//! 引数の検査の export `operand_check_words` に流す名前つきの入力の表と、host での照合の試験
//! （TASK-427 のポインタ）。
//!
//! 表の行は、export を通した結果・型の値のまま 3 つの検査関数を直接呼んだ結果・手で書いた期待の
//! 3 語（`out[0]`: 宣言の検査、`out[1]`: 投入の検査、`out[2]`: 続けて呼ぶ検査）を突き合わせる。
//! 符号化と判定の ID の写しは export の実装とは別に、試験の側で持つ。

use fandhe_silicon_core::dispatch_inputs::{DISPATCH_INPUTS, DispatchInput, ExpectedCheck};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, DType, OperandBinding, OperandConstant, OperandSpec, validate_declared_operands,
    validate_dispatch_operands, validate_operands,
};

use crate::operand_check_words;

const SENTINEL: u32 = 0xAAAA_AAAA;
const ZEROS: [u8; 4096] = [0; 4096];

/// 入力の表の 1 行。容量は束縛すべてに同じ値を渡す（`None` は容量の有無 0）。
/// `uncapped_slot` の束縛だけは、`cap` に依らず容量の有無を 0 にする。
struct Row {
    name: &'static str,
    max: u64,
    layout: &'static [u32],
    declared: &'static [OperandSpec<'static>],
    bindings: &'static [OperandBinding],
    cap: Option<u64>,
    uncapped_slot: Option<u32>,
    consts: &'static [(u32, usize)],
    expected: [u32; 3],
}

impl Row {
    /// `binding` に渡す容量。
    fn cap_of(&self, binding: &OperandBinding) -> Option<u64> {
        if self.uncapped_slot == Some(binding.slot) {
            None
        } else {
            self.cap
        }
    }
}

const F: DType = DType::F32;
const U: DType = DType::U32;
const MAX: u64 = u64::MAX;

const fn s(
    slot: u32,
    dtype: DType,
    shape: &'static [u64],
    stride: &'static [i64],
    alignment: u32,
) -> OperandSpec<'static> {
    OperandSpec {
        slot,
        dtype,
        shape,
        stride,
        alignment,
    }
}

const fn b(slot: u32, offset: u64) -> OperandBinding {
    OperandBinding { slot, offset }
}

#[allow(clippy::too_many_arguments)]
const fn row(
    name: &'static str,
    max: u64,
    layout: &'static [u32],
    declared: &'static [OperandSpec<'static>],
    bindings: &'static [OperandBinding],
    cap: Option<u64>,
    consts: &'static [(u32, usize)],
    expected: [u32; 3],
) -> Row {
    Row {
        name,
        max,
        layout,
        declared,
        bindings,
        cap,
        uncapped_slot: None,
        consts,
        expected,
    }
}

/// `slot` の束縛だけ容量の有無を 0 にした行。
const fn uncapped(slot: u32, row: Row) -> Row {
    Row {
        uncapped_slot: Some(slot),
        ..row
    }
}

const C8_D: &[OperandSpec<'static>] = &[
    s(2, F, &[0], &[1], 0),
    s(0, F, &[100], &[1], 16),
    s(1, U, &[3], &[1], 0),
];
const FIXED_D: &[OperandSpec<'static>] = &[
    s(2, F, &[1], &[1], 0),
    s(0, F, &[100], &[1], 16),
    s(1, U, &[3], &[1], 0),
];
const DUP_D: &[OperandSpec<'static>] = &[
    s(0, F, &[1], &[1], 0),
    s(0, F, &[1], &[1], 0),
    s(1, F, &[1], &[1], 0),
];
const SMALL_LARGE: &[OperandSpec<'static>] = &[s(0, F, &[1], &[1], 0), s(0, F, &[16], &[1], 0)];
const LARGE_SMALL: &[OperandSpec<'static>] = &[s(0, F, &[16], &[1], 0), s(0, F, &[1], &[1], 0)];
const GEMM_D: &[OperandSpec<'static>] = &[
    s(0, F, &[37, 53], &[53, 1], 4),
    s(1, F, &[53, 41], &[41, 1], 4),
    s(2, F, &[37, 41], &[41, 1], 4),
    s(3, U, &[3], &[1], 4),
];

static ROWS: [Row; 171] = [
    // 群 1: DISPATCH_INPUTS 由来。
    row(
        "pass_base",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [0, 0, 0],
    ),
    row(
        "pass_aligned_offset",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 16)],
        &[b(0, 16)],
        Some(1024),
        &[],
        [0, 0, 0],
    ),
    row(
        "pass_constant_len",
        MAX,
        &[3],
        &[s(3, U, &[3], &[1], 4)],
        &[],
        None,
        &[(3, 12)],
        [0, 0, 0],
    ),
    row(
        "c1_layout_count",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [1, 0, 1],
    ),
    row(
        "c3_stride_dims",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1, 1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [3, 0, 3],
    ),
    row(
        "c4_capacity",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "c4_offset_past_end",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 1000)],
        Some(4),
        &[],
        [0, 4, 4],
    ),
    row(
        "c5_alignment",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 16)],
        &[b(0, 4)],
        Some(1024),
        &[],
        [0, 5, 5],
    ),
    row(
        "c6_constant_len",
        MAX,
        &[3],
        &[s(3, U, &[3], &[1], 4)],
        &[],
        None,
        &[(3, 8)],
        [0, 6, 6],
    ),
    row(
        "c7_undeclared_slot",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[b(5, 0)],
        Some(16),
        &[],
        [0, 7, 7],
    ),
    row(
        "c8_zero_length",
        MAX,
        &[0],
        &[s(0, F, &[0], &[1], 4)],
        &[b(0, 0)],
        Some(4),
        &[],
        [0, 8, 8],
    ),
    // 群 2: 陽性 6 通り。
    row(
        "pos_matching_counts",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 4), s(1, F, &[4], &[1], 4)],
        &[b(0, 0), b(1, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "pos_exact_capacity",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [0, 0, 0],
    ),
    row(
        "pos_aligned_offset",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 16)],
        &[b(0, 16)],
        Some(1024),
        &[],
        [0, 0, 0],
    ),
    row(
        "pos_constant_length",
        MAX,
        &[0],
        &[s(0, U, &[3], &[1], 4)],
        &[],
        None,
        &[(0, 12)],
        [0, 0, 0],
    ),
    row(
        "pos_exact_limit",
        4000,
        &[0],
        &[s(0, F, &[1000], &[1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "pos_gemm",
        MAX,
        &[0, 1, 2, 3],
        GEMM_D,
        &[b(0, 0), b(1, 0), b(2, 0)],
        Some(1 << 20),
        &[(3, 12)],
        [0, 0, 0],
    ),
    // 群 3: 違反の順と C1・C3 の優先。
    row(
        "order_c8",
        MAX,
        &[2, 0, 1],
        C8_D,
        &[b(9, 0), b(0, 4)],
        Some(16),
        &[(1, 8)],
        [0, 8, 8],
    ),
    row(
        "order_c7",
        MAX,
        &[2, 0, 1],
        FIXED_D,
        &[b(9, 0), b(0, 4)],
        Some(16),
        &[(1, 8)],
        [0, 7, 7],
    ),
    row(
        "order_c4",
        MAX,
        &[2, 0, 1],
        FIXED_D,
        &[b(0, 4)],
        Some(16),
        &[(1, 8)],
        [0, 4, 4],
    ),
    row(
        "order_c5",
        MAX,
        &[2, 0, 1],
        FIXED_D,
        &[b(0, 4)],
        None,
        &[(1, 8)],
        [0, 5, 5],
    ),
    row(
        "order_c6",
        MAX,
        &[2, 0, 1],
        FIXED_D,
        &[b(0, 16)],
        None,
        &[(1, 8)],
        [0, 6, 6],
    ),
    row(
        "order_pass",
        MAX,
        &[2, 0, 1],
        FIXED_D,
        &[b(0, 16)],
        None,
        &[(1, 12)],
        [0, 0, 0],
    ),
    row(
        "order_c8_c7",
        MAX,
        &[0],
        &[s(0, F, &[0], &[1], 0)],
        &[b(9, 0)],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "order_c7_c4",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 0)],
        &[b(9, 0), b(0, 0)],
        Some(4),
        &[],
        [0, 7, 7],
    ),
    row(
        "order_c4_c5",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 16)],
        &[b(0, 4)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "order_c5_c6",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 16), s(1, U, &[3], &[1], 0)],
        &[b(0, 4)],
        None,
        &[(1, 8)],
        [0, 5, 5],
    ),
    row(
        "order_c1_c4",
        MAX,
        &[0, 1],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [1, 4, 1],
    ),
    row(
        "order_c3_c4",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1, 1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [3, 4, 3],
    ),
    // 群 4: 同じ slot の宣言が複数ある入力。
    row(
        "dup_c8_zero_last",
        MAX,
        &[0, 0],
        &[s(0, F, &[1], &[1], 0), s(0, F, &[0], &[1], 0)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "dup_c8_zero_first",
        MAX,
        &[0, 0],
        &[s(0, F, &[0], &[1], 0), s(0, F, &[1], &[1], 0)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "dup_c7_pass",
        MAX,
        &[0, 0, 1],
        DUP_D,
        &[b(1, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "dup_c7_undeclared",
        MAX,
        &[0, 0, 1],
        DUP_D,
        &[b(5, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "dup_c7_repeated_binding",
        MAX,
        &[0, 0, 1],
        DUP_D,
        &[b(0, 0), b(0, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "dup_c4_small_then_large_cap4",
        MAX,
        &[0, 0],
        SMALL_LARGE,
        &[b(0, 0)],
        Some(4),
        &[],
        [0, 4, 4],
    ),
    row(
        "dup_c4_small_then_large_cap64",
        MAX,
        &[0, 0],
        SMALL_LARGE,
        &[b(0, 0)],
        Some(64),
        &[],
        [0, 0, 0],
    ),
    row(
        "dup_c4_large_then_small_cap4",
        MAX,
        &[0, 0],
        LARGE_SMALL,
        &[b(0, 0)],
        Some(4),
        &[],
        [0, 0, 0],
    ),
    row(
        "dup_c5_aligned_first",
        MAX,
        &[0, 0],
        &[s(0, F, &[1], &[1], 16), s(0, F, &[1], &[1], 0)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "dup_c5_aligned_last",
        MAX,
        &[0, 0],
        &[s(0, F, &[1], &[1], 0), s(0, F, &[1], &[1], 16)],
        &[b(0, 4)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "dup_c6_small_then_large_const4",
        MAX,
        &[0, 0],
        SMALL_LARGE,
        &[],
        None,
        &[(0, 4)],
        [0, 0, 0],
    ),
    row(
        "dup_c6_small_then_large_const64",
        MAX,
        &[0, 0],
        SMALL_LARGE,
        &[],
        None,
        &[(0, 64)],
        [0, 6, 6],
    ),
    row(
        "dup_c6_large_then_small_const64",
        MAX,
        &[0, 0],
        LARGE_SMALL,
        &[],
        None,
        &[(0, 64)],
        [0, 0, 0],
    ),
    row(
        "dup_c6_large_then_small_const4",
        MAX,
        &[0, 0],
        LARGE_SMALL,
        &[],
        None,
        &[(0, 4)],
        [0, 6, 6],
    ),
    // 群 5: 宣言の件数と次元数（C1・C3）。
    row(
        "decl_c1_two_slots_two_declared",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 4), s(1, F, &[4], &[1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c1_two_slots_three_declared",
        MAX,
        &[0, 1],
        &[
            s(0, F, &[4], &[1], 4),
            s(1, F, &[4], &[1], 4),
            s(2, F, &[4], &[1], 4),
        ],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c1_two_slots_five_declared",
        MAX,
        &[0, 1],
        &[
            s(0, F, &[4], &[1], 4),
            s(1, F, &[4], &[1], 4),
            s(2, F, &[4], &[1], 4),
            s(3, F, &[4], &[1], 4),
            s(4, F, &[4], &[1], 4),
        ],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c1_one_slot_no_declared",
        MAX,
        &[0],
        &[],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c1_one_slot_one_declared",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c1_one_slot_two_declared",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4), s(1, F, &[4], &[1], 4)],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c1_one_slot_four_declared",
        MAX,
        &[0],
        &[
            s(0, F, &[4], &[1], 4),
            s(1, F, &[4], &[1], 4),
            s(2, F, &[4], &[1], 4),
            s(3, F, &[4], &[1], 4),
        ],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c3_shape2_stride1",
        MAX,
        &[0],
        &[s(0, F, &[4, 4], &[1], 4)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    row(
        "decl_c3_shape2_stride2",
        MAX,
        &[0],
        &[s(0, F, &[4, 4], &[4, 1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c3_shape2_unit_stride2",
        MAX,
        &[0],
        &[s(0, F, &[4, 4], &[1, 1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c3_shape2_stride3",
        MAX,
        &[0],
        &[s(0, F, &[4, 4], &[16, 4, 1], 4)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    row(
        "decl_c3_shape2x3_stride3",
        MAX,
        &[0],
        &[s(0, F, &[2, 3], &[3, 1, 1], 4)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    row(
        "decl_c3_shape2x3_stride2",
        MAX,
        &[0],
        &[s(0, F, &[2, 3], &[3, 1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row("decl_empty", MAX, &[], &[], &[], None, &[], [0, 0, 0]),
    row(
        "decl_c1_before_c8",
        0,
        &[0, 1],
        &[s(0, F, &[0], &[1], 0)],
        &[b(0, 0)],
        Some(0),
        &[],
        [1, 8, 1],
    ),
    row(
        "decl_c3_before_c8",
        0,
        &[0],
        &[s(0, F, &[0, 4], &[1], 0)],
        &[b(0, 0)],
        Some(0),
        &[],
        [3, 8, 3],
    ),
    row(
        "decl_c1_before_c3",
        MAX,
        &[0, 1],
        &[s(0, F, &[2, 3], &[1], 0)],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_c3_shape2x3_stride1",
        MAX,
        &[0],
        &[s(0, F, &[2, 3], &[1], 0)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    row(
        "decl_c1_two_slots_one_declared",
        MAX,
        &[0, 1],
        &[s(0, F, &[2], &[1], 0)],
        &[],
        None,
        &[],
        [1, 0, 1],
    ),
    row(
        "decl_two_declared_ranks_match",
        MAX,
        &[0, 1],
        &[s(0, F, &[2], &[1], 0), s(1, F, &[2, 3], &[3, 1], 0)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c3_shape1_stride0",
        MAX,
        &[0],
        &[s(0, F, &[4], &[], 0)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    row(
        "decl_scalar_rank0",
        MAX,
        &[0],
        &[s(0, F, &[], &[], 0)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "decl_c3_second_declared",
        MAX,
        &[5, 7],
        &[s(5, F, &[2], &[1], 0), s(7, F, &[2, 2], &[1], 0)],
        &[],
        None,
        &[],
        [3, 0, 3],
    ),
    // 群 6: 投入の検査（C8・C4・C5・C6・C7）の境目。
    row(
        "disp_c8_zero_shape_unbound",
        MAX,
        &[0],
        &[s(0, F, &[0], &[1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_gemm_m0",
        MAX,
        &[0, 1, 2],
        &[
            s(0, F, &[0, 4], &[4, 1], 4),
            s(1, F, &[4, 3], &[3, 1], 4),
            s(2, F, &[0, 3], &[3, 1], 4),
        ],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_gemm_m1",
        MAX,
        &[0, 1, 2],
        &[
            s(0, F, &[1, 4], &[4, 1], 4),
            s(1, F, &[4, 3], &[3, 1], 4),
            s(2, F, &[1, 3], &[3, 1], 4),
        ],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c8_u64_overflow",
        MAX,
        &[0],
        &[s(0, F, &[u64::MAX / 2, 4], &[4, 1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_over_limit",
        3999,
        &[0],
        &[s(0, F, &[1000], &[1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_huge_over_limit",
        (u64::MAX / 8) * 4 - 1,
        &[0],
        &[s(0, F, &[u64::MAX / 8], &[1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_huge_exact_limit",
        (u64::MAX / 8) * 4,
        &[0],
        &[s(0, F, &[u64::MAX / 8], &[1], 4)],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_unknown_capacity_offset0",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_unknown_capacity_offset4",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 4)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_unknown_capacity_offset16",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 16)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_unknown_capacity_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_unknown_capacity_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 2000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_need400_cap16_offset4",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 4)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_need400_cap16_offset16",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 16)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_need400_cap16_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 1000)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_need400_cap16_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 2000)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap16_offset0_len5",
        MAX,
        &[0],
        &[s(0, F, &[5], &[1], 4)],
        &[b(0, 0)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap16_offset4_len3",
        MAX,
        &[0],
        &[s(0, F, &[3], &[1], 4)],
        &[b(0, 4)],
        Some(16),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_cap16_offset4_len4",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[b(0, 4)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap16_offset16_len1",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 16)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap16_offset1000_len1",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 1000)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap16_offset2000_len1",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 2000)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap4096_offset1000_len774",
        MAX,
        &[0],
        &[s(0, F, &[774], &[1], 4)],
        &[b(0, 1000)],
        Some(4096),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_cap4096_offset1000_len775",
        MAX,
        &[0],
        &[s(0, F, &[775], &[1], 4)],
        &[b(0, 1000)],
        Some(4096),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_cap4096_offset2000_len524",
        MAX,
        &[0],
        &[s(0, F, &[524], &[1], 4)],
        &[b(0, 2000)],
        Some(4096),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_cap4096_offset2000_len525",
        MAX,
        &[0],
        &[s(0, F, &[525], &[1], 4)],
        &[b(0, 2000)],
        Some(4096),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_bool_scalar_no_room",
        MAX,
        &[0],
        &[s(0, DType::Bool, &[], &[], 4)],
        &[b(0, 16)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    uncapped(
        0,
        row(
            "disp_c4_unknown_first_known_fits",
            MAX,
            &[0, 1],
            &[s(0, F, &[100], &[1], 4), s(1, F, &[4], &[1], 4)],
            &[b(0, 0), b(1, 0)],
            Some(16),
            &[],
            [0, 0, 0],
        ),
    ),
    uncapped(
        0,
        row(
            "disp_c4_unknown_first_known_over",
            MAX,
            &[0, 1],
            &[s(0, F, &[100], &[1], 4), s(1, F, &[5], &[1], 4)],
            &[b(0, 0), b(1, 0)],
            Some(16),
            &[],
            [0, 4, 4],
        ),
    ),
    row(
        "disp_c5_align16_offset4",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 16)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align16_offset16",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 16)],
        &[b(0, 16)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align16_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 16)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align0_offset4",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 0)],
        &[b(0, 4)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align0_offset16",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 0)],
        &[b(0, 16)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align0_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 0)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align0_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 0)],
        &[b(0, 2000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align4_offset0",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align4_offset4",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 4)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align4_offset16",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 16)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align4_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align4_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 2000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align8_offset0",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 8)],
        &[b(0, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align8_offset4",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 8)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align8_offset16",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 8)],
        &[b(0, 16)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align8_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 8)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align8_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 8)],
        &[b(0, 2000)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align64_offset0",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 64)],
        &[b(0, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align64_offset4",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 64)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align64_offset16",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 64)],
        &[b(0, 16)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align64_offset1000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 64)],
        &[b(0, 1000)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align64_offset2000",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 64)],
        &[b(0, 2000)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align0_cap16",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 0)],
        &[b(0, 4)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c5_align0_cap20",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 0)],
        &[b(0, 4)],
        Some(20),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_align0_const8",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 0), s(1, U, &[3], &[1], 4)],
        &[b(0, 4)],
        None,
        &[(1, 8)],
        [0, 6, 6],
    ),
    row(
        "disp_c5_align0_const12",
        MAX,
        &[0, 1],
        &[s(0, F, &[4], &[1], 0), s(1, U, &[3], &[1], 4)],
        &[b(0, 4)],
        None,
        &[(1, 12)],
        [0, 0, 0],
    ),
    row(
        "disp_c6_u32x3_const8",
        MAX,
        &[0],
        &[s(0, U, &[3], &[1], 4)],
        &[],
        None,
        &[(0, 8)],
        [0, 6, 6],
    ),
    row(
        "disp_c6_u32x3_const16",
        MAX,
        &[0],
        &[s(0, U, &[3], &[1], 4)],
        &[],
        None,
        &[(0, 16)],
        [0, 6, 6],
    ),
    row(
        "disp_c6_u32x1_const8",
        MAX,
        &[0],
        &[s(0, U, &[1], &[1], 4)],
        &[],
        None,
        &[(0, 8)],
        [0, 6, 6],
    ),
    row(
        "disp_c6_u32x1_const4",
        MAX,
        &[0],
        &[s(0, U, &[1], &[1], 4)],
        &[],
        None,
        &[(0, 4)],
        [0, 0, 0],
    ),
    row(
        "disp_c7_binding_slot5",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(5, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_twice",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 0), b(0, 4)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_twice_same_offset",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 0), b(0, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_twice",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[],
        None,
        &[(0, 4), (0, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_once",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[],
        None,
        &[(0, 4)],
        [0, 0, 0],
    ),
    row(
        "disp_c7_const_slot5",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[],
        None,
        &[(5, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_slot5_with_binding",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[(5, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_slot0",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[],
        None,
        &[(0, 4)],
        [0, 0, 0],
    ),
    row(
        "disp_c7_const_slot1_with_binding0",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[(1, 4)],
        [0, 0, 0],
    ),
    row(
        "disp_c7_const_overlaps_binding0",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[(0, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_overlaps_binding1",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(1, 0)],
        None,
        &[(1, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_overlaps_second_binding",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(0, 0), b(1, 0)],
        None,
        &[(1, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding0",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding1",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(1, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding2",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(2, 0)],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c7_declared2_binding3",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(3, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding5",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(5, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding_twice_offset0",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(2, 0), b(2, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_binding_twice_offset4",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[b(2, 0), b(2, 4)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_const_twice",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[],
        None,
        &[(2, 4), (2, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_declared2_const_once",
        MAX,
        &[2],
        &[s(2, F, &[1], &[1], 4)],
        &[],
        None,
        &[(2, 4)],
        [0, 0, 0],
    ),
    row(
        "disp_empty_zero_limit",
        0,
        &[],
        &[],
        &[],
        None,
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c8_zero_shape_zero_cap",
        MAX,
        &[0],
        &[s(0, F, &[0], &[1], 0)],
        &[b(0, 0)],
        Some(0),
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_before_undeclared_binding",
        MAX,
        &[0],
        &[s(0, F, &[0], &[1], 4)],
        &[b(9, 0)],
        Some(0),
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_max_then_zero_dim",
        MAX,
        &[0],
        &[s(0, F, &[u64::MAX, 0], &[1, 1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_zero_dim_last",
        MAX,
        &[0],
        &[s(0, F, &[37, 0], &[1, 1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c8_second_declared",
        MAX,
        &[1, 2],
        &[s(1, F, &[3], &[1], 4), s(2, F, &[0], &[1], 4)],
        &[],
        None,
        &[],
        [0, 8, 8],
    ),
    row(
        "disp_c7_before_c4",
        MAX,
        &[0],
        &[s(0, F, &[100], &[1], 4)],
        &[b(0, 0), b(9, 0)],
        Some(16),
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_before_c4_c5",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(9, 3)],
        Some(0),
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_slot9",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[],
        None,
        &[(9, 1)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_const_overlaps_only_binding",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 0)],
        None,
        &[(0, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_twice_const_slot9",
        MAX,
        &[0],
        &[s(0, F, &[1], &[1], 4)],
        &[b(0, 0), b(0, 0)],
        None,
        &[(9, 4)],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_twice_two_declared",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(0, 0), b(0, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_slot5_two_declared",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 4), s(1, F, &[1], &[1], 4)],
        &[b(5, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c7_binding_slot9_no_align",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 0)],
        &[b(9, 0)],
        None,
        &[],
        [0, 7, 7],
    ),
    row(
        "disp_c4_exact_no_align",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 0)],
        &[b(0, 0)],
        Some(16),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c4_offset8_no_align",
        1024,
        &[0],
        &[s(0, F, &[4], &[1], 0)],
        &[b(0, 8)],
        Some(16),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c4_need16_cap8",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 4)],
        &[b(0, 0)],
        Some(8),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_c5_need16_align16_offset4",
        MAX,
        &[0],
        &[s(0, F, &[4], &[1], 16)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_c5_align16_offset16_cap32",
        4000,
        &[0],
        &[s(0, F, &[4], &[1], 16)],
        &[b(0, 16)],
        Some(32),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_c5_before_c6",
        MAX,
        &[0, 1],
        &[s(0, F, &[1], &[1], 16), s(1, U, &[3], &[1], 4)],
        &[b(0, 4)],
        None,
        &[(1, 8)],
        [0, 5, 5],
    ),
    row(
        "disp_c6_u32x3_const8_no_align",
        MAX,
        &[0],
        &[s(0, U, &[3], &[1], 0)],
        &[],
        None,
        &[(0, 8)],
        [0, 6, 6],
    ),
    row(
        "disp_dup_c4_cap4",
        1024,
        &[0, 0],
        &[s(0, F, &[1], &[1], 16), s(0, F, &[16], &[1], 0)],
        &[b(0, 0)],
        Some(4),
        &[],
        [0, 4, 4],
    ),
    row(
        "disp_dup_c4_cap64",
        1024,
        &[0, 0],
        &[s(0, F, &[1], &[1], 16), s(0, F, &[16], &[1], 0)],
        &[b(0, 0)],
        Some(64),
        &[],
        [0, 0, 0],
    ),
    row(
        "disp_dup_c5_offset4",
        1024,
        &[0, 0],
        &[s(0, F, &[1], &[1], 16), s(0, F, &[16], &[1], 0)],
        &[b(0, 4)],
        None,
        &[],
        [0, 5, 5],
    ),
    row(
        "disp_dup_c6_const4",
        1024,
        &[0, 0],
        &[s(0, F, &[1], &[1], 16), s(0, F, &[16], &[1], 0)],
        &[],
        None,
        &[(0, 4)],
        [0, 0, 0],
    ),
];

fn push_u64(v: &mut Vec<u32>, x: u64) {
    v.push(u32::try_from(x & 0xFFFF_FFFF).unwrap());
    v.push(u32::try_from(x >> 32).unwrap());
}

fn len32(n: usize) -> u32 {
    u32::try_from(n).unwrap()
}

fn dtype_code(d: DType) -> u32 {
    match d {
        DType::F32 => 0,
        DType::F16 => 1,
        DType::U32 => 2,
        DType::I32 => 3,
        DType::Bool => 4,
        _ => panic!("unmapped dtype"),
    }
}

/// export の語の並びに符号化する。束縛は (slot, offset, 容量)、定数は (slot, バイト数)。
fn encode(
    max: u64,
    layout: &[u32],
    declared: &[OperandSpec<'_>],
    bindings: &[(u32, u64, Option<u64>)],
    consts: &[(u32, usize)],
) -> Vec<u32> {
    let mut v = Vec::new();
    push_u64(&mut v, max);
    v.push(len32(layout.len()));
    v.extend_from_slice(layout);
    v.push(len32(declared.len()));
    for d in declared {
        v.push(d.slot);
        v.push(dtype_code(d.dtype));
        v.push(len32(d.shape.len()));
        for &x in d.shape {
            push_u64(&mut v, x);
        }
        v.push(len32(d.stride.len()));
        for &x in d.stride {
            push_u64(&mut v, x.cast_unsigned());
        }
        v.push(d.alignment);
    }
    v.push(len32(bindings.len()));
    for &(slot, off, cap) in bindings {
        v.push(slot);
        push_u64(&mut v, off);
        v.push(u32::from(cap.is_some()));
        push_u64(&mut v, cap.unwrap_or(0));
    }
    v.push(len32(consts.len()));
    for &(slot, n) in consts {
        v.push(slot);
        v.push(len32(n));
    }
    v
}

fn words(r: &Row) -> Vec<u32> {
    let bindings: Vec<_> = r
        .bindings
        .iter()
        .map(|x| (x.slot, x.offset, r.cap_of(x)))
        .collect();
    encode(r.max, r.layout, r.declared, &bindings, r.consts)
}

/// `DispatchInput` の欄から直接符号化する（上限は `u64::MAX`、容量は確保したバイト数）。
fn dispatch_input_words(i: &DispatchInput) -> Vec<u32> {
    let bindings: Vec<_> = i
        .buffers
        .iter()
        .map(|x| (x.slot, x.offset, Some(x.byte_len)))
        .collect();
    let consts: Vec<_> = i
        .constants
        .iter()
        .map(|c| {
            assert!(c.bytes.iter().all(|&x| x == 0));
            (c.slot, c.bytes.len())
        })
        .collect();
    encode(MAX, i.layout_slots, i.declared, &bindings, &consts)
}

/// 検査の結果を判定の ID に写す（export の実装とは別の写し）。
fn id(r: &Result<(), ContractError>) -> u32 {
    const ALL: [ExpectedCheck; 7] = [
        ExpectedCheck::C1,
        ExpectedCheck::C3,
        ExpectedCheck::C4,
        ExpectedCheck::C5,
        ExpectedCheck::C6,
        ExpectedCheck::C7,
        ExpectedCheck::C8,
    ];
    match r {
        Ok(()) => 0,
        Err(ContractError::InvalidArgument(m)) => ALL
            .iter()
            .find(|c| c.prefix().is_some_and(|p| m.starts_with(p)))
            .map_or(99, |&c| expected_id(c)),
        Err(_) => 99,
    }
}

fn expected_id(c: ExpectedCheck) -> u32 {
    match c {
        ExpectedCheck::Pass => 0,
        ExpectedCheck::C1 => 1,
        ExpectedCheck::C3 => 3,
        ExpectedCheck::C4 => 4,
        ExpectedCheck::C5 => 5,
        ExpectedCheck::C6 => 6,
        ExpectedCheck::C7 => 7,
        ExpectedCheck::C8 => 8,
        _ => panic!("not a check input"),
    }
}

/// 3 つの検査関数を型の値のまま呼び、判定の ID の 3 語を返す。
fn direct(
    declared: &[OperandSpec<'_>],
    layout: &[u32],
    bindings: &[OperandBinding],
    consts: &[(u32, usize)],
    cap: impl Fn(&OperandBinding) -> Option<u64>,
    max: u64,
) -> [u32; 3] {
    let layout = BindingLayout::new(layout.to_vec());
    let consts: Vec<_> = consts
        .iter()
        .map(|&(slot, n)| OperandConstant {
            slot,
            bytes: &ZEROS[..n],
        })
        .collect();
    [
        id(&validate_declared_operands(declared, &layout)),
        id(&validate_dispatch_operands(
            declared, bindings, &consts, &cap, max,
        )),
        id(&validate_operands(
            declared, &layout, bindings, &consts, &cap, max,
        )),
    ]
}

fn run(w: &[u32]) -> (u32, [u32; 3]) {
    let mut out = [SENTINEL; 3];
    let r = operand_check_words(w, &mut out);
    (r, out)
}

fn is_dispatch_row(r: &Row) -> bool {
    DISPATCH_INPUTS.iter().any(|i| i.name == r.name)
}

/// dims の 2 件を除く 11 件。
fn dispatch_checks() -> impl Iterator<Item = &'static DispatchInput> {
    DISPATCH_INPUTS.iter().filter(|i| {
        !matches!(
            i.expected,
            ExpectedCheck::ZeroDispatchDims | ExpectedCheck::DispatchDimsOverLimit
        )
    })
}

fn buffer_cap(i: &DispatchInput, b: &OperandBinding) -> Option<u64> {
    i.buffers
        .iter()
        .find(|x| x.slot == b.slot)
        .map(|x| x.byte_len)
}

// TASK-427・BIND-56 のポインタ: 表の名前は一意で、群の件数と期待の語の関係が保たれる。
#[test]
fn operand_check_table_names_and_groups() {
    let mut seen = std::collections::HashSet::new();
    for r in &ROWS {
        assert!(seen.insert(r.name), "duplicate name {}", r.name);
        assert!(
            r.name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "bad name {}",
            r.name
        );
        assert!("operand-check-".len() + r.name.len() <= 64, "{}", r.name);
        let [a, d, c] = r.expected;
        if a == 1 || a == 3 {
            assert_eq!(c, a, "{}", r.name);
        }
        if a == 0 {
            assert_eq!(c, d, "{}", r.name);
        }
    }
    let n = |p: &str| ROWS.iter().filter(|r| r.name.starts_with(p)).count();
    assert_eq!(ROWS.iter().filter(|r| is_dispatch_row(r)).count(), 11);
    assert_eq!((n("pos_"), n("order_"), n("dup_")), (6, 12, 14));
    assert_eq!((n("decl_"), n("disp_")), (23, 105));
    for want in [0, 1, 3, 4, 5, 6, 7, 8] {
        assert!(
            ROWS.iter().any(|r| r.expected.contains(&want)),
            "id {want} missing"
        );
    }
}

// TASK-427・BIND-56 のポインタ: 表の DISPATCH_INPUTS 由来の行は入力の欄から作った語と一致する。
#[test]
fn operand_check_table_dispatch_inputs_rows_match_words() {
    assert_eq!(dispatch_checks().count(), 11);
    for i in dispatch_checks() {
        let r = ROWS
            .iter()
            .find(|r| r.name == i.name)
            .unwrap_or_else(|| panic!("row missing: {}", i.name));
        assert_eq!(words(r), dispatch_input_words(i), "{}", i.name);
    }
    for r in ROWS.iter().filter(|r| is_dispatch_row(r)) {
        assert!(dispatch_checks().any(|i| i.name == r.name), "{}", r.name);
    }
}

// TASK-427・BIND-56 のポインタ: 同じ行の期待が `ExpectedCheck` と合い、C1・C3 の行の投入の検査は型の値の直接呼びと合う。
#[test]
fn operand_check_table_dispatch_inputs_expected_follow_expected_check() {
    for i in dispatch_checks() {
        let r = ROWS.iter().find(|r| r.name == i.name).unwrap();
        let e = expected_id(i.expected);
        let [a, d, c] = r.expected;
        match i.expected {
            ExpectedCheck::Pass => assert_eq!(r.expected, [0, 0, 0], "{}", i.name),
            ExpectedCheck::C1 | ExpectedCheck::C3 => {
                assert_eq!((a, c), (e, e), "{}", i.name);
                let got = id(&validate_dispatch_operands(
                    i.declared,
                    &i.operand_bindings(),
                    &i.operand_constants(),
                    |b| buffer_cap(i, b),
                    MAX,
                ));
                assert_eq!(d, got, "{}", i.name);
            }
            _ => assert_eq!((a, d, c), (0, e, e), "{}", i.name),
        }
    }
}

// TASK-427・BIND-56 のポインタ: 表の全行を export へ流した結果が期待の 3 語と一致する。
#[test]
fn operand_check_table_rows_through_export() {
    for r in &ROWS {
        assert_eq!(run(&words(r)), (0, r.expected), "{}", r.name);
    }
}

// TASK-427・BIND-56 のポインタ: 表の全行を型の値のまま 3 つの関数へ流した結果が期待の 3 語と一致する。
#[test]
fn operand_check_table_rows_direct_calls() {
    for r in &ROWS {
        let cap = |x: &OperandBinding| r.cap_of(x);
        let got = direct(r.declared, r.layout, r.bindings, r.consts, cap, r.max);
        assert_eq!(got, r.expected, "{}", r.name);
    }
}

// TASK-427・BIND-56 のポインタ: DISPATCH_INPUTS の各入力を語にして流した結果が、型の値のまま流した結果と同じ。
#[test]
fn operand_check_dispatch_inputs_words_match_direct() {
    for i in dispatch_checks() {
        let consts: Vec<_> = i
            .constants
            .iter()
            .map(|c| (c.slot, c.bytes.len()))
            .collect();
        let want = direct(
            i.declared,
            i.layout_slots,
            &i.operand_bindings(),
            &consts,
            |b| buffer_cap(i, b),
            MAX,
        );
        assert_eq!(run(&dispatch_input_words(i)), (0, want), "{}", i.name);
    }
}
const NODE_CASES: &str = include_str!("../../../node/cases.json");
const SIMD_NAMES: [&str; 4] = ["pos_gemm", "c1_layout_count", "c4_capacity", "order_c8_c7"];

/// `cases.json` の `operand_check_words` の行（id・build・入力・参照・参照の出どころ）。
struct NodeRow {
    id: String,
    export: String,
    build: String,
    input: String,
    reference: String,
    source: String,
}

fn quoted(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(&format!("\"{key}\": \""))?;
    Some(rest.trim_end_matches(',').trim_end_matches('"').to_string())
}

fn list(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(&format!("\"{key}\": "))?;
    rest.starts_with('[')
        .then(|| rest.trim_end_matches(',').to_string())
}

/// 1 行 1 鍵の整形のまま走査し、`operand_check_words` の行だけ返す。
fn node_rows() -> Vec<NodeRow> {
    let mut all: Vec<NodeRow> = Vec::new();
    for line in NODE_CASES.lines() {
        if let Some(id) = quoted(line, "id") {
            all.push(NodeRow {
                id,
                export: String::new(),
                build: String::new(),
                input: String::new(),
                reference: String::new(),
                source: String::new(),
            });
        } else if let Some(row) = all.last_mut() {
            if let Some(v) = quoted(line, "export") {
                row.export = v;
            } else if let Some(v) = quoted(line, "build") {
                row.build = v;
            } else if let Some(v) = list(line, "input") {
                row.input = v;
            } else if let Some(v) = list(line, "reference") {
                row.reference = v;
            } else if let Some(v) = quoted(line, "reference_source") {
                row.source = v;
            }
        }
    }
    all.retain(|r| r.export == "operand_check_words");
    all
}

fn hex_list(w: &[u32]) -> String {
    let v: Vec<_> = w.iter().map(|x| format!("\"{x:08x}\"")).collect();
    format!("[{}]", v.join(", "))
}

fn row_id(name: &str) -> String {
    format!("operand-check-{}", name.replace('_', "-"))
}

// TASK-427・BIND-56 のポインタ: 表の全行が `cases.json` の固定の行と 1 件ずつ対応し、simd128 の行は 4 件だけ。
#[test]
fn operand_check_table_rows_match_node_cases() {
    let rows = node_rows();
    assert_eq!(rows.len(), ROWS.len() + SIMD_NAMES.len());
    let check = |id: String, build: &str, r: &Row| {
        let found: Vec<_> = rows.iter().filter(|n| n.id == id).collect();
        assert_eq!(found.len(), 1, "{id}");
        let n = found[0];
        assert_eq!(n.build, build, "{id}");
        assert_eq!(n.source, "fixed", "{id}");
        assert_eq!(n.input, hex_list(&words(r)), "{id}");
        assert_eq!(n.reference, hex_list(&r.expected), "{id}");
    };
    for r in &ROWS {
        check(row_id(r.name), "scalar", r);
    }
    for name in SIMD_NAMES {
        let r = ROWS.iter().find(|r| r.name == name).unwrap();
        check(format!("{}-simd128", row_id(name)), "simd128", r);
    }
}
