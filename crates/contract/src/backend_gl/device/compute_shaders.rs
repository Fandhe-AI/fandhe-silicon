//! GL の device の、WGSL の計算のシェーダーの変換とコンパイル（TASK-2657）。
//!
//! 呼ぶのは兄弟の `compute_pipelines` と試験。この module はプログラムをリンクしない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL pipeline yet")
)]

use fandhe_silicon_core::execution::{PipelineConstant, PipelineInput};
use fandhe_silicon_core::wgsl::{__backend_translate_glsl, validate_compute_for_slots};

use super::super::gl::{Shader, ShaderStage};
use super::super::pipeline_input::accept_pipeline_input;
use super::*;

/// GL に渡す計算のソースの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceKind {
    /// WGSL を検証して変換した出力。
    TranslatedWgsl,
    /// 変換していないソース。
    #[cfg(test)]
    Untranslated,
}

impl SourceKind {
    /// コンパイルとリンクの失敗の理由の頭。
    pub(super) fn origin(self) -> &'static str {
        match self {
            Self::TranslatedWgsl => "translated from WGSL: ",
            #[cfg(test)]
            Self::Untranslated => "",
        }
    }

    /// 断りの文でソースを呼ぶ語。
    pub(super) fn language(self) -> &'static str {
        match self {
            Self::TranslatedWgsl => "WGSL",
            #[cfg(test)]
            Self::Untranslated => "shader",
        }
    }
}

/// 変換した計算のシェーダー。
#[derive(Debug)]
pub(super) struct TranslatedCompute {
    /// GLSL のソース。
    pub(super) source: String,
    /// `@binding` の昇順の、束縛するバッファの一覧。
    ///
    /// 使う側は、長さの変数に束縛した範囲のバイト数を入れ、最小の大きさに満たない範囲と整列の合わない位置を
    /// 処理の前に断る。
    pub(super) buffers: Vec<TranslatedBuffer>,
    /// `override` を代入した後の `@workgroup_size`。
    pub(super) workgroup_size: [u32; 3],
}

/// 変換したソースが束縛するバッファ 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TranslatedBuffer {
    /// WGSL の `@binding`。
    pub(super) binding: u32,
    /// GLSL のブロック名。
    pub(super) block_name: String,
    /// 長さを入れる変数の名前。
    pub(super) length_uniform: String,
    /// 束縛する範囲の最小のバイト数。
    pub(super) min_size: u64,
    /// 束縛する位置の整列（バイト）。
    pub(super) align: u32,
}

/// `translate_compute` に渡す、1 回の変換の入力。
#[derive(Debug, Clone, Copy)]
pub(super) struct TranslationRequest<'a> {
    /// シェーダーの入力。
    pub(super) input: &'a PipelineInput<'a>,
    /// 受ける `@binding`。
    pub(super) slots: &'a [u32],
    /// `override` に与える値。
    pub(super) constants: &'a [PipelineConstant<'a>],
    /// （`@binding`、ソースに書く番号）。GLES だけが使う。
    pub(super) numbers: &'a [(u32, u32)],
    /// context の種類と版。
    pub(super) context: ContextVersion,
    /// context から読んだシェーダー言語の版。
    pub(super) shading_language: u16,
}

/// 入力を照らし、WGSL を検証して、context の版の GLSL にする。GL は呼ばない。
///
/// 入力の種類の失敗は `accept_pipeline_input`、検証の失敗は検証の値のまま、変換できない版・番号・語は
/// `ArtifactRejected`（`kind: "wgsl-translate"`）。
pub(super) fn translate_compute<C: Capabilities + ?Sized>(
    op: &'static str,
    request: TranslationRequest<'_>,
    capabilities: &C,
) -> Result<TranslatedCompute, ContractError> {
    let TranslationRequest {
        input,
        slots,
        constants,
        numbers,
        context,
        shading_language,
    } = request;
    let wgsl = accept_pipeline_input(op, input)?;
    let validated = validate_compute_for_slots(
        wgsl.source,
        wgsl.entry_point,
        slots,
        constants,
        capabilities,
        BACKEND,
    )
    .map_err(|failure| failure.to_contract_error())?;
    let es = matches!(context, ContextVersion::Es(_));
    let (source, buffers) = __backend_translate_glsl(&validated, shading_language, es, numbers)
        .map_err(|reason| ContractError::ArtifactRejected {
            kind: "wgsl-translate",
            reason: reason.to_owned(),
        })?;
    let buffers = buffers
        .into_iter()
        .map(
            |(binding, block_name, length_uniform, min_size, align)| TranslatedBuffer {
                binding,
                block_name,
                length_uniform,
                min_size,
                align,
            },
        )
        .collect();
    Ok(TranslatedCompute {
        source,
        buffers,
        workgroup_size: validated.workgroup_size(),
    })
}

/// ドライバーの記録を失敗の理由に載せる形にする。空なら `(no log)`。
pub(super) fn log_or_absent(log: &str) -> &str {
    if log.is_empty() { "(no log)" } else { log }
}

impl GlDevice {
    /// ロストの照らし、順番の取得、溜まったエラーの読み切りの順に行い、取った順番の中で `body` を呼ぶ。
    /// `body` を抜けると順番を放す。
    ///
    /// - ロストした device は、順番を待たず、`body` を呼ばずに `DeviceLost`。
    /// - 順番・溜まっていたエラーの扱いは、バッファの `allocate` と同じ。
    pub(super) fn in_compile_turn<T>(
        &self,
        op: &'static str,
        body: impl FnOnce(&Current<'_>) -> Result<T, ContractError>,
    ) -> Result<T, ContractError> {
        self.check_not_lost()?;
        let gl = self.enter()?;
        self.keep_earlier_errors(op, &gl)?;
        body(&gl)
    }

    /// 計算のシェーダーをコンパイルする。
    ///
    /// - 前提: `gl` は、この device の `in_compile_turn` が渡した印。
    /// - 戻り値: 自動では消えない。呼び手が同じ順番の中で 1 回だけ消す。
    /// - コンパイルの失敗: `ArtifactRejected`（`kind: "glsl"`）で、理由に `kind` の頭、段の名前、ドライバーの記録
    ///   （`MESSAGE_BODY_LIMIT` バイトまで）を載せる。device は使い続けられる。
    /// - 作成の失敗はバッファの `allocate` と同じ扱い。どの失敗でも、作ったシェーダーは残さない。
    pub(super) fn compile_compute_shader(
        &self,
        op: &'static str,
        gl: &Current<'_>,
        source: &str,
        kind: SourceKind,
    ) -> Result<Shader, ContractError> {
        let Some(shader) = gl.create_shader(ShaderStage::Compute) else {
            return Err(self.allocation_failure(op, &read_errors(gl)));
        };
        let failure = (!gl.compile_shader(&shader, source)).then(|| gl.shader_info_log(&shader));
        // ロストやメモリ不足でも成否は偽になる。ソースの拒否にする前に、エラーを照らす。
        if let Err(errors) = check_errors(gl) {
            gl.delete_shader(shader);
            return Err(self.allocation_failure(op, &errors));
        }
        let Some(log) = failure else {
            return Ok(shader);
        };
        gl.delete_shader(shader);
        let log = log_or_absent(&log);
        let origin = kind.origin();
        Err(ContractError::ArtifactRejected {
            kind: "glsl",
            reason: format!("{origin}the compute shader failed to compile: {log}"),
        })
    }
}

#[cfg(test)]
mod tests {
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
    use super::super::super::values::SAMPLE;
    use super::super::super::version::ContextProfile;
    use super::*;

    const OP: &str = "create_pipeline";
    const SOURCE: &str = "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(1) fn main() { data[0] = 1u; }";
    const GL_INVALID_ENUM: u64 = 0x0500;
    const GL_INVALID_VALUE: u64 = 0x0501;
    const CREATE: Call = Call::Gl(GlCall::CreateShader);
    const STATUS: Call = Call::Gl(GlCall::GetShaderiv);
    const INFO_LOG: Call = Call::Gl(GlCall::GetShaderInfoLog);
    const GET_ERROR: Call = Call::Gl(GlCall::GetError);

    /// 検証が読む上限を持つ能力。
    struct Limits;
    impl Capabilities for Limits {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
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
            if !keys.contains(&key) {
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

    fn translate(
        input: &PipelineInput<'_>,
        context: ContextVersion,
        version: u16,
    ) -> Result<TranslatedCompute, ContractError> {
        let request = TranslationRequest {
            input,
            slots: &[0],
            constants: &[],
            numbers: &[(0, 3)],
            context,
            shading_language: version,
        };
        translate_compute(OP, request, &Limits)
    }

    const WGSL: PipelineInput<'static> = PipelineInput::Wgsl {
        source: SOURCE,
        entry_point: "main",
    };

    // GL-320
    #[test]
    fn the_translation_follows_the_version_and_kind_of_the_context() {
        let es = translate(&WGSL, ContextVersion::Es((3, 1)), 310).unwrap();
        assert!(es.source.starts_with("#version 310 es\n"), "{}", es.source);
        assert!(es.source.contains("binding = 3"), "{}", es.source);
        assert_eq!(es.buffers.len(), 1);
        let desktop = ContextVersion::Desktop((4, 3), ContextProfile::Core);
        let desktop = translate(&WGSL, desktop, 430).unwrap();
        assert!(
            desktop.source.starts_with("#version 430\n"),
            "{}",
            desktop.source
        );
        assert!(!desktop.source.contains("binding ="), "{}", desktop.source);
    }

    #[test]
    fn a_translation_failure_names_its_kind() {
        let version = translate(&WGSL, ContextVersion::Es((3, 0)), 300).unwrap_err();
        assert!(
            matches!(
                version,
                ContractError::ArtifactRejected {
                    kind: "wgsl-translate",
                    ..
                }
            ),
            "{version:?}"
        );
        let broken = PipelineInput::Wgsl {
            source: "fn",
            entry_point: "main",
        };
        let parsed = translate(&broken, ContextVersion::Es((3, 1)), 310).unwrap_err();
        assert!(
            matches!(parsed, ContractError::ArtifactRejected { kind: "wgsl", .. }),
            "{parsed:?}"
        );
        let other = PipelineInput::SpirV {
            words: &[],
            entry_point: "main",
        };
        let other = translate(&other, ContextVersion::Es((3, 1)), 310).unwrap_err();
        assert!(
            matches!(
                other,
                ContractError::ArtifactRejected {
                    kind: "unsupported-input",
                    ..
                }
            ),
            "{other:?}"
        );
    }

    /// ES 3.1 の GLSL にする。定数を与える。
    fn translate_with(
        source: &str,
        constants: &[PipelineConstant<'_>],
    ) -> Result<TranslatedCompute, ContractError> {
        let input = PipelineInput::Wgsl {
            source,
            entry_point: "main",
        };
        let request = TranslationRequest {
            input: &input,
            slots: &[0],
            constants,
            numbers: &[(0, 3)],
            context: ContextVersion::Es((3, 1)),
            shading_language: 310,
        };
        translate_compute(OP, request, &Limits)
    }

    fn constant(name: &str, value: u32) -> PipelineConstant<'_> {
        PipelineConstant {
            key: PipelineConstantKey::Name(name),
            value: FunctionConstantValue::U32(value),
        }
    }

    const OVERRIDE: &str = "override n: u32 = 1;
@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(n) fn main() { data[0] = n * 2u; }";

    #[test]
    fn an_override_value_reaches_the_workgroup_size_and_the_body() {
        let given = translate_with(OVERRIDE, &[constant("n", 9)])
            .unwrap()
            .source;
        assert!(given.contains("local_size_x = 9"), "{given}");
        assert!(given.contains("18u"), "{given}");
        let default = translate_with(OVERRIDE, &[]).unwrap().source;
        assert!(default.contains("local_size_x = 1,"), "{default}");
        assert!(!default.contains("18u"), "{default}");
    }

    #[test]
    fn a_constant_with_an_unknown_key_is_rejected() {
        let failure = translate_with(OVERRIDE, &[constant("m", 9)]).unwrap_err();
        assert!(
            matches!(
                failure,
                ContractError::ArtifactRejected { kind: "wgsl", .. }
            ),
            "{failure:?}"
        );
    }

    #[test]
    fn the_buffer_table_names_each_field() {
        let source = "@group(0) @binding(0) var<storage, read_write> data: array<vec4<u32>, 2>;
@compute @workgroup_size(1) fn main() { data[0] = vec4<u32>(1u); }";
        let translated = translate_with(source, &[]).unwrap();
        assert_eq!(
            translated.buffers,
            [TranslatedBuffer {
                binding: 0,
                block_name: "B0".to_owned(),
                length_uniform: "n0".to_owned(),
                min_size: 32,
                align: 16,
            }]
        );
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `errors` は、device を開いた後に読む値。
        fn new(simulation: Simulation, errors: &[u64]) -> Self {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(GET_ERROR, &[&[0], errors].concat());
            let source = Arc::new(SimulatedMarks {
                simulation,
                values: SAMPLE.gl,
            });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(Duration::from_millis(20))));
            Self { source, part }
        }

        fn open(&self) -> GlDevice {
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            let context = ContextVersion::Es((3, 1));
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        /// 1 回の順番の中で `body` を呼び、結果と GL の呼び出し（関数の名前と引数）を返す。
        fn in_one_turn<T>(
            &self,
            device: &GlDevice,
            body: impl FnOnce(&Current<'_>) -> Result<T, ContractError>,
        ) -> (Result<T, ContractError>, Vec<String>) {
            let (result, logged) = self
                .source
                .simulation
                .during(|| device.in_compile_turn(OP, body));
            let calls = logged
                .iter()
                .filter(|entry: &&Logged| {
                    !matches!(entry.call, Call::Egl(EglCall::MakeCurrent))
                        && entry.call != GET_ERROR
                })
                .map(|entry| format!("{} {}", entry.call.function(), entry.args))
                .collect();
            assert_eq!(self.source.simulation.unused_answers(), []);
            (result, calls)
        }

        /// コンパイルを 1 回呼び、できたシェーダーは同じ順番の中で消す。
        fn compile(&self, device: &GlDevice) -> (Result<(), ContractError>, Vec<String>) {
            self.in_one_turn(device, |gl| {
                let shader =
                    device.compile_compute_shader(OP, gl, SOURCE, SourceKind::TranslatedWgsl)?;
                gl.delete_shader(shader);
                Ok(())
            })
        }
    }

    #[test]
    fn a_compiled_shader_is_returned_without_reading_its_log() {
        let simulation = Simulation::new()
            .answering(CREATE, &[71])
            .answering(STATUS, &[1]);
        let fixture = Fixture::new(simulation, &[0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.compile(&device);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(
            calls,
            [
                "glCreateShader Compute".to_owned(),
                format!("glShaderSource 71 {SOURCE}"),
                "glCompileShader 71".to_owned(),
                "glGetShaderiv 71".to_owned(),
                "glDeleteShader 71".to_owned(),
            ]
        );
    }

    #[test]
    fn an_earlier_error_is_kept_and_not_charged_to_the_compile() {
        let simulation = Simulation::new()
            .answering(CREATE, &[71])
            .answering(STATUS, &[1]);
        let fixture = Fixture::new(simulation, &[GL_INVALID_VALUE, 0, 0]);
        let device = fixture.open();
        let (result, _) = fixture.compile(&device);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0501]);
    }

    // GL-318
    #[test]
    fn a_compile_failure_carries_the_log_and_deletes_the_shader() {
        let simulation = Simulation::new()
            .with_info_log(b"0:1: bad")
            .answering(CREATE, &[71])
            .answering(STATUS, &[0])
            .answering(INFO_LOG, &[8]);
        let fixture = Fixture::new(simulation, &[0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.compile(&device);
        let Err(ContractError::ArtifactRejected { kind, reason }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(kind, "glsl");
        assert_eq!(
            reason,
            "translated from WGSL: the compute shader failed to compile: 0:1: bad"
        );
        assert_eq!(calls.last().map(String::as_str), Some("glDeleteShader 71"));
        assert!(device.check_not_lost().is_ok());
    }

    #[test]
    fn a_compile_failure_of_an_untranslated_source_names_no_translation() {
        let simulation = Simulation::new()
            .with_info_log(b"0:1: bad")
            .answering(CREATE, &[71])
            .answering(STATUS, &[0])
            .answering(INFO_LOG, &[8]);
        let fixture = Fixture::new(simulation, &[0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.in_one_turn(&device, |gl| {
            let source = "void main() {}";
            let shader = device.compile_compute_shader(OP, gl, source, SourceKind::Untranslated)?;
            gl.delete_shader(shader);
            Ok(())
        });
        assert_eq!(
            result,
            Err(ContractError::ArtifactRejected {
                kind: "glsl",
                reason: "the compute shader failed to compile: 0:1: bad".to_owned(),
            })
        );
        assert_eq!(calls.last().map(String::as_str), Some("glDeleteShader 71"));
    }

    // ドライバーが返す記録と長さは信じない。
    #[test]
    fn a_broken_log_from_the_driver_is_cut_replaced_or_named_absent() {
        let long = vec![b'x'; MESSAGE_BODY_LIMIT + 8];
        let cut = "x".repeat(MESSAGE_BODY_LIMIT);
        let negative = u64::from((-1_i32).cast_unsigned());
        let cases: [(&[u8], u64, &str); 4] = [
            (&long, u64::from(i32::MAX.cast_unsigned()), &cut),
            (b"a\xffb", 3, "a\u{fffd}b"),
            (b"ignored", negative, "(no log)"),
            (b"", 0, "(no log)"),
        ];
        for (bytes, reported, expected) in cases {
            let simulation = Simulation::new()
                .with_info_log(bytes)
                .answering(CREATE, &[71])
                .answering(STATUS, &[0])
                .answering(INFO_LOG, &[reported]);
            let fixture = Fixture::new(simulation, &[0, 0]);
            let device = fixture.open();
            let (result, _) = fixture.compile(&device);
            let Err(ContractError::ArtifactRejected { reason, .. }) = result else {
                panic!("{result:?}");
            };
            let prefix = "translated from WGSL: the compute shader failed to compile: ";
            assert_eq!(reason.strip_prefix(prefix), Some(expected), "{reported}");
        }
    }

    #[test]
    fn an_error_after_compiling_is_not_reported_as_a_rejected_source() {
        let codes = [
            (GL_INVALID_VALUE, false),
            (u64::from(GL_CONTEXT_LOST), true),
        ];
        // コンパイルの成否が真でも偽でも、エラーを先に見る。
        for (status, (code, lost)) in [0, 1].into_iter().flat_map(|s| codes.map(|c| (s, c))) {
            let mut simulation = Simulation::new()
                .answering(CREATE, &[71])
                .answering(STATUS, &[status]);
            if status == 0 {
                simulation = simulation.answering(INFO_LOG, &[0]);
            }
            let fixture = Fixture::new(simulation, &[0, code, 0]);
            let device = fixture.open();
            let (result, calls) = fixture.compile(&device);
            let failure = result.unwrap_err();
            assert!(
                !matches!(failure, ContractError::ArtifactRejected { .. }),
                "{failure:?}"
            );
            assert_eq!(calls.last().map(String::as_str), Some("glDeleteShader 71"));
            assert_eq!(device.check_not_lost().is_err(), lost, "{code:#06X}");
        }
    }

    #[test]
    fn a_lost_device_answers_without_waiting_for_the_turn() {
        let fixture = Fixture::new(Simulation::new(), &[0]);
        let device = fixture.open();
        let _ = device.lose();
        std::thread::scope(|scope| {
            let (held, is_held) = std::sync::mpsc::channel();
            // 途中で失敗して抜けても送り手が落ち、持ち主のスレッドは順番を放す。
            let (release, released) = std::sync::mpsc::channel::<()>();
            let context = &fixture.part.context;
            scope.spawn(move || {
                let _entered = context.enter().unwrap();
                held.send(()).unwrap();
                let _ = released.recv();
            });
            is_held.recv().unwrap();
            let (result, calls) = fixture.source.simulation.during(|| {
                device.in_compile_turn(OP, |gl| {
                    device.compile_compute_shader(OP, gl, SOURCE, SourceKind::TranslatedWgsl)
                })
            });
            assert!(
                matches!(result, Err(ContractError::DeviceLost { .. })),
                "{result:?}"
            );
            assert_eq!(calls, []);
            drop(release);
        });
    }

    #[test]
    fn a_shader_not_created_for_a_continuable_error_leaves_the_device_usable() {
        let simulation = Simulation::new().answering(CREATE, &[0]);
        let fixture = Fixture::new(simulation, &[0, GL_INVALID_ENUM, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.compile(&device);
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        assert_eq!(calls, ["glCreateShader Compute"]);
        assert!(device.check_not_lost().is_ok());
    }

    #[test]
    fn a_shader_that_is_not_created_is_not_compiled() {
        let simulation = Simulation::new().answering(CREATE, &[0]);
        let fixture = Fixture::new(simulation, &[0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.compile(&device);
        assert!(result.is_err());
        assert_eq!(calls, ["glCreateShader Compute"]);
        assert!(device.check_not_lost().is_err());
        // ロストの後は GL を呼ばない。
        let (result, calls) = fixture.compile(&device);
        assert!(
            matches!(result, Err(ContractError::DeviceLost { .. })),
            "{result:?}"
        );
        assert_eq!(calls, Vec::<String>::new());
    }

    #[test]
    fn a_compiled_shader_is_linked_alone_and_deleted_in_the_same_turn() {
        let simulation = Simulation::new()
            .answering(CREATE, &[71])
            .answering(STATUS, &[1])
            .answering(Call::Gl(GlCall::CreateProgram), &[81])
            .answering(Call::Gl(GlCall::GetProgramiv), &[1]);
        let fixture = Fixture::new(simulation, &[0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.in_one_turn(&device, |gl| {
            let shader =
                device.compile_compute_shader(OP, gl, SOURCE, SourceKind::TranslatedWgsl)?;
            let program = gl.create_program().unwrap();
            let linked = gl.link_program(&program, &[&shader]);
            gl.delete_shader(shader);
            gl.delete_program(program);
            Ok(linked)
        });
        assert!(result.unwrap());
        assert_eq!(
            calls,
            [
                "glCreateShader Compute".to_owned(),
                format!("glShaderSource 71 {SOURCE}"),
                "glCompileShader 71".to_owned(),
                "glGetShaderiv 71".to_owned(),
                "glCreateProgram ".to_owned(),
                "glAttachShader 81 71".to_owned(),
                "glLinkProgram 81".to_owned(),
                "glGetProgramiv 81".to_owned(),
                "glDeleteShader 71".to_owned(),
                "glDeleteProgram 81".to_owned(),
            ]
        );
    }
}
