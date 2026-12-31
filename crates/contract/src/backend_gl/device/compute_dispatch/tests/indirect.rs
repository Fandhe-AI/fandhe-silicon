//! 間接の dispatch の、記録と投入の模擬 GL の試験。土台は親の試験の `Fixture`。

use super::*;

use super::super::INDIRECT_OP;

const GEN_BUFFERS: Call = Call::Gl(GlCall::GenBuffers);
const CREATE_SHADER: Call = Call::Gl(GlCall::CreateShader);
const GET_SHADER: Call = Call::Gl(GlCall::GetShaderiv);
const CREATE_PROGRAM: Call = Call::Gl(GlCall::CreateProgram);
const GET_PROGRAM: Call = Call::Gl(GlCall::GetProgramiv);
const LOCATION: Call = Call::Gl(GlCall::GetUniformLocation);
const LIMIT: Call = Call::Gl(GlCall::GetIntegeriV);
/// 模擬の `glGetUniformLocation` が「無い」と読む値。
const NO_LOCATION: u64 = 0xFFFF_FFFF;

/// 間接の実行だけが非対応の能力。
struct NoIndirect;

impl Capabilities for NoIndirect {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        if feature == DOWNLEVEL_INDIRECT_EXECUTION {
            CapabilityLevel::Unsupported
        } else {
            CapabilityLevel::S2
        }
    }
    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }
}

/// 照らしのプログラムを作るときの答え。`changed` の呼び出しは、その値に置き換える。
fn answer_check_program(fixture: &Fixture, changed: Option<(Call, u64)>) {
    let answers = [
        (CREATE_SHADER, 72),
        (GET_SHADER, 1),
        (CREATE_PROGRAM, 54),
        (GET_PROGRAM, 1),
        (LOCATION, 10),
        (LOCATION, 11),
        (LOCATION, 12),
        (LOCATION, 13),
        (LIMIT, 100),
        (LIMIT, 200),
        (LIMIT, 300),
    ];
    let mut replaced = false;
    let answers: Vec<_> = answers
        .into_iter()
        .map(|(call, value)| match changed {
            Some((target, other)) if target == call && !replaced => {
                replaced = true;
                (call, other)
            }
            _ => (call, value),
        })
        .collect();
    // `answer_next` は前に足すので、逆の順に入れる。
    for &(call, value) in answers.iter().rev() {
        fixture.source.simulation.answer_next(call, value);
    }
}

/// 長さ 512 の、間接の引数のバッファ（利用者のバッファの後に作れば、名前は 64）。
fn args(fixture: &Fixture) -> BufferHandle {
    fixture.device.allocate(512, BufferUsage::INDIRECT).unwrap()
}

fn record_with<C: Capabilities>(
    fixture: &Fixture,
    encoder: &mut CommandEncoder,
    buffers: &[BufferHandle; 3],
    indirect: &BufferHandle,
    offset: u64,
    capabilities: &C,
) -> Result<(), ContractError> {
    let [a, b, unused] = buffers;
    let bindings = [
        Binding::new(2, a, 256),
        Binding::new(7, b, 0),
        Binding::new(9, unused, 0),
    ];
    fixture.device.record_compute_dispatch_indirect(
        encoder,
        &fixture.pipeline,
        &bindings,
        &[],
        indirect,
        offset,
        THREADS,
        &[],
        &DispatchOptions::new(),
        capabilities,
    )
}

fn record(
    fixture: &Fixture,
    encoder: &mut CommandEncoder,
    buffers: &[BufferHandle; 3],
    indirect: &BufferHandle,
    offset: u64,
) -> Result<(), ContractError> {
    record_with(fixture, encoder, buffers, indirect, offset, &Caps)
}

/// 照らしのプログラムの答えを用意して、`offset` の間接の dispatch を 1 つ積んだ記録先を返す。
fn recorded_at(
    fixture: &Fixture,
    buffers: &[BufferHandle; 3],
    indirect: &BufferHandle,
    offset: u64,
) -> CommandEncoder {
    answer_check_program(fixture, None);
    let mut encoder = fixture.device.create_encoder();
    record(fixture, &mut encoder, buffers, indirect, offset).unwrap();
    encoder
}

/// `prefix` で始まる呼び出しの数。
fn count(calls: &[String], prefix: &str) -> usize {
    position(calls, prefix).len()
}

// GL-227
#[test]
fn an_indirect_dispatch_checks_the_counts_then_dispatches_from_the_copy() {
    // 開始位置と、束縛する範囲の開始と大きさ、その中の語の位置。
    for (offset, base, size, word) in [
        (0, 0, 12, 0),
        (252, 0, 264, 63),
        (256, 256, 12, 0),
        (268, 256, 24, 3),
    ] {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let indirect = args(&fixture);
        let encoder = recorded_at(&fixture, &buffers, &indirect, offset);
        let (result, all) = fixture.submit(encoder);
        let token = result.unwrap();
        assert_eq!(fixture.failure(token), None, "{offset}");

        let source = format!("glBindBufferRange 0x90D2 0 64 {base} {size}");
        let removed = format!("glBindBufferRange 0x90D2 1 64 {base} {size}");
        let word = format!("glUniform1ui 10 {word}");
        let expected = [
            "glUseProgram 54",
            source.as_str(),
            "glBindBufferRange 0x90D2 1 65 0 12",
            word.as_str(),
            "glUniform1ui 11 100",
            "glUniform1ui 12 200",
            "glUniform1ui 13 300",
            "glDispatchCompute 1 1 1",
            removed.as_str(),
            "glUseProgram 0",
            BOUND[0],
            BOUND[1],
            BOUND[2],
            BOUND[3],
            BOUND[4],
            "glBindBuffer 0x90EE 65",
            "glMemoryBarrier 0x2040",
            "glDispatchComputeIndirect 0",
            "glBindBuffer 0x90EE 0",
            "glUseProgram 0",
            "glDeleteBuffers 65",
        ];
        // 照らしの dispatch の前に、storage の barrier を 1 回だけ送る。
        let first = position(&all, "glMemoryBarrier 0x2000");
        assert_eq!(first.len(), 1, "{all:?}");
        assert!(
            first[0] < position(&all, "glDispatchCompute ")[0],
            "{all:?}"
        );
        let start = position(&all, "glUseProgram 54")[0];
        assert_eq!(all[start..start + expected.len()], expected, "{all:?}");
        assert_eq!(count(&all, "glDeleteBuffers 65"), 1, "{all:?}");
    }
}

#[test]
fn an_indirect_dispatch_records_the_uses_the_dispatch_and_the_barriers_of_the_bindings() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let encoder = recorded_at(&fixture, &buffers, &indirect, 8);
    let ids = buffers.each_ref().map(BufferHandle::__backend_id);
    let args_id = indirect.__backend_id();
    let kinds: Vec<String> = fixture
        .recorded(&encoder)
        .iter()
        .map(|command| match command {
            Command::Use(Used::Buffer(id)) => format!("use {id}"),
            Command::DispatchIndirect { buffer, offset, .. } => {
                format!("indirect {buffer} {offset}")
            }
            Command::BufferBarrier { buffer, .. } => format!("barrier {buffer}"),
            other => format!("{other:?}"),
        })
        .collect();
    let mut expected: Vec<String> = ids.iter().map(|id| format!("use {id}")).collect();
    expected.push(format!("use {args_id}"));
    expected.push(format!("indirect {args_id} 8"));
    expected.extend(ids.iter().map(|id| format!("barrier {id}")));
    assert_eq!(kinds, expected);
}

#[test]
fn two_indirect_dispatches_use_one_check_program_and_separate_copies() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    answer_check_program(&fixture, None);
    let mut encoder = fixture.device.create_encoder();
    record(&fixture, &mut encoder, &buffers, &indirect, 0).unwrap();
    let (second, logged) = fixture
        .source
        .simulation
        .during(|| record(&fixture, &mut encoder, &buffers, &indirect, 12));
    second.unwrap();
    // 後の記録は、順番も取らない。
    assert_eq!(logged, []);
    let (result, all) = fixture.submit(encoder);
    assert_eq!(fixture.failure(result.unwrap()), None);
    for name in [65, 66] {
        assert_eq!(count(&all, &format!("glBindBuffer 0x90EE {name}")), 1);
        assert_eq!(count(&all, &format!("glDeleteBuffers {name}")), 1);
    }
    assert_eq!(count(&all, "glDispatchComputeIndirect"), 2);
}

// GL-336
#[test]
fn each_indirect_record_check_refuses_without_a_command_or_a_gl_call() {
    let fixture = Fixture::new();
    let other = Fixture::new();
    let buffers = fixture.buffers();
    let good = args(&fixture);
    let theirs = args(&other);
    let cpu = BufferUsage::INDIRECT | BufferUsage::MAP_WRITE;
    let cpu = fixture.device.allocate(512, cpu).unwrap();
    let storage = fixture.device.allocate(512, BufferUsage::STORAGE).unwrap();
    let released = args(&fixture);
    fixture.device.release(&released);

    let mut encoder = fixture.device.create_encoder();
    let mut refusal = |indirect: &BufferHandle, offset| {
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| record(&fixture, &mut encoder, &buffers, indirect, offset));
        assert_eq!(logged, [], "{offset}");
        result.unwrap_err()
    };
    let invalid = |error: ContractError| {
        assert!(
            matches!(error, ContractError::InvalidArgument(_)),
            "{error:?}"
        );
    };
    assert_eq!(
        refusal(&cpu, 0),
        ContractError::Unsupported {
            op: INDIRECT_OP,
            backend: BACKEND,
        }
    );
    assert_eq!(refusal(&theirs, 0), ContractError::DeviceMismatch);
    invalid(refusal(&released, 0));
    invalid(refusal(&storage, 0));
    // 4 の倍数でない位置、終わりがはみ出る位置、足し算があふれる位置。
    invalid(refusal(&good, 2));
    invalid(refusal(&good, 504));
    invalid(refusal(&good, u64::MAX - 3));
    assert_eq!(fixture.recorded(&encoder), []);
}

// GL-228
#[test]
fn an_indirect_dispatch_needs_the_indirect_execution_capability() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let mut encoder = fixture.device.create_encoder();
    let (result, logged) = fixture
        .source
        .simulation
        .during(|| record_with(&fixture, &mut encoder, &buffers, &indirect, 0, &NoIndirect));
    assert_eq!(
        result,
        Err(ContractError::Unsupported {
            op: INDIRECT_OP,
            backend: BACKEND,
        })
    );
    assert_eq!(logged, []);
    assert_eq!(fixture.recorded(&encoder), []);
}

#[test]
fn a_failure_to_create_the_check_program_records_nothing_and_is_retried() {
    let rejected = |error: &ContractError| matches!(error, ContractError::ArtifactRejected { .. });
    let failed = |error: &ContractError| matches!(error, ContractError::BackendFailure { .. });
    type Expect = fn(&ContractError) -> bool;
    // 差し替える答えと、期待する失敗と、消す呼び出し。
    let cases: [(Call, u64, Expect, &str); 4] = [
        (GET_SHADER, 0, rejected, "glDeleteShader 72"),
        (GET_PROGRAM, 0, rejected, "glDeleteProgram 54"),
        (LOCATION, NO_LOCATION, failed, "glDeleteProgram 54"),
        (LIMIT, 0, failed, "glDeleteProgram 54"),
    ];
    for (call, value, expected, deleted) in cases {
        let fixture = Fixture::with(
            Simulation::new()
                .answering(Call::Gl(GlCall::GetShaderInfoLog), &[0; 4])
                .answering(Call::Gl(GlCall::GetProgramInfoLog), &[0; 4]),
            &[SIGNALED; 32],
        );
        let buffers = fixture.buffers();
        let indirect = args(&fixture);
        answer_check_program(&fixture, Some((call, value)));
        let mut encoder = fixture.device.create_encoder();
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| record(&fixture, &mut encoder, &buffers, &indirect, 0));
        let error = result.unwrap_err();
        assert!(expected(&error), "{call:?}: {error:?}");
        let all = calls(&logged);
        assert_eq!(count(&all, deleted), 1, "{call:?}: {all:?}");
        assert_eq!(fixture.recorded(&encoder), []);

        let encoder = recorded_at(&fixture, &buffers, &indirect, 0);
        assert!(!fixture.recorded(&encoder).is_empty());
    }
}

#[test]
fn a_gl_error_on_the_way_skips_the_dispatch_and_deletes_the_copy() {
    // 直後のエラーの読みに当てる呼び出し。基盤のバッファの確保、照らしの束縛、照らしの dispatch、barrier の順と、
    // 走る照らしの回数。
    for (call, checks) in [
        (GlCall::GenBuffers, 0),
        (GlCall::BindBufferRange, 0),
        (GlCall::DispatchCompute, 1),
        (GlCall::MemoryBarrier, 1),
    ] {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let indirect = args(&fixture);
        let encoder = recorded_at(&fixture, &buffers, &indirect, 0);
        if call == GlCall::MemoryBarrier {
            // 最初の barrier は dispatch の前のもの。その次の、間接の dispatch の直前の barrier で失敗させる。
            let source = Arc::clone(&fixture.source);
            fixture
                .source
                .simulation
                .before_next(Call::Gl(call), move || {
                    let next = Arc::clone(&source);
                    source.simulation.before_next(Call::Gl(call), move || {
                        next.simulation.answer_next(GET_ERROR, INVALID_VALUE);
                    });
                });
        } else {
            fixture.fail_at(call, INVALID_VALUE);
        }
        let (result, all) = fixture.submit(encoder);
        assert!(fixture.failure(result.unwrap()).is_some(), "{call:?}");
        assert_eq!(count(&all, "glDispatchComputeIndirect"), 0, "{call:?}");
        assert_eq!(count(&all, "glDeleteBuffers 65"), 1, "{call:?}: {all:?}");
        assert_eq!(
            count(&all, "glDispatchCompute "),
            checks,
            "{call:?}: {all:?}"
        );
        // 確保に失敗したら、照らしのプログラムも使わない。
        if call == GlCall::GenBuffers {
            assert_eq!(count(&all, "glUseProgram 54"), 0, "{all:?}");
        }
    }
}

/// 照らしのプログラムの錠とバッファの表の錠を持つ間は、読んだエラーを控えず、ロストへも移さない。
/// 錠を持つ所の最後の呼び出し（`glUseProgram 0`）の時点の状態と、戻った後の状態を比べる。
#[test]
fn an_error_of_the_check_is_handled_after_its_locks_are_released() {
    const USE: Call = Call::Gl(GlCall::UseProgram);
    for (code, lost) in [(INVALID_VALUE, false), (OUT_OF_MEMORY, true)] {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let indirect = args(&fixture);
        let _recorded = recorded_at(&fixture, &buffers, &indirect, 0);
        let device = &fixture.device;
        let seen = Arc::new(Mutex::new(None));
        let (source, part) = (Arc::clone(&fixture.source), Arc::clone(&device.part));
        let slot = Arc::clone(&seen);
        fixture.source.simulation.before_next(USE, move || {
            // 次のエラーの読みは、照らしの束縛の後。
            source.simulation.answer_next(GET_ERROR, code);
            source.simulation.before_next(USE, move || {
                let context = &part.context;
                let state = (context.take_kept_errors(), context.is_out_of_memory());
                *slot.lock().unwrap() = Some(state);
            });
        });
        let gl = device.part.context.enter().unwrap();
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| device.prepare_indirect(&gl, indirect.__backend_id(), 0));
        assert!(result.is_err(), "{code:#06X}");
        let all = calls(&logged);
        assert_eq!(count(&all, "glUseProgram"), 2, "{all:?}");
        assert_eq!(count(&all, "glDispatchCompute"), 0, "{all:?}");
        let held = seen.lock().unwrap().take();
        assert_eq!(held, Some((vec![], false)), "{code:#06X}");
        assert_eq!(device.check_not_lost().is_err(), lost, "{code:#06X}");
        let kept = if lost {
            vec![]
        } else {
            vec![u32::try_from(code).unwrap()]
        };
        assert_eq!(device.part.context.take_kept_errors(), kept);
    }
}

#[test]
fn a_copy_that_cannot_be_created_loses_the_device_without_a_dispatch() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let encoder = recorded_at(&fixture, &buffers, &indirect, 0);
    fixture.source.simulation.answer_next(GEN_BUFFERS, 0);
    let (result, all) = fixture.submit(encoder);
    // 名前を作れないのはメモリ不足と同じに扱う。
    assert!(
        matches!(result, Err(ContractError::DeviceLost { .. })),
        "{result:?}"
    );
    assert_eq!(count(&all, "glDispatchCompute"), 0, "{all:?}");
}

#[test]
fn dropping_the_device_deletes_the_check_program() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let encoder = recorded_at(&fixture, &buffers, &indirect, 0);
    drop(encoder);
    let Fixture { source, device, .. } = fixture;
    let (_, logged) = source.simulation.during(|| drop(device));
    assert_eq!(count(&calls(&logged), "glDeleteProgram 54"), 1);
}

#[test]
fn the_public_indirect_dispatch_is_still_refused() {
    let fixture = Fixture::new();
    let indirect = args(&fixture);
    let mut encoder = fixture.device.create_encoder();
    let result = CommandQueue::dispatch_indirect_ex(
        &fixture.device,
        &mut encoder,
        &fixture.pipeline,
        &[],
        &[],
        &indirect,
        0,
        THREADS,
        &[],
    );
    assert_eq!(
        result,
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_indirect_ex",
        })
    );
    assert_eq!(fixture.recorded(&encoder), []);
}

/// 照らしのシェーダーの中身は、模擬では走らないので、コンパイルへ渡す文字で照らす。
#[test]
fn the_check_shader_differs_only_in_the_version_lines_between_the_context_kinds() {
    let body = |fixture: Fixture, header: &str| {
        let buffers = fixture.buffers();
        let indirect = args(&fixture);
        answer_check_program(&fixture, None);
        let mut encoder = fixture.device.create_encoder();
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| record(&fixture, &mut encoder, &buffers, &indirect, 0));
        result.unwrap();
        let prefix = format!("glShaderSource 72 {header}");
        let all = calls(&logged);
        let source = all.iter().find_map(|call| call.strip_prefix(&prefix));
        source.unwrap_or_else(|| panic!("{all:?}")).to_owned()
    };
    let es = body(Fixture::new(), "#version 310 es\nprecision highp int;\n");
    let desktop = body(Fixture::desktop(), "#version 430\n");
    assert_eq!(es, desktop);
    // 3 つのどれかが上限を超えたら、3 つとも 0 にする。
    for line in [
        "bool over = x > limit_x || y > limit_y || z > limit_z;",
        "result[0] = over ? 0u : x;",
        "result[1] = over ? 0u : y;",
        "result[2] = over ? 0u : z;",
    ] {
        assert!(es.contains(line), "{line}");
    }
}

#[test]
fn filling_the_check_program_again_creates_nothing() {
    let fixture = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let _recorded = recorded_at(&fixture, &buffers, &indirect, 0);
    // 順番を待つ間に、別のスレッドが作り終えた後の状態。
    answer_check_program(&fixture, None);
    let gl = fixture.device.part.context.enter().unwrap();
    let (result, logged) = fixture
        .source
        .simulation
        .during(|| fixture.device.fill_indirect_check(&gl));
    assert_eq!(result, Ok(()));
    assert_eq!(logged, []);
}

#[test]
fn the_check_program_is_not_used_on_another_context() {
    let fixture = Fixture::new();
    let other = Fixture::new();
    let buffers = fixture.buffers();
    let indirect = args(&fixture);
    let _recorded = recorded_at(&fixture, &buffers, &indirect, 0);
    let gl = other.device.part.context.enter().unwrap();
    let (result, logged) = other.source.simulation.during(|| {
        let id = indirect.__backend_id();
        fixture.device.prepare_indirect(&gl, id, 0).map(|_| ())
    });
    assert!(result.is_err());
    let all = calls(&logged);
    assert_eq!(count(&all, "glUseProgram"), 0, "{all:?}");
    assert_eq!(count(&all, "glDispatchCompute"), 0, "{all:?}");
}

#[test]
fn an_args_buffer_bound_as_storage_gets_both_barrier_bits_before_the_indirect_dispatch() {
    let fixture = Fixture::new();
    let [_, b, unused] = fixture.buffers();
    let both = BufferUsage::INDIRECT | BufferUsage::STORAGE;
    let shared = fixture.device.allocate(512, both).unwrap();
    let buffers = [shared, b, unused];
    let encoder = recorded_at(&fixture, &buffers, &buffers[0], 0);
    let (result, all) = fixture.submit(encoder);
    assert_eq!(fixture.failure(result.unwrap()), None);
    // 引数のバッファ（名前は 64）を、照らしが読み、利用者の storage の番号 0 にも束縛する。
    let order = [
        "glBindBufferRange 0x90D2 0 64 0 12",
        "glDispatchCompute 1 1 1",
        "glBindBufferRange 0x90D2 0 64 256 256",
        "glMemoryBarrier 0x2040",
        "glDispatchComputeIndirect 0",
    ];
    let at = order.map(|call| {
        let found = position(&all, call);
        assert_eq!(found.len(), 1, "{call}: {all:?}");
        found[0]
    });
    assert!(at.is_sorted(), "{all:?}");
}

#[test]
fn an_error_of_the_barrier_before_the_first_dispatch_stops_every_dispatch() {
    for indirect in [false, true] {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let encoder = if indirect {
            let args = args(&fixture);
            recorded_at(&fixture, &buffers, &args, 0)
        } else {
            fixture.dispatched(&buffers)
        };
        fixture.fail_at(GlCall::MemoryBarrier, INVALID_VALUE);
        let (result, all) = fixture.submit(encoder);
        assert!(
            fixture.failure(result.unwrap()).is_some(),
            "{indirect}: {all:?}"
        );
        assert_eq!(count(&all, "glMemoryBarrier 0x2000"), 1, "{all:?}");
        assert_eq!(count(&all, "glDispatchCompute"), 0, "{all:?}");
        if indirect {
            assert_eq!(count(&all, "glDeleteBuffers 65"), 1, "{all:?}");
        }
    }
}

#[test]
fn a_barrier_comes_between_a_copy_and_a_dispatch_that_writes_the_copied_buffer() {
    let fixture = Fixture::new();
    let [_, b, unused] = fixture.buffers();
    let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
    let written = fixture.device.allocate(512, usage).unwrap();
    let kept = fixture.device.allocate(512, BufferUsage::UPLOAD).unwrap();
    let mut encoder = fixture.device.create_encoder();
    MemoryOps::copy_buffer_to_buffer(&fixture.device, &mut encoder, &written, 0, &kept, 0, 512)
        .unwrap();
    let buffers = [written, b, unused];
    fixture.record(&mut encoder, &buffers, [5, 6, 7]).unwrap();
    let (result, all) = fixture.submit(encoder);
    assert_eq!(fixture.failure(result.unwrap()), None);
    let copy = position(&all, "glCopyBufferSubData")[0];
    let barrier = position(&all, "glMemoryBarrier 0x2000")[0];
    let dispatch = position(&all, "glDispatchCompute ")[0];
    assert!(copy < barrier && barrier < dispatch, "{all:?}");
}

#[test]
fn a_barrier_comes_between_a_dispatch_and_the_check_that_reads_the_arguments() {
    let fixture = Fixture::new();
    let [_, b, unused] = fixture.buffers();
    let both = BufferUsage::INDIRECT | BufferUsage::STORAGE;
    let shared = fixture.device.allocate(512, both).unwrap();
    let buffers = [shared, b, unused];
    answer_check_program(&fixture, None);
    let mut encoder = fixture.device.create_encoder();
    fixture.record(&mut encoder, &buffers, [5, 6, 7]).unwrap();
    record(&fixture, &mut encoder, &buffers, &buffers[0], 0).unwrap();
    let (result, all) = fixture.submit(encoder);
    assert_eq!(fixture.failure(result.unwrap()), None);
    let writing = position(&all, "glDispatchCompute 5 6 7")[0];
    let check = position(&all, "glDispatchCompute 1 1 1")[0];
    let barriers = position(&all, "glMemoryBarrier 0x2000");
    assert_eq!(barriers.len(), 2, "{all:?}");
    assert!(barriers[0] < writing, "{all:?}");
    assert!(writing < barriers[1] && barriers[1] < check, "{all:?}");
}
