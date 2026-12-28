//! 追加の queue の順序と queue をまたぐ照らしを、公開の口だけで見る device の要る試験（TASK-326 のポインタ）。
//!
//! どの試験も device に触るので ignore の属性を付ける。macOS 以外では 0 件になる。
//! 先の投入を未完了にするには試験用の門（`arm_gate`。500 ms で開く）を使う。
//! `cargo test -p fandhe-silicon-contract --features backend-metal,graphics,fault-injection,native-blocking-wait --test backend_metal_multi_queue -- --ignored`
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{
    BindingLayout, CommandEncoder, CommandQueue, PipelineInput, QueueDescriptor, SubmitToken,
};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::graphics::PixelFormat;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandQueue, MTLCreateSystemDefaultDevice,
    MTLDevice, MTLEvent, MTLSharedEvent,
};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);
/// 試験のバッファの長さ。
const LEN: u64 = 64;

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする（固まりを失敗にする）。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    if let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(LIMIT) {
        panic!("the test body did not end within {LIMIT:?}");
    }
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

fn new_device() -> Box<dyn Device> {
    let request = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    };
    MetalDeviceProvider::request(request).expect("request")
}

fn added(device: &dyn Device) -> Box<dyn CommandQueue + '_> {
    device
        .create_queue(&QueueDescriptor::default())
        .expect("create_queue")
}

fn buffer(device: &dyn Device, fill: u8) -> BufferHandle {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let handle = device.memory().allocate(LEN, usage).expect("allocate");
    device
        .memory()
        .upload(&handle, 0, &[fill; LEN as usize])
        .expect("upload");
    handle
}

/// `queue` の記録先に、`src` から `dst` への写しを 1 つ積んで返す。
fn copy(
    device: &dyn Device,
    queue: &dyn CommandQueue,
    src: &BufferHandle,
    dst: &BufferHandle,
) -> CommandEncoder {
    let mut encoder = queue.create_encoder();
    device
        .memory()
        .copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, LEN)
        .expect("copy");
    encoder
}

fn after(
    queue: &dyn CommandQueue,
    encoder: CommandEncoder,
    token: SubmitToken,
) -> Result<SubmitToken, ContractError> {
    queue.submit_many(vec![encoder], &[token], &[])
}

fn arm_gate(device: &dyn Device) {
    device
        .fault_hooks()
        .expect("hooks")
        .arm_gate()
        .expect("gate");
}

fn read(device: &dyn Device, handle: &BufferHandle) -> Vec<u8> {
    device
        .memory()
        .download_blocking(handle, 0, LEN)
        .expect("download")
}

fn invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}

/// 先の queue の門で止めた写しを、後の queue が印を渡して待ち、順どおりの値が読めることを見る。
fn ordered_across(first: &dyn CommandQueue, second: &dyn CommandQueue, device: &dyn Device) {
    let (src, mid, dst) = (buffer(device, 7), buffer(device, 0), buffer(device, 0));
    arm_gate(device);
    let earlier = first
        .submit(copy(device, first, &src, &mid), &[])
        .expect("first");
    let later = after(second, copy(device, second, &mid, &dst), earlier).expect("second");
    second.wait_blocking(later, None).expect("wait");
    assert_eq!(second.poll(earlier), CompletionState::Complete);
    assert_eq!(read(device, &dst), [7; LEN as usize]);
}

#[test]
#[ignore = "requires a Metal device"]
fn an_added_queue_waits_for_the_default_queue_and_the_reverse() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        ordered_across(device.queue(), &*queue, &*device);
        ordered_across(&*queue, device.queue(), &*device);
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn a_use_on_another_queue_without_its_token_is_refused() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        let (src, dst) = (buffer(&*device, 1), buffer(&*device, 0));
        arm_gate(&*device);
        let earlier = device
            .queue()
            .submit(copy(&*device, device.queue(), &src, &dst), &[])
            .expect("first");
        invalid(queue.submit(copy(&*device, &*queue, &src, &dst), &[]));
        // 別の queue の印は、番号が後でも覆わない。
        let other = added(&*device);
        let unrelated = other.submit(other.create_encoder(), &[]).expect("empty");
        invalid(after(
            &*queue,
            copy(&*device, &*queue, &src, &dst),
            unrelated,
        ));
        device.queue().wait_blocking(earlier, None).expect("wait");
        // 終わった後は、印なしで通る。
        let later = queue
            .submit(copy(&*device, &*queue, &src, &dst), &[])
            .expect("after completion");
        queue.wait_blocking(later, None).expect("wait");
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn an_encoder_of_another_queue_is_refused() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        invalid(queue.submit(device.queue().create_encoder(), &[]));
        invalid(device.queue().submit(queue.create_encoder(), &[]));
        let mut encoder = queue.create_encoder();
        invalid(device.queue().set_encoder_label(&mut encoder, "name"));
        let token = queue.submit(encoder, &[]).expect("own queue");
        queue.wait_blocking(token, None).expect("wait");
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn a_failed_submission_fails_the_submission_that_waited_on_it() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        device
            .fault_hooks()
            .expect("hooks")
            .simulate_runtime_error("injected".into())
            .expect("arm");
        let earlier = device
            .queue()
            .submit(device.queue().create_encoder(), &[])
            .expect("first");
        let later = after(&*queue, queue.create_encoder(), earlier).expect("second");
        for token in [later, earlier] {
            let result = queue.wait_blocking(token, None);
            assert!(
                matches!(result, Err(ContractError::BackendFailure { .. })),
                "{result:?}"
            );
            assert_eq!(queue.poll(token), CompletionState::Lost);
        }
        // もう失敗している印も受け、同じ結果にする。
        let again = after(device.queue(), device.queue().create_encoder(), earlier).expect("third");
        assert!(device.queue().wait_blocking(again, None).is_err());
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn more_waiting_submissions_than_the_queue_holds_all_complete() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        arm_gate(&*device);
        let earlier = device
            .queue()
            .submit(device.queue().create_encoder(), &[])
            .expect("first");
        // 枠（64）より多く積む。途中の呼び出しは、門が開くまで錠の外で待つ。
        let tokens: Vec<SubmitToken> = (0..100)
            .map(|_| after(&*queue, queue.create_encoder(), earlier).expect("waiter"))
            .collect();
        for token in tokens {
            queue.wait_blocking(token, None).expect("wait");
        }
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn a_dropped_or_forgotten_queue_does_not_stop_destroy() {
    within(|| {
        for forget in [false, true] {
            let device = new_device();
            let queue = added(&*device);
            arm_gate(&*device);
            let earlier = device
                .queue()
                .submit(device.queue().create_encoder(), &[])
                .expect("first");
            after(&*queue, queue.create_encoder(), earlier).expect("waiter");
            if forget {
                std::mem::forget(queue);
            } else {
                drop(queue);
            }
            device.destroy();
        }
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn a_lost_device_refuses_create_queue() {
    within(|| {
        let device = new_device();
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .expect("lose");
        assert!(matches!(
            device.create_queue(&QueueDescriptor::default()).map(drop),
            Err(ContractError::DeviceLost { .. })
        ));
    });
}

#[test]
#[ignore = "requires a Metal device"]
fn a_lost_device_answers_before_the_queue_of_the_encoder_is_checked() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        let pipeline = device
            .compute()
            .expect("compute")
            .create_pipeline(
                PipelineInput::Msl {
                    source: "kernel void nothing() {}",
                    entry_point: "nothing",
                },
                &BindingLayout::new(vec![]),
            )
            .expect("create_pipeline");
        let mut of_default = device.queue().create_encoder();
        let mut of_added = queue.create_encoder();
        invalid(queue.dispatch(&mut of_default, &pipeline, &[], [1, 1, 1]));
        invalid(
            device
                .queue()
                .dispatch(&mut of_added, &pipeline, &[], [1, 1, 1]),
        );
        inject(
            device.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .expect("lose");
        assert!(matches!(
            queue.dispatch(&mut of_default, &pipeline, &[], [1, 1, 1]),
            Err(ContractError::DeviceLost { .. })
        ));
        assert!(matches!(
            device
                .queue()
                .dispatch(&mut of_added, &pipeline, &[], [1, 1, 1]),
            Err(ContractError::DeviceLost { .. })
        ));
    });
}

/// 投入 `WAIT_AT` 個で、次の command buffer を作る呼び出しが古い投入を待つ数。
const WAIT_AT: usize = 48;

fn graphics_device() -> Box<dyn Device> {
    let request = DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    };
    MetalDeviceProvider::request(request).expect("request")
}

/// `first` の門で止めた投入を待つ投入を、`waiting` へ `WAIT_AT` 個積み、止めた投入の印を返す。
fn fill_slots(
    device: &dyn Device,
    first: &dyn CommandQueue,
    waiting: &dyn CommandQueue,
) -> SubmitToken {
    arm_gate(device);
    let earlier = first.submit(first.create_encoder(), &[]).expect("first");
    for _ in 0..WAIT_AT {
        after(waiting, waiting.create_encoder(), earlier).expect("waiter");
    }
    earlier
}

#[test]
#[ignore = "requires a Metal device"]
fn creating_a_render_recording_waits_for_a_slot() {
    within(|| {
        let device = graphics_device();
        let ops = device.graphics().expect("graphics ops");
        let queue = added(&*device);
        let target = ops
            .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
            .expect("target");
        let earlier = fill_slots(&*device, &*queue, device.queue());
        assert_eq!(queue.poll(earlier), CompletionState::Pending);
        let encoder = ops.create_render_encoder(&target);
        assert!(encoder.__backend_rejected().is_none());
        // 呼び出しが戻るのは、古い投入が終わった後。
        assert_eq!(queue.poll(earlier), CompletionState::Complete);
    });
}

/// event の待ちが、何秒まで時間切れにならないかを出力する。`--nocapture` で読む。
#[test]
#[ignore = "requires a Metal device; takes about two minutes"]
fn how_long_an_event_wait_lasts() {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    for seconds in [1, 5, 15, 30, 60] {
        let event = device.newSharedEvent().expect("event");
        let buffer = queue.commandBuffer().expect("command buffer");
        let shared: &ProtocolObject<dyn MTLEvent> = ProtocolObject::from_ref(&*event);
        buffer.encodeWaitForEvent_value(shared, 1);
        buffer.commit();
        std::thread::sleep(Duration::from_secs(seconds));
        event.setSignaledValue(1);
        buffer.waitUntilCompleted();
        let status = buffer.status();
        println!(
            "event wait of {seconds}s: {status:?} {:?}",
            buffer.error().map(|e| e.code())
        );
        if seconds == 1 {
            assert_eq!(status, MTLCommandBufferStatus::Completed);
        }
        if status != MTLCommandBufferStatus::Completed {
            break;
        }
    }
}
