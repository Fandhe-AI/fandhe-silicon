//! パイプラインの作成を、後から走らせる所有の値の仕事にする型（TASK-1708）。
//!
//! `PipelineBuild` は入力と配置の写し・取り消しの印・背後実装の仕事の箱を持つ。
//! `run` を呼んだスレッドで作成を 1 回行い、結果を `PipelineBuildError` で返す。
//! 取り消しは `create` の前と後で調べ、途中では止めない。ロストは取り消しより先に照らす。
//! 基盤はスレッドを起こさず、完了のコールバックも持たない。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::ContractError;
use crate::execution::{
    BindingLayout, CudaCOptions, CudaDefine, FunctionConstant, FunctionConstantValue,
    MslFloatFunctions, MslMathMode, PipelineHandle, PipelineInput,
};
use crate::shader_runtime_checks::WgslOptions;

/// 作成の仕事が `PipelineHandle` を返さなかった理由。
///
/// `Failed` は作成の失敗で、中の `ContractError` は変えずに返る。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PipelineBuildError {
    /// 作成が失敗した。
    Failed(ContractError),
    /// 作成の結果を返さずに取り消された。
    Cancelled(CancelCause),
}

/// 取り消しの原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CancelCause {
    /// 取り消しの口から頼まれた。
    Requested,
    /// device のロストに当たった。`cancel` を呼んでいなくても返りうる。
    DeviceLost {
        /// ロストした世代。
        generation: u64,
    },
}

impl std::fmt::Display for PipelineBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(_) => f.write_str("pipeline build failed"),
            Self::Cancelled(CancelCause::Requested) => {
                f.write_str("pipeline build cancelled by request")
            }
            Self::Cancelled(CancelCause::DeviceLost { generation }) => write!(
                f,
                "pipeline build cancelled by device loss (generation {generation})"
            ),
        }
    }
}

impl std::error::Error for PipelineBuildError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Failed(e) => Some(e),
            Self::Cancelled(_) => None,
        }
    }
}

/// 背後実装が実装する、作成の仕事の hook。
///
/// `run` が順を持ち、この trait は 3 つの操作だけを渡す。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendBuildJob {
    /// device がロストしていれば、その世代を返す。
    fn lost_generation(&self) -> Option<u64>;
    /// 作成を 1 回行う。
    fn create(
        &mut self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError>;
    /// 作った物を背後実装の表から手放す。
    fn discard(&mut self, pipeline: PipelineHandle);
}

/// 背後実装の仕事の箱。native は `Send`、wasm32 は `Send` を求めない。
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub type __BackendBuildJobBox = Box<dyn __BackendBuildJob + Send>;
/// 背後実装の仕事の箱。native は `Send`、wasm32 は `Send` を求めない。
#[doc(hidden)]
#[cfg(target_arch = "wasm32")]
pub type __BackendBuildJobBox = Box<dyn __BackendBuildJob>;

/// 所有の値の作成の仕事。`Clone` は持たない。
///
/// `run` は値を消費する。`run` せずに落とすと、`create` も `discard` も呼ばずに写しと箱を手放す。
/// native では `Send`。
///
/// ```
/// fn assert_send<T: Send>() {}
/// fn assert_send_sync<T: Send + Sync>() {}
/// # #[cfg(not(target_arch = "wasm32"))]
/// # {
/// assert_send::<fandhe_silicon_core::pipeline_build::PipelineBuild>();
/// assert_send_sync::<fandhe_silicon_core::pipeline_build::PipelineBuildCanceller>();
/// # }
/// ```
///
/// 複製した取り消しの口から頼むと `run` は `Cancelled(Requested)` を返し、`create` を呼ばない。
/// ロストに当たった仕事は、`cancel` を呼んでいなくても `Cancelled(DeviceLost { .. })` を返す。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
/// use fandhe_silicon_core::pipeline_build::{
///     CancelCause, PipelineBuild, PipelineBuildError, __BackendBuildJob,
/// };
///
/// struct Job(Option<u64>);
/// impl __BackendBuildJob for Job {
///     fn lost_generation(&self) -> Option<u64> {
///         self.0
///     }
///     fn create(
///         &mut self,
///         _: PipelineInput<'_>,
///         _: &BindingLayout,
///     ) -> Result<PipelineHandle, ContractError> {
///         Ok(PipelineHandle::__backend_new(1, 1))
///     }
///     fn discard(&mut self, _: PipelineHandle) {}
/// }
///
/// let input = PipelineInput::Msl { source: "", entry_point: "main" };
/// let layout = BindingLayout::new(vec![0]);
///
/// let build = PipelineBuild::__backend_new(&input, &layout, Box::new(Job(None))).unwrap();
/// build.canceller().clone().cancel();
/// assert_eq!(
///     build.run().unwrap_err(),
///     PipelineBuildError::Cancelled(CancelCause::Requested)
/// );
///
/// let build = PipelineBuild::__backend_new(&input, &layout, Box::new(Job(Some(3)))).unwrap();
/// assert_eq!(
///     build.run().unwrap_err(),
///     PipelineBuildError::Cancelled(CancelCause::DeviceLost { generation: 3 })
/// );
/// ```
///
/// `run` は 2 回書けない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::pipeline_build::PipelineBuild;
///
/// fn twice(b: PipelineBuild) {
///     let _ = b.run();
///     let _ = b.run();
/// }
/// ```
pub struct PipelineBuild {
    input: OwnedInput,
    layout: BindingLayout,
    cancel: Arc<AtomicBool>,
    job: __BackendBuildJobBox,
}

impl PipelineBuild {
    /// 呼んだスレッドで作成を 1 回行う。
    ///
    /// 順は、ロスト → 取り消しの印 → `create` → 戻った後にロスト・`create` が返した `DeviceLost`・取り消しの印の順で照らす。
    /// ロストか取り消しに当たったときは `Cancelled` を返し、作った物があれば `discard` に渡す。
    /// `Cancelled(DeviceLost { .. })` は、`cancel` を呼んでいなくても device のロストに当たれば返りうる。
    /// 作成が返した `ContractError` は `Failed` の中でそのまま返る。
    pub fn run(self) -> Result<PipelineHandle, PipelineBuildError> {
        let Self {
            input,
            layout,
            cancel,
            mut job,
        } = self;
        if let Some(generation) = job.lost_generation() {
            return Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation,
            }));
        }
        if cancel.load(Ordering::Acquire) {
            return Err(PipelineBuildError::Cancelled(CancelCause::Requested));
        }
        let includes = input.include_refs().map_err(PipelineBuildError::Failed)?;
        let defines = input.define_refs().map_err(PipelineBuildError::Failed)?;
        let result = job.create(input.as_input(&includes, &defines), &layout);
        let cause = job
            .lost_generation()
            .map(|generation| CancelCause::DeviceLost { generation })
            .or(match &result {
                Err(ContractError::DeviceLost { generation }) => Some(CancelCause::DeviceLost {
                    generation: *generation,
                }),
                _ => None,
            })
            .or_else(|| {
                cancel
                    .load(Ordering::Acquire)
                    .then_some(CancelCause::Requested)
            });
        match (cause, result) {
            (Some(cause), Ok(handle)) => {
                job.discard(handle);
                Err(PipelineBuildError::Cancelled(cause))
            }
            (Some(cause), Err(_)) => Err(PipelineBuildError::Cancelled(cause)),
            (None, Ok(handle)) => Ok(handle),
            (None, Err(e)) => Err(PipelineBuildError::Failed(e)),
        }
    }

    /// 取り消しの口を返す。複製でき、何度頼んでも 1 回と同じ。
    #[must_use]
    pub fn canceller(&self) -> PipelineBuildCanceller {
        PipelineBuildCanceller {
            flag: Arc::clone(&self.cancel),
        }
    }

    /// 背後実装向けの組み立ての口。入力と配置を写す。確保の失敗は `AllocationFailed`。
    #[doc(hidden)]
    pub fn __backend_new(
        input: &PipelineInput<'_>,
        layout: &BindingLayout,
        job: __BackendBuildJobBox,
    ) -> Result<Self, ContractError> {
        Ok(Self {
            input: OwnedInput::copy_of(input)?,
            layout: BindingLayout::new(copy_slice(&layout.slots)?),
            cancel: Arc::new(AtomicBool::new(false)),
            job,
        })
    }
}

/// 作成の仕事の取り消しの口。中身は印だけ。
///
/// ```
/// # use fandhe_silicon_core::pipeline_build::PipelineBuildCanceller;
/// fn cancel_twice(c: &PipelineBuildCanceller) {
///     let again = c.clone();
///     c.cancel();
///     again.cancel();
/// }
/// # let _ = cancel_twice;
/// ```
#[derive(Debug, Clone)]
pub struct PipelineBuildCanceller {
    flag: Arc<AtomicBool>,
}

impl PipelineBuildCanceller {
    /// 取り消しを頼む。`run` が戻った後に呼んでも何も変えない。
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }
}

/// `PipelineInput` の所有の写し。
enum OwnedInput {
    Msl {
        source: String,
        entry_point: String,
    },
    SpirV {
        words: Vec<u32>,
        entry_point: String,
    },
    CudaC {
        source: String,
        entry_point: String,
    },
    Ptx {
        source: String,
        entry_point: String,
    },
    Dxil {
        bytes: Vec<u8>,
        entry_point: String,
    },
    Wgsl {
        source: String,
        entry_point: String,
    },
    MslSpecialized {
        source: String,
        entry_point: String,
        function_constants: Vec<FunctionConstant>,
    },
    MslWithOptions {
        source: String,
        entry_point: String,
        math_mode: MslMathMode,
    },
    MslSpecializedWithOptions {
        source: String,
        entry_point: String,
        function_constants: Vec<FunctionConstant>,
        math_mode: MslMathMode,
        float_functions: MslFloatFunctions,
    },
    CudaCWithOptions {
        source: String,
        entry_point: String,
        include_paths: Vec<String>,
        fmad: bool,
        seed: Option<u64>,
        defines: Vec<(String, FunctionConstantValue)>,
    },
    WgslWithOptions {
        source: String,
        entry_point: String,
        options: WgslOptions,
    },
    Metallib {
        bytes: Vec<u8>,
        entry_point: String,
    },
}

impl OwnedInput {
    fn copy_of(input: &PipelineInput<'_>) -> Result<Self, ContractError> {
        Ok(match input {
            PipelineInput::Msl {
                source,
                entry_point,
            } => Self::Msl {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::SpirV { words, entry_point } => Self::SpirV {
                words: copy_slice(words)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::CudaC {
                source,
                entry_point,
            } => Self::CudaC {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::Ptx {
                source,
                entry_point,
            } => Self::Ptx {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::Dxil { bytes, entry_point } => Self::Dxil {
                bytes: copy_slice(bytes)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::Wgsl {
                source,
                entry_point,
            } => Self::Wgsl {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
            },
            PipelineInput::MslSpecialized {
                source,
                entry_point,
                function_constants,
            } => Self::MslSpecialized {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
                function_constants: copy_slice(function_constants)?,
            },
            PipelineInput::MslWithOptions {
                source,
                entry_point,
                math_mode,
            } => Self::MslWithOptions {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
                math_mode: *math_mode,
            },
            PipelineInput::MslSpecializedWithOptions {
                source,
                entry_point,
                function_constants,
                math_mode,
                float_functions,
            } => Self::MslSpecializedWithOptions {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
                function_constants: copy_slice(function_constants)?,
                math_mode: *math_mode,
                float_functions: *float_functions,
            },
            PipelineInput::CudaCWithOptions {
                source,
                entry_point,
                options,
            } => {
                let CudaCOptions {
                    include_paths,
                    fmad,
                    seed,
                    defines,
                } = options;
                let mut copied = reserved::<String>(include_paths.len())?;
                for path in *include_paths {
                    copied.push(copy_str(path)?);
                }
                let mut copied_defines =
                    reserved::<(String, FunctionConstantValue)>(defines.len())?;
                for define in *defines {
                    copied_defines.push((copy_str(define.name)?, define.value));
                }
                Self::CudaCWithOptions {
                    source: copy_str(source)?,
                    entry_point: copy_str(entry_point)?,
                    include_paths: copied,
                    fmad: *fmad,
                    seed: *seed,
                    defines: copied_defines,
                }
            }
            PipelineInput::WgslWithOptions {
                source,
                entry_point,
                options,
            } => Self::WgslWithOptions {
                source: copy_str(source)?,
                entry_point: copy_str(entry_point)?,
                options: *options,
            },
            PipelineInput::Metallib { bytes, entry_point } => Self::Metallib {
                bytes: copy_slice(bytes)?,
                entry_point: copy_str(entry_point)?,
            },
        })
    }

    /// include の探索先の借用の列を組む。無い variant は空。
    fn include_refs(&self) -> Result<Vec<&str>, ContractError> {
        match self {
            Self::CudaCWithOptions { include_paths, .. } => {
                let mut refs = reserved::<&str>(include_paths.len())?;
                refs.extend(include_paths.iter().map(String::as_str));
                Ok(refs)
            }
            Self::Msl { .. }
            | Self::SpirV { .. }
            | Self::CudaC { .. }
            | Self::Ptx { .. }
            | Self::Dxil { .. }
            | Self::Wgsl { .. }
            | Self::WgslWithOptions { .. }
            | Self::MslSpecialized { .. }
            | Self::MslWithOptions { .. }
            | Self::MslSpecializedWithOptions { .. }
            | Self::Metallib { .. } => Ok(Vec::new()),
        }
    }

    /// 定数の定義の借用の列を組む。無い variant は空。
    fn define_refs(&self) -> Result<Vec<CudaDefine<'_>>, ContractError> {
        match self {
            Self::CudaCWithOptions { defines, .. } => {
                let mut refs = reserved::<CudaDefine<'_>>(defines.len())?;
                refs.extend(defines.iter().map(|(name, value)| CudaDefine {
                    name,
                    value: *value,
                }));
                Ok(refs)
            }
            Self::Msl { .. }
            | Self::SpirV { .. }
            | Self::CudaC { .. }
            | Self::Ptx { .. }
            | Self::Dxil { .. }
            | Self::Wgsl { .. }
            | Self::WgslWithOptions { .. }
            | Self::MslSpecialized { .. }
            | Self::MslWithOptions { .. }
            | Self::MslSpecializedWithOptions { .. }
            | Self::Metallib { .. } => Ok(Vec::new()),
        }
    }

    fn as_input<'a>(
        &'a self,
        includes: &'a [&'a str],
        defines: &'a [CudaDefine<'a>],
    ) -> PipelineInput<'a> {
        match self {
            Self::Msl {
                source,
                entry_point,
            } => PipelineInput::Msl {
                source,
                entry_point,
            },
            Self::SpirV { words, entry_point } => PipelineInput::SpirV { words, entry_point },
            Self::CudaC {
                source,
                entry_point,
            } => PipelineInput::CudaC {
                source,
                entry_point,
            },
            Self::Ptx {
                source,
                entry_point,
            } => PipelineInput::Ptx {
                source,
                entry_point,
            },
            Self::Dxil { bytes, entry_point } => PipelineInput::Dxil { bytes, entry_point },
            Self::Wgsl {
                source,
                entry_point,
            } => PipelineInput::Wgsl {
                source,
                entry_point,
            },
            Self::MslSpecialized {
                source,
                entry_point,
                function_constants,
            } => PipelineInput::MslSpecialized {
                source,
                entry_point,
                function_constants,
            },
            Self::MslWithOptions {
                source,
                entry_point,
                math_mode,
            } => PipelineInput::MslWithOptions {
                source,
                entry_point,
                math_mode: *math_mode,
            },
            Self::MslSpecializedWithOptions {
                source,
                entry_point,
                function_constants,
                math_mode,
                float_functions,
            } => PipelineInput::MslSpecializedWithOptions {
                source,
                entry_point,
                function_constants,
                math_mode: *math_mode,
                float_functions: *float_functions,
            },
            Self::CudaCWithOptions {
                source,
                entry_point,
                fmad,
                seed,
                ..
            } => {
                let options = CudaCOptions::new()
                    .with_include_paths(includes)
                    .with_defines(defines)
                    .with_fmad(*fmad);
                let options = match seed {
                    Some(seed) => options.with_seed(*seed),
                    None => options,
                };
                PipelineInput::CudaCWithOptions {
                    source,
                    entry_point,
                    options,
                }
            }
            Self::WgslWithOptions {
                source,
                entry_point,
                options,
            } => PipelineInput::WgslWithOptions {
                source,
                entry_point,
                options: *options,
            },
            Self::Metallib { bytes, entry_point } => PipelineInput::Metallib { bytes, entry_point },
        }
    }
}

fn allocation_failed<T>(len: usize) -> ContractError {
    let bytes = size_of::<T>()
        .checked_mul(len)
        .and_then(|b| u64::try_from(b).ok())
        .unwrap_or(u64::MAX);
    ContractError::AllocationFailed {
        requested_bytes: bytes,
    }
}

/// `len` 要素分を確保した空の `Vec` を返す。確保の失敗は `AllocationFailed`。
fn reserved<T>(len: usize) -> Result<Vec<T>, ContractError> {
    let mut v = Vec::new();
    v.try_reserve_exact(len)
        .map_err(|_| allocation_failed::<T>(len))?;
    Ok(v)
}

fn copy_slice<T: Copy>(src: &[T]) -> Result<Vec<T>, ContractError> {
    let mut v = reserved::<T>(src.len())?;
    v.extend_from_slice(src);
    Ok(v)
}

fn copy_str(src: &str) -> Result<String, ContractError> {
    let mut s = String::new();
    s.try_reserve_exact(src.len())
        .map_err(|_| allocation_failed::<u8>(src.len()))?;
    s.push_str(src);
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::FunctionConstantValue;
    use crate::shader_runtime_checks::ShaderRuntimeChecks;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn reserved_u8_reports_requested_bytes_on_failure() {
        assert_eq!(
            reserved::<u8>(usize::MAX).unwrap_err(),
            ContractError::AllocationFailed {
                requested_bytes: u64::MAX
            }
        );
    }

    #[test]
    fn reserved_u32_reports_requested_bytes_on_failure() {
        assert_eq!(
            reserved::<u32>(usize::MAX).unwrap_err(),
            ContractError::AllocationFailed {
                requested_bytes: u64::MAX
            }
        );
    }

    fn round_trip(input: &PipelineInput<'_>) {
        let owned = OwnedInput::copy_of(input).unwrap();
        let includes = owned.include_refs().unwrap();
        let defines = owned.define_refs().unwrap();
        let back = owned.as_input(&includes, &defines);
        assert_eq!(format!("{input:?}"), format!("{back:?}"));
    }

    #[test]
    fn copy_of_round_trips_all_variants() {
        let fc = [
            FunctionConstant {
                index: 1,
                value: FunctionConstantValue::U32(7),
            },
            FunctionConstant {
                index: 2,
                value: FunctionConstantValue::Bool(true),
            },
        ];
        let inc = ["inc_a", "inc_b"];
        let defs = [
            CudaDefine {
                name: "TILE",
                value: FunctionConstantValue::U32(16),
            },
            CudaDefine {
                name: "SCALE",
                value: FunctionConstantValue::F32(0.5),
            },
        ];
        let inputs = [
            PipelineInput::Msl {
                source: "msl",
                entry_point: "e0",
            },
            PipelineInput::SpirV {
                words: &[1, 2, 3],
                entry_point: "e1",
            },
            PipelineInput::CudaC {
                source: "cu",
                entry_point: "e2",
            },
            PipelineInput::Ptx {
                source: "ptx",
                entry_point: "e3",
            },
            PipelineInput::Dxil {
                bytes: &[9, 8],
                entry_point: "e4",
            },
            PipelineInput::Wgsl {
                source: "wgsl",
                entry_point: "e5",
            },
            PipelineInput::MslSpecialized {
                source: "s6",
                entry_point: "e6",
                function_constants: &fc,
            },
            PipelineInput::MslSpecialized {
                source: "s6",
                entry_point: "e6",
                function_constants: &[],
            },
            PipelineInput::MslWithOptions {
                source: "s7",
                entry_point: "e7",
                math_mode: MslMathMode::Fast,
            },
            PipelineInput::MslSpecializedWithOptions {
                source: "s8",
                entry_point: "e8",
                function_constants: &fc,
                math_mode: MslMathMode::Safe,
                float_functions: MslFloatFunctions::Precise,
            },
            PipelineInput::CudaCWithOptions {
                source: "s9",
                entry_point: "e9",
                options: CudaCOptions::new()
                    .with_include_paths(&inc)
                    .with_fmad(false)
                    .with_seed(5),
            },
            PipelineInput::CudaCWithOptions {
                source: "s9",
                entry_point: "e9",
                options: CudaCOptions::new(),
            },
            PipelineInput::CudaCWithOptions {
                source: "s9",
                entry_point: "e9",
                options: CudaCOptions::new().with_defines(&defs),
            },
            PipelineInput::WgslWithOptions {
                source: "s10",
                entry_point: "e10",
                options: WgslOptions::new()
                    .with_runtime_checks(ShaderRuntimeChecks::checked().with_bounds_checks(false)),
            },
            PipelineInput::Metallib {
                bytes: &[7, 6, 5],
                entry_point: "e11",
            },
        ];
        for input in &inputs {
            round_trip(input);
        }
    }

    use std::sync::Mutex;

    #[derive(Default)]
    struct Log {
        creates: usize,
        discards: Vec<PipelineHandle>,
        lost: Vec<Option<u64>>,
        result: Option<Result<PipelineHandle, ContractError>>,
        cancel_in_create: Option<PipelineBuildCanceller>,
    }

    struct Mock(Arc<Mutex<Log>>);

    impl __BackendBuildJob for Mock {
        fn lost_generation(&self) -> Option<u64> {
            let mut l = self.0.lock().unwrap();
            if l.lost.is_empty() {
                None
            } else {
                l.lost.remove(0)
            }
        }
        fn create(
            &mut self,
            _: PipelineInput<'_>,
            _: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            let mut l = self.0.lock().unwrap();
            l.creates += 1;
            if let Some(c) = l.cancel_in_create.take() {
                c.cancel();
            }
            l.result.take().unwrap()
        }
        fn discard(&mut self, pipeline: PipelineHandle) {
            self.0.lock().unwrap().discards.push(pipeline);
        }
    }

    fn handle() -> PipelineHandle {
        PipelineHandle::__backend_new(1, 1)
    }

    fn build(log: &Arc<Mutex<Log>>) -> PipelineBuild {
        let input = PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        PipelineBuild::__backend_new(
            &input,
            &BindingLayout::new(vec![0]),
            Box::new(Mock(Arc::clone(log))),
        )
        .unwrap()
    }

    fn log_with(
        lost: Vec<Option<u64>>,
        result: Result<PipelineHandle, ContractError>,
    ) -> Arc<Mutex<Log>> {
        Arc::new(Mutex::new(Log {
            lost,
            result: Some(result),
            ..Log::default()
        }))
    }

    #[test]
    fn lost_before_create_skips_create() {
        let log = log_with(vec![Some(3)], Ok(handle()));
        let r = build(&log).run();
        assert!(matches!(
            r,
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 3
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 0);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn cancel_before_create_skips_create() {
        let log = log_with(vec![], Ok(handle()));
        let b = build(&log);
        b.canceller().cancel();
        assert!(matches!(
            b.run(),
            Err(PipelineBuildError::Cancelled(CancelCause::Requested))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 0);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn lost_after_create_discards_once() {
        let log = log_with(vec![None, Some(5)], Ok(handle()));
        assert!(matches!(
            build(&log).run(),
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 5
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert_eq!(l.discards.len(), 1);
    }

    #[test]
    fn create_device_lost_error_is_cancelled() {
        let log = log_with(vec![], Err(ContractError::DeviceLost { generation: 7 }));
        assert!(matches!(
            build(&log).run(),
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 7
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn cancel_after_create_discards_once() {
        let log = log_with(vec![], Ok(handle()));
        let b = build(&log);
        log.lock().unwrap().cancel_in_create = Some(b.canceller());
        assert!(matches!(
            b.run(),
            Err(PipelineBuildError::Cancelled(CancelCause::Requested))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert_eq!(l.discards.len(), 1);
    }

    #[test]
    fn lost_takes_priority_over_cancel_before_create() {
        let log = log_with(vec![Some(3)], Ok(handle()));
        let b = build(&log);
        b.canceller().cancel();
        assert!(matches!(
            b.run(),
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 3
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 0);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn lost_after_create_takes_priority_over_cancel() {
        let log = log_with(vec![None, Some(5)], Ok(handle()));
        let b = build(&log);
        log.lock().unwrap().cancel_in_create = Some(b.canceller());
        assert!(matches!(
            b.run(),
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 5
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert_eq!(l.discards.len(), 1);
    }

    #[test]
    fn create_device_lost_error_takes_priority_over_cancel() {
        let log = log_with(vec![], Err(ContractError::DeviceLost { generation: 7 }));
        let b = build(&log);
        log.lock().unwrap().cancel_in_create = Some(b.canceller());
        assert!(matches!(
            b.run(),
            Err(PipelineBuildError::Cancelled(CancelCause::DeviceLost {
                generation: 7
            }))
        ));
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn failed_is_returned_unchanged() {
        let e = ContractError::AllocationFailed { requested_bytes: 9 };
        let log = log_with(vec![], Err(e.clone()));
        match build(&log).run() {
            Err(PipelineBuildError::Failed(got)) => assert_eq!(got, e),
            _ => panic!("expected Failed"),
        }
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert!(l.discards.is_empty());
    }

    #[test]
    fn ok_without_cause_is_not_discarded() {
        let log = log_with(vec![], Ok(handle()));
        assert!(build(&log).run().is_ok());
        let l = log.lock().unwrap();
        assert_eq!(l.creates, 1);
        assert!(l.discards.is_empty());
    }
}
