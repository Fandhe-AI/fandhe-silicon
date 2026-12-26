//! 上の層の device 全体の完了の確かめと待ちが、契約の値・引数をそのまま受け渡すことの統合テスト（TASK-2397）。
//!
//! `wait` の試験は feature `native-blocking-wait` の下でだけ組む。

mod common;

use common::{Call, Overrides, Recorder};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::UpperDevice;

/// `poll_device`・`wait_device` を上書きせず、他は `StubDevice` へ委譲する試験用の device。
struct DefaultBodyDevice(StubDevice);

impl Capabilities for DefaultBodyDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }
}

impl Device for DefaultBodyDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.0.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.0.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.0.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.0.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.0.ownership()
    }

    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.0.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.0.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.0.diagnostics()
    }
}

// UPPER-71
#[test]
fn device_poll_passes_all_five() {
    let dev = Recorder::new(Overrides::default());
    assert_eq!(UpperDevice::new(&dev).poll(), CompletionStateEx::Complete);
    assert_eq!(dev.calls(), vec![Call::PollDevice]);

    for value in [
        CompletionStateEx::Pending,
        CompletionStateEx::Complete,
        CompletionStateEx::RuntimeError,
        CompletionStateEx::Lost,
        CompletionStateEx::Unknown,
    ] {
        let dev = Recorder::new(Overrides {
            poll_device: Some(value),
            ..Overrides::default()
        });
        let upper = UpperDevice::new(&dev);
        assert_eq!(upper.poll(), value);
        assert_eq!(upper.poll(), value);
        // 1 回の呼び出しにつき記録が 1 件。
        assert_eq!(dev.calls(), vec![Call::PollDevice, Call::PollDevice]);
    }
}

// UPPER-71
#[cfg(feature = "native-blocking-wait")]
#[test]
fn device_wait_passes_value() {
    use std::time::Duration;

    use fandhe_silicon_core::error::ContractError;

    let dev = Recorder::new(Overrides::default());
    assert_eq!(UpperDevice::new(&dev).wait(None), Ok(()));
    assert_eq!(dev.calls(), vec![Call::WaitDevice { timeout: None }]);

    for timeout in [None, Some(Duration::from_millis(5))] {
        let errors = [
            ContractError::Timeout,
            ContractError::DeviceLost { generation: 7 },
            ContractError::BackendFailure {
                op: "wait_device",
                backend: BackendKind::Metal,
                detail: "injected".to_string(),
            },
        ];
        for err in errors {
            let dev = Recorder::new(Overrides {
                wait_device: Some(err.clone()),
                ..Overrides::default()
            });
            assert_eq!(UpperDevice::new(&dev).wait(timeout), Err(err));
            assert_eq!(dev.calls(), vec![Call::WaitDevice { timeout }]);
        }
    }
}

// UPPER-71
#[test]
fn device_wait_uses_default_body() {
    let dev = DefaultBodyDevice(StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    }));
    let upper = UpperDevice::new(&dev);
    assert_eq!(upper.poll(), CompletionStateEx::Unknown);

    #[cfg(feature = "native-blocking-wait")]
    {
        use fandhe_silicon_core::error::ContractError;

        assert_eq!(
            upper.wait(None),
            Err(ContractError::Unsupported {
                op: "wait_device",
                backend: dev.backend(),
            })
        );
    }
}
