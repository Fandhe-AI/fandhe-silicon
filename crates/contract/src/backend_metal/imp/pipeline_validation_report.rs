//! 検証を有効にしたパイプラインを使う command buffer に、ログを読む完了の通知を登録する（TASK-1570 のポインタ）。

use block2::RcBlock;
use core::ptr::NonNull;
use fandhe_silicon_core::diagnostic_message::MESSAGE_BODY_LIMIT;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2_foundation::{NSArray, NSString};
use objc2_metal::MTLCommandBufferStatus;
use std::panic::AssertUnwindSafe;

use super::super::validation_report::{
    REPORT_ENTRY_LIMIT, ReportCell, UNREADABLE_REPORT, report_of_log,
};
use super::*;

/// 完了した command buffer のログを読み、失敗の説明を返す。報告が無ければ `None`。
///
/// `Error` で終わった command buffer は読まない（状態が先に失敗を決める）。ほかの完了でない状態は、
/// 通知で渡る想定が無いので、読めなかった報告にする。
/// ログの入れ物は配列であることを確かめてから、件の数と、先頭の数件の説明を読む。どれも列挙を使わない。
fn read_report(buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Option<String> {
    let status = buffer.status();
    if status == MTLCommandBufferStatus::Error {
        return None;
    }
    if status != MTLCommandBufferStatus::Completed {
        return Some(UNREADABLE_REPORT.to_owned());
    }
    let logs = buffer.logs();
    let object: &AnyObject = logs.as_ref();
    let log = object.downcast_ref::<NSArray>().map(|array| {
        let total = array.count();
        let descriptions = (0..total.min(REPORT_ENTRY_LIMIT))
            .map(|index| {
                let entry = array.objectAtIndex(index);
                let description = entry.downcast_ref::<NSObject>()?.description();
                let text = description.downcast_ref::<NSString>()?;
                Some(text.to_string())
            })
            .collect();
        (total, descriptions)
    });
    report_of_log(log, MESSAGE_BODY_LIMIT)
}

/// `read` を呼び、途中の panic は外へ出さず、読めなかった報告にする。
fn guarded_report(read: impl FnOnce() -> Option<String>) -> Option<String> {
    std::panic::catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|payload| {
        discard_panic(payload);
        Some(UNREADABLE_REPORT.to_owned())
    })
}

/// `buffer` の完了の通知を登録する。通知はログを読んで `cell` に 1 回だけ書く。確定の前に呼ぶ。
///
/// 通知は Metal のスレッドで呼ばれる。錠を取らず、状態とログを読んで欄を書くだけで、利用者の
/// callback は呼ばない。読む途中の panic は、通知の外へ出さない。
pub(super) fn report_on_completion(buffer: &CommandBuffer, cell: Arc<ReportCell>) {
    let handler = RcBlock::new(
        move |completed: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
            let report = guarded_report(|| {
                // SAFETY: Metal は、完了した command buffer 自身を指す有効なポインタを通知に渡し、
                // 通知が戻るまで生かす。参照はこの呼び出しの中でだけ使い、持ち出さない。
                let completed = unsafe { completed.as_ref() };
                read_report(completed)
            });
            // 待つ側の期限が切れて欄が埋まっていれば、何も変えない。
            let _ = cell.set(report);
        },
    );
    // SAFETY: `handler` はこの呼び出しの間生きている block を指し、Metal は自分の写しを持つ。呼び出し元は
    // 確定の前に呼ぶ（Apple の `addCompletedHandler` の条件）。block が持つのは `Send + Sync` の欄の
    // 参照だけで、command buffer を持たないので参照の輪を作らない。
    unsafe { buffer.addCompletedHandler(RcBlock::as_ptr(&handler)) };
}

#[cfg(all(test, feature = "native-blocking-wait"))]
mod device_tests {
    use super::super::*;
    use crate::backend_metal::MetalDeviceProvider;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
    use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
    use fandhe_silicon_core::execution::{Binding, PipelineShaderValidation};
    use fandhe_silicon_core::execution::{PipelineHandle, SubmitToken};
    use fandhe_silicon_core::memory::{BufferHandle, MapMode};
    use fandhe_silicon_core::validation::ValidationIntake;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    const CHILD: &str = "FS_TEST_VALIDATION_INTAKE_CHILD";

    const MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void read_past_end(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
            dst[0] = src[20];\n\
        }\n";

    fn run_child() {
        let native = MTLCreateSystemDefaultDevice().expect("default device");
        let queue = native.newCommandQueue().expect("queue");
        let device = MetalDevice::new(
            __backend_next_device_id().expect("id"),
            take_next(&NEXT_GENERATION).expect("generation"),
            String::new(),
            LimitsTable {
                max_buffer_bytes: 1 << 20,
                max_dispatch_dims: [u32::MAX; 3],
                max_texture_size: MAX_TEXTURE_SIZE,
            },
            native,
            queue,
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        device.set_validation_callback(Box::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        }));
        let device = fandhe_silicon_core::scoped_device::__backend_scoped(Box::new(device));
        let pipeline = device
            .compute()
            .expect("compute")
            .create_pipeline_with_validation(
                PipelineInput::Msl {
                    source: MSL,
                    entry_point: "read_past_end",
                },
                &BindingLayout::new(vec![0, 1]),
                PipelineShaderValidation::Enabled,
            )
            .expect("create");
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let memory = device.memory();
        let src = memory.allocate(64, usage).expect("allocate");
        let dst = memory.allocate(4, usage).expect("allocate");
        let scope = device.errors().push_error_scope(ErrorFilter::Validation);
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                [1, 1, 1],
            )
            .expect("dispatch");
        let token = queue.submit(encoder, &[]).expect("submit");
        let result = queue.wait_blocking(token, Some(Duration::from_secs(10)));
        let Err(returned @ ContractError::ValidationFailed(_)) = result else {
            panic!("expected a validation failure: {result:?}");
        };
        assert_eq!(scope.pop(), Ok(Some(returned)));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(device.errors().take_uncaptured_errors(), (Vec::new(), 0));
    }

    #[test]
    #[ignore = "touches the Metal device; started by the other test of this module"]
    fn child() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        run_child();
        println!("intake: done");
    }

    /// この module の試験 `child` を、検証の変数を付けた子のプロセスで流し直し、標準出力を返す。
    ///
    /// 変数は子にだけ付け、このプロセスの環境は書き換えない。`role` は子の役を渡す変数の名前。
    fn run_in_child(child: &str, role: &str) -> String {
        let (_, module) = module_path!().split_once("::").expect("module path");
        let mut command = Command::new(std::env::current_exe().expect("current_exe"));
        command
            .arg("--ignored")
            .arg("--exact")
            .arg(format!("{module}::{child}"))
            .args(["--test-threads=1", "--nocapture"]);
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("MTL_SHADER_VALIDATION") || text.starts_with("MTL_DEBUG_LAYER") {
                command.env_remove(&name);
            }
        }
        command
            .env(role, "1")
            .env("MTL_SHADER_VALIDATION", "1")
            .env("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none");
        let output = command.output().expect("spawn the child");
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{}: {stdout}\n{stderr}",
            output.status
        );
        stdout
    }

    /// 戻り値で返した報告は、開いている検証の範囲には写り、検証の受け口へは渡らない。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn a_returned_report_reaches_the_scope_and_not_the_intake() {
        let stdout = run_in_child("child", CHILD);
        assert!(stdout.contains("intake: done"), "{stdout}");
    }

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

    /// 投入の結果の子の役を渡す変数。無いとき `report_child` は何もしない。
    const REPORT_CHILD: &str = "FS_TEST_VALIDATION_REPORT_CHILD";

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

        fn pipeline(
            &self,
            entry_point: &'static str,
            v: PipelineShaderValidation,
        ) -> PipelineHandle {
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
            (self.submit_into(pipeline, &dst), dst)
        }

        /// 書き先を、読み取りの対応付けもできる用途で確保して投入する。
        fn submit_mappable(&self, pipeline: &PipelineHandle) -> (SubmitToken, BufferHandle) {
            let usage = BufferUsage::STORAGE
                | BufferUsage::UPLOAD
                | BufferUsage::DOWNLOAD
                | BufferUsage::MAP_READ;
            let dst = self.device.memory().allocate(8, usage).expect("allocate");
            (self.submit_into(pipeline, &dst), dst)
        }

        fn submit_into(&self, pipeline: &PipelineHandle, dst: &BufferHandle) -> SubmitToken {
            let queue = self.device.queue();
            let mut encoder = queue.create_encoder();
            queue
                .dispatch(
                    &mut encoder,
                    pipeline,
                    &[Binding::new(0, &self.src, 0), Binding::new(1, dst, 0)],
                    [1, 1, 1],
                )
                .expect("dispatch");
            queue.submit(encoder, &[]).expect("submit")
        }

        /// `download_async` を呼び、callback が受けた値の受け口を返す。
        fn start_read(
            &self,
            handle: &BufferHandle,
        ) -> mpsc::Receiver<Result<Vec<u8>, ContractError>> {
            let (sender, receiver) = mpsc::channel();
            self.device.memory().download_async(
                handle,
                0,
                8,
                Box::new(move |result| {
                    let _ = sender.send(result);
                }),
            );
            receiver
        }

        /// 読み取りの向きの `map_async` を呼び、callback が受けた値の受け口を返す。
        fn start_map(&self, handle: &BufferHandle) -> mpsc::Receiver<Result<(), ContractError>> {
            let (sender, receiver) = mpsc::channel();
            self.device.memory().map_async(
                handle,
                MapMode::Read,
                0,
                8,
                Box::new(move |result| {
                    let _ = sender.send(result);
                }),
            );
            receiver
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

    /// 届いた 1 件が、報告の説明を持つ `op` の拒否であること。callback はそのあと手放されている。
    fn check_refused<T: std::fmt::Debug>(
        receiver: &mpsc::Receiver<Result<T, ContractError>>,
        expected_op: &str,
    ) {
        match receiver.try_recv() {
            Ok(Err(ContractError::BackendFailure {
                op,
                backend: BackendKind::Metal,
                detail,
            })) => {
                assert_eq!(op, expected_op);
                check_message(&detail);
            }
            other => panic!("expected a refused {expected_op}: {other:?}"),
        }
        assert_eq!(
            receiver.try_recv().err(),
            Some(mpsc::TryRecvError::Disconnected)
        );
    }

    /// 待たない読み戻しと読み取りの対応付け。報告のある投入の書き先は内容を渡さず、範囲の中だけの
    /// 投入の書き先は読める。
    fn check_async_reads(f: &Fixture, past_end: &PipelineHandle, in_bounds: &PipelineHandle) {
        let written = [100u32, 1].map(u32::to_le_bytes).concat();
        let memory = f.device.memory();
        let not_mapped = |dst: &BufferHandle| {
            assert!(matches!(
                memory.mapped_range(dst, 0, 8),
                Err(ContractError::InvalidArgument(_))
            ));
        };

        // 投入の直後に呼び、`poll` で駆動する。
        let (token, dst) = f.submit(past_end);
        let read = f.start_read(&dst);
        assert_eq!(poll_to_end(f, token), CompletionState::Lost);
        check_refused(&read, "download_async");
        // 失敗と分かった後に呼ぶと、呼び出しの中で拒む。
        check_refused(&f.start_read(&dst), "download_async");

        let (token, dst) = f.submit_mappable(past_end);
        let map = f.start_map(&dst);
        assert_eq!(poll_to_end(f, token), CompletionState::Lost);
        check_refused(&map, "map_async");
        not_mapped(&dst);
        check_refused(&f.start_map(&dst), "map_async");
        not_mapped(&dst);

        // 範囲の中だけの投入の書き先は、どちらの口でも読める。
        let (token, mut dst) = f.submit_mappable(in_bounds);
        let read = f.start_read(&dst);
        assert_eq!(poll_to_end(f, token), CompletionState::Complete);
        assert_eq!(read.try_recv(), Ok(Ok(written.clone())));
        assert_eq!(f.start_map(&dst).try_recv(), Ok(Ok(())));
        {
            let view = memory.mapped_range(&dst, 0, 8).expect("mapped range");
            assert_eq!(&view[..], &written[..]);
        }
        assert_eq!(memory.unmap(&mut dst), Ok(()));
    }

    fn run_report_child() {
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

            check_async_reads(&f, &past_end, &in_bounds);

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
    #[ignore = "touches the Metal device; started by the other test of this module"]
    fn report_child() {
        if std::env::var_os(REPORT_CHILD).is_none() {
            return;
        }
        run_report_child();
        println!("report: done");
    }

    /// 報告のある投入は、待ち・`poll`・callback・読み戻し（待たない読み戻しと対応付けを含む）・引き継ぎで
    /// 失敗になり、範囲の中だけの投入と指定の無い投入は通る。
    #[test]
    #[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
    fn a_validation_report_fails_the_submission() {
        let stdout = run_in_child("report_child", REPORT_CHILD);
        assert!(stdout.contains("report: done"), "{stdout}");
        // 説明の行は 1 件だけを写す。子の出力は試験の名前の行に続くことがあるので、位置で切り出す。
        if let Some(at) = stdout.find("report: message=") {
            println!("{}", stdout[at..].lines().next().unwrap_or_default());
        }
    }
}
