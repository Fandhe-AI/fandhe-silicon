//! 問合せの組の記述子・種類・handle の値を別の crate から固定する公開テスト（TASK-609）。

use fandhe_silicon_core::execution::PipelineStatisticsFlags;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};

#[test]
fn descriptor_new_has_no_label_and_fields_are_writable() {
    let mut d = QuerySetDescriptor::new(QueryType::Occlusion, 4);
    assert_eq!(d.label, None);
    assert_eq!(d.ty, QueryType::Occlusion);
    assert_eq!(d.count, 4);
    d.label = Some("q");
    d.count = 9;
    assert_eq!(d.label, Some("q"));
    assert_eq!(d.count, 9);
    assert_eq!(d.clone(), d);
}

#[test]
fn query_types_are_distinct_and_matching_needs_a_wildcard() {
    let all = [
        QueryType::Timestamp,
        QueryType::Occlusion,
        QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
    ];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
    }
    let name = |t: QueryType| match t {
        QueryType::Timestamp => "timestamp",
        _ => "other",
    };
    assert_eq!(name(QueryType::Timestamp), "timestamp");
    assert_eq!(
        name(QueryType::PipelineStatistics(
            PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS
        )),
        "other"
    );
}

#[test]
fn handle_round_trips_values_for_each_type() {
    for (ty, count) in [
        (QueryType::Timestamp, 1),
        (QueryType::Occlusion, 17),
        (
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
            4096,
        ),
    ] {
        let h = QuerySetHandle::__backend_new(5, 3, 2, ty, count);
        assert_eq!(h.ty(), ty);
        assert_eq!(h.count(), count);
        assert_eq!(h.__backend_generation(), 5);
        assert_eq!(h.__backend_id(), 3);
        assert_eq!(h.__backend_device_id(), 2);
    }
}
