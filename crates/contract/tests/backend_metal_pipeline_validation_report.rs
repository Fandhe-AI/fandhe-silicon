//! 検証を有効にしたパイプラインを使う投入が、検証の報告で失敗になることの、公開の口の試験（TASK-1570 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。検証の変数は、この試験の実行ファイルを
//! 流し直した子のプロセスにだけ付け、このプロセスの環境は書き換えない。
#![cfg(all(
    feature = "shader-validation",
    feature = "native-blocking-wait",
    target_os = "macos"
))]

use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, PipelineHandle, PipelineInput, PipelineShaderValidation, SubmitToken,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// `read_past_end` は 16 語の `src` の終わりより後ろの 1 語を読む。`copy_first` は範囲の中だけを触る。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void read_past_end(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[20];\n\
        dst[1] = 1;\n\
    }\n\
    kernel void copy_first(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[0];\n\
        dst[1] = 1;\n\
    }\n";

/// 子の役を渡す変数。無いとき `child` は何もしない。
const CHILD: &str = "FS_TEST_VALIDATION_REPORT_CHILD";

const LIMIT: Duration = Duration::from_secs(10);

/// 同じ形の投入を繰り返す回数。
const ROUNDS: usize = 20;

struct Fixture {
    device: Box<dyn Device>,
    src: BufferHandle,
}

impl Fixture {
    fn new() -> Self {
        let device = MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        });
        let device = match device {
            Ok(d) => d,
            Err(e) => panic!("request failed: {e:?}"),
        };
        let words: Vec<u32> = (0..16).map(|i| 100 + i).collect();
        let src = buffer(device.as_ref(), &words);
        Self { device, src }
    }

    fn pipeline(&self, entry_point: &'static str, v: PipelineShaderValidation) -> PipelineHandle {
        self.device
            .compute()
            .expect("compute")
            .create_pipeline_with_validation(
                PipelineInput::Msl {
                    source: KERNEL,
                    entry_point,
                },
                &BindingLayout::new(vec![0, 1]),
                v,
            )
            .expect("create")
    }

    fn submit(&self, pipeline: &PipelineHandle) -> (SubmitToken, BufferHandle) {
        let dst = buffer(self.device.as_ref(), &[u32::MAX, 0]);
        let queue = self.device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch(
                &mut encoder,
                pipeline,
                &[Binding::new(0, &self.src, 0), Binding::new(1, &dst, 0)],
                [1, 1, 1],
            )
            .expect("dispatch");
        (queue.submit(encoder, &[]).expect("submit"), dst)
    }

    fn read(&self, handle: &BufferHandle) -> Result<Vec<u8>, ContractError> {
        self.device.memory().download_blocking(handle, 0, 8)
    }
}

fn buffer(device: &dyn Device, words: &[u32]) -> BufferHandle {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let memory = device.memory();
    let handle = memory
        .allocate(bytes.len() as u64, usage)
        .expect("allocate");
    memory.upload(&handle, 0, &bytes).expect("upload");
    handle
}

/// 説明が種類の文だけを持ち、名前・アドレス・パスを持たないこと。
fn check_message(message: &str) {
    println!("report: message={message}");
    assert!(
        message.starts_with("shader validation reported 1 error(s): "),
        "{message}"
    );
    for part in ["0x", "<", "\"", "/", "read_past_end", "unreadable"] {
        assert!(!message.contains(part), "{part}: {message}");
    }
}

fn check_failed(result: Result<(), ContractError>) {
    match result {
        Err(ContractError::ValidationFailed(message)) => check_message(&message),
        other => panic!("expected a validation failure: {other:?}"),
    }
}

/// `poll` を終端まで呼び、返った値を返す。
fn poll_to_end(fixture: &Fixture, token: SubmitToken) -> CompletionState {
    let started = Instant::now();
    loop {
        match fixture.device.queue().poll(token) {
            CompletionState::Pending => assert!(started.elapsed() < LIMIT, "still pending"),
            done => return done,
        }
    }
}

fn run_child() {
    let f = Fixture::new();
    let queue = f.device.queue();
    let enabled = PipelineShaderValidation::Enabled;
    let past_end = f.pipeline("read_past_end", enabled);
    let in_bounds = f.pipeline("copy_first", enabled);
    let unchecked = f.pipeline("read_past_end", PipelineShaderValidation::Default);

    for round in 0..ROUNDS {
        // poll は一度も完了と答えない。
        let (token, dst) = f.submit(&past_end);
        assert_eq!(
            poll_to_end(&f, token),
            CompletionState::Lost,
            "round {round}"
        );
        assert_eq!(queue.poll_ex(token), CompletionStateEx::RuntimeError);
        check_failed(queue.wait_blocking(token, Some(LIMIT)));
        check_failed(queue.wait_blocking(token, None));
        match f.read(&dst) {
            Err(ContractError::BackendFailure { detail, .. }) => check_message(&detail),
            other => panic!("expected a refused read: {other:?}"),
        }

        // 期限の無い待ちと、期限のある待ちを、投入の直後に呼ぶ。
        let (token, _) = f.submit(&past_end);
        check_failed(queue.wait_blocking(token, None));
        let (token, _) = f.submit(&past_end);
        check_failed(queue.wait_blocking(token, Some(LIMIT)));

        // 待たずに読み戻しても、内容は渡らない。
        let (_, dst) = f.submit(&past_end);
        assert!(f.read(&dst).is_err(), "round {round}");

        // 範囲の中だけの投入と、指定の無いパイプラインの投入は通る。
        let (token, dst) = f.submit(&in_bounds);
        assert_eq!(queue.wait_blocking(token, Some(LIMIT)), Ok(()));
        assert_eq!(queue.poll(token), CompletionState::Complete);
        assert_eq!(f.read(&dst), Ok([100u32, 1].map(u32::to_le_bytes).concat()));
        let (token, _) = f.submit(&unchecked);
        assert_eq!(queue.wait_blocking(token, None), Ok(()));
    }

    // 失敗する投入の後ろに積んだ投入は、失敗を引き継ぐ。
    let (failed, _) = f.submit(&past_end);
    let after = queue
        .submit_many(vec![queue.create_encoder()], &[failed], &[])
        .expect("submit_many");
    match queue.wait_blocking(after, Some(LIMIT)) {
        Err(ContractError::BackendFailure { .. }) => {}
        other => panic!("expected an inherited failure: {other:?}"),
    }

    // callback は、駆動の呼び出しの中で失敗の値を受ける。
    let (sender, receiver) = mpsc::channel();
    let (token, _) = f.submit(&past_end);
    queue.on_complete(
        token,
        Box::new(move |state| {
            let _ = sender.send(state);
        }),
    );
    assert_eq!(poll_to_end(&f, token), CompletionState::Lost);
    assert_eq!(receiver.try_recv(), Ok(CompletionState::Lost));

    // 報告を読む前の投入を残して device を落としても、戻り、callback は 1 回呼ばれる。
    let (sender, receiver) = mpsc::channel();
    let (token, _) = f.submit(&past_end);
    queue.on_complete(
        token,
        Box::new(move |state| {
            let _ = sender.send(state);
        }),
    );
    drop(f);
    assert_eq!(receiver.try_recv(), Ok(CompletionState::Lost));
    assert!(receiver.try_recv().is_err());
}

#[test]
#[ignore = "requires a Metal device; started by the other test of this file"]
fn child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    run_child();
    println!("report: done");
}

#[test]
#[ignore = "requires a Metal device with Apple6 and macOS 15 or later"]
fn a_validation_report_fails_the_submission() {
    let mut command = Command::new(std::env::current_exe().expect("current_exe"));
    command.args(["--ignored", "--exact", "child", "--nocapture"]);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("MTL_SHADER_VALIDATION") || text.starts_with("MTL_DEBUG_LAYER") {
            command.env_remove(&name);
        }
    }
    command
        .env(CHILD, "1")
        .env("MTL_SHADER_VALIDATION", "1")
        .env("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none");
    let output = command.output().expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{}: {stdout}\n{stderr}",
        output.status
    );
    assert!(stdout.contains("report: done"), "{stdout}");
    // 説明の行は 1 件だけを写す。
    if let Some(line) = stdout.lines().find(|l| l.starts_with("report: message=")) {
        println!("{line}");
    }
}
