//! 種類から問合せ 1 つの大きさを返す `query_stride` と、問合せの組の指定を照らす `validate_query_set_desc` を公開のパスから確かめる（TASK-1877）。
//!
//! フラグの組はビット列の番号で全部作り、期待は試験の中でそのビット列から数える。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    PipelineStatisticsFlags, query_stride, validate_query_resolve, validate_query_set_desc,
};
use fandhe_silicon_core::query_set::QueryType;

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];

/// 5 ビットの番号 `mask` の立っているビットに当たるフラグを集めた組。
fn flags_of(mask: u8) -> PipelineStatisticsFlags {
    let all = [
        PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS,
        PipelineStatisticsFlags::CLIPPER_INVOCATIONS,
        PipelineStatisticsFlags::CLIPPER_PRIMITIVES_OUT,
        PipelineStatisticsFlags::FRAGMENT_SHADER_INVOCATIONS,
        PipelineStatisticsFlags::COMPUTE_SHADER_INVOCATIONS,
    ];
    let mut flags = PipelineStatisticsFlags::empty();
    for (j, f) in all.into_iter().enumerate() {
        if mask & (1 << j) != 0 {
            flags |= f;
        }
    }
    flags
}

fn statistics(mask: u8) -> QueryType {
    QueryType::PipelineStatistics(flags_of(mask))
}

fn unsupported(backend: BackendKind) -> Result<(), ContractError> {
    Err(ContractError::Unsupported {
        op: "create_query_set",
        backend,
    })
}

fn is_invalid(r: &Result<(), ContractError>, head: &str) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(head))
}

#[test]
fn stride_follows_the_query_type() {
    assert_eq!(query_stride(QueryType::Timestamp), 8);
    assert_eq!(query_stride(QueryType::Occlusion), 8);
    assert_eq!(query_stride(statistics(0)), 0);
    for mask in 1u8..32 {
        let want = u64::from(mask.count_ones()) * 8;
        assert_eq!(query_stride(statistics(mask)), want, "mask {mask}");
    }
}

#[test]
fn every_requested_and_supported_pair_is_classified() {
    for backend in BACKENDS {
        for requested in 0u8..32 {
            for supported in 0u8..32 {
                let r =
                    validate_query_set_desc(statistics(requested), 4, flags_of(supported), backend);
                let context = format!("requested {requested} supported {supported}: {r:?}");
                if requested & !supported != 0 {
                    assert_eq!(r, unsupported(backend), "{context}");
                } else if requested == 0 {
                    assert!(is_invalid(&r, "pipeline statistics flags"), "{context}");
                } else {
                    assert_eq!(r, Ok(()), "{context}");
                }
            }
        }
    }
}

#[test]
fn flags_are_checked_before_the_count() {
    let backend = BackendKind::Vulkan;
    for count in [0, 4097, u32::MAX] {
        let r = validate_query_set_desc(statistics(0b11), count, flags_of(0b01), backend);
        assert_eq!(r, unsupported(backend), "count {count}");
        let r = validate_query_set_desc(statistics(0), count, flags_of(0), backend);
        assert!(
            is_invalid(&r, "pipeline statistics flags"),
            "count {count}: {r:?}"
        );
    }
}

#[test]
fn count_is_checked_for_every_type() {
    let backend = BackendKind::Metal;
    // タイムスタンプと遮蔽は、対応の組が空でも個数だけで決まる。
    for (ty, supported) in [
        (QueryType::Timestamp, 0),
        (QueryType::Occlusion, 0),
        (statistics(0b11111), 0b11111),
    ] {
        for count in [1, 4096] {
            let r = validate_query_set_desc(ty, count, flags_of(supported), backend);
            assert_eq!(r, Ok(()), "{ty:?} {count}");
        }
        for count in [0, 4097, u32::MAX] {
            let r = validate_query_set_desc(ty, count, flags_of(supported), backend);
            assert!(is_invalid(&r, "query set count"), "{ty:?} {count}: {r:?}");
        }
    }
}

#[test]
fn stride_gives_the_resolve_size() {
    for mask in 1u8..32 {
        let bytes = validate_query_resolve(4, query_stride(statistics(mask)), 0, 4, 4096, 0);
        assert_eq!(
            bytes,
            Ok(u64::from(mask.count_ones()) * 8 * 4),
            "mask {mask}"
        );
    }
    let empty = validate_query_resolve(4, query_stride(statistics(0)), 0, 4, 4096, 0);
    assert!(
        matches!(&empty, Err(ContractError::InvalidArgument(m)) if m.starts_with("query resolve stride")),
        "{empty:?}"
    );
}
