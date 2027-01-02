//! GL の device の、計算のパイプラインを作る内側の関数と表（TASK-2664）。
//!
//! 変換、コンパイル、リンク、storage block の番号の設定、組ごとの共有、長さの uniform の位置の取得の順につなぐ。
//! 作る・外すを呼ぶのは試験だけ。引くのは dispatch の記録と実行。
//! 表はプログラムの識別子だけを持ち、GL の物はプログラムの表が消す。
//! 錠の順は「context の順番 → この表」で、表の錠を持ったままプログラムの取得と解放を呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL pipeline yet")
)]

use std::collections::BTreeMap;
use std::ffi::CString;

use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_COMPUTE_SHADERS;
use fandhe_silicon_core::execution::{BindingLayout, PipelineConstant, PipelineInput};

use super::super::binding::storage_numbers;
use super::super::gl::Program;
use super::super::pipeline_input::accept_pipeline_input;
use super::compute_shaders::{
    SourceKind, TranslatedBuffer, TranslationRequest, log_or_absent, translate_compute,
};
use super::programs::{ProgramId, ProgramKey};
use super::*;

/// 失敗に載せる操作の名前。`release_compute_pipeline` の失敗にも同じ名前を載せる。
const OP: &str = "create_pipeline";

/// 計算のパイプラインを 1 つ作る入力。
pub(super) struct ComputeRequest<'a, C: Capabilities + ?Sized> {
    pub(super) input: PipelineInput<'a>,
    pub(super) layout: &'a BindingLayout,
    /// `override` に与える値。
    pub(super) constants: &'a [PipelineConstant<'a>],
    /// context から読んだシェーダー言語の版。
    ///
    /// 呼び手は、1 つの device に同じ値を渡す。プログラムを共有する組はこの値を区別しない。
    pub(super) shading_language: u16,
    /// 対応の有無と計算の上限を答える能力。
    pub(super) capabilities: &'a C,
}

/// 作ったパイプライン 1 つ。
#[derive(Debug)]
pub(super) struct ComputePipeline {
    pub(super) program: ProgramId,
    /// プログラムのソースの種類。
    pub(super) kind: SourceKind,
    /// `@binding` の昇順の、束縛するバッファの一覧。扱いは `TranslatedCompute::buffers` と同じ。
    pub(super) buffers: Vec<TranslatedBuffer>,
    /// 配置の slot の並び。
    pub(super) slots: Vec<u32>,
    /// プログラムを得た印の context の識別子（`Current::context_id`）。
    pub(super) context: u64,
    /// シェーダーの `@workgroup_size`。
    pub(super) workgroup_size: [u32; 3],
    /// （`@binding`、storage block の番号）。`storage_numbers` が `slots` から決める。
    pub(super) numbers: Vec<(u32, u32)>,
    /// （`@binding`、長さの uniform の位置）。並びは `buffers` と同じ。`None` はシェーダーが長さを使わない。
    pub(super) length_locations: Vec<(u32, Option<i32>)>,
}

/// バッファ 1 件の、GL に渡す名前と番号。
struct BufferNames {
    binding: u32,
    number: u32,
    block: CString,
    length: CString,
}

/// `buffers` の名前と番号を揃える。GL に渡せない名前と、`numbers` に無い `@binding` は `BackendFailure`。
fn buffer_names(
    buffers: &[TranslatedBuffer],
    numbers: &[(u32, u32)],
) -> Result<Vec<BufferNames>, ContractError> {
    let failure = |detail: &str| ContractError::BackendFailure {
        op: OP,
        backend: BACKEND,
        detail: detail.to_owned(),
    };
    let name =
        |text: &str| CString::new(text).map_err(|_| failure("a buffer name contains a NUL byte"));
    buffers
        .iter()
        .map(|buffer| {
            let (_, number) = numbers
                .iter()
                .find(|(binding, _)| *binding == buffer.binding)
                .ok_or_else(|| failure("a storage buffer has no number"))?;
            Ok(BufferNames {
                binding: buffer.binding,
                number: *number,
                block: name(&buffer.block_name)?,
                length: name(&buffer.length_uniform)?,
            })
        })
        .collect()
}

/// パイプラインの表。
#[derive(Default)]
pub(super) struct ComputePipelines {
    /// 鍵は `PipelineHandle` の識別子。
    live: BTreeMap<u64, Arc<ComputePipeline>>,
    /// 次に払い出す識別子。増えるだけで、使い回さない。
    next: u64,
}

impl GlDevice {
    fn lock_compute_pipelines(&self) -> MutexGuard<'_, ComputePipelines> {
        self.compute_pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 計算のパイプラインを作る。同じ組のパイプラインは 1 つのプログラムを共有し、ハンドルは別になる。
    ///
    /// - 照らす順は、ロスト（`DeviceLost`）、能力（計算に対応しなければ `Unsupported`）、入力と WGSL（`translate_compute`）。
    ///   ここまでは GL を呼ばない。
    /// - コンパイルの失敗は `ArtifactRejected`（`kind: "glsl"`）、リンクの失敗は `kind: "compute-pipeline"`。
    /// - storage block の番号は、GLES ではソースに書き、デスクトップではプログラムを作るときに設定する。
    /// - どの失敗でも、作った GL の物は残さず、表は変えない。
    pub(super) fn create_compute_pipeline<C: Capabilities + ?Sized>(
        &self,
        request: ComputeRequest<'_, C>,
    ) -> Result<PipelineHandle, ContractError> {
        let ComputeRequest {
            input,
            layout,
            constants,
            shading_language,
            capabilities,
        } = request;
        self.check_not_lost()?;
        let level = capabilities.query(DOWNLEVEL_COMPUTE_SHADERS);
        if !satisfies(level, CapabilityLevel::S1) {
            return Err(unsupported(OP));
        }
        let numbers = storage_numbers(&layout.slots);
        let translation = TranslationRequest {
            input: &input,
            slots: &layout.slots,
            constants,
            numbers: &numbers,
            context: self.context,
            shading_language,
        };
        let translated = translate_compute(OP, translation, capabilities)?;
        let wgsl = accept_pipeline_input(OP, &input)?;
        let kind = SourceKind::TranslatedWgsl;
        // 0 初期化の欄は常に `true`。
        let key = ProgramKey::compute(
            kind,
            wgsl.source,
            wgsl.entry_point,
            true,
            constants,
            &layout.slots,
            &numbers,
        )
        .ok_or_else(|| unsupported(OP))?;
        let names = buffer_names(&translated.buffers, &numbers)?;
        let sets_numbers = !matches!(self.context, ContextVersion::Es(_));
        // GL の物を作る前に取る。後で尽きたと分かると、取ったプログラムが残る。
        let id = self.take_compute_pipeline_id()?;
        self.in_compile_turn(OP, |gl| {
            let program = self.acquire_program(OP, gl, key, || {
                let program = self.link_compute_program(gl, &translated.source, kind)?;
                if sets_numbers && let Err(error) = self.set_block_numbers(gl, &program, &names) {
                    gl.delete_program(program);
                    return Err(error);
                }
                Ok(program)
            })?;
            // 失敗は使う数を戻してから返す。戻しの失敗は捨て、元の失敗を返す。
            let release = || {
                let _ = self.release_program(OP, gl, program);
            };
            let length_locations = self
                .with_program(OP, gl, program, |program| {
                    let locations = names
                        .iter()
                        .map(|buffer| {
                            let location = gl.uniform_location(program, &buffer.length);
                            (buffer.binding, location)
                        })
                        .collect();
                    check_errors(gl).map(|()| locations)
                })
                .inspect_err(|_| release())?
                .map_err(|errors| {
                    release();
                    self.allocation_failure(OP, &errors)
                })?;
            let pipeline = ComputePipeline {
                program,
                kind,
                buffers: translated.buffers,
                slots: layout.slots.clone(),
                context: gl.context_id(),
                workgroup_size: translated.workgroup_size,
                numbers,
                length_locations,
            };
            self.lock_compute_pipelines()
                .live
                .insert(id, Arc::new(pipeline));
            Ok(())
        })?;
        Ok(PipelineHandle::__backend_new(id, self.id))
    }

    /// 識別子を 1 つ払い出す。尽きたら `BackendFailure`。
    fn take_compute_pipeline_id(&self) -> Result<u64, ContractError> {
        let mut pipelines = self.lock_compute_pipelines();
        let id = pipelines.next;
        pipelines.next = id
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op: OP,
                backend: BACKEND,
                detail: "pipeline id space is exhausted".to_owned(),
            })?;
        Ok(id)
    }

    /// GLSL のソースをコンパイルし、1 枚だけでリンクする。シェーダーは、どの経路でもここで消す。
    ///
    /// - 前提: `gl` は、この device の `in_compile_turn` が渡した印。
    /// - GL のエラーは、リンクの成否より先に見て、`allocation_failure` の値にする。
    /// - コンパイルとリンクの失敗の理由の頭は `kind` で決まる。
    fn link_compute_program(
        &self,
        gl: &Current<'_>,
        source: &str,
        kind: SourceKind,
    ) -> Result<Program, ContractError> {
        let shader = self.compile_compute_shader(OP, gl, source, kind)?;
        let program = gl.create_program();
        let failure = program.as_ref().and_then(|program| {
            (!gl.link_program(program, &[&shader])).then(|| gl.program_info_log(program))
        });
        gl.delete_shader(shader);
        let errors = read_errors(gl);
        let Some(program) = program else {
            return Err(self.allocation_failure(OP, &errors));
        };
        if !errors.is_empty() {
            gl.delete_program(program);
            return Err(self.allocation_failure(OP, &errors));
        }
        let Some(log) = failure else {
            return Ok(program);
        };
        gl.delete_program(program);
        let log = log_or_absent(&log);
        let origin = kind.origin();
        Err(ContractError::ArtifactRejected {
            kind: "compute-pipeline",
            reason: format!("{origin}the compute program failed to link: {log}"),
        })
    }

    /// リンクした `program` の storage block に番号を設定する。使われていない block は飛ばす。`program` は消さない。
    ///
    /// - 前提: デスクトップの context で、`gl` は、この device の `in_compile_turn` が渡した印。
    /// - GL の関数が無ければ、その名前を `detail` に載せた `BackendFailure`。device はロストにしない。
    /// - GL のエラーは、全部の block の後にまとめて読み、`allocation_failure` の値にする。
    fn set_block_numbers(
        &self,
        gl: &Current<'_>,
        program: &Program,
        names: &[BufferNames],
    ) -> Result<(), ContractError> {
        let missing = |function: &str| ContractError::BackendFailure {
            op: OP,
            backend: BACKEND,
            detail: format!("{function} is not available"),
        };
        for buffer in names {
            let index = gl
                .storage_block_index(program, &buffer.block)
                .map_err(|MissingFunction| missing("glGetProgramResourceIndex"))?;
            if let Some(index) = index {
                gl.storage_block_binding(program, index, buffer.number)
                    .map_err(|MissingFunction| missing("glShaderStorageBlockBinding"))?;
            }
        }
        check_errors(gl).map_err(|errors| self.allocation_failure(OP, &errors))
    }

    /// `handle` のパイプラインを引く。GL は呼ばない。
    ///
    /// 別の device のハンドルは `DeviceMismatch`、表に無いハンドルは `InvalidArgument`。
    pub(super) fn compute_pipeline(
        &self,
        handle: &PipelineHandle,
    ) -> Result<Arc<ComputePipeline>, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let pipelines = self.lock_compute_pipelines();
        let found = pipelines.live.get(&handle.__backend_id());
        found.cloned().ok_or_else(|| unknown("compute pipeline"))
    }

    /// 表のパイプラインの種類を書き換える。ほかに参照があれば panic。
    #[cfg(test)]
    pub(super) fn set_compute_pipeline_kind(&self, handle: &PipelineHandle, kind: SourceKind) {
        let mut pipelines = self.lock_compute_pipelines();
        let pipeline = pipelines.live.get_mut(&handle.__backend_id());
        let pipeline = pipeline.and_then(Arc::get_mut);
        pipeline.expect("the pipeline is not shared").kind = kind;
    }

    /// 識別子のパイプライン。表に無ければ `None`。
    pub(super) fn compute_pipeline_by_id(&self, id: u64) -> Option<Arc<ComputePipeline>> {
        self.lock_compute_pipelines().live.get(&id).cloned()
    }

    /// パイプラインを表から除き、プログラムの使う数を 1 減らす。失敗したときは表に残す。
    ///
    /// ハンドルの失敗は `compute_pipeline` と同じ。ロストした device は `DeviceLost`。
    pub(super) fn release_compute_pipeline(
        &self,
        handle: &PipelineHandle,
    ) -> Result<(), ContractError> {
        self.in_compile_turn(OP, |gl| {
            let pipeline = self.compute_pipeline(handle)?;
            self.release_program(OP, gl, pipeline.program)?;
            self.lock_compute_pipelines()
                .live
                .remove(&handle.__backend_id());
            Ok(())
        })
    }

    /// 表にあるパイプラインの数。
    pub(super) fn compute_pipeline_count(&self) -> usize {
        self.lock_compute_pipelines().live.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::diagnostic_message::MESSAGE_BODY_LIMIT;
    use fandhe_silicon_core::execution::{FunctionConstantValue, PipelineConstantKey};
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::limit_value::{
        LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    };
    use fandhe_silicon_core::value_key::{
        LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
    };

    use super::super::super::context::{MarkSource, SharedContext};
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile;
    use super::*;

    const SOURCE: &str = "override n: u32 = 1;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1) fn main() { data[0] = n; }
@compute @workgroup_size(1) fn other() { data[0] = n; }";
    const GL_INVALID_ENUM: u64 = 0x0500;
    const GL_INVALID_VALUE: u64 = 0x0501;
    const CREATE_SHADER: Call = Call::Gl(GlCall::CreateShader);
    const SHADER_STATUS: Call = Call::Gl(GlCall::GetShaderiv);
    const SHADER_LOG: Call = Call::Gl(GlCall::GetShaderInfoLog);
    const CREATE_PROGRAM: Call = Call::Gl(GlCall::CreateProgram);
    const LINK_STATUS: Call = Call::Gl(GlCall::GetProgramiv);
    const LINK_LOG: Call = Call::Gl(GlCall::GetProgramInfoLog);
    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const BLOCK_INDEX: Call = Call::Gl(GlCall::GetProgramResourceIndex);
    const LOCATION: Call = Call::Gl(GlCall::GetUniformLocation);
    const ES: (ContextVersion, &str) = (ContextVersion::Es((3, 1)), "OpenGL ES 3.1");
    const DESKTOP: (ContextVersion, &str) = (
        ContextVersion::Desktop((4, 3), ContextProfile::Core),
        "4.3 (Core Profile)",
    );
    /// 束縛するバッファが 2 件のソース。
    const PAIR: &str = "@group(0) @binding(2) var<storage, read_write> a: array<u32>;
@group(0) @binding(7) var<storage, read_write> b: array<u32>;
@compute @workgroup_size(1) fn main() { a[0] = b[0]; }";
    const SHORT: Duration = Duration::from_millis(20);

    /// 計算の対応の段階と、上限に答えるかを持つ能力。
    #[derive(Clone, Copy)]
    struct Caps {
        compute: CapabilityLevel,
        limits: bool,
    }

    const CAPS: Caps = Caps {
        compute: CapabilityLevel::S2,
        limits: true,
    };

    impl Capabilities for Caps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            if feature == DOWNLEVEL_COMPUTE_SHADERS {
                self.compute
            } else {
                CapabilityLevel::S2
            }
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn query_value(&self, key: ValueKey) -> LimitValueQuery {
            let keys = [
                LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
                LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y,
                LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
                LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP,
            ];
            if !self.limits || !keys.contains(&key) {
                return UNLISTED_LIMIT_VALUE_QUERY;
            }
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    /// 作る 1 回分の、組を分ける値。
    #[derive(Clone, Copy)]
    struct Spec {
        source: &'static str,
        entry_point: &'static str,
        constant: Option<u32>,
        slots: &'static [u32],
    }

    const SPEC: Spec = Spec {
        source: SOURCE,
        entry_point: "main",
        constant: None,
        slots: &[0],
    };

    const PAIR_SPEC: Spec = Spec {
        source: PAIR,
        slots: &[7, 2, 4],
        ..SPEC
    };

    fn create_with<C: Capabilities + ?Sized>(
        device: &GlDevice,
        input: PipelineInput<'_>,
        spec: Spec,
        shading_language: u16,
        capabilities: &C,
    ) -> Result<PipelineHandle, ContractError> {
        let layout = BindingLayout::new(spec.slots.to_vec());
        let constants: Vec<PipelineConstant<'_>> = spec
            .constant
            .map(|value| PipelineConstant {
                key: PipelineConstantKey::Name("n"),
                value: FunctionConstantValue::U32(value),
            })
            .into_iter()
            .collect();
        device.create_compute_pipeline(ComputeRequest {
            input,
            layout: &layout,
            constants: &constants,
            shading_language,
            capabilities,
        })
    }

    fn wgsl(spec: Spec) -> PipelineInput<'static> {
        PipelineInput::Wgsl {
            source: spec.source,
            entry_point: spec.entry_point,
        }
    }

    fn create(device: &GlDevice, spec: Spec) -> Result<PipelineHandle, ContractError> {
        create_with(device, wgsl(spec), spec, 310, &CAPS)
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
        context: ContextVersion,
    }

    impl Fixture {
        /// `errors` は、device を開いた後に読む値。
        fn new(simulation: Simulation, errors: &[u64]) -> Self {
            Self::with_limit(simulation, errors, SHORT)
        }

        fn with_limit(simulation: Simulation, errors: &[u64], limit: Duration) -> Self {
            Self::with_context(simulation, errors, limit, ES)
        }

        fn desktop(simulation: Simulation, errors: &[u64]) -> Self {
            Self::with_context(simulation, errors, SHORT, DESKTOP)
        }

        /// `context` は device の context の版と、模擬が関数の有無を決める `GL_VERSION`。
        fn with_context(
            simulation: Simulation,
            errors: &[u64],
            limit: Duration,
            (context, version): (ContextVersion, &'static str),
        ) -> Self {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(GET_ERROR, &[&[0], errors].concat());
            let source = Arc::new(SimulatedMarks {
                simulation,
                values: GlValues {
                    version: Some(version),
                    ..SAMPLE.gl
                },
            });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(limit)));
            Self {
                source,
                part,
                context,
            }
        }

        fn open(&self) -> GlDevice {
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            let context = self.context;
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        /// `op` を呼び、結果と GL の呼び出し（関数の名前と引数）を返す。順番の取得とエラーの読みは除く。
        fn during<T>(&self, op: impl FnOnce() -> T) -> (T, Vec<String>) {
            let (value, logged) = self.source.simulation.during(op);
            let calls = logged
                .iter()
                .filter(|entry: &&Logged| {
                    !matches!(entry.call, Call::Egl(EglCall::MakeCurrent))
                        && entry.call != GET_ERROR
                })
                .map(|entry| format!("{} {}", entry.call.function(), entry.args))
                .collect();
            (value, calls)
        }

        /// `op` を呼び、結果を返す。順番の取得とエラーの読みを含めて、何も呼ばないことを照らす。
        fn without_a_call<T>(&self, op: impl FnOnce() -> T) -> T {
            let (value, logged) = self.source.simulation.during(op);
            let calls: Vec<_> = logged.iter().map(|entry: &Logged| entry.call).collect();
            assert_eq!(calls, []);
            value
        }

        fn assert_all_answers_used(&self) {
            assert_eq!(self.source.simulation.unused_answers(), []);
        }
    }

    fn count(calls: &[String], function: &str) -> usize {
        calls
            .iter()
            .filter(|call| call.split(' ').next() == Some(function))
            .count()
    }

    /// デスクトップの device で作る。
    fn create_desktop(device: &GlDevice, spec: Spec) -> Result<PipelineHandle, ContractError> {
        create_with(device, wgsl(spec), spec, 430, &CAPS)
    }

    /// シェーダーとプログラムを作れる模擬。`links` はリンクの成否を順に返す。
    fn simulation(shaders: &[u64], programs: &[u64], links: &[u64]) -> Simulation {
        Simulation::new()
            .answering(CREATE_SHADER, shaders)
            .answering(SHADER_STATUS, &vec![1; shaders.len()])
            .answering(CREATE_PROGRAM, programs)
            .answering(LINK_STATUS, links)
    }

    #[test]
    fn a_pipeline_is_compiled_linked_and_kept_in_the_table() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4]);
        let fixture = Fixture::new(simulation, &[0; 4]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| create(&device, SPEC));
        let handle = result.unwrap();
        let functions: Vec<&str> = calls
            .iter()
            .filter_map(|call| call.split(' ').next())
            .collect();
        assert_eq!(
            functions,
            [
                "glCreateShader",
                "glShaderSource",
                "glCompileShader",
                "glGetShaderiv",
                "glCreateProgram",
                "glAttachShader",
                "glLinkProgram",
                "glGetProgramiv",
                "glDeleteShader",
                "glGetUniformLocation",
            ]
        );
        assert_eq!(device.compute_pipeline_count(), 1);
        let pipeline = device.compute_pipeline(&handle).unwrap();
        assert_eq!(pipeline.slots, [0]);
        assert_eq!(pipeline.buffers.len(), 1);
        assert_eq!(pipeline.buffers[0].binding, 0);
        assert_eq!(pipeline.numbers, [(0, 0)]);
        assert_eq!(pipeline.length_locations, [(0, Some(4))]);
        fixture.assert_all_answers_used();
    }

    // GL-222
    #[test]
    fn the_same_request_shares_one_program_until_the_last_release() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4, 4]);
        let fixture = Fixture::new(simulation, &[0; 8]);
        let device = fixture.open();
        let (handles, calls) = fixture.during(|| [(); 2].map(|()| create(&device, SPEC).unwrap()));
        assert_eq!(count(&calls, "glCreateProgram"), 1);
        assert_ne!(handles[0].__backend_id(), handles[1].__backend_id());
        let programs = handles
            .each_ref()
            .map(|handle| device.compute_pipeline(handle).unwrap().program);
        assert_eq!(programs[0], programs[1]);
        assert_eq!(device.compute_pipeline_count(), 2);
        let release = |handle| fixture.during(|| device.release_compute_pipeline(handle));
        assert_eq!(release(&handles[0]), (Ok(()), vec![]));
        assert_eq!(device.compute_pipeline_count(), 1);
        let (result, calls) = release(&handles[1]);
        assert_eq!(result, Ok(()));
        assert_eq!(calls, ["glDeleteProgram 81"]);
        assert_eq!(device.compute_pipeline_count(), 0);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_request_that_differs_gets_its_own_program() {
        let specs = [
            SPEC,
            Spec {
                constant: Some(2),
                ..SPEC
            },
            Spec {
                entry_point: "other",
                ..SPEC
            },
            Spec {
                slots: &[0, 1],
                ..SPEC
            },
        ];
        let shaders = [71, 72, 73, 74];
        let programs = [81, 82, 83, 84];
        let simulation = simulation(&shaders, &programs, &[1; 4]).answering(LOCATION, &[4; 4]);
        let fixture = Fixture::new(simulation, &[0; 16]);
        let device = fixture.open();
        let (handles, calls) = fixture.during(|| specs.map(|spec| create(&device, spec).unwrap()));
        assert_eq!(count(&calls, "glCreateProgram"), specs.len());
        let ids = handles.map(|handle| device.compute_pipeline(&handle).unwrap().program);
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[..index].contains(id), "{index}: {ids:?}");
        }
        fixture.assert_all_answers_used();
    }

    // GL-223
    #[test]
    fn a_device_without_compute_is_refused_without_a_gl_call() {
        let fixture = Fixture::new(Simulation::new(), &[]);
        let device = fixture.open();
        for compute in [CapabilityLevel::Unsupported, CapabilityLevel::S0] {
            let caps = Caps { compute, ..CAPS };
            let result =
                fixture.without_a_call(|| create_with(&device, wgsl(SPEC), SPEC, 310, &caps));
            assert_eq!(result.unwrap_err(), unsupported(OP), "{compute:?}");
        }
        // GL の device 自身は、計算の能力に答えない。
        let result =
            fixture.without_a_call(|| create_with(&device, wgsl(SPEC), SPEC, 310, &device));
        assert_eq!(result.unwrap_err(), unsupported(OP));
        assert_eq!(device.compute_pipeline_count(), 0);
        fixture.assert_all_answers_used();
    }

    /// 失敗が `kind` の `ArtifactRejected` であることを照らし、理由を返す。
    fn rejected(result: Result<PipelineHandle, ContractError>, expected: &str) -> String {
        let Err(ContractError::ArtifactRejected { kind, reason }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(kind, expected, "{reason}");
        reason
    }

    #[test]
    fn an_input_that_cannot_be_translated_is_refused_without_a_gl_call() {
        let fixture = Fixture::new(Simulation::new(), &[]);
        let device = fixture.open();
        let spirv = PipelineInput::SpirV {
            words: &[],
            entry_point: "main",
        };
        let broken = Spec {
            source: "fn",
            ..SPEC
        };
        let workgroup = Spec {
            source: "var<workgroup> w: u32;
@compute @workgroup_size(1) fn main() { w = 1u; }",
            ..SPEC
        };
        let large = Spec {
            source: "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(2048) fn main() { data[0] = 1u; }",
            ..SPEC
        };
        let silent = Caps {
            limits: false,
            ..CAPS
        };
        fixture.without_a_call(|| {
            let old = create_with(&device, wgsl(SPEC), SPEC, 300, &CAPS);
            rejected(old, "wgsl-translate");
            let other = create_with(&device, spirv, SPEC, 310, &CAPS);
            rejected(other, "unsupported-input");
            rejected(create(&device, broken), "wgsl");
            rejected(create(&device, workgroup), "wgsl-translate");
            let reason = rejected(create(&device, large), "wgsl");
            assert!(
                reason.ends_with("workgroup size exceeds the device limit"),
                "{reason}"
            );
            let unanswered = create_with(&device, wgsl(SPEC), SPEC, 310, &silent);
            let reason = rejected(unanswered, "wgsl");
            assert!(
                reason.ends_with("device limit value is unavailable"),
                "{reason}"
            );
        });
        assert_eq!(device.compute_pipeline_count(), 0);
        fixture.assert_all_answers_used();
    }

    // GL-222
    #[test]
    fn a_compile_failure_leaves_nothing_behind() {
        let simulation = Simulation::new()
            .with_info_log(b"0:1: bad")
            .answering(CREATE_SHADER, &[71, 72])
            .answering(SHADER_STATUS, &[0, 1])
            .answering(SHADER_LOG, &[8])
            .answering(CREATE_PROGRAM, &[81])
            .answering(LINK_STATUS, &[1])
            .answering(LOCATION, &[4]);
        let fixture = Fixture::new(simulation, &[0; 6]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| create(&device, SPEC));
        let reason = rejected(result, "glsl");
        assert!(reason.ends_with(": 0:1: bad"), "{reason}");
        assert_eq!(count(&calls, "glCreateProgram"), 0);
        assert_eq!(count(&calls, "glDeleteShader"), 1);
        assert_eq!(device.compute_pipeline_count(), 0);
        assert!(create(&device, SPEC).is_ok());
        fixture.assert_all_answers_used();
    }

    // GL-222
    #[test]
    fn a_link_failure_carries_the_log_and_leaves_nothing_behind() {
        let long = vec![b'x'; MESSAGE_BODY_LIMIT + 8];
        let cut = "x".repeat(MESSAGE_BODY_LIMIT);
        let cases: [(&[u8], u64, &str); 2] = [
            (&long, u64::from(i32::MAX.cast_unsigned()), &cut),
            (b"", 0, "(no log)"),
        ];
        for (bytes, reported, expected) in cases {
            let simulation = simulation(&[71, 72], &[81, 82], &[0, 1])
                .with_info_log(bytes)
                .answering(LINK_LOG, &[reported])
                .answering(LOCATION, &[4]);
            let fixture = Fixture::new(simulation, &[0; 7]);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create(&device, SPEC));
            let reason = rejected(result, "compute-pipeline");
            let prefix = "translated from WGSL: the compute program failed to link: ";
            assert_eq!(reason.strip_prefix(prefix), Some(expected), "{reported}");
            assert_eq!(count(&calls, "glDeleteShader"), 1);
            assert_eq!(count(&calls, "glDeleteProgram"), 1);
            assert_eq!(device.compute_pipeline_count(), 0);
            let (result, calls) = fixture.during(|| create(&device, SPEC));
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(count(&calls, "glCreateProgram"), 1);
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn a_link_failure_of_an_untranslated_source_names_no_translation() {
        let simulation = simulation(&[71], &[81], &[0])
            .with_info_log(b"0:1: bad")
            .answering(LINK_LOG, &[8]);
        let fixture = Fixture::new(simulation, &[0; 3]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| {
            device.in_compile_turn(OP, |gl| {
                let source = "void main() {}";
                let program = device.link_compute_program(gl, source, SourceKind::Untranslated)?;
                gl.delete_program(program);
                Ok(())
            })
        });
        assert_eq!(
            result,
            Err(ContractError::ArtifactRejected {
                kind: "compute-pipeline",
                reason: "the compute program failed to link: 0:1: bad".to_owned(),
            })
        );
        assert_eq!(count(&calls, "glDeleteShader"), 1);
        assert_eq!(count(&calls, "glDeleteProgram"), 1);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn an_error_after_linking_is_not_reported_as_a_rejected_source() {
        let codes = [
            (GL_INVALID_VALUE, false),
            (u64::from(GL_CONTEXT_LOST), true),
        ];
        for (status, (code, lost)) in [0, 1].into_iter().flat_map(|s| codes.map(|c| (s, c))) {
            let mut simulation = simulation(&[71], &[81], &[status]);
            if status == 0 {
                simulation = simulation.answering(LINK_LOG, &[0]);
            }
            let fixture = Fixture::new(simulation, &[0, 0, code, 0]);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create(&device, SPEC));
            let failure = result.unwrap_err();
            if lost {
                assert!(
                    matches!(failure, ContractError::DeviceLost { .. }),
                    "{failure:?}"
                );
            } else {
                assert!(
                    matches!(failure, ContractError::BackendFailure { .. }),
                    "{failure:?}"
                );
            }
            assert_eq!(count(&calls, "glDeleteShader"), 1);
            assert_eq!(count(&calls, "glDeleteProgram"), 1);
            assert_eq!(device.compute_pipeline_count(), 0);
            assert_eq!(device.check_not_lost().is_err(), lost, "{code:#06X}");
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn a_program_that_is_not_created_still_deletes_the_shader() {
        for (error, lost) in [(Some(GL_INVALID_ENUM), false), (None, true)] {
            let errors: Vec<u64> = [0, 0].into_iter().chain(error).chain([0]).collect();
            let fixture = Fixture::new(simulation(&[71], &[0], &[]), &errors);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create(&device, SPEC));
            assert!(result.is_err());
            assert_eq!(count(&calls, "glDeleteShader"), 1);
            assert_eq!(count(&calls, "glLinkProgram"), 0);
            assert_eq!(device.compute_pipeline_count(), 0);
            assert_eq!(device.check_not_lost().is_err(), lost, "{error:?}");
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn an_earlier_error_is_kept_and_not_charged_to_the_creation() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4]);
        let fixture = Fixture::new(simulation, &[GL_INVALID_VALUE, 0, 0, 0, 0]);
        let device = fixture.open();
        assert!(create(&device, SPEC).is_ok());
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0501]);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_handle_that_is_not_in_the_table_is_refused() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4]);
        let fixture = Fixture::new(simulation, &[0; 6]);
        let device = fixture.open();
        let handle = create(&device, SPEC).unwrap();
        let foreign = PipelineHandle::__backend_new(handle.__backend_id(), device.id + 1);
        assert_eq!(
            device.compute_pipeline(&foreign).unwrap_err(),
            ContractError::DeviceMismatch
        );
        device.release_compute_pipeline(&handle).unwrap();
        let gone = unknown("compute pipeline");
        assert_eq!(device.compute_pipeline(&handle).unwrap_err(), gone);
        let (result, calls) = fixture.during(|| device.release_compute_pipeline(&handle));
        assert_eq!(result, Err(gone));
        assert_eq!(calls, Vec::<String>::new());
        fixture.assert_all_answers_used();
    }

    #[test]
    fn an_exhausted_id_space_fails_without_a_gl_call() {
        let fixture = Fixture::new(Simulation::new(), &[]);
        let device = fixture.open();
        device.compute_pipelines.lock().unwrap().next = u64::MAX;
        let result = fixture.without_a_call(|| create(&device, SPEC));
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_lost_device_answers_without_waiting_for_the_turn() {
        let fixture = Fixture::new(Simulation::new(), &[]);
        let device = fixture.open();
        let _ = device.lose();
        std::thread::scope(|scope| {
            let (held, is_held) = mpsc::channel();
            // 途中で失敗して抜けても送り手が落ち、持ち主のスレッドは順番を放す。
            let (release, released) = mpsc::channel::<()>();
            let context = &fixture.part.context;
            scope.spawn(move || {
                let _entered = context.enter().unwrap();
                held.send(()).unwrap();
                let _ = released.recv();
            });
            is_held.recv().unwrap();
            let result = fixture.without_a_call(|| create(&device, SPEC));
            assert!(
                matches!(result, Err(ContractError::DeviceLost { .. })),
                "{result:?}"
            );
            drop(release);
        });
    }

    #[test]
    fn concurrent_creations_share_one_program_and_drop_deletes_it_once() {
        const THREADS: usize = 4;
        // 開いた後の読みは、順番と位置の取得ごとに 1 回と、作る 1 回のコンパイルとリンクの後。
        let fixture = Fixture::with_limit(
            simulation(&[71], &[81], &[1]).answering(LOCATION, &[4; THREADS]),
            &[0; THREADS * 2 + 2],
            Duration::from_secs(30),
        );
        let device = fixture.open();
        let (handles, calls) = fixture.during(|| {
            std::thread::scope(|scope| {
                let threads: Vec<_> = (0..THREADS)
                    .map(|_| scope.spawn(|| create(&device, SPEC).unwrap()))
                    .collect();
                threads
                    .into_iter()
                    .map(|thread| thread.join().unwrap())
                    .collect::<Vec<_>>()
            })
        });
        assert_eq!(count(&calls, "glCreateProgram"), 1);
        let ids: Vec<u64> = handles.iter().map(PipelineHandle::__backend_id).collect();
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[..index].contains(id), "{ids:?}");
        }
        assert_eq!(device.compute_pipeline_count(), THREADS);
        fixture.assert_all_answers_used();
        let ((), calls) = fixture.during(|| drop(device));
        assert_eq!(count(&calls, "glDeleteProgram"), 1);
    }

    #[test]
    fn a_desktop_context_sets_the_block_numbers_in_slot_order() {
        let simulation = simulation(&[71], &[81], &[1])
            .answering(BLOCK_INDEX, &[5, 3])
            .answering(LOCATION, &[4, 6]);
        let fixture = Fixture::desktop(simulation, &[0; 5]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| create_desktop(&device, PAIR_SPEC));
        let pipeline = device.compute_pipeline(&result.unwrap()).unwrap();
        let blocks: Vec<&str> = calls
            .iter()
            .map(String::as_str)
            .filter(|call| {
                call.starts_with("glGetProgramResourceIndex")
                    || call.starts_with("glShaderStorageBlockBinding")
            })
            .collect();
        assert_eq!(
            blocks,
            [
                "glGetProgramResourceIndex 81 0x92E6 B2",
                "glShaderStorageBlockBinding 81 5 0",
                "glGetProgramResourceIndex 81 0x92E6 B7",
                "glShaderStorageBlockBinding 81 3 2",
            ]
        );
        assert_eq!(pipeline.numbers, [(2, 0), (4, 1), (7, 2)]);
        assert_eq!(pipeline.length_locations, [(2, Some(4)), (7, Some(6))]);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_gles_context_writes_the_numbers_in_the_source_and_does_not_set_them() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4, 6]);
        let fixture = Fixture::new(simulation, &[0; 4]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| create(&device, PAIR_SPEC));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(count(&calls, "glGetProgramResourceIndex"), 0);
        assert_eq!(count(&calls, "glShaderStorageBlockBinding"), 0);
        let source = calls
            .iter()
            .find(|call| call.starts_with("glShaderSource"))
            .unwrap();
        assert!(source.contains("binding = 0) buffer B2 "), "{source}");
        assert!(source.contains("binding = 2) buffer B7 "), "{source}");
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_block_the_program_does_not_use_is_skipped() {
        let simulation = simulation(&[71], &[81], &[1])
            .answering(BLOCK_INDEX, &[u64::from(u32::MAX), 3])
            .answering(LOCATION, &[4, 6]);
        let fixture = Fixture::desktop(simulation, &[0; 5]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| create_desktop(&device, PAIR_SPEC));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(count(&calls, "glShaderStorageBlockBinding"), 1);
        assert!(calls.contains(&"glShaderStorageBlockBinding 81 3 2".to_owned()));
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_length_that_is_not_used_has_no_location() {
        let simulation =
            simulation(&[71], &[81], &[1]).answering(LOCATION, &[u64::from(u32::MAX), 0]);
        let fixture = Fixture::new(simulation, &[0; 4]);
        let device = fixture.open();
        let handle = create(&device, PAIR_SPEC).unwrap();
        let pipeline = device.compute_pipeline(&handle).unwrap();
        assert_eq!(pipeline.length_locations, [(2, None), (7, Some(0))]);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn an_error_after_setting_the_numbers_leaves_nothing_behind() {
        for (code, lost) in [
            (GL_INVALID_VALUE, false),
            (u64::from(GL_CONTEXT_LOST), true),
        ] {
            let mut errors = vec![0, 0, 0, code, 0];
            let mut names: (Vec<u64>, Vec<u64>) = (vec![71], vec![81]);
            if !lost {
                errors.extend([0; 5]);
                names.0.push(72);
                names.1.push(82);
            }
            let attempts = names.0.len();
            let simulation = simulation(&names.0, &names.1, &vec![1; attempts])
                .answering(BLOCK_INDEX, &vec![0; attempts])
                .answering(LOCATION, &vec![4; attempts - 1]);
            let fixture = Fixture::desktop(simulation, &errors);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create_desktop(&device, SPEC));
            let failure = result.unwrap_err();
            let expected = if lost {
                matches!(failure, ContractError::DeviceLost { .. })
            } else {
                matches!(failure, ContractError::BackendFailure { .. })
            };
            assert!(expected, "{failure:?}");
            assert_eq!(count(&calls, "glDeleteProgram"), 1);
            assert_eq!(count(&calls, "glGetUniformLocation"), 0);
            assert_eq!(device.compute_pipeline_count(), 0);
            assert_eq!(device.check_not_lost().is_err(), lost);
            if !lost {
                let (result, calls) = fixture.during(|| create_desktop(&device, SPEC));
                assert!(result.is_ok(), "{result:?}");
                assert_eq!(count(&calls, "glCreateProgram"), 1);
            }
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn a_shared_program_does_not_set_the_numbers_again() {
        let simulation = simulation(&[71], &[81], &[1])
            .answering(BLOCK_INDEX, &[0])
            .answering(LOCATION, &[4, 4]);
        let fixture = Fixture::desktop(simulation, &[0; 7]);
        let device = fixture.open();
        let first = create_desktop(&device, SPEC).unwrap();
        let (second, calls) = fixture.during(|| create_desktop(&device, SPEC).unwrap());
        assert_eq!(calls, ["glGetUniformLocation 81 n0"]);
        let [first, second] =
            [first, second].map(|handle| device.compute_pipeline(&handle).unwrap());
        assert_eq!(first.numbers, second.numbers);
        assert_eq!(first.length_locations, second.length_locations);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_context_without_the_block_functions_fails_and_keeps_no_program() {
        let desktop = |version| ContextVersion::Desktop(version, ContextProfile::Core);
        // 模擬は `GL_VERSION` で関数の有無を決める。GLES 3.1 の版は、番号を引く関数だけを持つ。
        let cases: [(_, &[u64], _); 2] = [
            (
                (desktop((3, 3)), "3.3 (Core Profile)"),
                &[],
                "glGetProgramResourceIndex is not available",
            ),
            (
                (desktop((4, 3)), "OpenGL ES 3.1"),
                &[0],
                "glShaderStorageBlockBinding is not available",
            ),
        ];
        for (context, blocks, expected) in cases {
            let simulation = simulation(&[71], &[81], &[1]).answering(BLOCK_INDEX, blocks);
            let fixture = Fixture::with_context(simulation, &[0; 3], SHORT, context);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create_desktop(&device, SPEC));
            assert_eq!(
                result.unwrap_err(),
                ContractError::BackendFailure {
                    op: OP,
                    backend: BACKEND,
                    detail: expected.to_owned(),
                }
            );
            assert_eq!(count(&calls, "glDeleteProgram"), 1, "{expected}");
            assert_eq!(device.compute_pipeline_count(), 0);
            assert_eq!(device.check_not_lost(), Ok(()));
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn an_error_after_reading_a_location_deletes_a_new_program() {
        for code in [GL_INVALID_VALUE, u64::from(GL_CONTEXT_LOST)] {
            let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4]);
            let fixture = Fixture::new(simulation, &[0, 0, 0, code, 0]);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| create(&device, SPEC));
            assert!(result.is_err(), "{code:#06X}");
            assert_eq!(count(&calls, "glDeleteProgram"), 1);
            assert_eq!(device.compute_pipeline_count(), 0);
            assert_eq!(
                device.check_not_lost().is_err(),
                code == u64::from(GL_CONTEXT_LOST)
            );
            fixture.assert_all_answers_used();
        }
    }

    #[test]
    fn an_error_after_reading_a_location_returns_the_use_of_a_shared_program() {
        let simulation = simulation(&[71], &[81], &[1]).answering(LOCATION, &[4, 4]);
        let errors = [0, 0, 0, 0, 0, GL_INVALID_VALUE, 0, 0];
        let fixture = Fixture::new(simulation, &errors);
        let device = fixture.open();
        let handle = create(&device, SPEC).unwrap();
        let (result, calls) = fixture.during(|| create(&device, SPEC));
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        assert_eq!(count(&calls, "glDeleteProgram"), 0);
        assert_eq!(device.compute_pipeline_count(), 1);
        assert!(device.compute_pipeline(&handle).is_ok());
        let (result, calls) = fixture.during(|| device.release_compute_pipeline(&handle));
        assert_eq!(result, Ok(()));
        assert_eq!(calls, ["glDeleteProgram 81"]);
        fixture.assert_all_answers_used();
    }

    #[test]
    fn a_name_or_a_number_that_cannot_be_used_is_refused() {
        let buffer = |block: &str, length: &str| TranslatedBuffer {
            binding: 2,
            block_name: block.to_owned(),
            length_uniform: length.to_owned(),
            min_size: 4,
            align: 4,
        };
        let cases: [(TranslatedBuffer, &[(u32, u32)]); 3] = [
            (buffer("B\0", "n2"), &[(2, 0)]),
            (buffer("B2", "n\0"), &[(2, 0)]),
            (buffer("B2", "n2"), &[]),
        ];
        for (buffer, numbers) in cases {
            let result = buffer_names(&[buffer], numbers).map(|names| names.len());
            assert!(
                matches!(result, Err(ContractError::BackendFailure { op: OP, .. })),
                "{result:?}"
            );
        }
    }
}
