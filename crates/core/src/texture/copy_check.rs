//! テクスチャのコピーの引数を、背後実装を呼ぶ前に照らす純粋関数と、バッファ側の配置の値の型（TASK-1947）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばず、エラーの文字列のほかは確保しない。

use super::{
    TextureAspect, TextureCopySpec, TextureDescriptor, TextureDimension, TextureExtent,
    TextureUsageRole, validate_texture_usage_for_role,
};
use crate::error::ContractError;
use crate::memory::{BufferUsage, UsageRole, validate_usage_for_role};
use crate::texture_format::TextureFormat;

/// 行ピッチの整列（バイト）。複数行のコピーの `bytes_per_row` はこの倍数に限る。
pub const COPY_BYTES_PER_ROW_ALIGNMENT: u32 = 256;

/// バッファの側の配置。3 つの欄で閉じている。
///
/// ```
/// use fandhe_silicon_core::texture::TextureDataLayout;
///
/// let l = TextureDataLayout::default();
/// assert_eq!(l.offset, 0);
/// assert_eq!(l.bytes_per_row, None);
/// assert_eq!(l.rows_per_image, None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextureDataLayout {
    /// バッファの先頭から最初のブロックまでのバイト数。
    pub offset: u64,
    /// 行の間隔（バイト）。複数行のコピーでは必須。
    pub bytes_per_row: Option<u32>,
    /// 1 枚の中の行数。奥行き・層が 2 以上のコピーでは必須。
    pub rows_per_image: Option<u32>,
}

fn reject(stage: &str, detail: &str) -> ContractError {
    ContractError::InvalidArgument(format!("texture copy {stage}: {detail}"))
}

/// mip の段の大きさ（ブロックの倍数へ切り上げた幅・高さと、奥行きまたは層数）。
fn mip_extent(tex: &TextureDescriptor<'_>, mip: u32) -> Result<(u32, u32, u32), ContractError> {
    if mip >= tex.mip_level_count {
        return Err(reject("range", "mip level out of range"));
    }
    let size = tex.size;
    let shr = |v: u32| {
        v.checked_shr(mip)
            .map(|x| x.max(1))
            .ok_or_else(|| reject("range", "mip level out of range"))
    };
    let width = shr(size.width)?;
    let height = match tex.dimension {
        TextureDimension::D1 => 1,
        _ => shr(size.height)?,
    };
    let depth = match tex.dimension {
        TextureDimension::D3 => shr(size.depth_or_array_layers)?,
        _ => size.depth_or_array_layers,
    };
    let (bw, bh) = tex.format.block_dimensions();
    let width = width
        .checked_next_multiple_of(bw)
        .ok_or_else(|| reject("range", "extent overflow"))?;
    let height = height
        .checked_next_multiple_of(bh)
        .ok_or_else(|| reject("range", "extent overflow"))?;
    Ok((width, height, depth))
}

fn check_range(
    spec: &TextureCopySpec<&TextureDescriptor<'_>>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    let (w, h, d) = mip_extent(spec.texture, spec.mip_level)?;
    let end = |origin: u32, len: u32| origin.checked_add(len);
    let ok = end(spec.origin.x, size.width).is_some_and(|e| e <= w)
        && end(spec.origin.y, size.height).is_some_and(|e| e <= h)
        && end(spec.origin.z, size.depth_or_array_layers).is_some_and(|e| e <= d);
    if ok {
        Ok(())
    } else {
        Err(reject("range", "copy region exceeds the mip level"))
    }
}

/// `aspect` が `format` の面に当たるか。
fn aspect_in_format(format: TextureFormat, aspect: TextureAspect) -> bool {
    use TextureFormat as F;
    match aspect {
        TextureAspect::All => !format.is_multi_planar_format(),
        TextureAspect::StencilOnly => matches!(
            format,
            F::Stencil8 | F::Depth24PlusStencil8 | F::Depth32FloatStencil8
        ),
        TextureAspect::DepthOnly => matches!(
            format,
            F::Depth16Unorm
                | F::Depth24Plus
                | F::Depth32Float
                | F::Depth24PlusStencil8
                | F::Depth32FloatStencil8
        ),
        TextureAspect::Plane0 | TextureAspect::Plane1 => format.is_multi_planar_format(),
        _ => false,
    }
}

/// `aspect` が形式のすべての面を覆うか。
fn aspect_covers_all(format: TextureFormat, aspect: TextureAspect) -> bool {
    use TextureFormat as F;
    match aspect {
        TextureAspect::All => true,
        TextureAspect::DepthOnly => {
            matches!(format, F::Depth16Unorm | F::Depth24Plus | F::Depth32Float)
        }
        TextureAspect::StencilOnly => format == F::Stencil8,
        _ => false,
    }
}

/// 原点・大きさがブロックの倍数か、深度・ステンシルの形式では mip の段の全体か。
fn check_block(
    spec: &TextureCopySpec<&TextureDescriptor<'_>>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    let format = spec.texture.format;
    let (bw, bh) = format.block_dimensions();
    let aligned = spec.origin.x.is_multiple_of(bw)
        && spec.origin.y.is_multiple_of(bh)
        && size.width.is_multiple_of(bw)
        && size.height.is_multiple_of(bh);
    if !aligned {
        return Err(reject("block", "origin or size is not a block multiple"));
    }
    if format.is_depth_stencil_format() {
        let (w, h, _) = mip_extent(spec.texture, spec.mip_level)?;
        if spec.origin.x != 0 || spec.origin.y != 0 || size.width != w || size.height != h {
            return Err(reject(
                "block",
                "depth/stencil copy must cover the whole mip level",
            ));
        }
    }
    Ok(())
}

/// バッファからテクスチャへのコピーの引数を照らす。
///
/// 用途・範囲・多平面・面・形式・サンプル数・ブロック・配置・offset・行ピッチ・バッファの範囲の順に照らし、
/// 最初に外れた所で返す。バッファの大きさと用途、テクスチャの記述子は、背後実装が作成時に記録した値を渡す。行ピッチは複数行のときだけ 256 の倍数を求める。
/// `offset` は 4 とブロックのバイト数の両方の倍数に限る。
/// バイト数の計算があふれたときも拒否する。
///
/// ```
/// use fandhe_silicon_core::memory::BufferUsage;
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureUsage, validate_buffer_to_texture_copy,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let ext = TextureExtent { width: 8, height: 4, depth_or_array_layers: 1 };
/// let desc = TextureDescriptor::new(
///     TextureDimension::D2,
///     ext,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::COPY_DST,
/// );
/// let usage = BufferUsage::DOWNLOAD;
/// let layout = TextureDataLayout {
///     offset: 0,
///     bytes_per_row: Some(256),
///     rows_per_image: None,
/// };
/// assert!(validate_buffer_to_texture_copy(1024, usage, layout, TextureCopySpec::whole(&desc), ext).is_ok());
/// ```
///
/// 複数行で `bytes_per_row` が 256 の倍数でないと拒否する。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::BufferUsage;
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureUsage, validate_buffer_to_texture_copy,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let ext = TextureExtent { width: 8, height: 4, depth_or_array_layers: 1 };
/// let desc = TextureDescriptor::new(
///     TextureDimension::D2,
///     ext,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::COPY_DST,
/// );
/// let usage = BufferUsage::DOWNLOAD;
/// let layout = TextureDataLayout {
///     offset: 0,
///     bytes_per_row: Some(32),
///     rows_per_image: None,
/// };
/// assert!(matches!(
///     validate_buffer_to_texture_copy(4096, usage, layout, TextureCopySpec::whole(&desc), ext),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 外れた段の名前を載せた `ContractError::InvalidArgument`。
pub fn validate_buffer_to_texture_copy(
    buffer_size: u64,
    buffer_usage: BufferUsage,
    layout: TextureDataLayout,
    dst: TextureCopySpec<&TextureDescriptor<'_>>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    // 用途。
    validate_texture_usage_for_role(dst.texture.usage, TextureUsageRole::CopyDestination)?;
    validate_usage_for_role(buffer_usage, UsageRole::CopyBufferToTextureSource)?;
    // 範囲。
    check_range(&dst, size)?;
    let format = dst.texture.format;
    // 多平面。
    if format.is_multi_planar_format() {
        return Err(reject(
            "multi-planar",
            "multi-planar format is not supported",
        ));
    }
    // 面。
    if !aspect_in_format(format, dst.aspect)
        || (format.is_combined_depth_stencil_format() && dst.aspect == TextureAspect::All)
    {
        return Err(reject("aspect", "aspect does not select exactly one plane"));
    }
    // 形式。
    let depth_blocked = match format {
        TextureFormat::Depth24Plus | TextureFormat::Depth32Float => true,
        TextureFormat::Depth24PlusStencil8 | TextureFormat::Depth32FloatStencil8 => {
            dst.aspect == TextureAspect::DepthOnly
        }
        _ => false,
    };
    if depth_blocked {
        return Err(reject(
            "format",
            "format/aspect cannot be a copy destination",
        ));
    }
    // サンプル数。
    if dst.texture.sample_count != 1 {
        return Err(reject("sample-count", "sample count must be 1"));
    }
    // ブロック。
    check_block(&dst, size)?;
    let block_size = u64::from(
        format
            .block_copy_size(dst.aspect)
            .ok_or_else(|| reject("block", "no block size for format and aspect"))?,
    );
    let (bw, bh) = format.block_dimensions();
    let wb = u64::from(size.width / bw);
    let hb = u64::from(size.height / bh);
    let layers = u64::from(size.depth_or_array_layers);
    let last_row = wb
        .checked_mul(block_size)
        .ok_or_else(|| reject("layout", "row size overflow"))?;
    let empty = size.width == 0 || size.height == 0 || size.depth_or_array_layers == 0;
    let multi_row = hb >= 2 || layers >= 2;
    // 配置の要否と下限。
    if multi_row && layout.bytes_per_row.is_none() {
        return Err(reject("layout", "bytes_per_row is required"));
    }
    if layers >= 2 && layout.rows_per_image.is_none() {
        return Err(reject("layout", "rows_per_image is required"));
    }
    if layout
        .bytes_per_row
        .is_some_and(|b| u64::from(b) < last_row)
    {
        return Err(reject("layout", "bytes_per_row is smaller than one row"));
    }
    if layout.rows_per_image.is_some_and(|r| u64::from(r) < hb) {
        return Err(reject("layout", "rows_per_image is smaller than one image"));
    }
    // offset。
    // 全形式で 4 とブロックのバイト数の両方の倍数。
    if !layout.offset.is_multiple_of(4) || !layout.offset.is_multiple_of(block_size) {
        return Err(reject("offset", "offset is not aligned"));
    }
    // 行ピッチ。
    if multi_row
        && layout
            .bytes_per_row
            .is_some_and(|b| !b.is_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT))
    {
        return Err(reject("bytes-per-row", "bytes_per_row is not aligned"));
    }
    // バッファの範囲。
    let mut required: u64 = 0;
    if !empty {
        let bpr = layout.bytes_per_row.map(u64::from);
        if layers > 1 {
            let rpi = layout.rows_per_image.map(u64::from);
            let (Some(rpi), Some(bpr)) = (rpi, bpr) else {
                return Err(reject("layout", "layout values are required"));
            };
            required = (layers - 1)
                .checked_mul(rpi)
                .and_then(|v| v.checked_mul(bpr))
                .and_then(|v| required.checked_add(v))
                .ok_or_else(|| reject("buffer-range", "size overflow"))?;
        }
        if hb > 1 {
            let Some(bpr) = bpr else {
                return Err(reject("layout", "bytes_per_row is required"));
            };
            required = (hb - 1)
                .checked_mul(bpr)
                .and_then(|v| required.checked_add(v))
                .ok_or_else(|| reject("buffer-range", "size overflow"))?;
        }
        required = required
            .checked_add(last_row)
            .ok_or_else(|| reject("buffer-range", "size overflow"))?;
    }
    match layout.offset.checked_add(required) {
        Some(end) if end <= buffer_size => Ok(()),
        _ => Err(reject("buffer-range", "copy exceeds the buffer")),
    }
}

/// テクスチャ間のコピーの引数を照らす。
///
/// 用途・範囲・多平面・面・形式・次元・サンプル数・ブロック・重なりの順に照らし、最初に外れた所で返す。
/// 元と先の形式は sRGB の別を除いて等しく、次元も等しく、面はすべての面を覆うものに限る。
/// `same_texture` が真で、同じ mip の領域が重なるコピーは拒否する。
/// 記述子と `same_texture` は、背後実装が作成時に記録した値から渡す。
///
/// ```
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureUsage, validate_texture_to_texture_copy,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let ext = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let make = |usage| {
///     TextureDescriptor::new(TextureDimension::D2, ext, TextureFormat::Rgba8Unorm, usage)
/// };
/// let src = make(TextureUsage::COPY_SRC);
/// let dst = make(TextureUsage::COPY_DST);
/// assert!(validate_texture_to_texture_copy(
///     TextureCopySpec::whole(&src),
///     TextureCopySpec::whole(&dst),
///     false,
///     ext
/// )
/// .is_ok());
/// ```
///
/// 先の用途に `COPY_DST` が無いと拒否する。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureUsage, validate_texture_to_texture_copy,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let ext = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let d = TextureDescriptor::new(
///     TextureDimension::D2,
///     ext,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::COPY_SRC,
/// );
/// assert!(matches!(
///     validate_texture_to_texture_copy(TextureCopySpec::whole(&d), TextureCopySpec::whole(&d), false, ext),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 外れた段の名前を載せた `ContractError::InvalidArgument`。
pub fn validate_texture_to_texture_copy(
    src: TextureCopySpec<&TextureDescriptor<'_>>,
    dst: TextureCopySpec<&TextureDescriptor<'_>>,
    same_texture: bool,
    size: TextureExtent,
) -> Result<(), ContractError> {
    // 用途。
    validate_texture_usage_for_role(src.texture.usage, TextureUsageRole::CopySource)?;
    validate_texture_usage_for_role(dst.texture.usage, TextureUsageRole::CopyDestination)?;
    // 範囲。
    check_range(&src, size)?;
    check_range(&dst, size)?;
    let (sf, df) = (src.texture.format, dst.texture.format);
    // 多平面。
    if sf.is_multi_planar_format() || df.is_multi_planar_format() {
        return Err(reject(
            "multi-planar",
            "multi-planar format is not supported",
        ));
    }
    // 面。
    for (f, a) in [(sf, src.aspect), (df, dst.aspect)] {
        if !aspect_in_format(f, a) || !aspect_covers_all(f, a) {
            return Err(reject("aspect", "aspect must cover every plane"));
        }
    }
    // 形式。
    if sf.remove_srgb_suffix() != df.remove_srgb_suffix() {
        return Err(reject("format", "source and destination formats differ"));
    }
    // 次元。
    if src.texture.dimension != dst.texture.dimension {
        return Err(reject(
            "dimension",
            "source and destination dimensions differ",
        ));
    }
    // サンプル数。
    if src.texture.sample_count != 1 || dst.texture.sample_count != 1 {
        return Err(reject("sample-count", "sample count must be 1"));
    }
    // ブロック。
    check_block(&src, size)?;
    check_block(&dst, size)?;
    // 重なり。
    if same_texture && overlaps(&src, &dst, size) {
        return Err(reject("overlap", "source and destination regions overlap"));
    }
    Ok(())
}

/// 同じテクスチャの同じ mip で、3 軸とも領域が重なるか（大きさ 0 は重ならない）。
///
/// 同じテクスチャかどうかは呼び出し側が渡す（`same_texture`）。
fn overlaps(
    src: &TextureCopySpec<&TextureDescriptor<'_>>,
    dst: &TextureCopySpec<&TextureDescriptor<'_>>,
    size: TextureExtent,
) -> bool {
    if src.mip_level != dst.mip_level {
        return false;
    }
    let axis = |s: u32, d: u32, len: u32| {
        len > 0 && s < d.saturating_add(len) && d < s.saturating_add(len)
    };
    axis(src.origin.x, dst.origin.x, size.width)
        && axis(src.origin.y, dst.origin.y, size.height)
        && axis(src.origin.z, dst.origin.z, size.depth_or_array_layers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::BufferUsage;
    use crate::texture::{TextureDescriptor, TextureUsage};

    fn ext(w: u32, h: u32, d: u32) -> TextureExtent {
        TextureExtent {
            width: w,
            height: h,
            depth_or_array_layers: d,
        }
    }

    type Tex = TextureDescriptor<'static>;
    type Buf = (u64, BufferUsage);

    fn tex(format: TextureFormat, e: TextureExtent, usage: TextureUsage) -> Tex {
        TextureDescriptor::new(TextureDimension::D2, e, format, usage)
    }

    fn buf(size: u64) -> Buf {
        (size, BufferUsage::DOWNLOAD)
    }

    fn lay(offset: u64, bpr: Option<u32>, rpi: Option<u32>) -> TextureDataLayout {
        TextureDataLayout {
            offset,
            bytes_per_row: bpr,
            rows_per_image: rpi,
        }
    }

    fn bt(b: &Buf, l: TextureDataLayout, t: &Tex, s: TextureExtent) -> Result<(), ContractError> {
        validate_buffer_to_texture_copy(b.0, b.1, l, TextureCopySpec::whole(t), s)
    }

    #[test]
    fn buffer_to_texture_boundaries() {
        let e = ext(8, 4, 1);
        let t = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        // 終端がちょうど size() で通り、1 超えると拒む。
        let need = 256 * 3 + 32;
        assert!(bt(&buf(need), lay(0, Some(256), None), &t, e).is_ok());
        assert!(bt(&buf(need - 1), lay(0, Some(256), None), &t, e).is_err());
        // 1 行だけなら 256 の倍数でなくてよい。
        let one = ext(8, 1, 1);
        assert!(bt(&buf(64), lay(0, Some(32), None), &t, one).is_ok());
        // offset の整列。
        assert!(bt(&buf(4096), lay(2, Some(256), None), &t, e).is_err());
        // bytes_per_row が無い複数行。
        assert!(bt(&buf(4096), lay(0, None, None), &t, e).is_err());
        // 大きさ 0 は通る。
        assert!(bt(&buf(0), lay(0, None, None), &t, ext(0, 0, 0)).is_ok());
    }

    #[test]
    fn overflow_is_rejected_without_panic() {
        let e = ext(8, 4, 1);
        let t = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        let b = buf(u64::MAX);
        assert!(bt(&b, lay(u64::MAX - 3, Some(256), None), &t, e).is_err());
        let spec = TextureCopySpec::new(
            &t,
            0,
            super::super::TextureOrigin {
                x: u32::MAX,
                y: 0,
                z: 0,
            },
        );
        assert!(
            validate_buffer_to_texture_copy(b.0, b.1, lay(0, Some(256), None), spec, e).is_err()
        );
    }

    const ORIGIN0: super::super::TextureOrigin = super::super::TextureOrigin { x: 0, y: 0, z: 0 };

    fn tex_d(
        dim: TextureDimension,
        format: TextureFormat,
        e: TextureExtent,
        mips: u32,
        usage: TextureUsage,
    ) -> Tex {
        let mut d = TextureDescriptor::new(dim, e, format, usage);
        d.mip_level_count = mips;
        d
    }

    #[test]
    fn layers_and_3d_need_rows_per_image() {
        let e = ext(4, 4, 2);
        for dim in [TextureDimension::D2, TextureDimension::D3] {
            let t = tex_d(dim, TextureFormat::Rgba8Unorm, e, 1, TextureUsage::COPY_DST);
            let b = buf(1 << 20);
            assert!(bt(&b, lay(0, Some(256), None), &t, e).is_err());
            assert!(bt(&b, lay(0, Some(256), Some(3)), &t, e).is_err());
            assert!(bt(&b, lay(0, Some(256), Some(4)), &t, e).is_ok());
            // 終端: 256 * 4 + 256 * 3 + 16 バイト。
            let need = 256 * 4 + 256 * 3 + 16;
            assert!(bt(&buf(need), lay(0, Some(256), Some(4)), &t, e).is_ok());
            assert!(bt(&buf(need - 1), lay(0, Some(256), Some(4)), &t, e).is_err());
        }
    }

    #[test]
    fn compressed_block_multiples() {
        let e = ext(8, 8, 1);
        let t = tex(TextureFormat::Bc1RgbaUnorm, e, TextureUsage::COPY_DST);
        let b = buf(4096);
        let l = lay(0, Some(256), None);
        assert!(bt(&b, l, &t, e).is_ok());
        assert!(bt(&b, l, &t, ext(6, 8, 1)).is_err());
        assert!(bt(&b, l, &t, ext(8, 6, 1)).is_err());
        let spec = TextureCopySpec::new(&t, 0, super::super::TextureOrigin { x: 2, y: 0, z: 0 });
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, spec, ext(4, 4, 1)).is_err());
    }

    #[test]
    fn mip_levels_bound_the_range() {
        let e = ext(8, 8, 1);
        let t = tex_d(
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            e,
            3,
            TextureUsage::COPY_DST,
        );
        let b = buf(4096);
        let l = lay(0, Some(256), None);
        let at = |mip| TextureCopySpec::new(&t, mip, ORIGIN0);
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, at(1), ext(4, 4, 1)).is_ok());
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, at(1), ext(8, 8, 1)).is_err());
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, at(2), ext(2, 2, 1)).is_ok());
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, at(3), ext(1, 1, 1)).is_err());
    }

    #[test]
    fn offset_alignment_requires_four_and_block_multiple() {
        let e = ext(4, 1, 1);
        let r8 = tex(TextureFormat::R8Unorm, e, TextureUsage::COPY_DST);
        assert!(bt(&buf(64), lay(1, None, None), &r8, e).is_err());
        assert!(bt(&buf(64), lay(2, None, None), &r8, e).is_err());
        assert!(bt(&buf(64), lay(3, None, None), &r8, e).is_err());
        assert!(bt(&buf(64), lay(4, None, None), &r8, e).is_ok());
        let rgba = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        assert!(bt(&buf(64), lay(2, None, None), &rgba, e).is_err());
        let s8 = tex(TextureFormat::Stencil8, e, TextureUsage::COPY_DST);
        let mut spec = TextureCopySpec::whole(&s8);
        spec.aspect = TextureAspect::StencilOnly;
        let b = buf(64);
        assert!(validate_buffer_to_texture_copy(b.0, b.1, lay(4, None, None), spec, e).is_ok());
        assert!(validate_buffer_to_texture_copy(b.0, b.1, lay(1, None, None), spec, e).is_err());
    }

    #[test]
    fn aspect_branches() {
        let e = ext(4, 4, 1);
        let b = buf(4096);
        let l = lay(0, Some(256), None);
        let with = |t: &Tex, a| {
            let mut s = TextureCopySpec::whole(t);
            s.aspect = a;
            validate_buffer_to_texture_copy(b.0, b.1, l, s, e)
        };
        let color = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        assert!(with(&color, TextureAspect::All).is_ok());
        assert!(with(&color, TextureAspect::DepthOnly).is_err());
        assert!(with(&color, TextureAspect::StencilOnly).is_err());
        assert!(with(&color, TextureAspect::Plane0).is_err());
        let s8 = tex(TextureFormat::Stencil8, e, TextureUsage::COPY_DST);
        assert!(with(&s8, TextureAspect::StencilOnly).is_ok());
        assert!(with(&s8, TextureAspect::DepthOnly).is_err());
        let d32 = tex(TextureFormat::Depth32Float, e, TextureUsage::COPY_DST);
        assert!(with(&d32, TextureAspect::DepthOnly).is_err());
        let nv = tex(TextureFormat::NV12, e, TextureUsage::COPY_DST);
        assert!(with(&nv, TextureAspect::Plane0).is_err());
    }

    #[test]
    fn usage_and_sample_count_are_rejected() {
        let e = ext(4, 4, 1);
        let l = lay(0, Some(256), None);
        let no_usage = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_SRC);
        assert!(bt(&buf(4096), l, &no_usage, e).is_err());
        let ok = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        let bad_buf = (4096, BufferUsage::UPLOAD);
        assert!(bt(&bad_buf, l, &ok, e).is_err());
        let mut d = TextureDescriptor::new(
            TextureDimension::D2,
            e,
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_DST,
        );
        d.sample_count = 4;
        assert!(bt(&buf(4096), l, &d, e).is_err());
    }

    #[test]
    fn same_texture_overlap_is_rejected() {
        let e = ext(8, 8, 1);
        let t = tex(
            TextureFormat::Rgba8Unorm,
            e,
            TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
        );
        let at = |x| TextureCopySpec::new(&t, 0, super::super::TextureOrigin { x, y: 0, z: 0 });
        let half = ext(4, 8, 1);
        assert!(validate_texture_to_texture_copy(at(0), at(4), true, half).is_ok());
        assert!(validate_texture_to_texture_copy(at(0), at(2), true, half).is_err());
        assert!(validate_texture_to_texture_copy(at(0), at(0), true, half).is_err());
        // 別のテクスチャなら同じ位置でも通る。
        assert!(validate_texture_to_texture_copy(at(0), at(0), false, half).is_ok());
        let mip = tex_d(
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            e,
            2,
            TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
        );
        let m0 = TextureCopySpec::whole(&mip);
        let m1 = TextureCopySpec::new(&mip, 1, ORIGIN0);
        assert!(validate_texture_to_texture_copy(m0, m1, true, ext(4, 4, 1)).is_ok());
    }

    #[test]
    fn depth_stencil_rules() {
        let e = ext(4, 4, 1);
        let t = tex(
            TextureFormat::Depth32FloatStencil8,
            e,
            TextureUsage::COPY_DST,
        );
        let b = buf(4096);
        let l = lay(0, Some(256), None);
        let mut s = TextureCopySpec::whole(&t);
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, s, e).is_err());
        s.aspect = TextureAspect::DepthOnly;
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, s, e).is_err());
        s.aspect = TextureAspect::StencilOnly;
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, s, e).is_ok());
        assert!(validate_buffer_to_texture_copy(b.0, b.1, l, s, ext(2, 4, 1)).is_err());
    }

    #[test]
    fn texture_to_texture_rules() {
        let e = ext(8, 8, 1);
        let a = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_SRC);
        let b = tex(TextureFormat::Rgba8UnormSrgb, e, TextureUsage::COPY_DST);
        let c = tex(TextureFormat::Bgra8Unorm, e, TextureUsage::COPY_DST);
        let w = TextureCopySpec::whole;
        assert!(validate_texture_to_texture_copy(w(&a), w(&b), false, e).is_ok());
        assert!(validate_texture_to_texture_copy(w(&a), w(&c), false, e).is_err());
        assert!(validate_texture_to_texture_copy(w(&a), w(&b), false, ext(9, 8, 1)).is_err());
    }

    #[test]
    fn partial_zero_extent_still_checks_layout_lower_bounds() {
        let t = tex(
            TextureFormat::Rgba8Unorm,
            ext(8, 4, 1),
            TextureUsage::COPY_DST,
        );
        let b = buf(4096);
        // 幅 0・高さ 4 でも、指定した bytes_per_row は下限（0）以上ならよく、rows_per_image は 4 未満を拒む。
        assert!(bt(&b, lay(0, Some(256), Some(4)), &t, ext(0, 4, 1)).is_ok());
        assert!(bt(&b, lay(0, Some(256), Some(3)), &t, ext(0, 4, 1)).is_err());
        // 幅 8・高さ 0 は 1 行 32 バイト未満の bytes_per_row を拒む。
        assert!(bt(&b, lay(0, Some(16), None), &t, ext(8, 0, 1)).is_err());
        assert!(bt(&b, lay(0, Some(32), None), &t, ext(8, 0, 1)).is_ok());
        assert!(bt(&b, lay(0, None, None), &t, ext(0, 0, 0)).is_ok());
    }

    #[test]
    fn bytes_per_row_alignment_boundary() {
        let e = ext(8, 2, 1);
        let t = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        let b = buf(1 << 16);
        assert!(bt(&b, lay(0, Some(COPY_BYTES_PER_ROW_ALIGNMENT), None), &t, e).is_ok());
        assert!(
            bt(
                &b,
                lay(0, Some(COPY_BYTES_PER_ROW_ALIGNMENT - 1), None),
                &t,
                e
            )
            .is_err()
        );
        assert!(
            bt(
                &b,
                lay(0, Some(COPY_BYTES_PER_ROW_ALIGNMENT + 1), None),
                &t,
                e
            )
            .is_err()
        );
    }

    #[test]
    fn dimensions_d1_d3_and_dimension_mismatch() {
        let d1 = tex_d(
            TextureDimension::D1,
            TextureFormat::Rgba8Unorm,
            ext(8, 1, 1),
            1,
            TextureUsage::COPY_DST,
        );
        assert!(bt(&buf(64), lay(0, None, None), &d1, ext(8, 1, 1)).is_ok());
        assert!(bt(&buf(64), lay(0, None, None), &d1, ext(8, 2, 1)).is_err());
        let d3 = tex_d(
            TextureDimension::D3,
            TextureFormat::Rgba8Unorm,
            ext(4, 4, 4),
            2,
            TextureUsage::COPY_DST,
        );
        let l = lay(0, Some(256), Some(4));
        assert!(bt(&buf(1 << 16), l, &d3, ext(4, 4, 4)).is_ok());
        assert!(bt(&buf(1 << 16), l, &d3, ext(4, 4, 5)).is_err());
        // 次元の違うテクスチャ間のコピーは拒む。
        let src = tex(
            TextureFormat::Rgba8Unorm,
            ext(4, 4, 4),
            TextureUsage::COPY_SRC,
        );
        let mut dst = d3;
        dst.usage = TextureUsage::COPY_DST;
        let w = TextureCopySpec::whole;
        assert!(validate_texture_to_texture_copy(w(&src), w(&dst), false, ext(4, 4, 4)).is_err());
    }

    #[test]
    fn compressed_depth_and_plane_formats_in_texture_copy() {
        let e = ext(8, 8, 1);
        let run = |f| {
            let (s, d) = (
                tex(f, e, TextureUsage::COPY_SRC),
                tex(f, e, TextureUsage::COPY_DST),
            );
            validate_texture_to_texture_copy(
                TextureCopySpec::whole(&s),
                TextureCopySpec::whole(&d),
                false,
                e,
            )
        };
        assert!(run(TextureFormat::Bc1RgbaUnorm).is_ok());
        assert!(run(TextureFormat::Depth32FloatStencil8).is_ok());
        assert!(run(TextureFormat::NV12).is_err());
    }
}
