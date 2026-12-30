//! GL の device の、WGSL の計算のシェーダーの変換とコンパイル（TASK-2657）。
//!
//! 作る操作にはまだつながず、呼ぶのは試験だけ。プログラムはリンクしない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL pipeline yet")
)]

use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::wgsl::{__backend_translate_glsl, validate_compute_for_slots};

use super::super::gl::{Shader, ShaderStage};
use super::super::pipeline_input::accept_pipeline_input;
use super::*;

/// 変換した計算のシェーダー。
#[derive(Debug)]
pub(super) struct TranslatedCompute {
    /// GLSL のソース。
    pub(super) source: String,
    /// `@binding` の昇順の（`@binding`、ブロック名、長さの変数名、最小の大きさ、整列）。
    ///
    /// 使う側は、長さの変数に束縛した範囲のバイト数を入れ、最小の大きさに満たない範囲と整列の合わない位置を
    /// 処理の前に断る。
    pub(super) buffers: Vec<(u32, String, String, u64, u32)>,
}

/// `input` を照らし、WGSL を検証して、context の版の GLSL にする。GL は呼ばない。
///
/// - 引数: `slots` は受ける `@binding`、`numbers` は（`@binding`、ソースに書く番号）で GLES だけが使う。
///   `shading_language` は context から読んだシェーダー言語の版。
/// - 入力の種類の失敗は `accept_pipeline_input`、検証の失敗は検証の値のまま、変換できない版・番号・語は
///   `ArtifactRejected`（`kind: "wgsl-translate"`）。
pub(super) fn translate_compute<C: Capabilities + ?Sized>(
    op: &'static str,
    input: &PipelineInput<'_>,
    slots: &[u32],
    numbers: &[(u32, u32)],
    context: ContextVersion,
    shading_language: u16,
    capabilities: &C,
) -> Result<TranslatedCompute, ContractError> {
    let wgsl = accept_pipeline_input(op, input)?;
    let validated = validate_compute_for_slots(
        wgsl.source,
        wgsl.entry_point,
        slots,
        &[],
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
    Ok(TranslatedCompute { source, buffers })
}

impl GlDevice {
    /// 変換した計算のシェーダーをコンパイルする。返したシェーダーは、呼び手が同じ context の順番の中で 1 回だけ消す。
    ///
    /// - コンパイルの失敗は `ArtifactRejected`（`kind: "glsl"`）で、理由に段の名前とドライバーの記録
    ///   （`MESSAGE_BODY_LIMIT` バイトまで）を載せる。device は使い続けられる。
    /// - 順番・溜まっていたエラー・作成の失敗の扱いは、バッファの `allocate` と同じ。
    /// - どの失敗でも、作ったシェーダーは残さない。
    pub(super) fn compile_compute_shader(
        &self,
        op: &'static str,
        source: &str,
    ) -> Result<Shader, ContractError> {
        self.check_not_lost()?;
        let gl = self.enter()?;
        self.keep_earlier_errors(op, &gl)?;
        let Some(shader) = gl.create_shader(ShaderStage::Compute) else {
            return Err(self.allocation_failure(op, &read_errors(&gl)));
        };
        let failure = (!gl.compile_shader(&shader, source)).then(|| gl.shader_info_log(&shader));
        // ロストやメモリ不足でも成否は偽になる。ソースの拒否にする前に、エラーを照らす。
        if let Err(errors) = check_errors(&gl) {
            gl.delete_shader(shader);
            return Err(self.allocation_failure(op, &errors));
        }
        let Some(log) = failure else {
            return Ok(shader);
        };
        gl.delete_shader(shader);
        let log = if log.is_empty() { "(no log)" } else { &log };
        Err(ContractError::ArtifactRejected {
            kind: "glsl",
            reason: format!("translated from WGSL: the compute shader failed to compile: {log}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::diagnostic_message::MESSAGE_BODY_LIMIT;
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
        translate_compute(OP, input, &[0], &[(0, 3)], context, version, &Limits)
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

        /// コンパイルを 1 回呼び、結果と GL の呼び出し（関数の名前と引数）を返す。
        fn compile(&self, device: &GlDevice) -> (Result<Shader, ContractError>, Vec<String>) {
            let (result, logged) = self
                .source
                .simulation
                .during(|| device.compile_compute_shader(OP, SOURCE));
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
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.compile_compute_shader(OP, SOURCE));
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
}
