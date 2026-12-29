//! 追加の queue の順序と queue をまたぐ照らしを、公開の口だけで見る device の要る試験（TASK-326 のポインタ）。
//!
//! どの試験も device に触るので ignore の属性を付ける。macOS 以外では 0 件になる。
//! 先の投入を未完了にするには試験用の門（`arm_gate`。500 ms で開く）を使う。
//! `cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_multi_queue -- --ignored`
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
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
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
    // 後の投入の呼び出しは、先の投入が終わるまで戻らない。
    assert_eq!(second.poll(earlier), CompletionState::Complete);
    second.wait_blocking(later, None).expect("wait");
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

/// 足した queue の投入が終わるまで、ホストからの `upload`・読み戻し・対応付けは拒まれるか待つ（TASK-1814 のポインタ）。
#[test]
#[ignore = "requires a Metal device"]
fn host_access_waits_for_a_submission_of_another_queue() {
    within(|| {
        let device = new_device();
        let queue = added(&*device);
        let usage = BufferUsage::STORAGE
            | BufferUsage::UPLOAD
            | BufferUsage::DOWNLOAD
            | BufferUsage::MAP_READ;
        let mut dst = device.memory().allocate(LEN, usage).expect("allocate");
        let (first, second) = (buffer(&*device, 7), buffer(&*device, 9));
        arm_gate(&*device);
        queue
            .submit(copy(&*device, &*queue, &first, &dst), &[])
            .expect("first");
        invalid(device.memory().upload(&dst, 0, &[0; 4]));
        assert_eq!(read(&*device, &dst), [7; LEN as usize]);
        arm_gate(&*device);
        let token = queue
            .submit(copy(&*device, &*queue, &second, &dst), &[])
            .expect("second");
        let (sender, mapped) = mpsc::channel();
        device.memory().map_async(
            &dst,
            MapMode::Read,
            0,
            LEN,
            Box::new(move |result| sender.send(result).expect("send")),
        );
        assert!(mapped.try_recv().is_err());
        while device.queue().poll(token) == CompletionState::Pending {
            std::thread::yield_now();
        }
        assert_eq!(device.queue().poll(token), CompletionState::Complete);
        assert_eq!(mapped.try_recv(), Ok(Ok(())));
        assert_eq!(
            &device.memory().mapped_range(&dst, 0, LEN).expect("view")[..],
            &[9; LEN as usize]
        );
        assert_eq!(device.memory().unmap(&mut dst), Ok(()));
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
