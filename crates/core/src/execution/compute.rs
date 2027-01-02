//! compute の dispatch に渡す公開の型（パイプラインの印・バッファの束縛・定数の束縛・共有メモリの指定）。
//!
//! `CommandQueue::dispatch` / `dispatch_ex`（`submit` モジュール）の引数として、
//! 上（`fandhe-silicon-upper`）・下-2（`fandhe-silicon-exec`）が組み立て、下-1 の背後実装が受け取る。
//! 値は純粋なデータで、背後実装の物を持たない。作成時の検査・下位の API へ渡す口は無い。
//! 背後実装だけが使う `__backend_new` は検査をせず、渡された値をそのまま写す。
//! パイプラインの slot の並びを持つ `BindingLayout` と、パイプライン生成の口 `ComputeOps` も置く。
//! `ComputeOps` は trait の宣言と既定の本体だけで、背後実装の物は持たない。
//! パイプラインの印は、作成の時点で照らした能力の要求の列を非公開の状態として持つ（TASK-2961 のポインタ）。
//! 対応づけ: TASK-769、TASK-415（ポインタのみ）。

use crate::capability_requirement::{Requirement, merge_requirements};
use crate::compile_diagnostic::CompileDiagnostic;
use crate::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use crate::error::ContractError;
#[cfg(feature = "shader-validation")]
use crate::execution::PipelineShaderValidation;
use crate::execution::{
    CacheKey, ComputePipelineOptions, OperandSpec, PipelineInput, validate_declared_operands,
};
use crate::memory::BufferHandle;
use crate::pipeline_build::PipelineBuild;
use crate::pipeline_cache::{CreationReport, PipelineCreationOptions};
use crate::pipeline_compile_info::PipelineCompileInfo;
use std::num::NonZeroU32;

/// 生成済みの compute パイプラインを指す印。
///
/// 背後実装が `__backend_new` で作り、`__backend_id`・`__backend_device_id` で読む。
/// 能力の要求の列は非公開の状態で、`__backend_new_with_requirements` で持たせ、`__backend_requirements` で読む。
/// `__backend_new` で作った印の要求の列は空。
/// `Clone`・`Copy` を持たない。外の crate は構造体式で作れない。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
/// use fandhe_silicon_core::capability_requirement::Requirement;
/// use fandhe_silicon_core::execution::PipelineHandle;
/// let p = PipelineHandle::__backend_new(3, 1);
/// assert_eq!(p.__backend_id(), 3);
/// assert_eq!(p.__backend_device_id(), 1);
/// assert!(p.__backend_requirements().is_empty());
/// let r = Requirement { feature: FeatureId("feature:example"), required: CapabilityLevel::S1 };
/// let q = PipelineHandle::__backend_new_with_requirements(4, 1, vec![r]);
/// assert_eq!(q.__backend_requirements(), &[r]);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::execution::PipelineHandle;
/// let _ = PipelineHandle { id: 3, device_id: 1, requirements: Vec::new() };
/// ```
#[derive(Debug)]
pub struct PipelineHandle {
    id: u64,
    device_id: u64,
    requirements: Vec<Requirement>,
}

impl PipelineHandle {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(id: u64, device_id: u64) -> Self {
        Self {
            id,
            device_id,
            requirements: Vec::new(),
        }
    }

    /// 背後実装向けの組み立ての口。作成の時点で照らした要求の列を持たせる。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new_with_requirements(
        id: u64,
        device_id: u64,
        requirements: Vec<Requirement>,
    ) -> Self {
        Self {
            id,
            device_id,
            requirements,
        }
    }

    /// 背後実装向けの読み出しの口（パイプラインの識別子）。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }

    /// 背後実装向けの読み出しの口（作成の時点で照らした能力の要求の列）。
    #[doc(hidden)]
    pub fn __backend_requirements(&self) -> &[Requirement] {
        &self.requirements
    }
}

/// バッファ 1 件の束縛。スロット番号・バッファ・先頭からの byte オフセットを持つ。
///
/// 外の crate は構造体式で作れない。`new` で作る。検査はしない。
///
/// ```
/// use fandhe_silicon_core::execution::Binding;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let b = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let x = Binding::new(2, &b, 16);
/// assert_eq!((x.slot, x.offset), (2, 16));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::Binding;
/// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
/// let b = BufferHandle::__backend_new(0, 1, 7, 64, BufferUsage::STORAGE);
/// let _ = Binding { slot: 2, buffer: &b, offset: 16 };
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Binding<'a> {
    /// 束縛先のスロット番号。
    pub slot: u32,
    /// 束縛するバッファ。
    pub buffer: &'a BufferHandle,
    /// バッファの先頭からの byte オフセット。
    pub offset: u64,
}

impl<'a> Binding<'a> {
    /// スロット・バッファ・オフセットから束縛を作る。検査はしない。
    pub fn new(slot: u32, buffer: &'a BufferHandle, offset: u64) -> Self {
        Self {
            slot,
            buffer,
            offset,
        }
    }
}

/// 定数（小さな値の bytes）1 件の束縛。
///
/// 外の crate は構造体式で作れない。`new` で作る。検査はしない。
///
/// ```
/// use fandhe_silicon_core::execution::ConstantBinding;
/// let c = ConstantBinding::new(1, &[1, 2, 3, 4]);
/// assert_eq!((c.slot, c.bytes), (1, &[1u8, 2, 3, 4][..]));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::ConstantBinding;
/// let _ = ConstantBinding { slot: 1, bytes: &[1, 2, 3, 4] };
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ConstantBinding<'a> {
    /// 束縛先のスロット番号。
    pub slot: u32,
    /// 定数の bytes。
    pub bytes: &'a [u8],
}

impl<'a> ConstantBinding<'a> {
    /// スロットと bytes から定数の束縛を作る。検査はしない。
    pub fn new(slot: u32, bytes: &'a [u8]) -> Self {
        Self { slot, bytes }
    }
}

/// スレッドグループ共有メモリ 1 件の指定。番号と byte 数を持つ。
///
/// 外の crate は構造体式で作れない。`new` で作る。検査はしない。
///
/// ```
/// use fandhe_silicon_core::execution::ThreadgroupMemory;
/// let t = ThreadgroupMemory::new(0, 256);
/// assert_eq!((t.index, t.bytes), (0, 256));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::ThreadgroupMemory;
/// let _ = ThreadgroupMemory { index: 0, bytes: 256 };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThreadgroupMemory {
    /// 共有メモリの番号。
    pub index: u32,
    /// 共有メモリの byte 数。
    pub bytes: u32,
}

impl ThreadgroupMemory {
    /// 番号と byte 数から指定を作る。検査はしない。
    pub fn new(index: u32, bytes: u32) -> Self {
        Self { index, bytes }
    }
}

/// パイプラインの作成に渡す slot の番号の並びを持つ値。
///
/// 外の crate は構造体式で作れない。`new` で作る。`new` は検査をせず、重複や並びもそのまま持つ。
/// `ComputeOps::create_pipeline` の引数として渡る。
///
/// ```
/// use fandhe_silicon_core::execution::BindingLayout;
/// let l = BindingLayout::new(vec![0, 1, 4]);
/// assert_eq!(l.slots, vec![0, 1, 4]);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::BindingLayout;
/// let _ = BindingLayout { slots: vec![0, 1, 4] };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BindingLayout {
    /// slot 番号の並び。
    pub slots: Vec<u32>,
}

impl BindingLayout {
    /// slot の並びから作る。検査はしない。
    pub fn new(slots: Vec<u32>) -> Self {
        Self { slots }
    }
}

/// compute パイプラインの生成の口。
///
/// 上（`fandhe-silicon-upper`）・下-2（`fandhe-silicon-exec`）が成果物と `BindingLayout` を渡して呼び、
/// 下-1 の背後実装が実装する。`create_pipeline`・`compute_extension_values`・`compute_pipeline_extension_values`・`pipeline_max_threads`・
/// `pipeline_binding_layout` は必ず実装する。既定の本体を持つメソッドは
/// `create_pipeline_checked`（TASK-457）と `pipeline_cache_key`（既定は `None`。TASK-501）、
/// 能力の要求を受ける `create_pipeline_with_requirements`・`create_pipeline_checked_with_requirements`（TASK-2961）。
///
/// 必須のメソッドを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::execution::ComputeOps;
/// struct C;
/// impl ComputeOps for C {}
/// ```
///
/// 持てば通る。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn create_pipeline(
///         &self,
///         _input: PipelineInput<'_>,
///         _layout: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
///     }
///     fn compute_pipeline_extension_values(
///         &self,
///         _p: &PipelineHandle,
///         _t: [u32; 3],
///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
/// }
/// ```
///
/// 必須のメソッドを 1 つだけ欠く実装も拒まれる。
///
/// `create_pipeline` を欠く例。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
///     }
///     fn compute_pipeline_extension_values(
///         &self,
///         _p: &PipelineHandle,
///         _t: [u32; 3],
///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
/// }
/// ```
///
/// `compute_extension_values` を欠く例。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn create_pipeline(
///         &self,
///         _input: PipelineInput<'_>,
///         _layout: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn compute_pipeline_extension_values(
///         &self,
///         _p: &PipelineHandle,
///         _t: [u32; 3],
///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
/// }
/// ```
///
/// `compute_pipeline_extension_values` を欠く例。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn create_pipeline(
///         &self,
///         _input: PipelineInput<'_>,
///         _layout: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
///     }
///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
/// }
/// ```
///
/// `pipeline_max_threads` を欠く例。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn create_pipeline(
///         &self,
///         _input: PipelineInput<'_>,
///         _layout: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
///     }
///     fn compute_pipeline_extension_values(
///         &self,
///         _p: &PipelineHandle,
///         _t: [u32; 3],
///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
/// }
/// ```
///
/// `pipeline_binding_layout` を欠く例。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
/// struct C;
/// impl ComputeOps for C {
///     fn create_pipeline(
///         &self,
///         _input: PipelineInput<'_>,
///         _layout: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
///     }
///     fn compute_pipeline_extension_values(
///         &self,
///         _p: &PipelineHandle,
///         _t: [u32; 3],
///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
///     }
/// }
/// ```
pub trait ComputeOps {
    /// 成果物と slot の並びからパイプラインを作る。検査と生成の中身は実装が決める。
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError>;

    /// パイプラインを作ったときに渡した `BindingLayout` の、所有する写しを返す。
    ///
    /// 既定の本体は無く、必ず実装する。上が、handle だけから配置を引くために呼ぶ。
    /// `slots` の並び・重なり・空は渡した値のまま。返した値を書き換えても、次の答えは変わらない。
    /// 手元の表を読むだけで、下位の API を呼ばず、GPU を待たず、表を変えない。
    ///
    /// ロストは記録済みの状態だけを読み、投入の状態を取りに行かない（まだ記録していないロストは見ない）。
    /// 照らす順は、ロスト（`DeviceLost`。呼んだ時点の世代）、別の device（`DeviceMismatch`）、
    /// 表に無い（`InvalidArgument`。描画のパイプラインを含む）。
    /// 呼び手の配置を受けない入口で作ったパイプラインも `InvalidArgument`。
    fn pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError>;

    /// device で決まる、compute の拡張の値を返す。
    ///
    /// 保持した値を読むだけで、下位の API を呼ばず、失敗しない。値を持たない欄は `None`。
    fn compute_extension_values(&self) -> ComputeExtensionValues;

    /// パイプラインで実行できる、1 グループの最大のスレッド数を返す。
    ///
    /// 既定の本体は無く、必ず実装する。値を持たない実装は `Unsupported` を返す。
    fn pipeline_max_threads(&self, pipeline: &PipelineHandle) -> Result<u32, ContractError>;

    /// パイプラインと起動の構成で決まる、compute の拡張の値を返す。
    ///
    /// 引数は `dispatch_ex` の同名の引数と同じ型。値を持たない実装は `Unsupported` を返す。
    /// GPU に仕事を積まない。値がパイプラインに依る実装は、下位の API に問い合わせて失敗を返すことがある。
    fn compute_pipeline_extension_values(
        &self,
        pipeline: &PipelineHandle,
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError>;

    /// 引数の宣言を `layout` と照らしてから、パイプラインを作る。
    ///
    /// 既定の本体は `validate_declared_operands(declared, layout)` を呼び、`Err` ならその値を返して
    /// `create_pipeline` を呼ばない。通れば `create_pipeline(input, layout)` を 1 回呼び、結果を値のまま返す。
    /// 件数が合わない宣言は、先頭が `C1` の `InvalidArgument` になる（BIND-60）。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     BindingLayout, ComputeOps, DType, OperandSpec, PipelineHandle, PipelineInput,
    /// };
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///         fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///             fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///         }
    ///         fn compute_pipeline_extension_values(
    ///             &self,
    ///             _p: &PipelineHandle,
    ///             _t: [u32; 3],
    ///             _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///         ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///             Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///         fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///             Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    /// }
    /// let input = || PipelineInput::Msl { source: "", entry_point: "main" };
    /// let declared = [OperandSpec { slot: 0, dtype: DType::F32, shape: &[4], stride: &[1], alignment: 4 }];
    /// let bad = C.create_pipeline_checked(input(), &BindingLayout::new(vec![0, 1]), &declared);
    /// assert!(matches!(bad, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")));
    /// let ok = C.create_pipeline_checked(input(), &BindingLayout::new(vec![0]), &declared);
    /// assert!(ok.is_ok());
    /// ```
    fn create_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        validate_declared_operands(declared, layout)?;
        self.create_pipeline(input, layout)
    }

    /// 能力の要求の宣言を受けて、パイプラインを作る。
    ///
    /// 既定の本体は、先に `merge_requirements(&[], requirements)` で宣言を照らし、`S0`・`Unsupported` の宣言は
    /// その `InvalidArgument` を返す。宣言が空なら `create_pipeline(input, layout)` を 1 回呼び、結果を値のまま返す。
    /// 空でない宣言では、`create_pipeline` を呼ばずに
    /// `UnsupportedExtensionDefault { op: "create_pipeline_with_requirements" }` を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{CapabilityLevel, FeatureId};
    /// use fandhe_silicon_core::capability_requirement::Requirement;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///         fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///             fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///         }
    ///         fn compute_pipeline_extension_values(
    ///             &self,
    ///             _p: &PipelineHandle,
    ///             _t: [u32; 3],
    ///             _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///         ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///             Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///         fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///             Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    /// }
    /// let input = || PipelineInput::Msl { source: "", entry_point: "main" };
    /// let layout = BindingLayout::new(vec![]);
    /// assert!(C.create_pipeline_with_requirements(input(), &layout, &[]).is_ok());
    /// let r = Requirement { feature: FeatureId("feature:example"), required: CapabilityLevel::S1 };
    /// assert_eq!(
    ///     C.create_pipeline_with_requirements(input(), &layout, &[r]).unwrap_err(),
    ///     ContractError::UnsupportedExtensionDefault { op: "create_pipeline_with_requirements" }
    /// );
    /// ```
    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        merge_requirements(&[], requirements)?;
        if requirements.is_empty() {
            return self.create_pipeline(input, layout);
        }
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_requirements",
        })
    }

    /// 引数の宣言を `layout` と照らしてから、能力の要求の宣言を受けてパイプラインを作る。
    ///
    /// 既定の本体は `validate_declared_operands(declared, layout)` を呼び、`Err` ならその値を返す。
    /// 通れば `create_pipeline_with_requirements(input, layout, requirements)` を 1 回呼び、結果を値のまま返す。
    fn create_pipeline_checked_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        validate_declared_operands(declared, layout)?;
        self.create_pipeline_with_requirements(input, layout, requirements)
    }

    /// 指定を添えて compute パイプラインを作り、ハンドルと作成の報告を返す。
    ///
    /// 既定の本体は、入れ物の無い指定なら `create_pipeline(input, layout)` を 1 回呼び、報告の無い値を添える。
    /// 入れ物のある指定では、`create_pipeline` を呼ばずに
    /// `UnsupportedExtensionDefault { op: "create_pipeline_reported" }` を返す。
    fn create_pipeline_reported(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &PipelineCreationOptions<'_>,
    ) -> Result<(PipelineHandle, CreationReport), ContractError> {
        // 欄を足したら、既定の本体がどう扱うかをここで決める。
        let PipelineCreationOptions { cache } = *options;
        if cache.is_some() {
            return Err(ContractError::UnsupportedExtensionDefault {
                op: "create_pipeline_reported",
            });
        }
        let pipeline = self.create_pipeline(input, layout)?;
        Ok((pipeline, CreationReport::new()))
    }

    /// 起動の時に渡す動的な共有メモリの上限を宣言して、パイプラインを作る。
    ///
    /// `max_dynamic_bytes` は、このパイプラインの 1 回の dispatch が渡す `threadgroup_memory` の合計の上限（バイト）。
    /// 宣言しない作り方では、device の既定の上限までしか渡せない。ほかの引数は `create_pipeline_with_requirements` と同じ。
    ///
    /// 既定の本体は引数を読まずに `UnsupportedExtensionDefault { op: "create_pipeline_with_group_memory" }` を返す。
    ///
    /// # Errors
    ///
    /// 宣言を使えない device では `CapabilityInsufficient`（鍵は `DYNAMIC_SHARED_MEMORY_OPT_IN`）、宣言が上限を超えれば
    /// `InvalidArgument`。ほかは `create_pipeline_with_requirements` と同じ。
    fn create_pipeline_with_group_memory(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _requirements: &[Requirement],
        _max_dynamic_bytes: u64,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_group_memory",
        })
    }

    /// subgroup の幅を指定して、パイプラインを作る。
    ///
    /// `subgroup_size` は、1 つの subgroup に入るスレッドの数。ほかの引数は `create_pipeline_with_requirements` と同じ。
    ///
    /// 既定の本体は、幅の値に依らず、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "create_pipeline_with_subgroup_size" }` を返す。`create_pipeline` へは渡さない。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     BindingLayout, ComputeOps, PipelineHandle, PipelineInput,
    /// };
    /// fn wide(ops: &dyn ComputeOps, input: PipelineInput<'_>, layout: &BindingLayout)
    ///     -> Result<PipelineHandle, ContractError> {
    ///     ops.create_pipeline_with_subgroup_size(input, layout, &[], 32)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    fn create_pipeline_with_subgroup_size(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _requirements: &[Requirement],
        _subgroup_size: u32,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_subgroup_size",
        })
    }

    /// 中身を決める指定を渡してパイプラインを作る。ほかの引数は `create_pipeline` と同じ。
    ///
    /// 既定の本体は、指定の値に依らず、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "create_pipeline_with_options" }` を返す。`create_pipeline` へは渡さない。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     BindingLayout, ComputeOps, ComputePipelineOptions, PipelineHandle, PipelineInput,
    /// };
    /// fn filled(ops: &dyn ComputeOps, input: PipelineInput<'_>, layout: &BindingLayout)
    ///     -> Result<PipelineHandle, ContractError> {
    ///     ops.create_pipeline_with_options(input, layout, &ComputePipelineOptions::new(true))
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    fn create_pipeline_with_options(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_options",
        })
    }

    /// 中身を決める指定を渡した `create_pipeline_checked`。ほかの引数は `create_pipeline_checked` と同じ。
    ///
    /// 既定の本体は、指定の値に依らず、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "create_pipeline_checked_with_options" }` を返す。宣言も照らさない。
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    fn create_pipeline_checked_with_options(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _declared: &[OperandSpec<'_>],
        _options: &ComputePipelineOptions,
    ) -> Result<PipelineHandle, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_checked_with_options",
        })
    }

    /// シェーダーの検証の指定を添えてパイプラインを作る。ほかの引数は `create_pipeline` と同じ。
    ///
    /// 既定の本体は、`Default` なら `create_pipeline(input, layout)` を 1 回呼び、結果を値のまま返す。
    /// ほかの指定では、引数を読まず、作成の口も呼ばない。
    ///
    /// # Errors
    ///
    /// 既定の本体は、`Default` 以外で
    /// `UnsupportedExtensionDefault { op: "create_pipeline_with_validation" }`。
    #[cfg(feature = "shader-validation")]
    fn create_pipeline_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        match validation {
            PipelineShaderValidation::Default => self.create_pipeline(input, layout),
            PipelineShaderValidation::Enabled => Err(ContractError::UnsupportedExtensionDefault {
                op: "create_pipeline_with_validation",
            }),
        }
    }

    /// 検証の指定を添えた `create_pipeline_checked`。ほかの引数は `create_pipeline_checked` と同じ。
    ///
    /// 既定の本体は、`Default` なら `create_pipeline_checked(input, layout, declared)` を 1 回呼び、結果を値のまま返す。
    /// ほかの指定では、引数を読まず、宣言も照らさない。
    ///
    /// # Errors
    ///
    /// 既定の本体は、`Default` 以外で
    /// `UnsupportedExtensionDefault { op: "create_pipeline_checked_with_validation" }`。
    #[cfg(feature = "shader-validation")]
    fn create_pipeline_checked_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        validation: PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        match validation {
            PipelineShaderValidation::Default => {
                self.create_pipeline_checked(input, layout, declared)
            }
            PipelineShaderValidation::Enabled => Err(ContractError::UnsupportedExtensionDefault {
                op: "create_pipeline_checked_with_validation",
            }),
        }
    }

    /// 作成済みのパイプラインの中身を、`input` から作る新しい成果物に差し替える。
    ///
    /// 配置は渡さない。能力の鍵は `pipeline_replace_key::PIPELINE_REPLACE`。
    ///
    /// 既定の本体は、引数を読まずに `UnsupportedExtensionDefault { op: "replace_pipeline" }` を返す。作成の口も呼ばない。
    ///
    /// `pipeline` を書き換えの借用で受けるので、`CheckedBindings` を使い終えた後なら呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     CommandEncoder, CommandQueue, ComputeOps, PipelineHandle, PipelineInput,
    /// };
    ///
    /// fn f(
    ///     ops: &dyn ComputeOps,
    ///     queue: &dyn CommandQueue,
    ///     encoder: &mut CommandEncoder,
    ///     pipeline: &mut PipelineHandle,
    ///     input: PipelineInput<'_>,
    /// ) -> Result<(), ContractError> {
    ///     let checked = queue.check_bindings(pipeline, &[], &[], &[])?;
    ///     queue.dispatch_prechecked(encoder, &checked, [1, 1, 1], [1, 1, 1], &[])?;
    ///     ops.replace_pipeline(pipeline, input)
    /// }
    /// ```
    ///
    /// この値を後で使うなら、差し替えに渡せない。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     CommandEncoder, CommandQueue, ComputeOps, PipelineHandle, PipelineInput,
    /// };
    ///
    /// fn f(
    ///     ops: &dyn ComputeOps,
    ///     queue: &dyn CommandQueue,
    ///     encoder: &mut CommandEncoder,
    ///     pipeline: &mut PipelineHandle,
    ///     input: PipelineInput<'_>,
    /// ) -> Result<(), ContractError> {
    ///     let checked = queue.check_bindings(pipeline, &[], &[], &[])?;
    ///     ops.replace_pipeline(pipeline, input)?;
    ///     queue.dispatch_prechecked(encoder, &checked, [1, 1, 1], [1, 1, 1], &[])
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    #[cfg(feature = "hot-reload")]
    fn replace_pipeline(
        &self,
        _pipeline: &mut PipelineHandle,
        _input: PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "replace_pipeline",
        })
    }

    /// 引数の宣言を添えた `replace_pipeline`。ほかの引数は `replace_pipeline` と同じ。
    ///
    /// 宣言を照らす配置は trait から読めないので、既定の本体は宣言も照らさずに
    /// `UnsupportedExtensionDefault { op: "replace_pipeline_checked" }` を返す。`replace_pipeline` へは渡さない。
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    #[cfg(feature = "hot-reload")]
    fn replace_pipeline_checked(
        &self,
        _pipeline: &mut PipelineHandle,
        _input: PipelineInput<'_>,
        _declared: &[OperandSpec<'_>],
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "replace_pipeline_checked",
        })
    }

    /// 差し替えで使わなくなった成果物のうち、まだ破棄していない物を数える。数えない実装では `None`。
    ///
    /// 既定の本体は `None`。
    #[cfg(feature = "hot-reload")]
    fn pending_pipeline_release_count(&self) -> Option<u64> {
        None
    }

    /// 成果物のキャッシュキーを返す。
    ///
    /// 既定の本体は入力を読まずに `None` を返す。背後実装は、キーを返す入力で上書きする。
    /// パイプラインは作らず、背後実装の表にも何も足さない。
    /// `bounds_checked` はキーの `bounds_checked` に入る値。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///         fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///             fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///         }
    ///         fn compute_pipeline_extension_values(
    ///             &self,
    ///             _p: &PipelineHandle,
    ///             _t: [u32; 3],
    ///             _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///         ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///             Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///         fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///             Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    /// }
    /// let input = PipelineInput::Msl { source: "", entry_point: "main" };
    /// assert!(C.pipeline_cache_key(&input, true).is_none());
    /// ```
    fn pipeline_cache_key(
        &self,
        _input: &PipelineInput<'_>,
        _bounds_checked: bool,
    ) -> Option<CacheKey> {
        None
    }

    /// コンパイルの診断の一覧を返す。
    ///
    /// 既定の本体は入力を読まずに `UnsupportedExtensionDefault { op: "compile_diagnostics" }` を返す。
    /// 上書きした実装は、コンパイルできない入力には `Ok` を返して一覧に重大度 `Error` を含め、
    /// コンパイルできる入力には `Ok` で空の一覧か警告などを返す。`Err` は操作そのものが失敗したとき。
    /// パイプラインは作らず、handle も残さない。
    ///
    /// ```
    /// use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///         fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///             fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///         }
    ///         fn compute_pipeline_extension_values(
    ///             &self,
    ///             _p: &PipelineHandle,
    ///             _t: [u32; 3],
    ///             _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///         ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///             Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///         fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///             Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    /// }
    /// let input = PipelineInput::Msl { source: "", entry_point: "main" };
    /// let layout = BindingLayout::new(vec![]);
    /// assert!(matches!(
    ///     C.compile_diagnostics(input, &layout),
    ///     Err(ContractError::UnsupportedExtensionDefault { op: "compile_diagnostics" })
    /// ));
    ///
    /// struct D;
    /// impl ComputeOps for D {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///         fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///             fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///         }
    ///         fn compute_pipeline_extension_values(
    ///             &self,
    ///             _p: &PipelineHandle,
    ///             _t: [u32; 3],
    ///             _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///         ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///             Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///         fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///             Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///         }
    ///         fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///     fn compile_diagnostics(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<Vec<CompileDiagnostic>, ContractError> {
    ///         Ok(vec![CompileDiagnostic::new(DiagnosticSeverity::Error, "bad")])
    ///     }
    /// }
    /// let input = PipelineInput::Msl { source: "", entry_point: "main" };
    /// assert_eq!(D.compile_diagnostics(input, &layout).unwrap().len(), 1);
    /// ```
    fn compile_diagnostics(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "compile_diagnostics",
        })
    }

    /// パイプラインの作成を、コンパイルせずに仕事として開始する。
    ///
    /// 既定の本体は入力を読まず、`create_pipeline` も呼ばずに
    /// `UnsupportedExtensionDefault { op: "begin_create_pipeline" }` を返す。
    /// 上書きした実装は、作成を呼ばずに `PipelineBuild` を返す。結果は `PipelineBuild::run` が返す。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///     }
    ///     fn compute_pipeline_extension_values(
    ///         &self,
    ///         _p: &PipelineHandle,
    ///         _t: [u32; 3],
    ///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    /// }
    /// let input = PipelineInput::Msl { source: "", entry_point: "main" };
    /// let layout = BindingLayout::new(vec![]);
    /// assert!(matches!(
    ///     C.begin_create_pipeline(input, &layout).err(),
    ///     Some(ContractError::UnsupportedExtensionDefault { op: "begin_create_pipeline" })
    /// ));
    /// ```
    fn begin_create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineBuild, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "begin_create_pipeline",
        })
    }

    /// 作った後のパイプラインのコンパイル結果の情報を返す。
    ///
    /// 既定の本体は入力を読まず `UnsupportedExtensionDefault { op: "pipeline_compile_info" }` を返す。
    /// 上書きした実装の値は包みを通してもそのまま戻り、ハンドルは変わらない。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///     }
    ///     fn compute_pipeline_extension_values(
    ///         &self,
    ///         _p: &PipelineHandle,
    ///         _t: [u32; 3],
    ///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    /// }
    /// let p = PipelineHandle::__backend_new(1, 1);
    /// assert!(matches!(
    ///     C.pipeline_compile_info(&p),
    ///     Err(ContractError::UnsupportedExtensionDefault { op: "pipeline_compile_info" })
    /// ));
    /// ```
    fn pipeline_compile_info(
        &self,
        _pipeline: &PipelineHandle,
    ) -> Result<PipelineCompileInfo, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "pipeline_compile_info",
        })
    }

    /// 作った後のパイプラインの occupancy を返す。
    ///
    /// 既定の本体は入力を読まず `UnsupportedExtensionDefault { op: "pipeline_occupancy" }` を返す。
    /// 上書きした実装の値は包みを通してもそのまま戻り、ハンドルは変わらない。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
    /// struct C;
    /// impl ComputeOps for C {
    ///     fn create_pipeline(
    ///         &self,
    ///         _input: PipelineInput<'_>,
    ///         _layout: &BindingLayout,
    ///     ) -> Result<PipelineHandle, ContractError> {
    ///         Ok(PipelineHandle::__backend_new(1, 1))
    ///     }
    ///     fn compute_extension_values(&self) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
    ///         fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    ///     }
    ///     fn compute_pipeline_extension_values(
    ///         &self,
    ///         _p: &PipelineHandle,
    ///         _t: [u32; 3],
    ///         _m: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ///     ) -> Result<fandhe_silicon_core::compute_extension::PipelineExtensionValues, ContractError> {
    ///         Err(ContractError::Unsupported { op: "compute_pipeline_extension_values", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    ///     fn pipeline_binding_layout(&self, _p: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
    ///     fn pipeline_max_threads(&self, _p: &PipelineHandle) -> Result<u32, ContractError> {
    ///         Err(ContractError::Unsupported { op: "pipeline_max_threads", backend: fandhe_silicon_core::capability::BackendKind::Vulkan })
    ///     }
    /// }
    /// let p = PipelineHandle::__backend_new(1, 1);
    /// assert!(matches!(
    ///     C.pipeline_occupancy(&p, 64, 0),
    ///     Err(ContractError::UnsupportedExtensionDefault { op: "pipeline_occupancy" })
    /// ));
    /// ```
    fn pipeline_occupancy(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_group: u32,
        _dynamic_group_memory_bytes: u64,
    ) -> Result<u32, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "pipeline_occupancy",
        })
    }

    /// 同時に走らせられる作成の仕事の数を返す。既定の本体は 1（直列）。
    fn build_parallelism(&self) -> NonZeroU32 {
        NonZeroU32::MIN
    }
}
