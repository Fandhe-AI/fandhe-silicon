//! 捕捉の値の公開テスト（TASK-1918 のポインタ）。
//!
//! 終えた時と捨てた時に、背後実装の口がちょうど 1 回呼ばれることと、device の既定の本体の値を、公開のパスだけで確かめる。GPU には触れない。

use std::cell::Cell;
use std::rc::Rc;

use fandhe_silicon_core::capture::{__BackendCaptureCloser, CaptureRegion, DeviceCapture};
use fandhe_silicon_core::error::ContractError;

/// 呼ばれた回数を数え、決めた値を返す口。
struct Closer(Rc<Cell<u32>>, Result<(), ContractError>);

impl __BackendCaptureCloser for Closer {
    fn finish(self: Box<Self>) -> Result<(), ContractError> {
        self.0.set(self.0.get() + 1);
        self.1
    }
}

fn closer(result: &Result<(), ContractError>) -> (Box<Closer>, Rc<Cell<u32>>) {
    let calls = Rc::new(Cell::new(0));
    (Box::new(Closer(Rc::clone(&calls), result.clone())), calls)
}

#[test]
fn ending_a_capture_closes_it_once_and_returns_the_value() {
    let failure = ContractError::AllocationFailed { requested_bytes: 8 };
    for want in [Ok(()), Err(failure)] {
        let (boxed, calls) = closer(&want);
        assert_eq!(CaptureRegion::__backend_new(boxed).end_capture(), want);
        assert_eq!(calls.get(), 1);
        let (boxed, calls) = closer(&want);
        assert_eq!(DeviceCapture::__backend_new(boxed).stop_capture(), want);
        assert_eq!(calls.get(), 1);
    }
}

#[test]
fn dropping_a_capture_closes_it_once() {
    let (boxed, calls) = closer(&Ok(()));
    let region = CaptureRegion::__backend_new(boxed);
    assert_eq!(calls.get(), 0);
    drop(region);
    assert_eq!(calls.get(), 1);
    let (boxed, calls) = closer(&Err(ContractError::DeviceMismatch));
    drop(DeviceCapture::__backend_new(boxed));
    assert_eq!(calls.get(), 1);
}

// 試験用の device は feature `test-support` のビルドにだけある。
#[cfg(feature = "test-support")]
#[test]
fn a_device_without_captures_returns_unsupported() {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::capture::CaptureDestination;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::stub_device::StubDevice;

    let device = StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    let destination = CaptureDestination::TraceDocument("secret/path".into());
    assert_eq!(
        device.start_capture(&destination).map(drop),
        Err(ContractError::Unsupported {
            op: "start_capture",
            backend: BackendKind::Vulkan
        })
    );
}
