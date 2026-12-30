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
pub(super) fn read_report(buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Option<String> {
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
pub(super) fn guarded_report(read: impl FnOnce() -> Option<String>) -> Option<String> {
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
            // 待ち終えた側が先に欄を埋めていれば、何も変えない。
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
    use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
    use fandhe_silicon_core::execution::{Binding, PipelineShaderValidation};
    use fandhe_silicon_core::validation::ValidationIntake;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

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

    /// 戻り値で返した報告は、開いている検証の範囲には写り、検証の受け口へは渡らない。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn a_returned_report_reaches_the_scope_and_not_the_intake() {
        let (_, module) = module_path!().split_once("::").expect("module path");
        let mut command = Command::new(std::env::current_exe().expect("current_exe"));
        command
            .arg("--ignored")
            .arg("--exact")
            .arg(format!("{module}::child"))
            .args(["--test-threads=1", "--nocapture"]);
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
        assert!(stdout.contains("intake: done"), "{stdout}");
    }
}
