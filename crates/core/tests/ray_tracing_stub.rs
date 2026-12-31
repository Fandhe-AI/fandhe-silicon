//! 加速構造のスタブの作成・解放・能力の問合せ・作れない種類の返し（TASK-685）。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId,
};
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::{ContractError, DeviceLostReason, UnsupportedReason};
use fandhe_silicon_core::fault::ray_tracing::{RayTracingSupport, StubRayTracing};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::ray_tracing::{BlasHandle, TlasInstance};

const CREATION_KEYS: [&str; 4] = [
    "api:wgpu/src/api/blas.rs:new:82",
    "api:wgpu/src/api/blas.rs:set_blas:95",
    "api:wgpu/src/api/device.rs:create_blas:754",
    "api:wgpu/src/api/device.rs:create_tlas:777",
];
const COMPACTION_KEYS: [&str; 2] = [
    "api:wgpu/src/api/blas.rs:prepare_compaction_async:327",
    "api:wgpu/src/api/blas.rs:ready_for_compaction:337",
];
const ADDRESS_KEY: &str = "api:wgpu/src/api/blas.rs:handle:189";

const REFUSING: [(RayTracingSupport, BackendKind); 3] = [
    (RayTracingSupport::NotSupported, BackendKind::Metal),
    (RayTracingSupport::NotEnabled, BackendKind::Vulkan),
    (RayTracingSupport::SameGpuVulkan, BackendKind::Cuda),
];

const DEVICE_ID: u64 = 7;

fn available() -> StubRayTracing {
    StubRayTracing::new(BackendKind::Metal, RayTracingSupport::Available, DEVICE_ID)
}

#[test]
fn an_available_device_creates_and_frees() {
    let stub = available();
    let first = stub.create_blas(true, || Ok(())).unwrap();
    let second = stub.create_blas(false, || Ok(())).unwrap();
    let tlas = stub.create_tlas(2, || Ok(())).unwrap();
    let ids = [
        first.__backend_id(),
        second.__backend_id(),
        tlas.__backend_id(),
    ];
    assert_eq!(ids, [1, 2, 3]);
    assert_eq!(first.__backend_device_id(), DEVICE_ID);
    assert_eq!(tlas.__backend_device_id(), DEVICE_ID);
    assert_eq!(tlas.get().len(), 2);
    assert_eq!(stub.created_count(), 3);

    let other_device = BlasHandle::__backend_new(
        first.__backend_generation(),
        first.__backend_id(),
        DEVICE_ID + 1,
    );
    let other_generation = BlasHandle::__backend_new(
        first.__backend_generation() + 1,
        first.__backend_id(),
        DEVICE_ID,
    );
    // TLAS の識別子は、BLAS としては知らない識別子。
    let unknown_id =
        BlasHandle::__backend_new(first.__backend_generation(), tlas.__backend_id(), DEVICE_ID);
    stub.free_blas(other_device);
    stub.free_blas(other_generation);
    stub.free_blas(unknown_id);
    assert_eq!(stub.created_count(), 3);

    stub.free_blas(first);
    assert_eq!(stub.created_count(), 2);
    let third = stub.create_blas(false, || Ok(())).unwrap();
    assert_eq!(third.__backend_id(), 4);
}

#[test]
fn a_successful_creation_checks_arguments_once_outside_the_lock() {
    let stub = available();
    let mut calls = 0;
    // `created_count` は錠を取る。錠を持ったまま呼ばれると、ここから戻らない。
    let _blas = stub
        .create_blas(false, || {
            calls += 1;
            assert_eq!(stub.created_count(), 0);
            Ok(())
        })
        .unwrap();
    assert_eq!(calls, 1);
    let _tlas = stub
        .create_tlas(1, || {
            calls += 1;
            assert_eq!(stub.created_count(), 1);
            Ok(())
        })
        .unwrap();
    assert_eq!(calls, 2);
}

#[test]
fn dropping_a_tlas_keeps_the_count() {
    let stub = available();
    let tlas = stub.create_tlas(1, || Ok(())).unwrap();
    assert_eq!(stub.created_count(), 1);
    drop(tlas);
    assert_eq!(stub.created_count(), 1);
}

#[test]
fn a_device_without_compaction_creates() {
    let stub = StubRayTracing::new(
        BackendKind::Metal,
        RayTracingSupport::WithoutCompaction,
        DEVICE_ID,
    );
    stub.create_blas(false, || Ok(())).unwrap();
    stub.create_tlas(1, || Ok(())).unwrap();
    assert_eq!(stub.created_count(), 2);
}

#[test]
fn instances_point_at_blases_of_the_stub() {
    let stub = available();
    let first = stub.create_blas(false, || Ok(())).unwrap();
    let second = stub.create_blas(false, || Ok(())).unwrap();
    let second_id = second.__backend_id();
    let mut instance = TlasInstance::new(&first, [0.0; 12], 0, 0xff);
    instance.set_blas(&second);
    let mut tlas = stub.create_tlas(1, || Ok(())).unwrap();
    *tlas.get_mut_single(0).unwrap() = Some(instance);
    stub.free_blas(second);
    let placed = tlas.get()[0].as_ref().unwrap();
    assert_eq!(placed.__backend_blas_id(), second_id);
    assert_eq!(placed.__backend_blas_device_id(), DEVICE_ID);
}

/// 期待する値。根拠は照らす行だけ `Some`。
type Expected = (
    CapabilityLevel,
    Option<UnsupportedReason>,
    Option<Option<CapabilityEvidence>>,
);

const USABLE: Expected = (
    CapabilityLevel::S2,
    None,
    Some(Some(CapabilityEvidence::RuntimeApi)),
);
const NOT_SUPPORTED: Expected = (
    CapabilityLevel::Unsupported,
    Some(UnsupportedReason::NotSupported),
    None,
);
const NOT_SUPPORTED_BY_API: Expected = (
    CapabilityLevel::Unsupported,
    Some(UnsupportedReason::NotSupported),
    Some(Some(CapabilityEvidence::RuntimeApi)),
);
const SAME_GPU: Expected = (
    CapabilityLevel::Unsupported,
    Some(UnsupportedReason::ProvidedBySameGpu {
        backend: BackendKind::Vulkan,
    }),
    None,
);

fn check_key(stub: &StubRayTracing, key: &'static str, expected: Expected) {
    let (level, reason, evidence) = expected;
    let got = stub.query_ex(FeatureId(key));
    if level == CapabilityLevel::S2 {
        assert!(satisfies(got.level, level), "{key}: {got:?}");
    } else {
        assert_eq!(got.level, level, "{key}");
    }
    assert_eq!(got.unsupported_reason, reason, "{key}");
    if let Some(evidence) = evidence {
        assert_eq!(got.evidence, evidence, "{key}");
    }
    assert_eq!(stub.query(FeatureId(key)), got.level, "{key}");
}

#[test]
fn the_answers_follow_the_kind() {
    // 種類、作成の鍵、圧縮の鍵の期待。
    let table = [
        (RayTracingSupport::Available, USABLE, USABLE),
        (RayTracingSupport::WithoutCompaction, USABLE, NOT_SUPPORTED),
        (
            RayTracingSupport::NotSupported,
            NOT_SUPPORTED_BY_API,
            NOT_SUPPORTED_BY_API,
        ),
        (RayTracingSupport::NotEnabled, USABLE, USABLE),
        (RayTracingSupport::SameGpuVulkan, SAME_GPU, SAME_GPU),
    ];
    for (support, creation, compaction) in table {
        let stub = StubRayTracing::new(BackendKind::Vulkan, support, DEVICE_ID);
        for key in CREATION_KEYS {
            check_key(&stub, key, creation);
        }
        for key in COMPACTION_KEYS {
            check_key(&stub, key, compaction);
        }
        check_key(&stub, ADDRESS_KEY, NOT_SUPPORTED);
        let limits = stub.limits();
        assert_eq!(limits.max_buffer_bytes, 0);
        assert_eq!(limits.max_dispatch_dims, [0, 0, 0]);
        assert_eq!(limits.max_texture_size, 0);
        assert_eq!(
            stub.query_ex(FeatureId("feature:none")),
            UNLISTED_FEATURE_QUERY
        );
    }
}

#[test]
fn creation_is_refused_without_side_effects() {
    for (support, backend) in REFUSING {
        let stub = StubRayTracing::new(backend, support, DEVICE_ID);
        let mut calls = 0;
        for _ in 0..2 {
            let blas = stub.create_blas(true, || {
                calls += 1;
                Ok(())
            });
            assert_eq!(
                blas.unwrap_err(),
                ContractError::Unsupported {
                    op: "create_blas",
                    backend
                }
            );
            let tlas = stub.create_tlas(1, || {
                calls += 1;
                Ok(())
            });
            assert_eq!(
                tlas.unwrap_err(),
                ContractError::Unsupported {
                    op: "create_tlas",
                    backend
                }
            );
        }
        assert_eq!(calls, 0, "{support:?}");
        assert_eq!(stub.created_count(), 0, "{support:?}");
    }
}

fn bad_arguments() -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument("bad".to_string()))
}

/// BLAS の作成が `blas`、TLAS の作成が `tlas` を返し、何も残さないことを確かめる。
fn refused_with(stub: &StubRayTracing, blas: &ContractError, tlas: &ContractError) {
    assert_eq!(&stub.create_blas(false, bad_arguments).unwrap_err(), blas);
    assert_eq!(&stub.create_tlas(1, bad_arguments).unwrap_err(), tlas);
    assert_eq!(stub.created_count(), 0);
}

#[test]
fn the_first_failing_check_wins() {
    let unsupported = |op| ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    };
    let absent = StubRayTracing::new(
        BackendKind::Metal,
        RayTracingSupport::NotSupported,
        DEVICE_ID,
    );
    refused_with(
        &absent,
        &unsupported("create_blas"),
        &unsupported("create_tlas"),
    );

    inject(
        Some(&absent),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .unwrap();
    let lost = ContractError::DeviceLost { generation: 1 };
    refused_with(&absent, &lost, &lost);

    let invalid = bad_arguments().unwrap_err();
    let stub = available();
    refused_with(&stub, &invalid, &invalid);
    // 失敗した作成は識別子を進めない。
    let next = stub.create_blas(false, || Ok(())).unwrap();
    assert_eq!(next.__backend_id(), 1);
}

#[test]
fn a_lost_device_refuses_every_kind_before_the_arguments() {
    let lost = ContractError::DeviceLost { generation: 1 };
    for support in [
        RayTracingSupport::Available,
        RayTracingSupport::WithoutCompaction,
    ] {
        let stub = StubRayTracing::new(BackendKind::Metal, support, DEVICE_ID);
        let _blas = stub.create_blas(false, || Ok(())).unwrap();
        inject(
            Some(&stub),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .unwrap();
        let mut calls = 0;
        let blas = stub.create_blas(false, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(blas.unwrap_err(), lost, "{support:?}");
        let tlas = stub.create_tlas(1, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(tlas.unwrap_err(), lost, "{support:?}");
        assert_eq!(calls, 0, "{support:?}");
        // 失われる前に作った 1 つは、数えに残る。
        assert_eq!(stub.created_count(), 1, "{support:?}");
    }
    for (support, backend) in REFUSING {
        let stub = StubRayTracing::new(backend, support, DEVICE_ID);
        inject(
            Some(&stub),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .unwrap();
        refused_with(&stub, &lost, &lost);
    }
}

fn query_failed() -> StubRayTracing {
    StubRayTracing::new(
        BackendKind::Metal,
        RayTracingSupport::QueryFailed,
        DEVICE_ID,
    )
}

fn insufficient(key: &'static str) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature: FeatureId(key),
        required: CapabilityLevel::S2,
        actual: CapabilityLevel::S0,
    }
}

#[test]
fn a_failed_capability_query_answers_s0_for_every_key() {
    let stub = query_failed();
    for key in CREATION_KEYS
        .into_iter()
        .chain(COMPACTION_KEYS)
        .chain([ADDRESS_KEY])
    {
        let got = stub.query_ex(FeatureId(key));
        assert_eq!(got.level, CapabilityLevel::S0, "{key}");
        assert_eq!(got.unsupported_reason, None, "{key}");
        assert_eq!(got.evidence, None, "{key}");
        assert_eq!(stub.query(FeatureId(key)), CapabilityLevel::S0, "{key}");
    }
    assert_eq!(
        stub.query_ex(FeatureId("feature:none")),
        UNLISTED_FEATURE_QUERY
    );
}

#[test]
fn a_failed_capability_query_refuses_creation_without_side_effects() {
    let stub = query_failed();
    let mut calls = 0;
    for round in 1..=2 {
        let blas = stub.create_blas(true, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(
            blas.unwrap_err(),
            insufficient("api:wgpu/src/api/device.rs:create_blas:754")
        );
        assert_eq!(calls, 2 * round - 1);
        let tlas = stub.create_tlas(1, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(
            tlas.unwrap_err(),
            insufficient("api:wgpu/src/api/device.rs:create_tlas:777")
        );
        assert_eq!(calls, 2 * round);
    }
    assert_eq!(stub.created_count(), 0);
}

#[test]
fn a_failed_capability_query_is_reported_after_the_arguments() {
    let stub = query_failed();
    let invalid = bad_arguments().unwrap_err();
    refused_with(&stub, &invalid, &invalid);
    inject(
        Some(&stub),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .unwrap();
    let lost = ContractError::DeviceLost { generation: 1 };
    let mut calls = 0;
    let blas = stub.create_blas(true, || {
        calls += 1;
        bad_arguments()
    });
    assert_eq!(blas.unwrap_err(), lost);
    let tlas = stub.create_tlas(1, || {
        calls += 1;
        bad_arguments()
    });
    assert_eq!(tlas.unwrap_err(), lost);
    assert_eq!(calls, 0);
}

/// 準備と問合せの両方が同じエラーを返し、callback は 1 回だけ呼ばれることを確かめる。
fn compaction_refused_with(
    stub: &StubRayTracing,
    blas: &BlasHandle,
    expected: impl Fn(&ContractError) -> bool,
) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    stub.prepare_compaction(
        blas,
        Box::new(move |result| record.lock().unwrap().push(result)),
    );
    stub.poll();
    let seen = seen.lock().unwrap().clone();
    assert!(
        matches!(seen.as_slice(), [Err(error)] if expected(error)),
        "{seen:?}"
    );
    let ready = stub.ready_for_compaction(blas);
    assert!(matches!(&ready, Err(error) if expected(error)), "{ready:?}");
}

#[test]
fn a_failed_capability_query_checks_compaction_handles_first() {
    let stub = query_failed();
    let unknown = BlasHandle::__backend_new(1, 1, DEVICE_ID);
    let other_device = BlasHandle::__backend_new(1, 1, DEVICE_ID + 1);
    compaction_refused_with(&stub, &unknown, |e| {
        matches!(e, ContractError::InvalidArgument(_))
    });
    compaction_refused_with(&stub, &other_device, |e| {
        *e == ContractError::DeviceMismatch
    });
    inject(
        Some(&stub),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .unwrap();
    compaction_refused_with(&stub, &other_device, |e| {
        *e == ContractError::DeviceLost { generation: 1 }
    });
}
