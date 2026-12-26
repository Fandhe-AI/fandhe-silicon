//! CUDA の `Imported` の device の採用と、渡した側の context の寿命の試験（TASK-172 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
#![cfg(not(target_arch = "wasm32"))]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cudarc::driver::sys::CUresult;
use cudarc::driver::{CudaContext, CudaSlice, CudaStream, DriverError};
use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, NativeDeviceHandle, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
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

fn request(ownership: DeviceOwnership) -> Result<Box<dyn Device>, ContractError> {
    CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership,
    })
}

/// `given` への参照を包んで `Imported` で要求する。
fn request_imported(given: &Arc<CudaContext>) -> Result<Box<dyn Device>, ContractError> {
    request(DeviceOwnership::Imported {
        native: NativeDeviceHandle::new(Arc::clone(given)),
    })
}

fn open(result: Result<Box<dyn Device>, ContractError>) -> Box<dyn Device> {
    match result {
        Ok(device) => device,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 渡す側の context と、その上に渡す側が作った stream とバッファ。
struct Given {
    context: Arc<CudaContext>,
    stream: Arc<CudaStream>,
    slice: CudaSlice<u8>,
    references: usize,
}

const KEPT: [u8; 4] = [9, 8, 7, 6];

impl Given {
    fn new() -> Self {
        let context = CudaContext::new(0).expect("the context of device 0");
        let stream = context.new_stream().expect("the stream of the given side");
        let slice = stream
            .clone_htod(&KEPT)
            .expect("the buffer of the given side");
        let references = Arc::strong_count(&context);
        Self {
            context,
            stream,
            slice,
            references,
        }
    }

    /// 渡した側の stream とバッファが使え、参照の数が渡す前と同じこと。
    fn assert_untouched(&self) {
        assert_eq!(Arc::strong_count(&self.context), self.references);
        assert_eq!(self.stream.clone_dtoh(&self.slice), Ok(KEPT.to_vec()));
        self.context.new_stream().expect("another stream");
    }
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn read_back(device: &dyn Device, handle: &BufferHandle) -> Result<Vec<u8>, ContractError> {
    let received = Arc::new(Mutex::new(None));
    let writer = Arc::clone(&received);
    device.memory().download_async(
        handle,
        0,
        handle.size(),
        Box::new(move |result| *writer.lock().expect("the sink") = Some(result)),
    );
    let result = received.lock().expect("the sink").take();
    result.expect("the callback ran")
}

/// バッファを確保し、その全体を 0 で埋める仕事を投入する。終わりは待たない。
fn leave_work(device: &dyn Device) -> BufferHandle {
    const LEN: u64 = 64 << 20;
    let (memory, queue) = (device.memory(), device.queue());
    let handle = memory.allocate(LEN, usage()).expect("allocate");
    let mut encoder = queue.create_encoder();
    assert_eq!(memory.clear_buffer(&mut encoder, &handle, 0, LEN), Ok(()));
    queue.submit(encoder, &[]).expect("submit");
    handle
}

// DEV-18
/// 渡された context の上で確保・書き込み・読み戻しができ、所有形態と adapter の名前が渡した context のものになる。
#[test]
#[ignore = "requires a CUDA device"]
fn an_imported_device_adopts_the_given_context_and_round_trips_bytes() {
    within(|| {
        let given = Given::new();
        let device = open(request_imported(&given.context));
        assert_eq!(device.backend(), BackendKind::Cuda);
        assert!(matches!(
            device.ownership(),
            DeviceOwnership::Imported { .. }
        ));
        assert!(Arc::strong_count(&given.context) > given.references);
        let name = given.context.name().expect("the device name");
        assert!(device.diagnostics().adapter_name.starts_with(&name));

        let handle = device.memory().allocate(16, usage()).expect("allocate");
        let bytes: Vec<u8> = (0_u8..16).map(|i| i * 5 + 1).collect();
        assert_eq!(device.memory().upload(&handle, 0, &bytes), Ok(()));
        assert_eq!(read_back(&*device, &handle), Ok(bytes));
        device.memory().free(handle);
        device.destroy();
        given.assert_untouched();
    });
}

// DEV-18
/// 投入を待たずに落としても、device が作った物は残らず、渡した側の stream とバッファは使える。
#[test]
#[ignore = "requires a CUDA device"]
fn dropping_an_imported_device_releases_what_it_made_and_keeps_the_given_context() {
    within(|| {
        let given = Given::new();
        let device = open(request_imported(&given.context));
        let _handle = leave_work(&*device);
        drop(device);
        given.assert_untouched();
    });
}

// DEV-18
/// 投入を待たずに `destroy` しても同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn destroying_an_imported_device_releases_what_it_made_and_keeps_the_given_context() {
    within(|| {
        let given = Given::new();
        let device = open(request_imported(&given.context));
        let _handle = leave_work(&*device);
        device.destroy();
        given.assert_untouched();
    });
}

/// 渡した側の失敗が context に残っていても、落とせば device が作った物は残らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failure_of_the_given_side_does_not_keep_what_the_device_made() {
    within(|| {
        let given = Given::new();
        let device = open(request_imported(&given.context));
        let _handle = leave_work(&*device);
        leave_failure(&given.context);
        drop(device);
        given.assert_untouched();
    });
}

// DEV-18
/// 同じ context を渡した 2 つの `Imported` と `ProductIndependent` は、どれも別の device で、互いのバッファを受けない。
#[test]
#[ignore = "requires a CUDA device"]
fn devices_on_one_given_context_do_not_share() {
    within(|| {
        let given = Given::new();
        let devices = [
            open(request_imported(&given.context)),
            open(request_imported(&given.context)),
            open(request(DeviceOwnership::ProductIndependent)),
        ];
        for (i, owner) in devices.iter().enumerate() {
            let handle = owner.memory().allocate(16, usage()).expect("allocate");
            for (j, other) in devices.iter().enumerate().filter(|(j, _)| *j != i) {
                assert_ne!(owner.generation(), other.generation(), "{i} {j}");
                assert_eq!(
                    other.memory().upload(&handle, 0, &[0; 16]),
                    Err(ContractError::DeviceMismatch),
                    "{i} {j}"
                );
            }
        }
        devices.into_iter().for_each(Device::destroy);
        given.assert_untouched();
    });
}

/// 渡した側の失敗を context に 1 つ残す。
fn leave_failure(context: &CudaContext) {
    context.record_err::<()>(Err(DriverError(CUresult::CUDA_ERROR_INVALID_VALUE)));
}

/// 渡した側の失敗が残っている要求は 1 回だけ `DeviceUnavailable` になり、その失敗は渡した側にはもう返らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failure_left_before_the_request_fails_it_once() {
    within(|| {
        let given = Given::new();
        leave_failure(&given.context);
        match request_imported(&given.context) {
            Err(ContractError::DeviceUnavailable(_)) => {}
            Err(e) => panic!("{e:?}"),
            Ok(_) => panic!("the request succeeded"),
        }
        assert_eq!(given.context.check_err(), Ok(()));
        open(request_imported(&given.context)).destroy();
        given.assert_untouched();
    });
}

/// 渡した側の失敗を、次の device の操作が自分の失敗として返す。返した後は、どちらの側にも残らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failure_of_the_given_side_is_returned_by_the_next_operation() {
    within(|| {
        let given = Given::new();
        let device = open(request_imported(&given.context));
        let handle = device.memory().allocate(16, usage()).expect("allocate");
        leave_failure(&given.context);
        let failed = device.memory().upload(&handle, 0, &[1; 16]);
        assert!(
            matches!(failed, Err(ContractError::BackendFailure { .. })),
            "{failed:?}"
        );
        assert_eq!(given.context.check_err(), Ok(()));
        assert_eq!(device.memory().upload(&handle, 0, &[1; 16]), Ok(()));
        device.destroy();
        given.assert_untouched();
    });
}
