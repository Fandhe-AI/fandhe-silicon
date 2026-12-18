//! テクスチャのコピーの引数を、背後実装を呼ぶ前に照らす純粋関数と、バッファ側の配置の値の型（TASK-1947）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばず、エラーの文字列のほかは確保しない。

use super::{
    TextureAspect, TextureCopySpec, TextureDimension, TextureExtent, TextureHandle,
    TextureUsageRole, validate_texture_usage_for_role,
};
use crate::error::ContractError;
use crate::memory::{BufferHandle, UsageRole, validate_usage_for_role};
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
fn mip_extent(tex: &TextureHandle, mip: u32) -> Result<(u32, u32, u32), ContractError> {
    if mip >= tex.mip_level_count() {
        return Err(reject("range", "mip level out of range"));
    }
    let size = tex.size();
    let shr = |v: u32| v.checked_shr(mip).unwrap_or(0).max(1);
    let width = shr(size.width);
    let height = match tex.dimension() {
        TextureDimension::D1 => 1,
        _ => shr(size.height),
    };
    let depth = match tex.dimension() {
        TextureDimension::D3 => shr(size.depth_or_array_layers),
        _ => size.depth_or_array_layers,
    };
    let (bw, bh) = tex.format().block_dimensions();
    let width = width
        .checked_next_multiple_of(bw)
        .ok_or_else(|| reject("range", "extent overflow"))?;
    let height = height
        .checked_next_multiple_of(bh)
        .ok_or_else(|| reject("range", "extent overflow"))?;
    Ok((width, height, depth))
}

fn check_range(
    spec: &TextureCopySpec<&TextureHandle>,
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
    spec: &TextureCopySpec<&TextureHandle>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    let format = spec.texture.format();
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
/// 用途・範囲・形式・面・サンプル数・ブロック・配置・バッファの大きさの順に照らし、
/// 最初に外れた所で返す。行ピッチは複数行のときだけ 256 の倍数を求める。
/// `offset` はブロックのバイト数の倍数で、深度・ステンシルの形式では 4 の倍数も求める。
/// バイト数の計算があふれたときも拒否する。
///
/// ```
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureHandle, TextureUsage, validate_buffer_to_texture_copy,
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
/// let tex = TextureHandle::__backend_new(1, 1, 1, &desc);
/// let buf = BufferHandle::__backend_new(1, 2, 1, 1024, BufferUsage::DOWNLOAD);
/// let layout = TextureDataLayout {
///     offset: 0,
///     bytes_per_row: Some(256),
///     rows_per_image: None,
/// };
/// assert!(validate_buffer_to_texture_copy(&buf, layout, TextureCopySpec::whole(&tex), ext).is_ok());
/// ```
///
/// 複数行で `bytes_per_row` が 256 の倍数でないと拒否する。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureHandle, TextureUsage, validate_buffer_to_texture_copy,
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
/// let tex = TextureHandle::__backend_new(1, 1, 1, &desc);
/// let buf = BufferHandle::__backend_new(1, 2, 1, 4096, BufferUsage::DOWNLOAD);
/// let layout = TextureDataLayout {
///     offset: 0,
///     bytes_per_row: Some(32),
///     rows_per_image: None,
/// };
/// assert!(matches!(
///     validate_buffer_to_texture_copy(&buf, layout, TextureCopySpec::whole(&tex), ext),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 外れた段の名前を載せた `ContractError::InvalidArgument`。
pub fn validate_buffer_to_texture_copy(
    buffer: &BufferHandle,
    layout: TextureDataLayout,
    dst: TextureCopySpec<&TextureHandle>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    // 用途。
    validate_texture_usage_for_role(dst.texture.usage(), TextureUsageRole::CopyDestination)?;
    validate_usage_for_role(buffer.usage(), UsageRole::CopyBufferToTextureSource)?;
    // 範囲。
    check_range(&dst, size)?;
    let format = dst.texture.format();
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
    if dst.texture.sample_count() != 1 {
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
    if !empty {
        if layout
            .bytes_per_row
            .is_some_and(|b| u64::from(b) < last_row)
        {
            return Err(reject("layout", "bytes_per_row is smaller than one row"));
        }
        if layout.rows_per_image.is_some_and(|r| u64::from(r) < hb) {
            return Err(reject("layout", "rows_per_image is smaller than one image"));
        }
    }
    // offset。
    // 4 の倍数は深度・ステンシルの形式に限り、それ以外はブロックのバイト数の倍数。
    if (format.is_depth_stencil_format() && !layout.offset.is_multiple_of(4))
        || !layout.offset.is_multiple_of(block_size)
    {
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
        Some(end) if end <= buffer.size() => Ok(()),
        _ => Err(reject("buffer-range", "copy exceeds the buffer")),
    }
}

/// テクスチャ間のコピーの引数を照らす。
///
/// 用途・範囲・形式・面・サンプル数・ブロックの順に照らし、最初に外れた所で返す。
/// 元と先の形式は sRGB の別を除いて等しく、面はすべての面を覆うものに限る。
/// 同じテクスチャの同じ mip で領域が重なるコピーは拒否する。
///
/// ```
/// use fandhe_silicon_core::texture::{
///     TextureCopySpec, TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
///     TextureUsage, validate_texture_to_texture_copy,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let ext = TextureExtent { width: 8, height: 8, depth_or_array_layers: 1 };
/// let make = |usage| {
///     let d = TextureDescriptor::new(TextureDimension::D2, ext, TextureFormat::Rgba8Unorm, usage);
///     TextureHandle::__backend_new(1, 1, 1, &d)
/// };
/// let src = make(TextureUsage::COPY_SRC);
/// let dst = make(TextureUsage::COPY_DST);
/// assert!(validate_texture_to_texture_copy(
///     TextureCopySpec::whole(&src),
///     TextureCopySpec::whole(&dst),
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
///     TextureCopySpec, TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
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
/// let t = TextureHandle::__backend_new(1, 1, 1, &d);
/// assert!(matches!(
///     validate_texture_to_texture_copy(TextureCopySpec::whole(&t), TextureCopySpec::whole(&t), ext),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 外れた段の名前を載せた `ContractError::InvalidArgument`。
pub fn validate_texture_to_texture_copy(
    src: TextureCopySpec<&TextureHandle>,
    dst: TextureCopySpec<&TextureHandle>,
    size: TextureExtent,
) -> Result<(), ContractError> {
    // 用途。
    validate_texture_usage_for_role(src.texture.usage(), TextureUsageRole::CopySource)?;
    validate_texture_usage_for_role(dst.texture.usage(), TextureUsageRole::CopyDestination)?;
    // 範囲。
    check_range(&src, size)?;
    check_range(&dst, size)?;
    let (sf, df) = (src.texture.format(), dst.texture.format());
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
    // サンプル数。
    if src.texture.sample_count() != 1 || dst.texture.sample_count() != 1 {
        return Err(reject("sample-count", "sample count must be 1"));
    }
    // ブロック。
    check_block(&src, size)?;
    check_block(&dst, size)?;
    // 重なり。
    if overlaps(&src, &dst, size) {
        return Err(reject("overlap", "source and destination regions overlap"));
    }
    Ok(())
}

/// 同じテクスチャの同じ mip で、3 軸とも領域が重なるか（大きさ 0 は重ならない）。
fn overlaps(
    src: &TextureCopySpec<&TextureHandle>,
    dst: &TextureCopySpec<&TextureHandle>,
    size: TextureExtent,
) -> bool {
    let (a, b) = (src.texture, dst.texture);
    if a.id != b.id || a.generation != b.generation || a.device_id != b.device_id {
        return false;
    }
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
    use std::sync::atomic::{AtomicU64, Ordering};

    fn ext(w: u32, h: u32, d: u32) -> TextureExtent {
        TextureExtent {
            width: w,
            height: h,
            depth_or_array_layers: d,
        }
    }

    fn tex(format: TextureFormat, e: TextureExtent, usage: TextureUsage) -> TextureHandle {
        let d = TextureDescriptor::new(TextureDimension::D2, e, format, usage);
        // 別のテクスチャとして区別できるよう、id を呼ぶたびに変える。
        static NEXT_ID: AtomicU64 = AtomicU64::new(100);
        TextureHandle::__backend_new(1, NEXT_ID.fetch_add(1, Ordering::Relaxed), 1, &d)
    }

    fn buf(size: u64) -> BufferHandle {
        BufferHandle::__backend_new(1, 2, 1, size, BufferUsage::DOWNLOAD)
    }

    fn lay(offset: u64, bpr: Option<u32>, rpi: Option<u32>) -> TextureDataLayout {
        TextureDataLayout {
            offset,
            bytes_per_row: bpr,
            rows_per_image: rpi,
        }
    }

    fn bt(
        b: &BufferHandle,
        l: TextureDataLayout,
        t: &TextureHandle,
        s: TextureExtent,
    ) -> Result<(), ContractError> {
        validate_buffer_to_texture_copy(b, l, TextureCopySpec::whole(t), s)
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
        assert!(validate_buffer_to_texture_copy(&b, lay(0, Some(256), None), spec, e).is_err());
    }

    const ORIGIN0: super::super::TextureOrigin = super::super::TextureOrigin { x: 0, y: 0, z: 0 };

    fn tex_d(
        dim: TextureDimension,
        format: TextureFormat,
        e: TextureExtent,
        mips: u32,
        usage: TextureUsage,
    ) -> TextureHandle {
        let mut d = TextureDescriptor::new(dim, e, format, usage);
        d.mip_level_count = mips;
        TextureHandle::__backend_new(1, 1, 1, &d)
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
        assert!(validate_buffer_to_texture_copy(&b, l, spec, ext(4, 4, 1)).is_err());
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
        assert!(validate_buffer_to_texture_copy(&b, l, at(1), ext(4, 4, 1)).is_ok());
        assert!(validate_buffer_to_texture_copy(&b, l, at(1), ext(8, 8, 1)).is_err());
        assert!(validate_buffer_to_texture_copy(&b, l, at(2), ext(2, 2, 1)).is_ok());
        assert!(validate_buffer_to_texture_copy(&b, l, at(3), ext(1, 1, 1)).is_err());
    }

    #[test]
    fn offset_alignment_depends_on_format() {
        let e = ext(4, 1, 1);
        let r8 = tex(TextureFormat::R8Unorm, e, TextureUsage::COPY_DST);
        assert!(bt(&buf(64), lay(1, None, None), &r8, e).is_ok());
        assert!(bt(&buf(64), lay(3, None, None), &r8, e).is_ok());
        let rgba = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_DST);
        assert!(bt(&buf(64), lay(2, None, None), &rgba, e).is_err());
        let s8 = tex(TextureFormat::Stencil8, e, TextureUsage::COPY_DST);
        let mut spec = TextureCopySpec::whole(&s8);
        spec.aspect = TextureAspect::StencilOnly;
        let b = buf(64);
        assert!(validate_buffer_to_texture_copy(&b, lay(4, None, None), spec, e).is_ok());
        assert!(validate_buffer_to_texture_copy(&b, lay(1, None, None), spec, e).is_err());
    }

    #[test]
    fn aspect_branches() {
        let e = ext(4, 4, 1);
        let b = buf(4096);
        let l = lay(0, Some(256), None);
        let with = |t: &TextureHandle, a| {
            let mut s = TextureCopySpec::whole(t);
            s.aspect = a;
            validate_buffer_to_texture_copy(&b, l, s, e)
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
        let bad_buf = BufferHandle::__backend_new(1, 2, 1, 4096, BufferUsage::UPLOAD);
        assert!(bt(&bad_buf, l, &ok, e).is_err());
        let mut d = TextureDescriptor::new(
            TextureDimension::D2,
            e,
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_DST,
        );
        d.sample_count = 4;
        let ms = TextureHandle::__backend_new(1, 1, 1, &d);
        assert!(bt(&buf(4096), l, &ms, e).is_err());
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
        assert!(validate_texture_to_texture_copy(at(0), at(4), half).is_ok());
        assert!(validate_texture_to_texture_copy(at(0), at(2), half).is_err());
        assert!(validate_texture_to_texture_copy(at(0), at(0), half).is_err());
        let mip = tex_d(
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            e,
            2,
            TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
        );
        let m0 = TextureCopySpec::whole(&mip);
        let m1 = TextureCopySpec::new(&mip, 1, ORIGIN0);
        assert!(validate_texture_to_texture_copy(m0, m1, ext(4, 4, 1)).is_ok());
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
        assert!(validate_buffer_to_texture_copy(&b, l, s, e).is_err());
        s.aspect = TextureAspect::DepthOnly;
        assert!(validate_buffer_to_texture_copy(&b, l, s, e).is_err());
        s.aspect = TextureAspect::StencilOnly;
        assert!(validate_buffer_to_texture_copy(&b, l, s, e).is_ok());
        assert!(validate_buffer_to_texture_copy(&b, l, s, ext(2, 4, 1)).is_err());
    }

    #[test]
    fn texture_to_texture_rules() {
        let e = ext(8, 8, 1);
        let a = tex(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_SRC);
        let b = tex(TextureFormat::Rgba8UnormSrgb, e, TextureUsage::COPY_DST);
        let c = tex(TextureFormat::Bgra8Unorm, e, TextureUsage::COPY_DST);
        let w = TextureCopySpec::whole;
        assert!(validate_texture_to_texture_copy(w(&a), w(&b), e).is_ok());
        assert!(validate_texture_to_texture_copy(w(&a), w(&c), e).is_err());
        assert!(validate_texture_to_texture_copy(w(&a), w(&b), ext(9, 8, 1)).is_err());
    }
}
