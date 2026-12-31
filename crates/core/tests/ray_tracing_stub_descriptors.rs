//! 作成と構築の記述の検査を、加速構造のスタブの上で確かめる統合テスト（TASK-2085）。
//!
//! 入力の表は検査だけの試験と同じ `common/` のもの。期待は値のリテラルで書く。

use std::collections::BTreeMap;

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::ray_tracing::{RayTracingSupport, StubRayTracing};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, AccelerationStructureUpdateMode as Mode, BlasCountLimits,
    BlasHandle, CreateBlasDescriptor, CreateTlasDescriptor, Tlas, TlasInstance, check_create_blas,
    check_create_tlas, check_tlas_instances,
};

#[path = "common/ray_tracing_build_rows.rs"]
mod ray_tracing_build_rows;
#[path = "common/ray_tracing_create_rows.rs"]
mod ray_tracing_create_rows;

use ray_tracing_build_rows as build;
use ray_tracing_create_rows as create;

const DEVICE_ID: u64 = 7;
const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

fn stub_of(support: RayTracingSupport) -> StubRayTracing {
    StubRayTracing::new(BackendKind::Metal, support, DEVICE_ID)
}

fn available() -> StubRayTracing {
    stub_of(RayTracingSupport::Available)
}

#[track_caller]
fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>, name: &str) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{name}: {result:?}"
    );
}

/// 記述の検査をつないで BLAS を作る。
fn create_blas(stub: &StubRayTracing, row: &create::BlasRow) -> Result<BlasHandle, ContractError> {
    stub.create_blas(row.flags.contains(F::ALLOW_COMPACTION), || row.check())
}

/// 記述の検査をつないで TLAS を作る。
fn create_tlas(stub: &StubRayTracing, row: &create::TlasRow) -> Result<Tlas, ContractError> {
    stub.create_tlas(row.max_instances, || row.check())
}

fn lose(stub: &StubRayTracing) {
    inject(Some(stub), HookFault::DeviceLost(DeviceLostReason::Unknown)).unwrap();
}

/// 構築を投入して終わらせ、圧縮の準備を完了させる。
fn prepared(stub: &StubRayTracing, blas: &BlasHandle) {
    stub.submit_build(blas).unwrap();
    stub.end_build(blas, Ok(64)).unwrap();
    stub.prepare_compaction(blas, Box::new(|_| {}));
    assert_eq!(stub.ready_for_compaction(blas), Ok(true));
}

#[test]
fn refused_blas_descriptors_leave_the_stub_unchanged() {
    let rows: Vec<create::BlasRow> = [
        create::flags_and_update_mode_rows(),
        create::geometry_shape_rows(),
        create::vertex_return_rows(),
        create::count_limit_rows(),
        create::large_count_rows(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let stub = available();
    let good = create::row("good", create::tris(&[create::tri(3)]), true);
    for row in &rows {
        let before = stub.created_count();
        let result = create_blas(&stub, row);
        if row.ok {
            assert!(result.is_ok(), "{}: {result:?}", row.name);
            assert_eq!(stub.created_count(), before + 1, "{}", row.name);
        } else {
            assert_invalid(result, &row.name);
            assert_eq!(stub.created_count(), before, "{}", row.name);
            assert!(create_blas(&stub, &good).is_ok(), "{}", row.name);
        }
    }
}

#[test]
fn refused_tlas_descriptors_leave_the_stub_unchanged() {
    let stub = available();
    let good = CreateTlasDescriptor {
        label: None,
        flags: F::empty(),
        update_mode: Mode::Build,
        max_instances: 1,
    };
    for row in create::tlas_rows() {
        let before = stub.created_count();
        if row.ok {
            // 通る行の大きい最大数は、槽を確保させない。検査だけの試験が流す。
            if row.max_instances <= 8 {
                assert!(create_tlas(&stub, &row).is_ok(), "{}", row.name);
                assert_eq!(stub.created_count(), before + 1, "{}", row.name);
            }
        } else {
            assert_invalid(create_tlas(&stub, &row), row.name);
            assert_eq!(stub.created_count(), before, "{}", row.name);
            let next = stub.create_tlas(1, || check_create_tlas(&good, 1));
            assert!(next.is_ok(), "{}", row.name);
        }
    }
}

#[test]
fn refused_builds_keep_the_preparation() {
    let rows: Vec<build::BuildRow> = [
        build::base_rows(),
        build::triangle_count_rows(),
        build::triangle_attribute_rows(),
        build::transform_presence_rows(),
        build::aabb_creation_rows(),
        build::kind_and_count_rows(),
        build::usage_rows(),
        build::vertex_range_rows(),
        build::stride_rows(),
        build::index_range_rows(),
        build::transform_alignment_rows(),
        build::aabb_range_rows(),
        build::whole_build_rows(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let good = build::base_rows().remove(0);
    for row in rows {
        let stub = available();
        // 項目が 2 つ以上の行は、項目の数だけ BLAS を作る。
        let count = row.created.len().max(row.given.len());
        let blases: Vec<BlasHandle> = (0..count)
            .map(|_| stub.create_blas(true, || Ok(())).unwrap())
            .collect();
        for blas in &blases {
            prepared(&stub, blas);
        }
        let submit = |row: &build::BuildRow| {
            stub.submit_build_with(&blases[0], || {
                build::check(&row.created, &row.given, &blases)
            })
        };
        if row.ok {
            assert_eq!(submit(&row), Ok(()), "{}", row.name);
            assert_eq!(
                stub.ready_for_compaction(&blases[0]),
                Ok(false),
                "{}",
                row.name
            );
        } else {
            assert_invalid(submit(&row), &row.name);
            for blas in &blases {
                assert_eq!(stub.ready_for_compaction(blas), Ok(true), "{}", row.name);
            }
            // 構築の番号が進んでいないので、終わらせる構築は無い。
            assert_invalid(stub.end_build(&blases[0], Ok(1)), &row.name);
            assert_eq!(submit(&good), Ok(()), "{}", row.name);
        }
    }
}

#[test]
fn the_argument_check_runs_once_outside_the_lock() {
    let stub = available();
    let blas = stub.create_blas(false, || Ok(())).unwrap();
    let mut calls = 0;
    // `created_count` は錠を取る。錠を持ったまま呼ばれると、ここから戻らない。
    let result = stub.submit_build_with(&blas, || {
        calls += 1;
        assert_eq!(stub.created_count(), 1);
        Ok(())
    });
    assert_eq!(result, Ok(()));
    assert_eq!(calls, 1);
    assert_eq!(stub.end_build(&blas, Ok(64)), Ok(()));
}

#[test]
fn a_blas_freed_during_the_argument_check_is_unknown() {
    let stub = available();
    let blas = stub.create_blas(false, || Ok(())).unwrap();
    let copy = BlasHandle::__backend_new(
        blas.__backend_generation(),
        blas.__backend_id(),
        blas.__backend_device_id(),
    );
    let result = stub.submit_build_with(&blas, || {
        stub.free_blas(copy);
        Ok(())
    });
    assert_invalid(result, "freed");
    assert_eq!(stub.created_count(), 0);
}

#[test]
fn the_argument_check_is_not_called_before_the_entry_checks_pass() {
    let refused = |stub: &StubRayTracing, blas: &BlasHandle| {
        let mut calls = 0;
        let result = stub.submit_build_with(blas, || {
            calls += 1;
            Ok(())
        });
        assert_eq!(calls, 0);
        result.unwrap_err()
    };
    let unknown = BlasHandle::__backend_new(1, 1, DEVICE_ID);
    for support in [
        RayTracingSupport::NotSupported,
        RayTracingSupport::NotEnabled,
        RayTracingSupport::SameGpuVulkan,
    ] {
        let stub = stub_of(support);
        assert_eq!(
            refused(&stub, &unknown),
            ContractError::Unsupported {
                op: "submit_build",
                backend: BackendKind::Metal,
            }
        );
    }

    let stub = available();
    let blas = stub.create_blas(false, || Ok(())).unwrap();
    let other_device = BlasHandle::__backend_new(1, blas.__backend_id(), DEVICE_ID + 1);
    assert_eq!(refused(&stub, &other_device), ContractError::DeviceMismatch);
    let missing = BlasHandle::__backend_new(1, blas.__backend_id() + 1, DEVICE_ID);
    assert_invalid::<()>(Err(refused(&stub, &missing)), "unknown");
    lose(&stub);
    assert_eq!(
        refused(&stub, &blas),
        ContractError::DeviceLost { generation: 1 }
    );
}

#[test]
fn a_bad_descriptor_is_reported_before_a_missing_capability() {
    let stub = stub_of(RayTracingSupport::QueryFailed);
    let bad = create::row("bad", create::tris(&[]), false);
    let good = create::row("good", create::tris(&[create::tri(3)]), true);
    assert_invalid(create_blas(&stub, &bad), "blas");
    assert_eq!(
        create_blas(&stub, &good).unwrap_err(),
        ContractError::CapabilityInsufficient {
            feature: FeatureId("api:wgpu/src/api/device.rs:create_blas:754"),
            required: CapabilityLevel::S2,
            actual: CapabilityLevel::S0,
        }
    );
    assert_eq!(stub.created_count(), 0);
}

#[test]
fn a_blas_without_the_compaction_flag_cannot_be_prepared() {
    for (flags, allowed) in [(F::empty(), false), (F::ALLOW_COMPACTION, true)] {
        let stub = available();
        let row = create::row("blas", create::tris(&[create::tri(3)]), true).flags(flags);
        let blas = create_blas(&stub, &row).unwrap();
        stub.submit_build(&blas).unwrap();
        stub.end_build(&blas, Ok(64)).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        stub.prepare_compaction(&blas, Box::new(move |result| send.send(result).unwrap()));
        let result = receive.try_recv().unwrap();
        if allowed {
            assert_eq!(result, Ok(()));
        } else {
            assert_invalid(result, "not allowed");
        }
        assert_eq!(stub.ready_for_compaction(&blas), Ok(allowed));
    }
}

#[test]
fn a_slot_at_the_largest_count_does_not_exist() {
    let stub = available();
    let desc = CreateTlasDescriptor {
        label: None,
        flags: F::empty(),
        update_mode: Mode::Build,
        max_instances: 4,
    };
    let mut tlas = stub
        .create_tlas(desc.max_instances, || check_create_tlas(&desc, 4))
        .unwrap();
    assert!(tlas.get_mut_single(4).is_none());
    assert!(tlas.get_mut_single(3).is_some());
}

#[test]
fn instances_of_stub_blases_are_checked() {
    let stub = available();
    let return_flag = F::ALLOW_RAY_HIT_VERTEX_RETURN;
    let mut recorded: BTreeMap<u64, F> = BTreeMap::new();
    let mut make = |flags: F| {
        let desc = CreateBlasDescriptor {
            label: None,
            flags,
            update_mode: Mode::Build,
        };
        let limits = BlasCountLimits {
            max_geometry_count: 1,
            max_primitive_count: 1,
        };
        let sizes = create::tris(&[create::tri(3)]);
        let blas = stub
            .create_blas(false, || check_create_blas(&desc, &sizes, &limits))
            .unwrap();
        recorded.insert(blas.__backend_id(), flags);
        blas
    };
    let plain = make(F::empty());
    let returning = make(return_flag);

    let check = |tlas_flags: F, instance: TlasInstance| {
        let mut tlas = stub.create_tlas(2, || Ok(())).unwrap();
        *tlas.get_mut_single(1).unwrap() = Some(instance);
        check_tlas_instances(tlas_flags, tlas.get(), |i| {
            Ok(recorded[&i.__backend_blas_id()])
        })
    };
    let instance = |blas: &BlasHandle| TlasInstance::new(blas, IDENTITY, 0, 0xff);

    assert_eq!(check(return_flag, instance(&returning)), Ok(()));
    assert_invalid(check(return_flag, instance(&plain)), "vertex return");
    let mut custom = instance(&plain);
    custom.custom_data = 1 << 24;
    assert_invalid(check(F::empty(), custom), "custom data");
    let mut transform = instance(&plain);
    transform.transform[0] = f32::NAN;
    assert_invalid(check(F::empty(), transform), "transform");
}

#[test]
fn a_refused_submission_keeps_the_wait_and_drives_the_others() {
    let stub = available();
    let first = stub.create_blas(true, || Ok(())).unwrap();
    let second = stub.create_blas(true, || Ok(())).unwrap();
    let prepare = |blas: &BlasHandle| {
        let (send, receive) = std::sync::mpsc::channel();
        stub.prepare_compaction(blas, Box::new(move |result| send.send(result).unwrap()));
        receive
    };
    stub.submit_build(&first).unwrap();
    let first_answer = prepare(&first);
    stub.submit_build(&second).unwrap();
    let second_answer = prepare(&second);
    // 終わりを起こしただけでは callback は呼ばれない。
    stub.end_build(&second, Ok(64)).unwrap();
    assert!(second_answer.try_recv().is_err());

    let error = ContractError::InvalidArgument("refused by the caller".to_string());
    assert_eq!(
        stub.submit_build_with(&first, || Err(error.clone())),
        Err(error.clone())
    );
    assert_eq!(second_answer.try_recv(), Ok(Ok(())));
    assert!(first_answer.try_recv().is_err());

    stub.end_build(&first, Ok(64)).unwrap();
    stub.poll();
    assert_eq!(first_answer.try_recv(), Ok(Ok(())));
}

#[test]
fn a_loss_during_the_argument_check_refuses_the_build() {
    let stub = available();
    let blas = stub.create_blas(true, || Ok(())).unwrap();
    stub.submit_build(&blas).unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    stub.prepare_compaction(&blas, Box::new(move |result| send.send(result).unwrap()));
    let lost = ContractError::DeviceLost { generation: 1 };

    let result = stub.submit_build_with(&blas, || {
        lose(&stub);
        Ok(())
    });
    assert_eq!(result, Err(lost.clone()));
    assert_eq!(receive.try_recv(), Ok(Err(lost)));
    stub.poll();
    assert!(receive.try_recv().is_err());
}
