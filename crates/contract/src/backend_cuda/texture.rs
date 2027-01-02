//! CUDA の背後実装のテクスチャの作成と破棄（`TextureOps`）。
//!
//! テクスチャは CUDA array（`cuArray3DCreate_v2`）1 つで、専用の錠の表に持つ。texture object と surface object は作らない。
//! 作る前に、core の記述子の検査と、この背後実装が作る形の照らしを通す。下位の呼び出しは `ArrayCalls` の裏に置き、
//! 作成の順と失敗の写しは device に触らない試験で確かめる。
//!
//! spec との対応: TASK-409（ポインタ表記。説明は `docs/cuda-texture-create.md`）。

use std::collections::BTreeMap;

use cudarc::driver::sys::{
    CUDA_ARRAY3D_DESCRIPTOR, CUDA_ARRAY3D_LAYERED, CUDA_ARRAY3D_SURFACE_LDST, CUarray,
    CUarray_format, CUarray_st, CUresult,
};
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
use fandhe_silicon_core::texture::{
    ExternalTexture, ExternalTextureDescriptor, TextureDescriptor, TextureDimension, TextureHandle,
    TextureOps, TextureUsage, TextureView, TextureViewDescriptor, validate_texture_descriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::library_call;
use super::status::DriverFailure;
use super::{BACKEND, CudaDevice, backend_failure, guard_memory_panic, remove_issued};

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_texture";

/// 作るテクスチャの形式の表。1 行は、core の形式・CUDA の配列の形式・成分数・1 テクセルのバイト数。CUDA の値は公開しない。
const FORMATS: [(TextureFormat, CUarray_format, u32, u64); 30] = {
    use CUarray_format as F;
    use TextureFormat as T;
    [
        (T::R8Unorm, F::CU_AD_FORMAT_UNORM_INT8X1, 1, 1),
        (T::Rg8Unorm, F::CU_AD_FORMAT_UNORM_INT8X2, 2, 2),
        (T::Rgba8Unorm, F::CU_AD_FORMAT_UNORM_INT8X4, 4, 4),
        (T::R8Snorm, F::CU_AD_FORMAT_SNORM_INT8X1, 1, 1),
        (T::Rg8Snorm, F::CU_AD_FORMAT_SNORM_INT8X2, 2, 2),
        (T::Rgba8Snorm, F::CU_AD_FORMAT_SNORM_INT8X4, 4, 4),
        (T::R8Uint, F::CU_AD_FORMAT_UNSIGNED_INT8, 1, 1),
        (T::Rg8Uint, F::CU_AD_FORMAT_UNSIGNED_INT8, 2, 2),
        (T::Rgba8Uint, F::CU_AD_FORMAT_UNSIGNED_INT8, 4, 4),
        (T::R8Sint, F::CU_AD_FORMAT_SIGNED_INT8, 1, 1),
        (T::Rg8Sint, F::CU_AD_FORMAT_SIGNED_INT8, 2, 2),
        (T::Rgba8Sint, F::CU_AD_FORMAT_SIGNED_INT8, 4, 4),
        (T::R16Uint, F::CU_AD_FORMAT_UNSIGNED_INT16, 1, 2),
        (T::Rg16Uint, F::CU_AD_FORMAT_UNSIGNED_INT16, 2, 4),
        (T::Rgba16Uint, F::CU_AD_FORMAT_UNSIGNED_INT16, 4, 8),
        (T::R16Sint, F::CU_AD_FORMAT_SIGNED_INT16, 1, 2),
        (T::Rg16Sint, F::CU_AD_FORMAT_SIGNED_INT16, 2, 4),
        (T::Rgba16Sint, F::CU_AD_FORMAT_SIGNED_INT16, 4, 8),
        (T::R16Float, F::CU_AD_FORMAT_HALF, 1, 2),
        (T::Rg16Float, F::CU_AD_FORMAT_HALF, 2, 4),
        (T::Rgba16Float, F::CU_AD_FORMAT_HALF, 4, 8),
        (T::R32Uint, F::CU_AD_FORMAT_UNSIGNED_INT32, 1, 4),
        (T::Rg32Uint, F::CU_AD_FORMAT_UNSIGNED_INT32, 2, 8),
        (T::Rgba32Uint, F::CU_AD_FORMAT_UNSIGNED_INT32, 4, 16),
        (T::R32Sint, F::CU_AD_FORMAT_SIGNED_INT32, 1, 4),
        (T::Rg32Sint, F::CU_AD_FORMAT_SIGNED_INT32, 2, 8),
        (T::Rgba32Sint, F::CU_AD_FORMAT_SIGNED_INT32, 4, 16),
        (T::R32Float, F::CU_AD_FORMAT_FLOAT, 1, 4),
        (T::Rg32Float, F::CU_AD_FORMAT_FLOAT, 2, 8),
        (T::Rgba32Float, F::CU_AD_FORMAT_FLOAT, 4, 16),
    ]
};

/// 作らない形に返す値。
fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: OP,
        backend: BACKEND,
    }
}

/// 配列の持ち主の値。アドレスを整数で持ち（`Send + Sync` を保つ）、`Clone` も `Copy` も持たない。
/// 破棄は値を消費して 1 回だけ行う。
#[derive(Debug)]
pub(super) struct RawArray(usize);

impl RawArray {
    /// 作った配列の持ち主になる。
    fn new(array: CUarray) -> Self {
        Self(array.expose_provenance())
    }

    /// 下位の API に渡すハンドルへ戻す。
    fn handle(&self) -> CUarray {
        std::ptr::with_exposed_provenance_mut::<CUarray_st>(self.0)
    }
}

/// テクスチャの表の 1 件。
struct TextureEntry {
    raw: RawArray,
    /// 払い出したときの device の世代。
    generation: u64,
}

/// device が持つテクスチャの表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct TextureTable {
    last_id: u64,
    map: BTreeMap<u64, TextureEntry>,
}

impl TextureTable {
    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }
}

/// 作る配列の内容。`plan_array` が作る。
#[derive(Debug, Clone, Copy)]
struct ArraySpec {
    format: CUarray_format,
    channels: u32,
    /// 1 テクセルのバイト数。
    texel_bytes: u64,
    width: usize,
    height: usize,
    depth: usize,
    flags: u32,
    /// バイト数の計算に使う、記述子の 3 辺（幅・高さ・奥行きまたは層数）。
    extent: [u32; 3],
}

impl ArraySpec {
    /// 下位の API に渡す記述子。
    ///
    /// `NumChannels` は、`UNORM_INT8X*` / `SNORM_INT8X*` のように形式の名前が成分数を含むものでも、成分数を渡す。
    /// 2 成分・4 成分のそれらに 1 を渡すと、`cuArray3DCreate_v2` が拒む。
    fn descriptor(&self) -> CUDA_ARRAY3D_DESCRIPTOR {
        CUDA_ARRAY3D_DESCRIPTOR {
            Width: self.width,
            Height: self.height,
            Depth: self.depth,
            Format: self.format,
            NumChannels: self.channels,
            Flags: self.flags,
        }
    }

    /// 全テクセルのバイト数。あふれたら `InvalidArgument`。
    fn requested_bytes(&self) -> Result<u64, ContractError> {
        self.extent
            .into_iter()
            .map(u64::from)
            .try_fold(self.texel_bytes, u64::checked_mul)
            .ok_or_else(|| {
                ContractError::InvalidArgument("texture byte size overflows u64".to_string())
            })
    }
}

/// 記述子から作る配列の内容を決める純粋関数。下位の API を呼ばない。
///
/// 作らない形（形式の表に無い形式・`COPY_SRC`・`COPY_DST`・`TEXTURE_BINDING`・`STORAGE_BINDING` 以外の用途・
/// サンプル数が 1 以外・mip の段数が 1 以外・元の形式と違う `view_formats`）は `Unsupported`。
fn plan_array(desc: &TextureDescriptor<'_>) -> Result<ArraySpec, ContractError> {
    let &(_, format, channels, texel_bytes) = FORMATS
        .iter()
        .find(|(f, ..)| *f == desc.format)
        .ok_or_else(unsupported)?;
    let allowed = TextureUsage::COPY_SRC
        | TextureUsage::COPY_DST
        | TextureUsage::TEXTURE_BINDING
        | TextureUsage::STORAGE_BINDING;
    if desc.usage.bits() & !allowed.bits() != 0
        || desc.sample_count != 1
        || desc.mip_level_count != 1
        || desc.view_formats.iter().any(|f| *f != desc.format)
    {
        return Err(unsupported());
    }
    let to_usize = |v: u32| {
        usize::try_from(v)
            .map_err(|_| ContractError::InvalidArgument("texture size exceeds usize".to_string()))
    };
    let (width, height, third) = (
        to_usize(desc.size.width)?,
        to_usize(desc.size.height)?,
        to_usize(desc.size.depth_or_array_layers)?,
    );
    let mut flags = 0;
    let (height, depth) = match desc.dimension {
        TextureDimension::D1 => (0, 0),
        TextureDimension::D2 if third == 1 => (height, 0),
        TextureDimension::D2 => {
            flags |= CUDA_ARRAY3D_LAYERED;
            (height, third)
        }
        TextureDimension::D3 => (height, third),
        _ => return Err(unsupported()),
    };
    if desc.usage.contains(TextureUsage::STORAGE_BINDING) {
        flags |= CUDA_ARRAY3D_SURFACE_LDST;
    }
    Ok(ArraySpec {
        format,
        channels,
        texel_bytes,
        width,
        height,
        depth,
        flags,
        extent: [
            desc.size.width,
            desc.size.height,
            desc.size.depth_or_array_layers,
        ],
    })
}

/// 下位の作成の失敗を写す。メモリ不足は `AllocationFailed`、不正な値は `InvalidArgument`、ほかは `BackendFailure`。
fn texture_failure(
    failure: DriverFailure,
    desc: &TextureDescriptor<'_>,
    requested_bytes: u64,
) -> ContractError {
    if failure.is(CUresult::CUDA_ERROR_OUT_OF_MEMORY) {
        ContractError::AllocationFailed { requested_bytes }
    } else if failure.is(CUresult::CUDA_ERROR_INVALID_VALUE) {
        ContractError::InvalidArgument(format!(
            "cuArray3DCreate_v2 rejected the texture: dimension {:?}, size {}x{}x{}, format {:?}, usage bits {:#x}",
            desc.dimension,
            desc.size.width,
            desc.size.height,
            desc.size.depth_or_array_layers,
            desc.format,
            desc.usage.bits(),
        ))
    } else {
        backend_failure(OP, failure.name_only())
    }
}

/// 作成の前の照らしを全部行う。何も作らず、下位の API を呼ばない。
///
/// 順は、`ensure_not_lost`、core の記述子の検査（上限は `u32::MAX`。辺の上限は下位の失敗で受ける）、`plan_array`、
/// バイト数の計算。
fn check_texture_request(
    desc: &TextureDescriptor<'_>,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<(ArraySpec, u64), ContractError> {
    ensure_not_lost()?;
    validate_texture_descriptor(desc, u32::MAX, u32::MAX, u32::MAX, u32::MAX)?;
    let spec = plan_array(desc)?;
    let bytes = spec.requested_bytes()?;
    Ok((spec, bytes))
}

/// 配列の作成と破棄の下位の呼び出し。
pub(super) trait ArrayCalls {
    /// 記述子の配列を作る。
    fn create_array(&self, desc: &CUDA_ARRAY3D_DESCRIPTOR) -> Result<CUarray, DriverFailure>;
    /// 持ち主の値を消費して配列を破棄する。
    fn destroy_array(&self, raw: RawArray) -> Result<(), DriverFailure>;
}

/// 実物の下位の呼び出し。呼ぶ前に、今のスレッドへ device の context を結び付けておく。
pub(super) struct CudaArrayCalls;

impl ArrayCalls for CudaArrayCalls {
    fn create_array(&self, desc: &CUDA_ARRAY3D_DESCRIPTOR) -> Result<CUarray, DriverFailure> {
        let mut handle: CUarray = std::ptr::null_mut();
        // SAFETY: 呼び出し側が先に今のスレッドへ context を結び付けている。`desc` は `check_texture_request` を通した値だけで
        // 作った記述子への参照で、`handle` はこの関数の局所変数への排他の参照から作ったポインタ。どちらも呼び出しの間だけ有効で、
        // ほかから読み書きされない。ドライバのライブラリか関数が見つからないときは、呼ばずに `None` が返る。
        let status = unsafe { library_call::cuArray3DCreate_v2(&mut handle, desc) };
        DriverFailure::check("cuArray3DCreate_v2", status).map(|()| handle)
    }

    fn destroy_array(&self, raw: RawArray) -> Result<(), DriverFailure> {
        // SAFETY: `raw` は `cuArray3DCreate_v2` が返し表に入れた配列の持ち主の値で、表から外した後に消費して渡すので、
        // 破棄は 1 回だけ。テクスチャを使う投入を作る口は無く、device の `Drop` では stream の同期を確かめた後にだけ呼ぶ。
        // 呼び出し側が先に今のスレッドへ context を結び付けている。ライブラリか関数が無いときの扱いは作成と同じ。
        let status = unsafe { library_call::cuArrayDestroy(raw.handle()) };
        DriverFailure::check("cuArrayDestroy", status)
    }
}

/// 配列を作って表に入れ、識別子を返す。表の錠の中で呼ぶ。
///
/// 識別子が尽きているときは、下位の作成を呼ばずに `AllocationFailed`。`finish` は下位の結果を写す（ロストへの移しを含む）。
/// 作成が失敗したときは、表も `last_id` も変えない。
fn create_and_register(
    calls: &impl ArrayCalls,
    table: &mut TextureTable,
    spec: &ArraySpec,
    bytes: u64,
    generation: u64,
    finish: impl FnOnce(Result<CUarray, DriverFailure>) -> Result<CUarray, ContractError>,
) -> Result<u64, ContractError> {
    let id = table.next_id().ok_or(ContractError::AllocationFailed {
        requested_bytes: bytes,
    })?;
    let array = finish(calls.create_array(&spec.descriptor()))?;
    table.last_id = id;
    table.map.insert(
        id,
        TextureEntry {
            raw: RawArray::new(array),
            generation,
        },
    );
    Ok(id)
}

/// `device_id` の device の表から、handle のテクスチャを外して返す。破棄は呼び出し側が行う。
///
/// 別の device の handle と、払い出しの世代と識別子の組が表に無い handle は、表を変えずに `None`。
fn take_texture(
    table: &mut TextureTable,
    device_id: u64,
    texture: &TextureHandle,
) -> Option<RawArray> {
    if texture.__backend_device_id() != device_id {
        return None;
    }
    remove_issued(
        &mut table.map,
        texture.__backend_id(),
        texture.__backend_generation(),
        |entry| entry.generation,
    )
    .map(|entry| entry.raw)
}

/// device の破棄で、表に残る配列を全部破棄する。`bound` が偽なら何も呼ばずに手放す（漏らす）。結果は捨てる。
pub(super) fn destroy_all(calls: &impl ArrayCalls, table: TextureTable, bound: bool) {
    for entry in table.map.into_values() {
        if bound {
            let _ = calls.destroy_array(entry.raw);
        }
    }
}

impl CudaDevice {
    /// テクスチャの表の錠を取る。poison されていても中身を使う。
    fn lock_textures(&self) -> std::sync::MutexGuard<'_, TextureTable> {
        self.textures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// テクスチャの作成と破棄を行う。`destroy_view` と `destroy_external_texture` は何もせず、
/// `create_view`・`create_external_texture`・`create_sampler` は `Unsupported`。
impl TextureOps for CudaDevice {
    /// ロストの照らし、記述子の検査、作る形の照らしの順に照らしてから、配列を 1 つ作る。
    ///
    /// ロストの後は `DeviceLost`。core の検査のエラーはそのまま返す。作らない形は `Unsupported`、バイト数のあふれと
    /// ドライバが拒む値は `InvalidArgument`、メモリが確保できないとき・識別子が尽きたときは `AllocationFailed`。
    /// 拒否と失敗の後は、表も識別子も変えない。
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        let _deliver = self.lost_delivery();
        let generation = self.current_generation();
        let (spec, bytes) = check_texture_request(desc, || self.check_not_lost())?;
        guard_memory_panic(OP, || {
            self.driver_result(
                "bind_to_thread",
                self.stream.context().bind_to_thread(),
                |e| backend_failure("bind_to_thread", e),
            )
        })?;
        let id = guard_memory_panic(OP, || {
            let mut table = self.lock_textures();
            create_and_register(
                &CudaArrayCalls,
                &mut table,
                &spec,
                bytes,
                generation,
                |result| {
                    self.driver_result("cuArray3DCreate_v2", result, |e| {
                        texture_failure(e, desc, bytes)
                    })
                },
            )
        })?;
        Ok(TextureHandle::__backend_new(generation, id, self.id, desc))
    }

    /// この device の表のテクスチャを外して、配列を破棄する。別の device の handle と表に無い handle は何もしない。
    /// ロストの後も破棄する。context を結び付けられなければ、配列は破棄せずに手放す。
    fn destroy_texture(&self, texture: TextureHandle) {
        let _deliver = self.lost_delivery();
        let Some(raw) = take_texture(&mut self.lock_textures(), self.id, &texture) else {
            return;
        };
        let bound = guard_memory_panic("destroy_texture", || {
            self.driver_result(
                "bind_to_thread",
                self.stream.context().bind_to_thread(),
                |e| backend_failure("bind_to_thread", e),
            )
        })
        .is_ok();
        if bound {
            let _ = guard_memory_panic("destroy_texture", || {
                self.driver_result("cuArrayDestroy", CudaArrayCalls.destroy_array(raw), |e| {
                    backend_failure("cuArrayDestroy", e)
                })
            });
        }
    }

    fn create_view<'t>(
        &self,
        _texture: &'t TextureHandle,
        _desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_view",
            backend: BACKEND,
        })
    }

    fn destroy_view<'t>(&self, view: TextureView<'t>) {
        let _ = view;
    }

    fn create_external_texture<'v>(
        &self,
        _desc: &ExternalTextureDescriptor<'_>,
        _planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        Err(ContractError::Unsupported {
            op: "create_external_texture",
            backend: BACKEND,
        })
    }

    fn destroy_external_texture(&self, texture: ExternalTexture<'_>) {
        let _ = texture;
    }

    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError> {
        let _ = desc;
        Err(ContractError::Unsupported {
            op: "create_sampler",
            backend: BACKEND,
        })
    }
}

/// 作成の鍵（`API_DEVICE_CREATE_TEXTURE`）の値。能力の捕捉があれば `S2`、なければ `S0`。理由・根拠は無い。
pub(super) fn create_texture_query(captured: bool) -> CapabilityQuery {
    CapabilityQuery {
        level: if captured {
            CapabilityLevel::S2
        } else {
            CapabilityLevel::S0
        },
        unsupported_reason: None,
        evidence: None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use fandhe_silicon_core::capability::{
        API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, CapabilityLevel,
    };
    use fandhe_silicon_core::texture::TextureExtent;

    use super::super::{CapabilitySnapshot, cuda_capability_of};
    use super::*;

    /// 下位の呼び出しを記録するだけの値。
    #[derive(Default)]
    struct Recorder {
        created: RefCell<Vec<CUDA_ARRAY3D_DESCRIPTOR>>,
        destroyed: Cell<usize>,
        fail_with: Cell<Option<CUresult>>,
    }

    impl ArrayCalls for Recorder {
        fn create_array(&self, desc: &CUDA_ARRAY3D_DESCRIPTOR) -> Result<CUarray, DriverFailure> {
            if let Some(code) = self.fail_with.get() {
                return Err(code.into());
            }
            let mut created = self.created.borrow_mut();
            created.push(*desc);
            Ok(std::ptr::without_provenance_mut(created.len()))
        }

        fn destroy_array(&self, raw: RawArray) -> Result<(), DriverFailure> {
            let _ = raw;
            self.destroyed.set(self.destroyed.get() + 1);
            Ok(())
        }
    }

    fn ext(width: u32, height: u32, layers: u32) -> TextureExtent {
        TextureExtent {
            width,
            height,
            depth_or_array_layers: layers,
        }
    }

    fn desc2d(format: TextureFormat) -> TextureDescriptor<'static> {
        TextureDescriptor::new(
            TextureDimension::D2,
            ext(4, 3, 1),
            format,
            TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
        )
    }

    fn create(
        calls: &Recorder,
        table: &mut TextureTable,
        desc: &TextureDescriptor<'_>,
        generation: u64,
    ) -> Result<u64, ContractError> {
        let (spec, bytes) = check_texture_request(desc, || Ok(()))?;
        create_and_register(calls, table, &spec, bytes, generation, |r| {
            r.map_err(|e| texture_failure(e, desc, bytes))
        })
    }

    /// 形式の表は、独立に書いた期待と 1 行ずつ一致し、どの鍵も重複しない。
    #[test]
    fn format_table_is_one_to_one() {
        use CUarray_format as F;
        use TextureFormat as T;
        let (u8s, i8s, u16s, i16s, hf, u32s, i32s, fl) = (
            F::CU_AD_FORMAT_UNSIGNED_INT8,
            F::CU_AD_FORMAT_SIGNED_INT8,
            F::CU_AD_FORMAT_UNSIGNED_INT16,
            F::CU_AD_FORMAT_SIGNED_INT16,
            F::CU_AD_FORMAT_HALF,
            F::CU_AD_FORMAT_UNSIGNED_INT32,
            F::CU_AD_FORMAT_SIGNED_INT32,
            F::CU_AD_FORMAT_FLOAT,
        );
        let expected = [
            (T::R8Unorm, F::CU_AD_FORMAT_UNORM_INT8X1, 1, 1),
            (T::Rg8Unorm, F::CU_AD_FORMAT_UNORM_INT8X2, 2, 2),
            (T::Rgba8Unorm, F::CU_AD_FORMAT_UNORM_INT8X4, 4, 4),
            (T::R8Snorm, F::CU_AD_FORMAT_SNORM_INT8X1, 1, 1),
            (T::Rg8Snorm, F::CU_AD_FORMAT_SNORM_INT8X2, 2, 2),
            (T::Rgba8Snorm, F::CU_AD_FORMAT_SNORM_INT8X4, 4, 4),
            (T::R8Uint, u8s, 1, 1),
            (T::Rg8Uint, u8s, 2, 2),
            (T::Rgba8Uint, u8s, 4, 4),
            (T::R8Sint, i8s, 1, 1),
            (T::Rg8Sint, i8s, 2, 2),
            (T::Rgba8Sint, i8s, 4, 4),
            (T::R16Uint, u16s, 1, 2),
            (T::Rg16Uint, u16s, 2, 4),
            (T::Rgba16Uint, u16s, 4, 8),
            (T::R16Sint, i16s, 1, 2),
            (T::Rg16Sint, i16s, 2, 4),
            (T::Rgba16Sint, i16s, 4, 8),
            (T::R16Float, hf, 1, 2),
            (T::Rg16Float, hf, 2, 4),
            (T::Rgba16Float, hf, 4, 8),
            (T::R32Uint, u32s, 1, 4),
            (T::Rg32Uint, u32s, 2, 8),
            (T::Rgba32Uint, u32s, 4, 16),
            (T::R32Sint, i32s, 1, 4),
            (T::Rg32Sint, i32s, 2, 8),
            (T::Rgba32Sint, i32s, 4, 16),
            (T::R32Float, fl, 1, 4),
            (T::Rg32Float, fl, 2, 8),
            (T::Rgba32Float, fl, 4, 16),
        ];
        assert_eq!(FORMATS.len(), expected.len());
        for (row, want) in FORMATS.iter().zip(expected.iter()) {
            assert_eq!(row, want);
        }
        for (i, a) in FORMATS.iter().enumerate() {
            for b in &FORMATS[i + 1..] {
                assert_ne!(a.0, b.0);
                assert!((a.1, a.2) != (b.1, b.2));
            }
        }
        for format in [
            T::Bgra8Unorm,
            T::Rgba8UnormSrgb,
            T::Rgb9e5Ufloat,
            T::Rgb10a2Unorm,
            T::Rg11b10Ufloat,
            T::R64Uint,
            T::Depth32Float,
        ] {
            assert!(FORMATS.iter().all(|row| row.0 != format), "{format:?}");
        }
    }

    /// 作らない形（形式・用途・サンプル数・mip・`view_formats`）は `Unsupported` で、下位の作成を呼ばない。
    #[test]
    fn shapes_outside_the_range_are_unsupported_without_a_call() {
        let calls = Recorder::default();
        let mut table = TextureTable::default();
        let mut cases = Vec::new();
        cases.push(desc2d(TextureFormat::Depth32Float));
        cases.push(desc2d(TextureFormat::Bgra8Unorm));
        for usage in [
            TextureUsage::RENDER_ATTACHMENT,
            TextureUsage::STORAGE_ATOMIC | TextureUsage::STORAGE_BINDING,
            TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT,
        ] {
            let mut d = desc2d(TextureFormat::Rgba8Unorm);
            d.usage = usage;
            cases.push(d);
        }
        let mut samples = desc2d(TextureFormat::Rgba8Unorm);
        samples.usage = TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING;
        samples.sample_count = 4;
        cases.push(samples);
        let mut mips = desc2d(TextureFormat::Rgba8Unorm);
        mips.size = ext(4, 4, 1);
        mips.mip_level_count = 2;
        cases.push(mips);
        let mut views = desc2d(TextureFormat::Rgba8Unorm);
        views.view_formats = &[TextureFormat::Rgba8UnormSrgb];
        cases.push(views);
        for desc in &cases {
            assert!(
                matches!(
                    create(&calls, &mut table, desc, 1),
                    Err(ContractError::Unsupported {
                        op: "create_texture",
                        backend: BACKEND
                    })
                ),
                "{desc:?}"
            );
        }
        assert!(calls.created.borrow().is_empty());
        assert!(table.map.is_empty());
        assert_eq!(table.last_id, 0);
    }

    /// ロストは検査より先に返り、core の検査のエラーはそのまま返る。どちらも下位の作成を呼ばない。
    #[test]
    fn lost_and_core_errors_come_first() {
        let calls = Recorder::default();
        let lost = ContractError::DeviceLost { generation: 7 };
        let desc = desc2d(TextureFormat::Rgba8Unorm);
        let got = check_texture_request(&desc, || Err(lost.clone()));
        assert_eq!(got.unwrap_err(), lost);
        let mut empty = desc2d(TextureFormat::Rgba8Unorm);
        empty.usage = TextureUsage::empty();
        assert!(matches!(
            check_texture_request(&empty, || Ok(())),
            Err(ContractError::InvalidArgument(_))
        ));
        // 作らない形でもロストが先に返る。
        let unsupported = desc2d(TextureFormat::Depth32Float);
        assert_eq!(
            check_texture_request(&unsupported, || Err(lost.clone())).unwrap_err(),
            lost
        );
        assert!(calls.created.borrow().is_empty());
    }

    /// `Flags` と Width・Height・Depth が次元ごとに決まる。
    #[test]
    fn flags_and_extents_follow_the_dimension() {
        let usage = TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
        let plan = |dimension, size, usage| {
            let mut d = desc2d(TextureFormat::Rgba8Unorm);
            d.dimension = dimension;
            d.size = size;
            d.usage = usage;
            plan_array(&d).expect("plan")
        };
        let d1 = plan(TextureDimension::D1, ext(8, 1, 1), usage);
        assert_eq!((d1.width, d1.height, d1.depth, d1.flags), (8, 0, 0, 0));
        let d2 = plan(TextureDimension::D2, ext(4, 3, 1), usage);
        assert_eq!((d2.width, d2.height, d2.depth, d2.flags), (4, 3, 0, 0));
        let layered = plan(TextureDimension::D2, ext(4, 3, 6), usage);
        assert_eq!(
            (layered.width, layered.height, layered.depth, layered.flags),
            (4, 3, 6, CUDA_ARRAY3D_LAYERED)
        );
        let d3 = plan(TextureDimension::D3, ext(4, 3, 5), usage);
        assert_eq!((d3.width, d3.height, d3.depth, d3.flags), (4, 3, 5, 0));
        let storage = plan(
            TextureDimension::D2,
            ext(4, 3, 1),
            TextureUsage::STORAGE_BINDING,
        );
        assert_eq!(storage.flags, CUDA_ARRAY3D_SURFACE_LDST);
        let both = plan(
            TextureDimension::D2,
            ext(4, 3, 2),
            TextureUsage::STORAGE_BINDING | TextureUsage::COPY_SRC,
        );
        assert_eq!(both.flags, CUDA_ARRAY3D_LAYERED | CUDA_ARRAY3D_SURFACE_LDST);
        let raw = both.descriptor();
        assert_eq!((raw.Width, raw.Height, raw.Depth), (4, 3, 2));
        assert_eq!(raw.NumChannels, 4);
        assert_eq!(raw.Flags, both.flags);
    }

    /// `NumChannels` は、どの形式でも成分数になる。
    #[test]
    fn num_channels_is_the_component_count() {
        for (f, want) in [
            (TextureFormat::R8Unorm, 1),
            (TextureFormat::Rg8Unorm, 2),
            (TextureFormat::Rgba8Unorm, 4),
            (TextureFormat::R8Snorm, 1),
            (TextureFormat::Rg8Snorm, 2),
            (TextureFormat::Rgba8Snorm, 4),
            (TextureFormat::Rgba8Uint, 4),
            (TextureFormat::Rg16Float, 2),
            (TextureFormat::Rgba32Float, 4),
        ] {
            let raw = plan_array(&desc2d(f)).expect("plan").descriptor();
            assert_eq!(raw.NumChannels, want, "{f:?}");
        }
    }

    /// バイト数は積で、あふれは `InvalidArgument`。あふれでは下位の作成を呼ばない。
    #[test]
    fn byte_count_and_overflow() {
        let mut d = desc2d(TextureFormat::Rgba32Float);
        d.size = ext(4, 3, 2);
        assert_eq!(plan_array(&d).unwrap().requested_bytes().unwrap(), 384);
        let calls = Recorder::default();
        let mut table = TextureTable::default();
        let mut big = desc2d(TextureFormat::Rgba32Float);
        big.dimension = TextureDimension::D3;
        big.size = ext(u32::MAX, u32::MAX, u32::MAX);
        assert!(matches!(
            create(&calls, &mut table, &big, 1),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(calls.created.borrow().is_empty());
    }

    /// 失敗の写し 3 種。失敗の後は表も識別子も変わらない。
    #[test]
    fn failures_are_mapped_and_leave_the_table_unchanged() {
        let calls = Recorder::default();
        let mut table = TextureTable::default();
        let desc = desc2d(TextureFormat::Rgba8Unorm);
        calls
            .fail_with
            .set(Some(CUresult::CUDA_ERROR_OUT_OF_MEMORY));
        assert_eq!(
            create(&calls, &mut table, &desc, 1).unwrap_err(),
            ContractError::AllocationFailed {
                requested_bytes: 48
            }
        );
        calls
            .fail_with
            .set(Some(CUresult::CUDA_ERROR_INVALID_VALUE));
        match create(&calls, &mut table, &desc, 1).unwrap_err() {
            ContractError::InvalidArgument(text) => {
                assert!(text.contains("4x3x1"), "{text}");
                assert!(text.contains("Rgba8Unorm"), "{text}");
            }
            other => panic!("{other:?}"),
        }
        calls
            .fail_with
            .set(Some(CUresult::CUDA_ERROR_NOT_INITIALIZED));
        assert!(matches!(
            create(&calls, &mut table, &desc, 1),
            Err(ContractError::BackendFailure {
                op: "create_texture",
                backend: BACKEND,
                detail,
            }) if detail == "CUDA_ERROR_NOT_INITIALIZED"
        ));
        assert!(table.map.is_empty());
        assert_eq!(table.last_id, 0);
        calls.fail_with.set(None);
        assert_eq!(create(&calls, &mut table, &desc, 1).unwrap(), 1);
    }

    // TASK-2974
    #[test]
    fn a_function_that_was_not_loaded_is_a_backend_failure() {
        let missing = DriverFailure::check("cuArray3DCreate_v2", None).unwrap_err();
        let error = texture_failure(missing, &desc2d(TextureFormat::R8Uint), 12);
        assert!(
            matches!(
                &error,
                ContractError::BackendFailure {
                    op: "create_texture",
                    backend: BACKEND,
                    detail,
                } if detail == "cuArray3DCreate_v2 is not loadable"
            ),
            "{error:?}"
        );
    }

    /// 識別子は 1 から進み、破棄しても再利用しない。尽きたら下位の作成を呼ばずに `AllocationFailed`。
    #[test]
    fn ids_advance_and_exhaust() {
        let calls = Recorder::default();
        let mut table = TextureTable::default();
        let desc = desc2d(TextureFormat::R8Uint);
        assert_eq!(create(&calls, &mut table, &desc, 1).unwrap(), 1);
        assert_eq!(create(&calls, &mut table, &desc, 1).unwrap(), 2);
        table.map.remove(&2);
        assert_eq!(create(&calls, &mut table, &desc, 1).unwrap(), 3);
        table.last_id = u64::MAX;
        let before = calls.created.borrow().len();
        assert!(matches!(
            create(&calls, &mut table, &desc, 1),
            Err(ContractError::AllocationFailed { .. })
        ));
        assert_eq!(calls.created.borrow().len(), before);
    }

    /// `take_texture` は別の device・表に無い・世代の違う handle を無視し、この device の handle だけを外す。
    #[test]
    fn take_texture_ignores_foreign_handles() {
        let calls = Recorder::default();
        let mut table = TextureTable::default();
        let desc = desc2d(TextureFormat::R8Uint);
        let id = create(&calls, &mut table, &desc, 5).unwrap();
        let foreign = TextureHandle::__backend_new(5, id, 99, &desc);
        let missing = TextureHandle::__backend_new(5, id + 1, 10, &desc);
        let stale = TextureHandle::__backend_new(4, id, 10, &desc);
        for handle in [&foreign, &missing, &stale] {
            assert!(take_texture(&mut table, 10, handle).is_none());
            assert_eq!(table.map.len(), 1);
        }
        let own = TextureHandle::__backend_new(5, id, 10, &desc);
        assert!(take_texture(&mut table, 10, &own).is_some());
        assert!(table.map.is_empty());
        assert!(take_texture(&mut table, 10, &own).is_none());
    }

    /// `destroy_all` は、結び付けられたときだけ各項目を 1 回ずつ破棄し、そうでなければ呼ばない。
    #[test]
    fn destroy_all_respects_the_bound_flag() {
        for (bound, want) in [(true, 3), (false, 0)] {
            let calls = Recorder::default();
            let mut table = TextureTable::default();
            let desc = desc2d(TextureFormat::R8Uint);
            for _ in 0..3 {
                create(&calls, &mut table, &desc, 1).unwrap();
            }
            destroy_all(&calls, table, bound);
            assert_eq!(calls.destroyed.get(), want);
        }
    }

    /// 作成の鍵は捕捉があれば `S2`、なければ `S0`。サンプラーの鍵は表に行が無いままの値を返す。
    #[test]
    fn create_texture_key_values() {
        for (captured, level) in [(true, CapabilityLevel::S2), (false, CapabilityLevel::S0)] {
            let q = create_texture_query(captured);
            assert_eq!(q.level, level);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, None);
        }
        for cc in [(5, 3), (7, 5), (9, 0)] {
            for map in [None, Some(false), Some(true)] {
                let snapshot = CapabilitySnapshot {
                    compute_capability: cc,
                    can_map_host_memory: map,
                };
                assert_eq!(
                    cuda_capability_of(&snapshot, API_DEVICE_CREATE_TEXTURE).level,
                    CapabilityLevel::S2
                );
                assert_eq!(
                    cuda_capability_of(&snapshot, API_DEVICE_CREATE_SAMPLER),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY
                );
            }
        }
    }
}
