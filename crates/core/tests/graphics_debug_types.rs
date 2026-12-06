//! feature `graphics` の描画パスのデバッグ用のマーカーとグループの 3 操作の引数と戻り値の型と、
//! `check_debug_label`・`check_query_index`・`occlusion_offset` の型と境界の入力を、
//! 公開のパスだけで外の crate から確かめる統合テスト（TASK-840）。

// 引数と戻り値の型を `fn` ポインタの型として書き下すこと自体が試験の目的なので、複雑さの警告は許す。
#![allow(clippy::type_complexity)]

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    GraphicsOps, RenderEncoder, check_debug_label, check_query_index, occlusion_offset,
};

#[test]
fn debug_op_signatures_have_listed_types() {
    let _: fn(&dyn GraphicsOps, &mut RenderEncoder, &str) -> Result<(), ContractError> =
        |g, e, l| g.insert_debug_marker(e, l);
    let _: fn(&dyn GraphicsOps, &mut RenderEncoder, &str) -> Result<(), ContractError> =
        |g, e, l| g.push_debug_group(e, l);
    let _: fn(&dyn GraphicsOps, &mut RenderEncoder) -> Result<(), ContractError> =
        |g, e| g.pop_debug_group(e);
}

#[test]
fn debug_pure_fn_signatures_have_listed_types() {
    let _: fn(&str) -> Result<(), ContractError> = check_debug_label;
    let _: fn(u32, u32) -> Result<(), ContractError> = check_query_index;
    let _: fn(u32, u64) -> Result<u64, ContractError> = occlusion_offset;
}

fn rejected<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(s)) if !s.is_empty())
}

#[test]
fn query_pure_fns_boundary_inputs() {
    assert!(rejected(check_query_index(0, 0)));
    assert!(check_query_index(1, 0).is_ok());
    assert!(check_query_index(4, 3).is_ok());
    assert!(rejected(check_query_index(4, 4)));
    assert!(check_query_index(u32::MAX, u32::MAX - 1).is_ok());
    assert!(rejected(check_query_index(u32::MAX, u32::MAX)));

    let top = 8 * u64::from(u32::MAX);
    assert_eq!(occlusion_offset(0, 0).unwrap(), 0);
    assert!(rejected(occlusion_offset(1, 7)));
    assert_eq!(occlusion_offset(1, 8).unwrap(), 8);
    assert_eq!(occlusion_offset(4096, 8 * 4096).unwrap(), 32768);
    assert_eq!(occlusion_offset(u32::MAX, top).unwrap(), top);
    assert!(rejected(occlusion_offset(u32::MAX, top - 1)));
    assert_eq!(occlusion_offset(0, u64::MAX).unwrap(), 0);
}
