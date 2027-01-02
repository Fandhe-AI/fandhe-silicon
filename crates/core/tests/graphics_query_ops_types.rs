//! feature `graphics` の描画パスのタイムスタンプの書き込みとパイプライン統計の開始の 2 操作の
//! 引数と戻り値の型と、`check_query_use` の型と境界の入力を、公開のパスだけで外の crate から
//! 確かめる統合テスト（TASK-840）。

// 引数と戻り値の型を `fn` ポインタの型として書き下すこと自体が試験の目的なので、複雑さの警告は許す。
#![allow(clippy::type_complexity)]

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineStatisticsFlags;
use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder, check_query_use};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};

#[test]
fn query_op_signatures_have_listed_types() {
    let _: fn(
        &dyn GraphicsOps,
        &mut RenderEncoder,
        &QuerySetHandle,
        u32,
    ) -> Result<(), ContractError> = |g, e, q, i| g.write_timestamp(e, q, i);
    let _: fn(
        &dyn GraphicsOps,
        &mut RenderEncoder,
        &QuerySetHandle,
        u32,
    ) -> Result<(), ContractError> = |g, e, q, i| g.begin_pipeline_statistics_query(e, q, i);
}

#[test]
fn query_use_fn_signature_has_listed_type() {
    let _: fn(&QuerySetHandle, QueryType, u32) -> Result<(), ContractError> = check_query_use;
}

fn rejected<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(s)) if !s.is_empty())
}

fn set(ty: QueryType, count: u32) -> QuerySetHandle {
    QuerySetHandle::__backend_new(1, 1, 1, ty, count)
}

#[test]
fn check_query_use_boundary_inputs() {
    let ts = set(QueryType::Timestamp, 4);
    assert!(rejected(check_query_use(
        &ts,
        QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
        0
    )));
    assert!(rejected(check_query_use(&ts, QueryType::Occlusion, 0)));
    assert!(check_query_use(&ts, QueryType::Timestamp, 3).is_ok());
    assert!(rejected(check_query_use(&ts, QueryType::Timestamp, 4)));
    assert!(rejected(check_query_use(&ts, QueryType::Occlusion, 4)));

    let empty = set(QueryType::Timestamp, 0);
    assert!(rejected(check_query_use(&empty, QueryType::Timestamp, 0)));

    let big = set(QueryType::Timestamp, u32::MAX);
    assert!(check_query_use(&big, QueryType::Timestamp, u32::MAX - 1).is_ok());
    assert!(rejected(check_query_use(
        &big,
        QueryType::Timestamp,
        u32::MAX
    )));
}
