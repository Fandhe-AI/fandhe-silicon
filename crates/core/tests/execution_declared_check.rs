//! `execution` の C1・C3 の検査を外の crate から公開のパスで呼ぶ統合テスト（TASK-420 のポインタ）。
//!
//! 宣言の件数が `BindingLayout` の `slots` の件数と違う入力が `InvalidArgument`（文言の先頭 `C1`）で拒否され、
//! 件数が一致する入力は通ることを確かめる。feature なしで動く。
//! `shape` と `stride` の次元数が違う宣言が `InvalidArgument`（文言の先頭 `C3`）で拒否され、次元数をそろえた対照は通ること、
//! 戻り値の型が `Result<(), ContractError>` であることも確かめる。
//! 配列を持つ宣言から作った入力でも C1・C3 を確かめる（TASK-420 のポインタ）。

use core::num::NonZeroU32;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType, BufferBindingType,
    ShaderStageSet,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, DType, OperandSpec, validate_declared_operands,
};

/// `shape` と `stride` を受けて宣言を 1 件作る。dtype と alignment は検査に影響しない固定値。
fn spec<'a>(slot: u32, shape: &'a [u64], stride: &'a [i64]) -> OperandSpec<'a> {
    OperandSpec {
        slot,
        dtype: DType::F32,
        shape,
        stride,
        alignment: 0,
    }
}

/// 結果が `InvalidArgument` で、文言の先頭が `name` かを返す（`ContractError` は `#[non_exhaustive]` なので `matches!` で見る）。
fn is_rejected_by(r: &Result<(), ContractError>, name: &str) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(name))
}

/// 配列の有無を問わず使う束縛の種類。
fn storage() -> BindingType {
    BindingType::buffer(BufferBindingType::Storage { read_only: false })
}

/// 配列でない束縛の宣言を作る。
fn single(binding: u32) -> BindingDeclaration {
    BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, storage())
}

/// 要素の数が `count` の配列の束縛の宣言を作る。
fn array(binding: u32, count: u32) -> BindingDeclaration {
    let count = NonZeroU32::new(count).expect("non-zero");
    BindingDeclaration::array(binding, ShaderStageSet::COMPUTE, storage(), count)
}

/// 束縛の組の配置を作り、`entries()` の `binding` の番号を並べて `BindingLayout` にする。
///
/// 配列の束縛を要素の数で展開せず 1 束縛として並べる変換は、このヘルパーが行う。
/// このヘルパーを使う試験が確かめるのは、`BindGroupLayout::entries()` の保持する件数と `validate_declared_operands` の判定まで。
fn layout_of(entries: &[BindingDeclaration]) -> BindingLayout {
    let group = BindGroupLayout::__backend_new(0, &BindGroupLayoutDescriptor::new(entries));
    BindingLayout::new(group.entries().iter().map(|d| d.binding).collect())
}

/// 宣言 1 件に対し `slots` が 2 件だと C1 で拒否される（BIND-33）。
#[test]
fn c1_binding_count_mismatch_is_rejected() {
    let d = [spec(0, &[4], &[1])];
    let r = validate_declared_operands(&d, &BindingLayout::new(vec![0, 1]));
    assert!(is_rejected_by(&r, "C1"), "{r:?}");
}

/// 宣言 2 件と `slots` 2 件は件数が一致するので通る（BIND-33）。
#[test]
fn c1_binding_count_match_is_accepted() {
    let d = [spec(0, &[4], &[1]), spec(1, &[4], &[1])];
    let r = validate_declared_operands(&d, &BindingLayout::new(vec![0, 1]));
    assert!(r.is_ok(), "{r:?}");
}

// ART-93
/// 宣言 2 件（slot 0・1）に対し `slots` が 1 件だと C1 で拒否され、宣言を 1 件にそろえると通る（TASK-475 のポインタ）。
#[test]
fn c1_two_declared_for_one_slot_is_rejected() {
    let layout = BindingLayout::new(vec![0]);
    let two = [spec(0, &[4], &[1]), spec(1, &[4], &[1])];
    let rejected = validate_declared_operands(&two, &layout);
    assert!(is_rejected_by(&rejected, "C1"), "{rejected:?}");
    let accepted = validate_declared_operands(&two[..1], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
}

// COMP-98
/// 宣言 3 件（slot 0・1・2）に対し `slots` が 2 件だと C1 で拒否され、宣言を 2 件にそろえると通る（TASK-771 のポインタ）。
#[test]
fn c1_more_declared_than_slots_is_rejected() {
    let layout = BindingLayout::new(vec![0, 1]);
    let more = [
        spec(0, &[4], &[1]),
        spec(1, &[4], &[1]),
        spec(2, &[4], &[1]),
    ];
    let rejected = validate_declared_operands(&more, &layout);
    assert!(is_rejected_by(&rejected, "C1"), "{rejected:?}");
    let accepted = validate_declared_operands(&more[..2], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
}

/// `shape` 2 次元・`stride` 1 次元の宣言は C3 で拒否され、`stride` を 2 次元にそろえると通る（BIND-34）。
#[test]
fn c3_shape_stride_dimension_mismatch_is_rejected() {
    let layout = BindingLayout::new(vec![0]);
    let rejected = validate_declared_operands(&[spec(0, &[4, 4], &[1])], &layout);
    assert!(is_rejected_by(&rejected, "C3"), "{rejected:?}");
    let accepted = validate_declared_operands(&[spec(0, &[4, 4], &[4, 1])], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
}

// COMP-98
/// `shape` 1 次元・`stride` 2 次元の宣言は C3 で拒否され、`shape` を 2 次元にそろえると通る（TASK-771 のポインタ）。
#[test]
fn c3_stride_with_more_dimensions_than_shape_is_rejected() {
    let layout = BindingLayout::new(vec![0]);
    let rejected = validate_declared_operands(&[spec(0, &[4], &[1, 1])], &layout);
    assert!(is_rejected_by(&rejected, "C3"), "{rejected:?}");
    let accepted = validate_declared_operands(&[spec(0, &[4, 4], &[1, 1])], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
}

// ART-93
/// `shape` 2 次元・`stride` 3 次元の宣言は C3 で拒否され、`stride` を 2 次元にそろえると通る（TASK-475 のポインタ）。
#[test]
fn c3_three_stride_dimensions_for_two_shape_dimensions_is_rejected() {
    let layout = BindingLayout::new(vec![0]);
    let rejected = validate_declared_operands(&[spec(0, &[2, 3], &[3, 1, 1])], &layout);
    assert!(is_rejected_by(&rejected, "C3"), "{rejected:?}");
    let accepted = validate_declared_operands(&[spec(0, &[2, 3], &[3, 1])], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
}

// BIND-33
/// 要素 4 の配列の宣言 1 つに対し、引数の宣言 1 件は通り、4 件と 0 件は拒否される。
#[test]
fn c1_array_declaration_counts_as_one() {
    let layout = layout_of(&[array(0, 4)]);
    let four = [
        spec(0, &[4], &[1]),
        spec(1, &[4], &[1]),
        spec(2, &[4], &[1]),
        spec(3, &[4], &[1]),
    ];
    let accepted = validate_declared_operands(&four[..1], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
    let rejected = validate_declared_operands(&four, &layout);
    assert!(is_rejected_by(&rejected, "C1"), "{rejected:?}");
    let empty = validate_declared_operands(&[], &layout);
    assert!(is_rejected_by(&empty, "C1"), "{empty:?}");
}

// BIND-33
/// 要素 4 の配列の宣言と配列でない宣言の 2 つに対し、引数の宣言 2 件は通り、5 件は拒否される。
#[test]
fn c1_array_and_single_declarations_are_counted_per_binding() {
    let layout = layout_of(&[array(0, 4), single(1)]);
    let five = [
        spec(0, &[4], &[1]),
        spec(1, &[4], &[1]),
        spec(2, &[4], &[1]),
        spec(3, &[4], &[1]),
        spec(4, &[4], &[1]),
    ];
    let accepted = validate_declared_operands(&five[..2], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
    let rejected = validate_declared_operands(&five, &layout);
    assert!(is_rejected_by(&rejected, "C1"), "{rejected:?}");
}

// BIND-33
/// 配列でない宣言と、要素の数 1・4・`u32::MAX` の配列の宣言の結果が同じになる。
#[test]
fn c1_result_does_not_depend_on_the_element_count() {
    let two = [spec(0, &[4], &[1]), spec(1, &[4], &[1])];
    for entry in [single(0), array(0, 1), array(0, 4), array(0, u32::MAX)] {
        let layout = layout_of(core::slice::from_ref(&entry));
        let accepted = validate_declared_operands(&two[..1], &layout);
        assert!(accepted.is_ok(), "{entry:?}: {accepted:?}");
        let rejected = validate_declared_operands(&two, &layout);
        assert!(is_rejected_by(&rejected, "C1"), "{entry:?}: {rejected:?}");
    }
}

// BIND-34
/// 配列の宣言の配置でも、`shape` と `stride` の次元数がそろえば通り、違えば拒否される。
#[test]
fn c3_array_declaration_adds_no_dimension() {
    let layout = layout_of(&[array(0, 4)]);
    let accepted = validate_declared_operands(&[spec(0, &[4, 4], &[4, 1])], &layout);
    assert!(accepted.is_ok(), "{accepted:?}");
    let fewer = validate_declared_operands(&[spec(0, &[4, 4], &[1])], &layout);
    assert!(is_rejected_by(&fewer, "C3"), "{fewer:?}");
    let more = validate_declared_operands(&[spec(0, &[4, 4], &[16, 4, 1])], &layout);
    assert!(is_rejected_by(&more, "C3"), "{more:?}");
}

/// 戻り値の型が `Result<(), ContractError>` であることを署名ごとコンパイル時に固定する。
#[test]
fn declared_check_return_type_is_pinned() {
    type Signature = fn(&[OperandSpec<'_>], &BindingLayout) -> Result<(), ContractError>;
    let f: Signature = validate_declared_operands;
    let r: Result<(), ContractError> = f(&[], &BindingLayout::new(vec![]));
    assert_eq!(r, Ok(()));
}
