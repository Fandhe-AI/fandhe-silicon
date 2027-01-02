//! feature `test-support` と `graphics` の試験用の device で、描画パスのタイムスタンプの書き込みと
//! パイプライン統計の開始の 2 操作の返しを公開のパスだけで確かめる統合テスト（TASK-840）。
//!
//! `backend` は `BackendKind::Vulkan`、所有形態は `DeviceOwnership::ProductIndependent` に固定する。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineStatisticsFlags;
use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat, RenderEncoder};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

type OpResults = Vec<(&'static str, Result<(), ContractError>)>;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn target(d: &dyn Device) -> RenderTargetHandle {
    d.graphics()
        .expect("graphics")
        .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
        .expect("target")
}

fn timestamp_set(d: &dyn Device) -> QuerySetHandle {
    d.query_sets()
        .expect("query sets")
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4))
        .expect("set")
}

/// 2 操作を 1 回ずつ呼び、（操作名, 結果）を返す。
fn call_query_ops(
    g: &dyn GraphicsOps,
    enc: &mut RenderEncoder,
    set: &QuerySetHandle,
    index: u32,
) -> OpResults {
    vec![
        ("write_timestamp", g.write_timestamp(enc, set, index)),
        (
            "begin_pipeline_statistics_query",
            g.begin_pipeline_statistics_query(enc, set, index),
        ),
    ]
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn write_timestamp_accepts_once_per_index() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let set = timestamp_set(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    assert_eq!(g.write_timestamp(&mut enc, &set, 0), Ok(()));
    assert_eq!(g.write_timestamp(&mut enc, &set, 1), Ok(()));
    assert!(is_invalid(&g.write_timestamp(&mut enc, &set, 0)));
    assert!(is_invalid(&g.write_timestamp(&mut enc, &set, 4)));
    assert_eq!(g.write_timestamp(&mut enc, &set, 2), Ok(()));
}

#[test]
fn stub_device_does_not_create_non_timestamp_sets() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    for ty in [
        QueryType::Occlusion,
        QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
    ] {
        let r = d
            .query_sets()
            .expect("query sets")
            .create_query_set(&QuerySetDescriptor::new(ty, 4));
        assert!(
            matches!(r, Err(ContractError::Unsupported { .. })),
            "{ty:?}"
        );
    }
    let set = timestamp_set(d.as_ref());
    assert_eq!(g.write_timestamp(&mut enc, &set, 3), Ok(()));
}

#[test]
fn write_timestamp_rejects_foreign_and_destroyed_sets() {
    let a = device();
    let b = device();
    let ga = a.graphics().expect("graphics");
    let t = target(a.as_ref());
    let mut enc = ga.create_render_encoder(&t);

    let foreign = timestamp_set(b.as_ref());
    assert_eq!(
        ga.write_timestamp(&mut enc, &foreign, 0),
        Err(ContractError::DeviceMismatch)
    );

    let set = timestamp_set(a.as_ref());
    // `QuerySetHandle` は複製できないので、同じ値を組み立て直して破棄後の使用を試す。
    let copy = QuerySetHandle::__backend_new(
        set.__backend_generation(),
        set.__backend_id(),
        set.__backend_device_id(),
        set.ty(),
        set.count(),
    );
    a.query_sets().expect("query sets").destroy(set);
    assert!(is_invalid(&ga.write_timestamp(&mut enc, &copy, 0)));
}

#[test]
fn query_ops_reject_other_device_encoder() {
    let a = device();
    let b = device();
    let ga = a.graphics().expect("graphics");
    let foreign_target = target(b.as_ref());
    let mut enc = ga.create_render_encoder(&foreign_target);
    let set = timestamp_set(a.as_ref());
    for (name, r) in call_query_ops(ga, &mut enc, &set, 0) {
        assert_eq!(r, Err(ContractError::DeviceMismatch), "{name}");
    }
}

#[test]
fn query_ops_reject_destroyed_target_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let set = timestamp_set(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    g.destroy_offscreen_target(t);
    let results = call_query_ops(g, &mut enc, &set, 0);
    for (name, r) in &results {
        assert!(is_invalid(r), "{name}");
    }
    assert_eq!(results[0].1, results[1].1);
}

#[test]
fn begin_pipeline_statistics_query_is_unsupported() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let set = timestamp_set(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    match g.begin_pipeline_statistics_query(&mut enc, &set, 0) {
        Err(ContractError::Unsupported { op, .. }) => {
            assert_eq!(op, "begin_pipeline_statistics_query");
        }
        other => panic!("unexpected: {other:?}"),
    }
    // 組の添字が範囲外でも、返しは同じ種類。
    assert!(matches!(
        g.begin_pipeline_statistics_query(&mut enc, &set, 99),
        Err(ContractError::Unsupported { .. })
    ));
}

#[test]
fn write_timestamp_does_not_consume_encoder_and_submit_checks_sets() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let set = timestamp_set(d.as_ref());

    let mut enc = g.create_render_encoder(&t);
    assert_eq!(g.write_timestamp(&mut enc, &set, 0), Ok(()));
    assert!(g.submit_render(enc, &[]).is_ok());

    let mut enc2 = g.create_render_encoder(&t);
    assert_eq!(g.write_timestamp(&mut enc2, &set, 1), Ok(()));
    d.query_sets().expect("query sets").destroy(set);
    assert!(is_invalid(&g.submit_render(enc2, &[])));
}

#[test]
fn query_counts_are_independent_per_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let set = timestamp_set(d.as_ref());
    let mut a = g.create_render_encoder(&t);
    let mut b = g.create_render_encoder(&t);
    assert_eq!(g.write_timestamp(&mut a, &set, 0), Ok(()));
    assert_eq!(g.write_timestamp(&mut b, &set, 0), Ok(()));
    assert!(is_invalid(&g.write_timestamp(&mut a, &set, 0)));
}
