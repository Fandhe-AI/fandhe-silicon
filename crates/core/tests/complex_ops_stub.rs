//! 試験用の device の複素数の演算の口（TASK-2803）。
//!
//! `StubDevice` は引数だけを照らし、計算も記録もしない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::complex::{ComplexBuffer, ComplexOp, ComplexPrecision};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::stub_device::StubDevice;

fn device(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

#[test]
fn the_port_follows_the_profile() {
    assert!(device(Profile::CpuOnly).complex().is_none());
    assert!(device(Profile::ComputeOnly).complex().is_some());
    assert!(device(Profile::Graphics).complex().is_some());
}

#[test]
fn arguments_are_checked_and_nothing_is_computed() {
    let device = device(Profile::ComputeOnly);
    let input = device
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate");
    let output = device
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate");
    let mut encoder = device.queue().create_encoder();
    // `Debug` の表示は、記録した件数 `recorded` を含む。
    let before = format!("{encoder:?}");
    let mut record = |elements| {
        device.complex().expect("port").record_complex(
            &mut encoder,
            ComplexOp::Conj,
            ComplexPrecision::F32,
            elements,
            &[ComplexBuffer {
                buffer: &input,
                offset: 0,
            }],
            ComplexBuffer {
                buffer: &output,
                offset: 0,
            },
        )
    };
    for elements in [0, 3] {
        assert!(matches!(
            record(elements),
            Err(ContractError::InvalidArgument(_))
        ));
    }
    assert_eq!(
        record(2),
        Err(ContractError::Unsupported {
            op: "record_complex",
            backend: BackendKind::Vulkan,
        })
    );
    // 断った呼び出しは記録先に何も足さず、そのまま投入できる。
    assert_eq!(format!("{encoder:?}"), before);
    assert!(device.queue().submit(encoder, &[]).is_ok());
}
