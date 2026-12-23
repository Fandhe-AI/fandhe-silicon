//! 試験の中の名前の表と `BackendKind`・`BackendSet` の対応の総当たり（TASK-1390。集合の型は TASK-139）。
//!
//! 表は 6 行。4 行が単独の要素へ当たり、2 行は要素を持たない。`Cuda` に当たる行は無い。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT,
    WEBGPU_PORT_UNSUPPORTED,
};
use fandhe_silicon_core::capability_rule::check_webgpu_ports;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::stub_device::StubDevice;

/// 表の行の名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Vulkan,
    Metal,
    Dx12,
    Gl,
    NullBackend,
    Browser,
}

const ROWS: [(Named, Option<BackendKind>); 6] = [
    (Named::Vulkan, Some(BackendKind::Vulkan)),
    (Named::Metal, Some(BackendKind::Metal)),
    (Named::Dx12, Some(BackendKind::Dx12Compute)),
    (Named::Gl, Some(BackendKind::Gl)),
    (Named::NullBackend, None),
    (Named::Browser, None),
];

/// 4 行の期待の単独の定数。
fn expected_constant(row: Named) -> Option<BackendSet> {
    match row {
        Named::Vulkan => Some(BackendSet::VULKAN),
        Named::Metal => Some(BackendSet::METAL),
        Named::Dx12 => Some(BackendSet::DX12_COMPUTE),
        Named::Gl => Some(BackendSet::GL),
        Named::NullBackend | Named::Browser => None,
    }
}

// DEV-218
#[test]
fn every_backend_kind_is_a_row_or_the_cuda_element() {
    let all = BackendSet::all();
    assert_eq!(all.bits(), 0b1_1111);
    assert_eq!(all.iter().count(), 5);
    for element in all.iter() {
        let kind = element.to_kind().expect("each element maps to a kind");
        let in_rows = ROWS.iter().filter(|(_, k)| *k == Some(kind)).count();
        if kind == BackendKind::Cuda {
            assert_eq!(in_rows, 0);
        } else {
            assert_eq!(in_rows, 1, "{kind:?} must appear in exactly one row");
        }
    }
}

// DEV-218
#[test]
fn named_rows_map_to_single_set_constants() {
    for (row, kind) in ROWS {
        match (kind, expected_constant(row)) {
            (Some(kind), Some(constant)) => {
                assert_eq!(BackendSet::from_kind(kind), constant, "{row:?}");
                assert_eq!(constant.to_kind(), Some(kind), "{row:?}");
            }
            (None, None) => {}
            other => panic!("row {row:?} disagrees: {other:?}"),
        }
    }
}

// DEV-218
#[test]
fn rows_without_an_element_leave_the_set_at_five() {
    let empty_rows = ROWS.iter().filter(|(_, k)| k.is_none()).count();
    assert_eq!(empty_rows, 2);
    let union = ROWS
        .iter()
        .filter_map(|(_, k)| *k)
        .map(BackendSet::from_kind)
        .fold(BackendSet::empty(), BackendSet::union);
    assert_eq!(
        union,
        BackendSet::VULKAN
            .union(BackendSet::METAL)
            .union(BackendSet::DX12_COMPUTE)
            .union(BackendSet::GL)
    );
    assert_eq!(union.complement(), BackendSet::CUDA);
    assert_eq!(BackendSet::all().iter().count(), 5);
}

// DEV-218
#[test]
fn cuda_has_no_named_row() {
    assert!(ROWS.iter().all(|(_, k)| *k != Some(BackendKind::Cuda)));
    assert_eq!(BackendSet::from_kind(BackendKind::Cuda), BackendSet::CUDA);
}

// DEV-218
#[test]
fn browser_port_keys_are_unsupported_on_the_stub_device() {
    let profiles = [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics];
    for element in BackendSet::all().iter() {
        let backend = element.to_kind().expect("each element maps to a kind");
        for profile in profiles {
            let device = StubDevice::new(DeviceRequest {
                backend,
                profile,
                ownership: DeviceOwnership::Shared,
            });
            assert!(
                check_webgpu_ports(&device).is_ok(),
                "{backend:?}/{profile:?}"
            );
            for key in [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT] {
                assert_eq!(device.query_ex(key), WEBGPU_PORT_UNSUPPORTED);
                assert_eq!(device.query(key), CapabilityLevel::Unsupported);
            }
        }
    }
}
