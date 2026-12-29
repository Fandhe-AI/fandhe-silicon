//! シェーダーのログが診断の口へ届くことを Metal の device で照らす試験（TASK-1567 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DroppedLogCount, LogKind, MessageSeverity, MessageSource,
};
use fandhe_silicon_core::execution::Binding;
use std::time::{Duration, Instant};

/// `levels` は 1 本のスレッドが 5 つのレベルで 1 件ずつ、`many` は全部のスレッドが 1 件ずつ出す。どちらも先頭の語に印を書く。
const MSL: &str = "#include <metal_stdlib>\n\
    #include <metal_logging>\n\
    using namespace metal;\n\
    kernel void levels(device uint* out [[buffer(0)]]) {\n\
        uint tag = out[1];\n\
        os_log_default.log_debug(\"debug %u\", tag);\n\
        os_log_default.log_info(\"info %u\", tag);\n\
        os_log_default.log(\"default %u\", tag);\n\
        os_log_default.log_error(\"error %u\", tag);\n\
        os_log_default.log_fault(\"fault %u\", tag);\n\
        out[0] = 1;\n\
    }\n\
    kernel void many(device uint* out [[buffer(0)]], uint i [[thread_position_in_grid]]) {\n\
        os_log_default.log_info(\"many %u\", i);\n\
        if (i == 0) { out[0] = 1; }\n\
    }\n";

/// 完了とログを待つ上限。
const LIMIT: Duration = Duration::from_secs(10);

/// これだけの間 1 件も届かなければ、届き終えたとみなす。
const QUIET: Duration = Duration::from_secs(1);

/// 届いた 1 件のうち、照らす 4 つ。
type Row = (MessageSeverity, Option<LogKind>, MessageSource, String);

fn request(
    logs: ShaderLogOptions,
    ownership: DeviceOwnership,
) -> Result<MetalDevice, ContractError> {
    request_with_faults(logs, ownership, Faults::default())
}

fn request_with_faults(
    logs: ShaderLogOptions,
    ownership: DeviceOwnership,
    faults: Faults,
) -> Result<MetalDevice, ContractError> {
    let req = DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership,
    };
    request_concrete_with(req, faults, logs)
}

fn logging(buffer_bytes: u32) -> ShaderLogOptions {
    let mut logs = ShaderLogOptions::default();
    logs.enabled = true;
    logs.buffer_bytes = buffer_bytes;
    logs
}

fn device(logs: ShaderLogOptions) -> MetalDevice {
    request(logs, DeviceOwnership::ProductIndependent).expect("this test needs macOS 15 and Apple6")
}

/// `run_on` を、device の既定の queue で流す。
fn run(d: &MetalDevice, entry_point: &str, tag: u32, groups: u32) -> SubmitToken {
    run_on(d, d.queue(), entry_point, tag, groups)
}

/// `entry_point` を `queue` で `groups` 個のグループだけ 1 回流し、完了と印を確かめて、その投入の印を返す。
fn run_on(
    d: &MetalDevice,
    queue: &dyn CommandQueue,
    entry_point: &str,
    tag: u32,
    groups: u32,
) -> SubmitToken {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let out = d.allocate(8, usage).expect("allocate");
    let words: Vec<u8> = [0, tag].iter().flat_map(|w| w.to_le_bytes()).collect();
    d.upload(&out, 0, &words).expect("upload");
    let input = PipelineInput::Msl {
        source: MSL,
        entry_point,
    };
    let pipeline = d
        .create_pipeline(input, &BindingLayout::new(vec![0]))
        .expect("create_pipeline");
    let mut encoder = queue.create_encoder();
    let bindings = [Binding::new(0, &out, 0)];
    let dims = [groups, 1, 1];
    queue
        .dispatch_ex(
            &mut encoder,
            &pipeline,
            &bindings,
            &[],
            dims,
            [1, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
    let token = queue.submit(encoder, &[]).expect("submit");
    let started = Instant::now();
    while d.poll(token) == CompletionState::Pending {
        assert!(started.elapsed() < LIMIT, "the submission did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(d.poll(token), CompletionState::Complete);
    let head = d.read_range("download_blocking", &out, 0, 4).expect("read");
    assert_eq!(head, 1u32.to_le_bytes());
    token
}

/// 届き終えるまで診断の口から取り出す。1 件目までは `LIMIT`、全体では `LIMIT` の 3 倍まで待つ。
/// 保持の上限で落ちた件数も返す（取り出すたびに 0 に戻るので足し合わせる）。
fn drain(d: &MetalDevice, token: SubmitToken) -> (Vec<DiagnosticMessage>, u64) {
    let port = d.diagnostic_messages().expect("diagnostic port");
    let mut messages = Vec::new();
    let mut overflow = 0;
    let started = Instant::now();
    let mut last = started;
    loop {
        // 完了した投入の `poll` が、溜まったログを渡す。
        assert_eq!(d.poll(token), CompletionState::Complete);
        let taken = port.take_diagnostic_messages();
        let lost: u64 = [
            MessageSeverity::Info,
            MessageSeverity::Warning,
            MessageSeverity::Error,
            MessageSeverity::Fatal,
        ]
        .into_iter()
        .map(|severity| taken.overflow_count(severity))
        .sum();
        let taken = taken.into_messages();
        if !taken.is_empty() || lost > 0 {
            last = Instant::now();
        }
        messages.extend(taken);
        overflow += lost;
        assert!(started.elapsed() < LIMIT * 3, "logs keep arriving");
        let wait = if messages.is_empty() { LIMIT } else { QUIET };
        if last.elapsed() >= wait {
            return (messages, overflow);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn row(message: &DiagnosticMessage) -> Row {
    (
        message.severity(),
        message.kind(),
        message.source(),
        message.body().to_owned(),
    )
}

/// `levels` が `tag` で出す 5 件の期待。
fn expected_levels(tag: u32) -> Vec<Row> {
    [
        (MessageSeverity::Info, LogKind::Verbose, "debug"),
        (MessageSeverity::Info, LogKind::Info, "info"),
        (MessageSeverity::Info, LogKind::Info, "default"),
        (MessageSeverity::Error, LogKind::Error, "error"),
        (MessageSeverity::Error, LogKind::Error, "fault"),
    ]
    .into_iter()
    .map(|(severity, kind, word)| {
        let source = MessageSource::Backend(BACKEND);
        (severity, Some(kind), source, format!("{word} {tag}"))
    })
    .collect()
}

fn assert_levels(d: &MetalDevice, tag: u32) {
    let token = run(d, "levels", tag, 1);
    assert_received(d, token, tag);
}

/// `token` の投入の `levels` が `tag` で出した 5 件だけが届く。
fn assert_received(d: &MetalDevice, token: SubmitToken, tag: u32) {
    let (messages, overflow) = drain(d, token);
    let mut rows: Vec<Row> = messages.iter().map(row).collect();
    let mut expected = expected_levels(tag);
    // 届く順は照らさない。
    rows.sort_by(|a, b| a.3.cmp(&b.3));
    expected.sort_by(|a, b| a.3.cmp(&b.3));
    assert_eq!(rows, expected);
    assert_eq!(overflow, 0);
}

// ERR-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn every_level_reaches_the_diagnostic_port() {
    let d = device(logging(ShaderLogOptions::DEFAULT_BUFFER_BYTES));
    assert_levels(&d, 7);
    assert_levels(&d, 8);
}

// ERR-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn two_devices_receive_only_their_own_logs() {
    let first = device(logging(ShaderLogOptions::DEFAULT_BUFFER_BYTES));
    let second = device(logging(ShaderLogOptions::DEFAULT_BUFFER_BYTES));
    let tokens = [run(&first, "levels", 1, 1), run(&second, "levels", 2, 1)];
    for (d, token, tag) in [(&first, tokens[0], 1), (&second, tokens[1], 2)] {
        let (messages, _) = drain(d, token);
        let mut bodies: Vec<&str> = messages.iter().map(DiagnosticMessage::body).collect();
        bodies.sort_unstable();
        let expected = ["debug", "default", "error", "fault", "info"].map(|w| format!("{w} {tag}"));
        assert_eq!(bodies, expected);
    }
}

/// 追加の queue も device と同じログの状態を使い、届く先は同じ診断の口になる。
// ERR-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn logs_of_an_added_queue_reach_the_port_of_its_device() {
    let d = device(logging(ShaderLogOptions::DEFAULT_BUFFER_BYTES));
    let added = d
        .create_queue(&QueueDescriptor::default())
        .expect("create_queue");
    let token = run_on(&d, &*added, "levels", 3, 1);
    assert_received(&d, token, 3);
    assert_levels(&d, 4);
}

/// 最小のバッファへ入り切らない数を出すと、届く件数が出した件数より少なく、件数の口は 0 件と答えない。
/// 続く投入のログは届く。
// ERR-74
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_full_buffer_loses_messages_and_later_logs_arrive() {
    const SENT: u32 = 65_536;
    let d = device(logging(1024));
    let token = run(&d, "many", 0, SENT);
    let (messages, overflow) = drain(&d, token);
    let received = messages.len() as u64 + overflow;
    println!("shader-log-full: sent={SENT} received={received}");
    assert!(received > 0);
    assert!(received < u64::from(SENT));
    let dropped = d.dropped_logs().expect("dropped log report");
    assert_eq!(dropped.dropped_log_count(), DroppedLogCount::Unavailable);
    assert_levels(&d, 9);
}

// ERR-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_device_without_logging_has_no_ports_and_runs_the_same_shader() {
    let d = device(ShaderLogOptions::default());
    assert!(d.diagnostic_messages().is_none());
    assert!(d.dropped_logs().is_none());
    run(&d, "levels", 1, 1);
}

// ERR-71
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn requests_that_cannot_receive_logs_are_refused() {
    let independent = || DeviceOwnership::ProductIndependent;
    let default = ShaderLogOptions::DEFAULT_BUFFER_BYTES;
    assert_eq!(
        request(logging(default), DeviceOwnership::Shared).err(),
        Some(ContractError::InvalidCombination(
            "a shared device cannot receive shader logs".to_owned()
        ))
    );
    assert!(matches!(
        request(logging(1023), independent()).err(),
        Some(ContractError::InvalidArgument(_))
    ));
    let faults = Faults {
        capability_capture_fails: true,
        ..Faults::default()
    };
    assert_eq!(
        request_with_faults(logging(default), independent(), faults).err(),
        Some(ContractError::Unsupported {
            op: "request(shader log)",
            backend: BACKEND,
        })
    );
}
