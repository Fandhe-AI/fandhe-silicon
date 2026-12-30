//! GL の device の、バッファからテクスチャへのコピーの記録と実行（TASK-2681 のポインタ）。
//!
//! 記録の関数は GL を呼ばない。実行の関数は投入が、context の順番を持ったまま記録の順に呼ぶ。CPU 側のメモリを持つ
//! バッファは、実行の時点の中身を書く。

#![forbid(unsafe_code)]

use fandhe_silicon_core::texture::{
    TextureAspect, TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureExtent,
    TextureHandle, TextureOrigin, validate_buffer_to_texture_copy,
};

use super::super::encoder::Command;
use super::super::format::{self, Pixels};
use super::super::gl::{Region, Strides, Unpack};
use super::super::texture::{self, GL_TEXTURE_CUBE_MAP_POSITIVE_X};
use super::*;

const OP: &str = "copy_buffer_to_texture";

/// 記録した、バッファからテクスチャへのコピー。値は記録の時に照らしたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::backend_gl) struct TextureCopy {
    /// 元のバッファの識別子。
    pub(in crate::backend_gl) src: u64,
    /// 元の中の並び。
    pub(super) layout: TextureDataLayout,
    /// 先のテクスチャの識別子。
    pub(in crate::backend_gl) dst: u64,
    pub(super) mip_level: u32,
    pub(super) origin: TextureOrigin,
    pub(super) size: TextureExtent,
}

/// 層を持つ target の、z の offset。配列と cube 配列は層の番号、3 次元は原点の z。ほかの target は `None`。
fn layer_offset(target: texture::Target, z: u32) -> Option<i32> {
    use texture::Target as T;
    match target {
        T::D2Array | T::CubeMapArray | T::D3 => i32::try_from(z).ok(),
        T::D2 | T::CubeMap | T::D2Multisample => None,
    }
}

/// 元の中のブロックの並び。単位はバイトと、ブロックの行。
#[derive(Debug, Clone, Copy)]
struct Blocks {
    /// 1 ブロックのバイト数。
    block: u64,
    /// ブロックの行の、中身のバイト数。
    row: u64,
    /// 1 枚の、ブロックの行の数。
    rows: u64,
    /// 行の先頭どうしの間。
    pitch: u64,
    /// 枚の先頭どうしの間。
    image: u64,
    /// 層の数。
    layers: u64,
}

impl Blocks {
    /// `layout` と大きさから数える。数が `u64` に収まらなければ `None`。
    fn new(layout: TextureDataLayout, [wide, rows, layers]: [u32; 3], block: u32) -> Option<Self> {
        let block = u64::from(block);
        let row = u64::from(wide).checked_mul(block)?;
        let pitch = layout.bytes_per_row.map_or(row, u64::from);
        let image = pitch.checked_mul(u64::from(layout.rows_per_image.unwrap_or(rows)))?;
        Some(Self {
            block,
            row,
            rows: u64::from(rows),
            pitch,
            image,
            layers: u64::from(layers),
        })
    }

    /// 先頭から、最後の中身のバイトの次まで。大きさは 0 でないこと。
    fn len(&self) -> Option<u64> {
        let images = self.layers.checked_sub(1)?.checked_mul(self.image)?;
        let lines = self.rows.checked_sub(1)?.checked_mul(self.pitch)?;
        images.checked_add(lines)?.checked_add(self.row)
    }

    /// 行の間に詰め物が無いか。
    fn rows_packed(&self) -> bool {
        self.rows < 2 || self.pitch == self.row
    }
}

/// 元のバッファ。`offset` を進めて、何回かに分けて読む。
#[derive(Clone, Copy)]
struct Source<'a>(&'a LiveBuffer);

impl<'a> Source<'a> {
    /// `offset` バイト目から読ませる元。GL の buffer も読める CPU 側のメモリも無ければ `None`。
    fn at(self, offset: u64) -> Option<Unpack<'a>> {
        match &self.0.name {
            Some(buffer) => Some(Unpack::Buffer {
                buffer,
                len: self.0.byte_len,
                offset,
            }),
            None => {
                let start = usize::try_from(offset).ok()?;
                // 対応付け中のバッファを使う投入は、番号を取る前に拒んでいる。ビューを貸していれば読まない。
                let bytes = self.0.memory.as_ref()?.bytes().ok()?;
                Some(Unpack::Memory(bytes.get(start..)?))
            }
        }
    }
}

impl GlDevice {
    /// `encoder` の記録に、`src` の中身を `dst` のテクスチャへ写す命令を足す。
    ///
    /// - 照らす順は、ロスト（`DeviceLost`）、記録先、device（`DeviceMismatch`）、表に在るか、共通の検査
    ///   （`validate_buffer_to_texture_copy`。後ろはどれも `InvalidArgument`）、この context で書けるか
    ///   （`Unsupported`）。大きさが 0 なら、全部を通した後に何も足さない。
    /// - 書けないのは、深度とステンシルを持つ形式のステンシル、GL 4.4 より前の context の `Stencil8`、GLES の
    ///   context の `Bgra8*`。
    /// - 拒んだときは、記録を変えない。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no product code records a buffer to texture copy")
    )]
    pub(super) fn record_buffer_to_texture(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        layout: TextureDataLayout,
        dst: TextureCopySpec<&TextureHandle>,
        size: TextureExtent,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        if dst.texture.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let (src, byte_len, usage) = {
            let buffers = self.lock_buffers();
            let id = self.checked_buffer(&buffers, src)?;
            let buffer = buffers.held(id);
            (id, buffer.byte_len, buffer.usage)
        };
        let desc = self.texture_descriptor(dst.texture)?;
        let mut checked = TextureCopySpec::new(&desc, dst.mip_level, dst.origin);
        checked.aspect = dst.aspect;
        validate_buffer_to_texture_copy(byte_len, usage, layout, checked, size)?;

        let format = format::describe(desc.format).ok_or_else(|| unsupported(OP))?;
        // 深度とステンシルを持つ形式で、ここまで通るのはステンシルだけの指定。画素の並びは 2 つの面の組なので、渡せない。
        if desc.format.is_combined_depth_stencil_format()
            || !format
                .pixels
                .is_none_or(|pixels| Pixels::is_uploadable(pixels, self.context))
        {
            return Err(unsupported(OP));
        }
        if size.width == 0 || size.height == 0 || size.depth_or_array_layers == 0 {
            return Ok(());
        }
        let copy = TextureCopy {
            src,
            layout,
            dst: dst.texture.__backend_id(),
            mip_level: dst.mip_level,
            origin: dst.origin,
            size,
        };
        let command = Command::CopyBufferToTexture(copy);
        self.encoders.record(encoder.__backend_id(), command)?;
        encoder.__backend_record();
        Ok(())
    }

    /// `CopyBufferToTexture` の実行。テクスチャを束縛して書き、束縛を解く。
    ///
    /// `Err` は、元が足りないか、書き込み先が受けないときの操作の名前。それより後ろの分は書かない。
    pub(super) fn run_buffer_to_texture(
        &self,
        gl: &Current<'_>,
        copy: TextureCopy,
    ) -> Result<(), &'static str> {
        // 表の錠は、バッファ、テクスチャの順に取る。
        let buffers = self.lock_buffers();
        let textures = self.lock_textures();
        let (name, target, desc) = textures.held(copy.dst).ok_or(OP)?;
        gl.bind_texture(target, Some(name));
        let written = write(gl, buffers.held(copy.src), target, desc, copy);
        gl.bind_texture(target, None);
        written.ok_or(OP)
    }
}

/// 束縛したテクスチャへ、元の中身を書く。書けなければ `None`。
fn write(
    gl: &Current<'_>,
    buffer: &LiveBuffer,
    target: texture::Target,
    desc: &TextureDescriptor<'_>,
    copy: TextureCopy,
) -> Option<()> {
    let TextureCopy {
        layout,
        mip_level,
        origin,
        size,
        ..
    } = copy;
    let format = format::describe(desc.format)?;
    let (block_width, block_height) = desc.format.block_dimensions();
    let block = desc.format.block_copy_size(TextureAspect::All)?;
    let counts = [
        size.width / block_width,
        size.height / block_height,
        size.depth_or_array_layers,
    ];
    let blocks = Blocks::new(layout, counts, block)?;
    // 渡す直前にも、読む長さがバッファに収まることを照らす。
    let end = layout.offset.checked_add(blocks.len()?)?;
    if end > buffer.byte_len {
        return None;
    }
    // GL が受けるのは、mip の段の大きさまで。共通の検査は、ブロックの倍数へ切り上げた大きさまで通す。
    let level_size = |base: u32| base.checked_shr(mip_level).unwrap_or(0).max(1);
    let width = size
        .width
        .min(level_size(desc.size.width).saturating_sub(origin.x));
    let height = size
        .height
        .min(level_size(desc.size.height).saturating_sub(origin.y));
    let int = |value: u32| i32::try_from(value).ok();
    let region = Region {
        target: target as u32,
        level: int(mip_level)?,
        origin: [int(origin.x)?, int(origin.y)?],
        size: [int(width)?, int(height)?],
        layers: None,
    };
    // 書く画像の組と、その元の先頭。cube は面ごと、ほかは 1 つ。
    let images = match target {
        texture::Target::D2 => vec![(region, layout.offset, blocks)],
        texture::Target::CubeMap => (0..size.depth_or_array_layers)
            .map(|face| {
                let index = origin.z.checked_add(face).filter(|index| *index < 6)?;
                let region = Region {
                    target: GL_TEXTURE_CUBE_MAP_POSITIVE_X + index,
                    ..region
                };
                let start = u64::from(face).checked_mul(blocks.image)?;
                let start = start.checked_add(layout.offset)?;
                Some((
                    region,
                    start,
                    Blocks {
                        layers: 1,
                        ..blocks
                    },
                ))
            })
            .collect::<Option<Vec<_>>>()?,
        layered => {
            let layers = [
                layer_offset(layered, origin.z)?,
                int(size.depth_or_array_layers)?,
            ];
            let region = Region {
                layers: Some(layers),
                ..region
            };
            vec![(region, layout.offset, blocks)]
        }
    };
    let source = Source(buffer);
    for (region, start, blocks) in images {
        match format.pixels {
            Some(pixels) => write_pixels(gl, source, region, pixels, start, blocks)?,
            None => write_blocks(
                gl,
                source,
                region,
                format.internal,
                block_height,
                start,
                blocks,
            )?,
        }
    }
    Some(())
}

/// `region` の `layer` 番の層だけの範囲。層を持たない範囲はそのまま。
fn one_layer(region: Region, layer: u64) -> Option<Region> {
    let index = i32::try_from(layer).ok()?;
    let layers = match region.layers {
        Some([z, _]) => Some([z.checked_add(index)?, 1]),
        None => None,
    };
    Some(Region { layers, ..region })
}

/// `start` から `stride` ずつの `index` 番目の位置。
fn advanced(start: u64, index: u64, stride: u64) -> Option<u64> {
    index.checked_mul(stride)?.checked_add(start)
}

/// 非圧縮の画素を 1 回で書く。行と枚の間は、`UNPACK_*` で飛ばす。
fn write_pixels(
    gl: &Current<'_>,
    source: Source<'_>,
    region: Region,
    pixels: Pixels,
    start: u64,
    blocks: Blocks,
) -> Option<()> {
    // 行も枚も 1 つなら、間は読まれないので、詰まっているとする。複数なら、行ピッチは 256 の倍数で、画素の倍数。
    let row_length = if blocks.rows < 2 && blocks.layers < 2 {
        0
    } else if blocks.pitch.is_multiple_of(blocks.block) {
        i32::try_from(blocks.pitch / blocks.block).ok()?
    } else {
        return None;
    };
    let image_height = if blocks.layers < 2 {
        0
    } else {
        i32::try_from(blocks.image.checked_div(blocks.pitch)?).ok()?
    };
    let strides = Strides {
        row_length,
        image_height,
    };
    gl.write_texture_pixels(region, pixels, source.at(start)?, strides)
        .ok()
}

/// 圧縮のブロックを書く。GL に渡すのは中身だけで、詰め物があれば分けて書く。
///
/// - 行も枚も詰まっていれば、1 回。
/// - 行は詰まっていて枚の間に詰め物があれば、層ごと。
/// - 行の間に詰め物があれば、層のブロックの行ごと。
fn write_blocks(
    gl: &Current<'_>,
    source: Source<'_>,
    region: Region,
    internal: u32,
    block_height: u32,
    start: u64,
    blocks: Blocks,
) -> Option<()> {
    let send = |region: Region, offset: u64, size: u64| {
        let size = i32::try_from(size).ok()?;
        gl.write_compressed_texture(region, internal, source.at(offset)?, size)
            .ok()
    };
    let image_bytes = blocks.row.checked_mul(blocks.rows)?;
    let rows_packed = blocks.rows_packed();
    if rows_packed && (blocks.layers < 2 || blocks.image == image_bytes) {
        return send(region, start, image_bytes.checked_mul(blocks.layers)?);
    }
    let block_height = i32::try_from(block_height).ok()?;
    for layer in 0..blocks.layers {
        let region = one_layer(region, layer)?;
        let base = advanced(start, layer, blocks.image)?;
        if rows_packed {
            send(region, base, image_bytes)?;
            continue;
        }
        for line in 0..blocks.rows {
            let above = i32::try_from(line).ok()?.checked_mul(block_height)?;
            let [x, y] = region.origin;
            let [width, height] = region.size;
            // 渡す高さが残っていない行は、書かずに失敗にする。
            let rest = height.checked_sub(above).filter(|rest| *rest > 0)?;
            let region = Region {
                origin: [x, y.checked_add(above)?],
                size: [width, block_height.min(rest)],
                ..region
            };
            send(region, advanced(base, line, blocks.pitch)?, blocks.row)?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::texture::{TextureDimension, TextureUsage};
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{Call, GlCall, Logged, SimulatedMarks, Simulation};
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile::Core;
    use super::*;

    const ES30: ContextVersion = ContextVersion::Es((3, 0));
    const DOWNLOAD: BufferUsage = BufferUsage::DOWNLOAD;
    const UPLOAD: BufferUsage = BufferUsage::UPLOAD;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    struct Fixture {
        source: Arc<SimulatedMarks>,
    }

    impl Fixture {
        /// `glBufferStorage` を使えない GLES 3.0 の device を開く。
        fn open() -> (Self, GlDevice) {
            Self::open_as(ES30)
        }

        fn open_as(context: ContextVersion) -> (Self, GlDevice) {
            // 投入の fence は `GL_SIGNALED`。
            Self::open_with(context, 0x9119)
        }

        /// バッファの名前は 61 から、テクスチャの名前は 71 から。`status` は fence の状態の答え。
        fn open_with(context: ContextVersion, status: u64) -> (Self, GlDevice) {
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22, 61, 62, 63, 64, 65])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(Call::Gl(GlCall::GenTextures), &[71, 72, 73, 74, 75])
                .answering(Call::Gl(GlCall::FenceSync), &[81, 82, 83, 84])
                .answering(Call::Gl(GlCall::GetError), &[0; 64])
                .answering(Call::Gl(GlCall::ClientWaitSync), &[0x911C; 8])
                .answering(Call::Gl(GlCall::GetSynciv), &[status; 16]);
            let values: GlValues = SAMPLE.gl;
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let device =
                GlDevice::open(part, String::new(), None, labels, context, request).unwrap();
            (Self { source }, device)
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }
    }

    /// 1 段の、標本が 1 つのテクスチャ。大きさは幅・高さ・層数。
    fn texture(
        device: &GlDevice,
        dimension: TextureDimension,
        format: TextureFormat,
        [width, height, layers]: [u32; 3],
    ) -> TextureHandle {
        let size = extent([width, height, layers]);
        let usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
        let desc = TextureDescriptor::new(dimension, size, format, usage);
        device.create_texture(&desc).unwrap()
    }

    fn rgba(device: &GlDevice, size: [u32; 3]) -> TextureHandle {
        let format = TextureFormat::Rgba8Unorm;
        texture(device, TextureDimension::D2, format, size)
    }

    fn extent([width, height, layers]: [u32; 3]) -> TextureExtent {
        TextureExtent {
            width,
            height,
            depth_or_array_layers: layers,
        }
    }

    fn layout(offset: u64, bytes_per_row: Option<u32>, rows: Option<u32>) -> TextureDataLayout {
        TextureDataLayout {
            offset,
            bytes_per_row,
            rows_per_image: rows,
        }
    }

    /// mip 0 の、`origin` から。
    fn at(texture: &TextureHandle, origin: [u32; 3]) -> TextureCopySpec<&TextureHandle> {
        let [x, y, z] = origin;
        let at = TextureOrigin { x, y, z };
        TextureCopySpec::new(texture, 0, at)
    }

    /// CPU 側のメモリを持つ、`bytes` を入れたバッファ。
    fn memory_buffer(device: &GlDevice, bytes: &[u8], usage: BufferUsage) -> BufferHandle {
        let buffer = device
            .allocate(bytes.len() as u64, WRITE | DOWNLOAD | usage)
            .unwrap();
        put(device, &buffer, bytes);
        buffer
    }

    fn put(device: &GlDevice, buffer: &BufferHandle, bytes: &[u8]) {
        let mut buffers = device.lock_buffers();
        let buffer = buffers.held_mut(buffer.__backend_id());
        let memory = buffer.memory.as_mut().expect("the buffer has a CPU side");
        memory
            .bytes_mut()
            .expect("no view is lent")
            .copy_from_slice(bytes);
    }

    /// 1 つの記録先に `record` で積んで投入する。
    fn submit(
        device: &GlDevice,
        record: impl FnOnce(&mut CommandEncoder),
    ) -> Result<SubmitToken, ContractError> {
        let mut encoder = device.create_encoder();
        record(&mut encoder);
        device.submit_recorded(vec![encoder], &[], &[])
    }

    /// テクスチャへ書いた呼び出しの引数。
    fn writes(calls: &[Logged]) -> Vec<&str> {
        let is_write = |call: Call| {
            [
                GlCall::TexSubImage2D,
                GlCall::TexSubImage3D,
                GlCall::CompressedTexSubImage2D,
                GlCall::CompressedTexSubImage3D,
            ]
            .map(Call::Gl)
            .contains(&call)
        };
        let written = calls.iter().filter(|logged| is_write(logged.call));
        written.map(|logged| logged.args.as_str()).collect()
    }

    /// 束縛と `glPixelStorei` と書き込みの呼び出し。
    fn uploads(calls: &[Logged]) -> Vec<String> {
        let kept = |logged: &&Logged| {
            let name = match logged.call {
                Call::Gl(call) => call,
                _ => return false,
            };
            matches!(
                name,
                GlCall::BindTexture
                    | GlCall::BindBuffer
                    | GlCall::PixelStorei
                    | GlCall::TexSubImage2D
                    | GlCall::TexSubImage3D
            )
        };
        let line = |logged: &Logged| match logged.call {
            Call::Gl(call) => format!("{} {}", call.function(), logged.args),
            _ => String::new(),
        };
        calls.iter().filter(kept).map(line).collect()
    }

    // GL-270
    #[test]
    fn a_copy_from_a_cpu_buffer_writes_its_bytes_at_the_submission() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = memory_buffer(&device, &[1, 2, 3, 4, 5, 6, 7, 8], UPLOAD);
        let mut encoder = device.create_encoder();
        let ((), calls) = fixture.during(|| {
            let layout = layout(0, None, None);
            let size = extent([2, 1, 1]);
            let target = at(&texture, [1, 2, 0]);
            device
                .record_buffer_to_texture(&mut encoder, &source, layout, target, size)
                .unwrap();
        });
        assert_eq!(uploads(&calls), [""; 0]);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        result.unwrap();
        assert_eq!(
            uploads(&calls),
            [
                "glBindTexture 0x0DE1 71",
                "glBindBuffer 0x88EC 0",
                "glPixelStorei Unpack=1",
                "glPixelStorei RowLength=0",
                "glPixelStorei ImageHeight=0",
                "glTexSubImage2D 0x0DE1 0 1,2 2x1 0x1908 0x1401 [1, 2, 3, 4, 5, 6, 7, 8]",
                "glPixelStorei RowLength=0",
                "glPixelStorei ImageHeight=0",
                "glBindTexture 0x0DE1 0",
            ]
        );
    }

    // GL-270
    #[test]
    fn a_copy_from_a_gl_buffer_binds_it_for_unpacking_and_passes_the_offset() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(1024, DOWNLOAD).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                let layout = layout(8, Some(256), None);
                let size = extent([3, 2, 1]);
                let target = at(&texture, [0, 0, 0]);
                device
                    .record_buffer_to_texture(encoder, &source, layout, target, size)
                    .unwrap();
            })
        });
        result.unwrap();
        assert_eq!(
            uploads(&calls),
            [
                "glBindTexture 0x0DE1 71",
                "glBindBuffer 0x88EC 61",
                "glPixelStorei Unpack=1",
                "glPixelStorei RowLength=64",
                "glPixelStorei ImageHeight=0",
                "glTexSubImage2D 0x0DE1 0 0,0 3x2 0x1908 0x1401 offset=8",
                "glPixelStorei RowLength=0",
                "glPixelStorei ImageHeight=0",
                "glBindBuffer 0x88EC 0",
                "glBindTexture 0x0DE1 0",
            ]
        );
    }

    /// 9 の詰め物の中の、`start` から `stride` おきに、2 バイトずつの中身を置いたバイト。
    fn rows_of(len: usize, starts: &[usize]) -> Vec<u8> {
        let mut bytes = vec![9; len];
        for (row, &start) in starts.iter().enumerate() {
            let first = u8::try_from(row * 2 + 1).unwrap();
            bytes[start..start + 2].copy_from_slice(&[first, first + 1]);
        }
        bytes
    }

    // GL-270
    #[test]
    fn layered_targets_are_written_in_one_call_without_the_padding() {
        let (fixture, device) = Fixture::open();
        let format = TextureFormat::R8Unorm;
        // 行の間は 256、層の間は 3 行。
        let bytes = rows_of(1028, &[0, 256, 768, 1024]);
        let source = memory_buffer(&device, &bytes, UPLOAD);
        for (dimension, name) in [(TextureDimension::D2, 71), (TextureDimension::D3, 72)] {
            let texture = texture(&device, dimension, format, [2, 2, 4]);
            let (result, calls) = fixture.during(|| {
                submit(&device, |encoder| {
                    let layout = layout(0, Some(256), Some(3));
                    let size = extent([2, 2, 2]);
                    let target = at(&texture, [0, 0, 1]);
                    device
                        .record_buffer_to_texture(encoder, &source, layout, target, size)
                        .unwrap();
                })
            });
            result.unwrap();
            let target = if name == 71 { "0x8C1A" } else { "0x806F" };
            let uploads = uploads(&calls);
            assert!(uploads.contains(&format!("glBindTexture {target} {name}")));
            assert!(uploads.contains(&"glPixelStorei RowLength=256".to_owned()));
            assert!(uploads.contains(&"glPixelStorei ImageHeight=3".to_owned()));
            let write = format!(
                "glTexSubImage3D {target} 0 0,0,1 2x2x2 0x1903 0x1401 [1, 2, 3, 4, 5, 6, 7, 8]"
            );
            assert!(uploads.contains(&write), "{uploads:?}");
        }
    }

    // GL-270
    #[test]
    fn a_cube_is_written_face_by_face_with_an_advancing_offset() {
        let (fixture, device) = Fixture::open();
        let format = TextureFormat::Rgba8Unorm;
        // 6 層の正方形のテクスチャは、cube になる。
        let texture = texture(&device, TextureDimension::D2, format, [4, 4, 6]);
        let source = device.allocate(8192, DOWNLOAD).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                let layout = layout(16, Some(256), Some(5));
                let size = extent([4, 4, 3]);
                let target = at(&texture, [0, 0, 2]);
                device
                    .record_buffer_to_texture(encoder, &source, layout, target, size)
                    .unwrap();
            })
        });
        result.unwrap();
        let expected = [(0x8517, 16), (0x8518, 1296), (0x8519, 2576)]
            .map(|(face, offset)| format!("{face:#06X} 0 0,0 4x4 0x1908 0x1401 offset={offset}"));
        assert_eq!(writes(&calls), expected);
    }

    // GL-270
    #[test]
    fn a_copy_sees_the_memory_in_the_order_of_the_records() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = memory_buffer(&device, &[1; 8], UPLOAD);
        let other = memory_buffer(&device, &[2; 8], UPLOAD);
        let copy = |encoder: &mut CommandEncoder| {
            let layout = layout(0, None, None);
            let size = extent([2, 1, 1]);
            let target = at(&texture, [0, 0, 0]);
            device
                .record_buffer_to_texture(encoder, &source, layout, target, size)
                .unwrap();
        };
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                copy(encoder);
                device
                    .record_copy(encoder, (&other, 0), (&source, 0), 8)
                    .unwrap();
                copy(encoder);
                // 記録の後に書いた中身も、投入の時点の中身として読む。
                put(&device, &other, &[3; 8]);
            })?;
            // 前の投入の完了を待たずに、次を投入する。
            submit(&device, |encoder| {
                device.clear_buffer(encoder, &source, 4, 4).unwrap();
                copy(encoder);
            })
        });
        result.unwrap();
        let expected = ["[1, 1, 1, 1, 1, 1, 1, 1]", "[3, 3, 3, 3, 3, 3, 3, 3]"]
            .into_iter()
            .chain(["[3, 3, 3, 3, 0, 0, 0, 0]"]);
        let written = writes(&calls);
        assert_eq!(written.len(), 3);
        for (args, bytes) in written.into_iter().zip(expected) {
            assert!(args.ends_with(bytes), "{args} {bytes}");
        }
    }

    // GL-270
    #[test]
    fn a_rejected_copy_leaves_the_record_as_it_was() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(1024, DOWNLOAD).unwrap();
        let plain = device.allocate(1024, UPLOAD).unwrap();
        let generation = source.__backend_generation();
        let id = source.__backend_id();
        let foreign = BufferHandle::__backend_new(generation, id, device.id + 1, 1024, DOWNLOAD);
        let mut encoder = device.create_encoder();
        let mut record = |source: &BufferHandle, offset, row, origin, size| {
            let layout = layout(offset, row, None);
            let target = at(&texture, origin);
            device.record_buffer_to_texture(&mut encoder, source, layout, target, extent(size))
        };
        let ((), calls) = fixture.during(|| {
            assert_eq!(
                record(&foreign, 0, None, [0, 0, 0], [2, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            type Case<'a> = (&'a BufferHandle, u64, Option<u32>, [u32; 3], [u32; 3]);
            let cases: [Case<'_>; 7] = [
                (&plain, 0, None, [0, 0, 0], [2, 1, 1]),
                (&source, 1020, None, [0, 0, 0], [2, 1, 1]),
                (&source, u64::MAX - 3, None, [0, 0, 0], [2, 1, 1]),
                (&source, 2, None, [0, 0, 0], [2, 1, 1]),
                (&source, 0, Some(8), [0, 0, 0], [2, 2, 1]),
                (&source, 0, None, [7, 0, 0], [2, 1, 1]),
                // 大きさが 0 でも、前の検査は通らなければならない。
                (&plain, 0, None, [0, 0, 0], [0, 1, 1]),
            ];
            for (buffer, offset, row, origin, size) in cases {
                let result = record(buffer, offset, row, origin, size);
                assert!(
                    matches!(result, Err(ContractError::InvalidArgument(_))),
                    "{offset} {row:?} {origin:?} {size:?} {result:?}"
                );
            }
            assert_eq!(record(&source, 0, None, [0, 0, 0], [0, 1, 1]), Ok(()));
        });
        assert_eq!(uploads(&calls), [""; 0]);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        result.unwrap();
        assert_eq!(uploads(&calls), [""; 0]);
    }

    // GL-270
    #[test]
    fn a_context_that_cannot_write_a_format_refuses_the_record() {
        let refused = Err(unsupported(OP));
        let copy = |device: &GlDevice, format, aspect| {
            let texture = texture(device, TextureDimension::D2, format, [4, 4, 1]);
            let source = device.allocate(1024, DOWNLOAD).unwrap();
            let mut encoder = device.create_encoder();
            let layout = layout(0, Some(256), None);
            let mut target = at(&texture, [0, 0, 0]);
            target.aspect = aspect;
            // 深度とステンシルの形式は、mip の段の全体しか写せない。
            let size = extent([4, 4, 1]);
            device.record_buffer_to_texture(&mut encoder, &source, layout, target, size)
        };
        let desktop = |version| ContextVersion::Desktop(version, Core);
        let bgra = TextureFormat::Bgra8Unorm;
        let (_fixture, device) = Fixture::open();
        assert_eq!(copy(&device, bgra, TextureAspect::All), refused);
        let (_fixture, device) = Fixture::open_as(desktop((4, 3)));
        assert_eq!(copy(&device, bgra, TextureAspect::All), Ok(()));
        for format in [
            TextureFormat::Depth24PlusStencil8,
            TextureFormat::Depth32FloatStencil8,
        ] {
            let stencil = copy(&device, format, TextureAspect::StencilOnly);
            assert_eq!(stencil, refused, "{format:?}");
        }
        let stencil = TextureFormat::Stencil8;
        assert_eq!(copy(&device, stencil, TextureAspect::All), refused);
        let (_fixture, device) = Fixture::open_as(desktop((4, 4)));
        assert_eq!(copy(&device, stencil, TextureAspect::All), Ok(()));
    }

    // GL-270
    #[test]
    fn an_object_destroyed_before_the_submission_rejects_it() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        let mut encoder = device.create_encoder();
        let size = extent([2, 1, 1]);
        let layout = layout(0, None, None);
        let target = at(&texture, [0, 0, 0]);
        device
            .record_buffer_to_texture(&mut encoder, &source, layout, target, size)
            .unwrap();
        device.destroy_texture(&texture);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_eq!(uploads(&calls), [""; 0]);
    }

    // GL-270
    #[test]
    fn a_destroyed_texture_in_use_is_still_found_at_the_execution() {
        // 投入の完了を確かめられないので、破棄しても GL のテクスチャを残す。
        let (_fixture, device) = Fixture::open_with(ES30, 0x9118);
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        submit(&device, |encoder| {
            let layout = layout(0, None, None);
            let target = at(&texture, [0, 0, 0]);
            let size = extent([2, 1, 1]);
            device
                .record_buffer_to_texture(encoder, &source, layout, target, size)
                .unwrap();
        })
        .unwrap();
        device.destroy_texture(&texture);
        let textures = device.lock_textures();
        assert!(textures.held(texture.__backend_id()).is_some());
    }

    // GL-270
    #[test]
    fn a_lost_device_refuses_the_record() {
        let (_fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        let mut encoder = device.create_encoder();
        device.lose();
        let layout = layout(0, None, None);
        let target = at(&texture, [0, 0, 0]);
        let size = extent([2, 1, 1]);
        let result = device.record_buffer_to_texture(&mut encoder, &source, layout, target, size);
        assert!(
            matches!(result, Err(ContractError::DeviceLost { .. })),
            "{result:?}"
        );
    }

    // GL-270
    #[test]
    fn a_texture_that_cannot_take_the_copy_is_rejected_at_the_record() {
        let (_fixture, device) = Fixture::open();
        let (_other_fixture, other) = Fixture::open();
        let size = extent([8, 4, 1]);
        let format = TextureFormat::Rgba8Unorm;
        let usage = TextureUsage::TEXTURE_BINDING;
        let desc = TextureDescriptor::new(TextureDimension::D2, size, format, usage);
        let unwritable = device.create_texture(&desc).unwrap();
        let foreign = rgba(&other, [8, 4, 1]);
        let destroyed = rgba(&device, [8, 4, 1]);
        device.destroy_texture(&destroyed);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        let mut encoder = device.create_encoder();
        let mut record = |texture| {
            let layout = layout(0, None, None);
            let target = at(texture, [0, 0, 0]);
            let size = extent([2, 1, 1]);
            device.record_buffer_to_texture(&mut encoder, &source, layout, target, size)
        };
        assert_eq!(record(&foreign), Err(ContractError::DeviceMismatch));
        for texture in [&unwritable, &destroyed] {
            let result = record(texture);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{result:?}"
            );
        }
    }

    // GL-270
    #[test]
    fn a_buffer_freed_before_the_submission_rejects_it() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        let mut encoder = device.create_encoder();
        let layout = layout(0, None, None);
        let target = at(&texture, [0, 0, 0]);
        let size = extent([2, 1, 1]);
        device
            .record_buffer_to_texture(&mut encoder, &source, layout, target, size)
            .unwrap();
        device.free(source);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_eq!(writes(&calls), [""; 0]);
    }

    /// 255 の詰め物の中の `starts` の順の位置に、順の番号（1 から）の行（`len` バイト）を置いたバイトと、
    /// 中身だけを順に並べたバイトの表示。
    fn numbered_rows(total: usize, len: usize, starts: &[usize]) -> (Vec<u8>, String) {
        let mut bytes = vec![255; total];
        let mut content = Vec::new();
        for (index, &start) in starts.iter().enumerate() {
            let row = vec![u8::try_from(index + 1).unwrap(); len];
            bytes[start..start + len].copy_from_slice(&row);
            content.extend(row);
        }
        (bytes, format!("{content:?}"))
    }

    /// CPU 側のメモリの `bytes` を `target` へ写して投入し、書いた呼び出しの引数を返す。
    fn uploaded(
        (fixture, device): (&Fixture, &GlDevice),
        bytes: &[u8],
        layout: TextureDataLayout,
        target: TextureCopySpec<&TextureHandle>,
        size: [u32; 3],
    ) -> Vec<String> {
        let source = memory_buffer(device, bytes, UPLOAD);
        let (result, calls) = fixture.during(|| {
            submit(device, |encoder| {
                device
                    .record_buffer_to_texture(encoder, &source, layout, target, extent(size))
                    .unwrap();
            })
        });
        result.unwrap();
        writes(&calls).into_iter().map(str::to_owned).collect()
    }

    // GL-270
    #[test]
    fn a_cube_array_is_written_at_its_layer_in_one_call() {
        let (fixture, device) = Fixture::open_as(ContextVersion::Desktop((4, 4), Core));
        let format = TextureFormat::Rgba8Unorm;
        let texture = texture(&device, TextureDimension::D2, format, [4, 4, 12]);
        let starts = [0, 256, 512, 768, 1024, 1280, 1536, 1792];
        let (bytes, content) = numbered_rows(1808, 16, &starts);
        let written = uploaded(
            (&fixture, &device),
            &bytes,
            layout(0, Some(256), Some(4)),
            at(&texture, [0, 0, 7]),
            [4, 4, 2],
        );
        let expected = format!("0x9009 0 0,0,7 4x4x2 0x1908 0x1401 {content}");
        assert_eq!(written, [expected]);
    }

    // GL-270
    #[test]
    fn depth_and_stencil_pixels_are_written_with_their_own_order() {
        let (fixture, device) = Fixture::open_as(ContextVersion::Desktop((4, 4), Core));
        let cases = [
            (TextureFormat::Depth16Unorm, 8, "0x1902 0x1403"),
            (TextureFormat::Stencil8, 4, "0x1901 0x1401"),
        ];
        for (format, row, order) in cases {
            let texture = texture(&device, TextureDimension::D2, format, [4, 4, 1]);
            let (bytes, content) = numbered_rows(1024, row, &[0, 256, 512, 768]);
            let written = uploaded(
                (&fixture, &device),
                &bytes,
                layout(0, Some(256), None),
                at(&texture, [0, 0, 0]),
                [4, 4, 1],
            );
            let expected = format!("0x0DE1 0 0,0 4x4 {order} {content}");
            assert_eq!(written, [expected], "{format:?}");
        }
    }

    // GL-270
    #[test]
    fn a_three_dimensional_texture_is_written_at_a_smaller_mip_level() {
        let (fixture, device) = Fixture::open();
        let size = extent([8, 8, 8]);
        let usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
        let format = TextureFormat::R8Unorm;
        let mut desc = TextureDescriptor::new(TextureDimension::D3, size, format, usage);
        desc.mip_level_count = 2;
        let texture = device.create_texture(&desc).unwrap();
        let starts = [0, 256, 512, 768, 1024, 1280, 1536, 1792];
        let (bytes, content) = numbered_rows(1796, 4, &starts);
        let mut target = at(&texture, [0, 0, 1]);
        target.mip_level = 1;
        let written = uploaded(
            (&fixture, &device),
            &bytes,
            layout(0, Some(256), Some(4)),
            target,
            [4, 4, 2],
        );
        let expected = format!("0x806F 1 0,0,1 4x4x2 0x1903 0x1401 {content}");
        assert_eq!(written, [expected]);
    }

    // GL-270
    #[test]
    fn a_one_dimensional_texture_is_written_as_a_row() {
        let (fixture, device) = Fixture::open();
        let format = TextureFormat::Rgba8Unorm;
        let texture = texture(&device, TextureDimension::D1, format, [8, 1, 1]);
        let (bytes, content) = numbered_rows(12, 12, &[0]);
        let written = uploaded(
            (&fixture, &device),
            &bytes,
            layout(0, None, None),
            at(&texture, [2, 0, 0]),
            [3, 1, 1],
        );
        let expected = format!("0x0DE1 0 2,0 3x1 0x1908 0x1401 {content}");
        assert_eq!(written, [expected]);
    }

    // GL-270
    #[test]
    fn a_buffer_freed_after_the_submission_is_kept_until_the_completion() {
        // 投入の完了を確かめられないので、解放しても GL の buffer を残す。
        let (fixture, device) = Fixture::open_with(ES30, 0x9118);
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        let id = source.__backend_id();
        submit(&device, |encoder| {
            let layout = layout(0, None, None);
            let target = at(&texture, [0, 0, 0]);
            let size = extent([2, 1, 1]);
            device
                .record_buffer_to_texture(encoder, &source, layout, target, size)
                .unwrap();
        })
        .unwrap();
        let ((), calls) = fixture.during(|| device.free(source));
        let deleted = Call::Gl(GlCall::DeleteBuffers);
        assert!(calls.iter().all(|logged| logged.call != deleted));
        let buffers = device.lock_buffers();
        assert!(buffers.doomed.iter().any(|doomed| doomed.id == id));
    }

    const BC1: TextureFormat = TextureFormat::Bc1RgbaUnorm;

    /// 詰め物を 255 にした中の、`starts` の順の位置から `len` バイトを、順の番号（1 から）で埋めたバイト。
    fn blocks_at(total: usize, len: usize, starts: &[usize]) -> Vec<u8> {
        let mut bytes = vec![255; total];
        for (index, &start) in starts.iter().enumerate() {
            bytes[start..start + len].fill(u8::try_from(index + 1).unwrap());
        }
        bytes
    }

    /// 書き込みの記録の後ろ。`values` の順に、`len` バイトずつ並んだ中身。
    fn sent(values: &[u8], len: usize) -> String {
        let bytes: Vec<u8> = values.iter().flat_map(|&value| vec![value; len]).collect();
        format!("size={} {bytes:?}", bytes.len())
    }

    /// `source` から `texture` の `mip_level` へ写して投入し、書いた呼び出しの引数を返す。
    fn copied(
        (fixture, device): (&Fixture, &GlDevice),
        source: &BufferHandle,
        layout: TextureDataLayout,
        (texture, mip_level): (&TextureHandle, u32),
        origin: [u32; 3],
        size: [u32; 3],
    ) -> Vec<String> {
        let (result, calls) = fixture.during(|| {
            submit(device, |encoder| {
                let mut target = at(texture, origin);
                target.mip_level = mip_level;
                device
                    .record_buffer_to_texture(encoder, source, layout, target, extent(size))
                    .unwrap();
            })
        });
        result.unwrap();
        writes(&calls).into_iter().map(str::to_owned).collect()
    }

    // GL-271
    #[test]
    fn packed_blocks_are_written_in_one_call() {
        let (fixture, device) = Fixture::open();
        // 128 画素の幅の BC1 は、ブロックの行が 256 バイト。
        let texture = texture(&device, TextureDimension::D2, BC1, [128, 8, 2]);
        let bytes = blocks_at(1024, 256, &[0, 256, 512, 768]);
        let source = memory_buffer(&device, &bytes, UPLOAD);
        let written = copied(
            (&fixture, &device),
            &source,
            layout(0, Some(256), Some(2)),
            (&texture, 0),
            [0, 0, 0],
            [128, 8, 2],
        );
        let expected = sent(&[1, 2, 3, 4], 256);
        assert_eq!(
            written,
            [format!("0x8C1A 0 0,0,0 128x8x2 0x83F1 {expected}")]
        );
    }

    // GL-271
    #[test]
    fn padding_between_block_rows_or_layers_is_never_passed() {
        let (fixture, device) = Fixture::open();
        let one = texture(&device, TextureDimension::D2, BC1, [128, 8, 1]);
        let two = texture(&device, TextureDimension::D2, BC1, [128, 8, 2]);
        let run = |bytes: Vec<u8>, layout, texture, size| {
            let source = memory_buffer(&device, &bytes, UPLOAD);
            let device = (&fixture, &device);
            copied(device, &source, layout, (texture, 0), [0, 0, 0], size)
        };
        // 行の間の詰め物は、ブロックの行ごと。
        let bytes = blocks_at(768, 256, &[0, 512]);
        let written = run(bytes, layout(0, Some(512), None), &one, [128, 8, 1]);
        let expected = [(0, 1), (4, 2)].map(|(y, value)| {
            let sent = sent(&[value], 256);
            format!("0x0DE1 0 0,{y} 128x4 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
        // 層の間だけの詰め物は、層ごと。
        let bytes = blocks_at(1280, 256, &[0, 256, 768, 1024]);
        let written = run(bytes, layout(0, Some(256), Some(3)), &two, [128, 8, 2]);
        let expected = [(0, [1, 2]), (1, [3, 4])].map(|(z, values)| {
            let sent = sent(&values, 256);
            format!("0x8C1A 0 0,0,{z} 128x8x1 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
        // 両方あれば、層のブロックの行ごと。
        let bytes = blocks_at(2304, 256, &[0, 512, 1536, 2048]);
        let written = run(bytes, layout(0, Some(512), Some(3)), &two, [128, 8, 2]);
        let expected = [(0, 0, 1), (4, 0, 2), (0, 1, 3), (4, 1, 4)].map(|(y, z, value)| {
            let sent = sent(&[value], 256);
            format!("0x8C1A 0 0,{y},{z} 128x4x1 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
    }

    // GL-271
    #[test]
    fn a_single_block_row_is_passed_without_the_rest_of_its_pitch() {
        let (fixture, device) = Fixture::open();
        let two = texture(&device, TextureDimension::D2, BC1, [8, 4, 2]);
        // 層の間は `bytes_per_row` × `rows_per_image`。
        let source = memory_buffer(&device, &blocks_at(528, 16, &[0, 512]), UPLOAD);
        let written = copied(
            (&fixture, &device),
            &source,
            layout(0, Some(256), Some(2)),
            (&two, 0),
            [0, 0, 0],
            [8, 4, 2],
        );
        let expected = [(0, 1), (1, 2)].map(|(z, value)| {
            let sent = sent(&[value], 16);
            format!("0x8C1A 0 0,0,{z} 8x4x1 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
    }

    // GL-271
    #[test]
    fn blocks_in_a_gl_buffer_are_read_from_each_row_offset() {
        let (fixture, device) = Fixture::open();
        let texture = texture(&device, TextureDimension::D2, BC1, [8, 8, 1]);
        let source = device.allocate(280, DOWNLOAD).unwrap();
        let written = copied(
            (&fixture, &device),
            &source,
            layout(8, Some(256), None),
            (&texture, 0),
            [0, 0, 0],
            [8, 8, 1],
        );
        assert_eq!(
            written,
            [
                "0x0DE1 0 0,0 8x4 0x83F1 size=16 offset=8",
                "0x0DE1 0 0,4 8x4 0x83F1 size=16 offset=264",
            ]
        );
    }

    // GL-271
    #[test]
    fn a_compressed_cube_is_written_face_by_face() {
        let (fixture, device) = Fixture::open();
        let texture = texture(&device, TextureDimension::D2, BC1, [4, 4, 6]);
        let source = memory_buffer(&device, &blocks_at(264, 8, &[0, 256]), UPLOAD);
        let written = copied(
            (&fixture, &device),
            &source,
            layout(0, Some(256), Some(1)),
            (&texture, 0),
            [0, 0, 2],
            [4, 4, 2],
        );
        let expected = [(0x8517, 1), (0x8518, 2)].map(|(face, value)| {
            let sent = sent(&[value], 8);
            format!("{face:#06X} 0 0,0 4x4 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
    }

    // GL-270
    #[test]
    fn the_size_passed_to_gl_stops_at_the_edge_of_the_mip_level() {
        let (fixture, device) = Fixture::open();
        let size = extent([12, 12, 1]);
        let usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
        let mut desc = TextureDescriptor::new(TextureDimension::D2, size, BC1, usage);
        desc.mip_level_count = 2;
        let texture = device.create_texture(&desc).unwrap();
        let source = memory_buffer(&device, &blocks_at(272, 16, &[0, 256]), UPLOAD);
        let run = |layout, origin, size| {
            let device = (&fixture, &device);
            copied(device, &source, layout, (&texture, 1), origin, size)
        };
        // mip 1 は 6x6 で、ブロックの倍数へ切り上げると 8x8。
        let written = run(layout(0, None, None), [4, 4, 0], [4, 4, 1]);
        let expected = sent(&[1], 8);
        assert_eq!(written, [format!("0x0DE1 1 4,4 2x2 0x83F1 {expected}")]);
        let written = run(layout(0, Some(256), None), [0, 0, 0], [8, 8, 1]);
        let expected = [(0, 4, 1), (4, 2, 2)].map(|(y, height, value)| {
            let sent = sent(&[value], 16);
            format!("0x0DE1 1 0,{y} 6x{height} 0x83F1 {sent}")
        });
        assert_eq!(written, expected);
    }

    // GL-386
    #[test]
    fn only_layered_targets_have_a_layer_offset() {
        use texture::Target as T;
        for target in [T::D2Array, T::CubeMapArray, T::D3] {
            assert_eq!(layer_offset(target, 7), Some(7), "{target:?}");
            assert_eq!(layer_offset(target, u32::MAX), None, "{target:?}");
        }
        for target in [T::D2, T::CubeMap, T::D2Multisample] {
            assert_eq!(layer_offset(target, 1), None, "{target:?}");
        }
    }

    // GL-386
    #[test]
    fn an_execution_that_does_not_fit_fails_the_submission_without_a_write() {
        let (fixture, device) = Fixture::open();
        let texture = rgba(&device, [8, 4, 1]);
        let source = device.allocate(64, DOWNLOAD).unwrap();
        // 記録の照らしを通らない値を、記録に直接積む。
        let copy = TextureCopy {
            src: source.__backend_id(),
            layout: layout(64, None, None),
            dst: texture.__backend_id(),
            mip_level: 0,
            origin: TextureOrigin { x: 0, y: 0, z: 0 },
            size: extent([2, 1, 1]),
        };
        let (result, calls) = fixture.during(|| {
            let token = submit(&device, |encoder| {
                let command = Command::CopyBufferToTexture(copy);
                let id = encoder.__backend_id();
                device.encoders.record(id, command).unwrap();
                encoder.__backend_record();
            });
            device.wait_submission(token.unwrap(), None)
        });
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        assert_eq!(writes(&calls), [""; 0]);
    }

    // GL-271
    #[test]
    fn a_failure_in_the_middle_leaves_the_rows_already_sent() {
        let (fixture, device) = Fixture::open();
        let texture = texture(&device, TextureDimension::D2, BC1, [8, 8, 1]);
        let source = device.allocate(528, DOWNLOAD).unwrap();
        // 記録の照らしを通らない、段より高いコピーを直接積む。3 行目は渡す高さが残らない。
        let copy = TextureCopy {
            src: source.__backend_id(),
            layout: layout(0, Some(256), None),
            dst: texture.__backend_id(),
            mip_level: 0,
            origin: TextureOrigin { x: 0, y: 0, z: 0 },
            size: extent([8, 12, 1]),
        };
        let (result, calls) = fixture.during(|| {
            let token = submit(&device, |encoder| {
                let command = Command::CopyBufferToTexture(copy);
                let id = encoder.__backend_id();
                device.encoders.record(id, command).unwrap();
                encoder.__backend_record();
            });
            device.wait_submission(token.unwrap(), None)
        });
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        assert_eq!(
            writes(&calls),
            [
                "0x0DE1 0 0,0 8x4 0x83F1 size=16 offset=0",
                "0x0DE1 0 0,4 8x4 0x83F1 size=16 offset=256",
            ]
        );
    }
}
