//! `execution` の C8・C7・C4・C5・C6 の検査を外の crate から公開のパスで呼ぶ統合テスト（TASK-421・TASK-423・TASK-424・TASK-425・TASK-2952 のポインタ）。
//!
//! 長さ 0 の次元・`u64` のあふれ・上限超過（C8）、バッファの残容量不足（C4）、offset の alignment 違反（C5）、
//! 定数の長さが宣言の必要バイト数と違う場合（C6）が `InvalidArgument`（文言の先頭が各検査名）で拒否され、
//! 境界ちょうど・同じ長さは通ることを確かめる。feature なしで動く。
//! 宣言に無い束縛の `slot`、束縛の `slot` の重複、定数の `slot` の重複が `InvalidArgument`（先頭 `C7`）で拒否され、1 回だけの対照は通ることを確かめる（TASK-2952）。
//! 定数の `slot` が宣言に無い入力と、定数の `slot` が束縛の `slot` と重なる入力も `C7` で拒否され、対照は通ることを確かめる（TASK-424・BIND-40・BIND-57 のポインタ）。
//! 戻り値の型の照合は契約のエラー型 `ContractError`（TASK-2951 のポインタ）。
//! 戻り値の型の固定と、C4〜C8 の拒否がどれも `InvalidArgument` であることは `contract_error_` で始まる試験で確かめる（TASK-2951 の 2/2）。
//! alignment 0 の宣言は C5 を判定せず、C4・C6 は判定することも確かめる（TASK-425・BIND-59 のポインタ）。
//! 定数の側の C7 の文言の全体と、alignment 4・8・64 の C5 の倍数の判定も確かめる（TASK-476・ART-90・ART-92 のポインタ）。
//! 配列を持つ宣言から作った入力の C7 も確かめる（TASK-422）。
//! 2 番目の次元が 0 の宣言の C8 を、`slot` と文言の全体でも確かめる（TASK-477）。

use core::num::NonZeroU32;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType, BufferBindingType,
    ShaderStageSet,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    DType, OperandBinding, OperandConstant, OperandSpec, required_bytes, validate_dispatch_operands,
};

fn spec(slot: u32, dtype: DType, shape: &[u64]) -> OperandSpec<'_> {
    OperandSpec {
        slot,
        dtype,
        shape,
        stride: &[],
        alignment: 4,
    }
}

fn check(declared: &[OperandSpec<'_>], max: u64) -> Result<(), ContractError> {
    validate_dispatch_operands(declared, &[], &[], |_| None, max)
}

/// variant と文言の先頭が検査名 `name` であることだけを見る（`ContractError` は `non_exhaustive`）。
fn is_rejected_by(r: &Result<(), ContractError>, name: &str) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(name))
}

/// 束縛・定数・束縛の容量を渡せる呼び出し（容量はどの束縛にも同じ値を返す）。
fn run(
    declared: &[OperandSpec<'_>],
    bindings: &[OperandBinding],
    consts: &[OperandConstant<'_>],
    cap: Option<u64>,
) -> Result<(), ContractError> {
    validate_dispatch_operands(declared, bindings, consts, |_| cap, u64::MAX)
}

/// variant と文言の先頭 `C8` だけを見る。
fn is_c8(r: &Result<(), ContractError>) -> bool {
    is_rejected_by(r, "C8")
}

/// shape に 0 の次元があれば、上限が最大でも C8 で拒否される。
#[test]
fn c8_zero_length_shape_is_rejected() {
    let shape = [0u64];
    let r = check(&[spec(0, DType::F32, &shape)], u64::MAX);
    assert!(is_c8(&r), "{r:?}");
}

/// GEMM の宣言（A・B・C の 3 件）で M=0 なら拒否され、M=1 なら通る（拒否の原因が M=0 だけ）。
#[test]
fn c8_gemm_zero_dimension_is_rejected() {
    let build = |m: u64| {
        let a = [m, 4];
        let b = [4u64, 3];
        let c = [m, 3];
        check(
            &[
                spec(0, DType::F32, &a),
                spec(1, DType::F32, &b),
                spec(2, DType::F32, &c),
            ],
            u64::MAX,
        )
    };
    let rejected = build(0);
    assert!(is_c8(&rejected), "{rejected:?}");
    assert_eq!(build(1), Ok(()));
}

/// A=[m, k]（slot 0）・B=[k, n]（slot 1）・C=[m, n]（slot 2）の GEMM の宣言を流す。
fn check_gemm(m: u64, k: u64, n: u64) -> Result<(), ContractError> {
    let a = [m, k];
    let b = [k, n];
    let c = [m, n];
    check(
        &[
            spec(0, DType::F32, &a),
            spec(1, DType::F32, &b),
            spec(2, DType::F32, &c),
        ],
        u64::MAX,
    )
}

/// `slot` の宣言の長さ 0 の次元を拒む結果（文言の全体）。
fn zero_dimension_at(slot: u32) -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument(format!(
        "C8: slot {slot}: shape contains a zero-length dimension"
    )))
}

/// N=0 は、0 を持つ最初の宣言（B）の `slot` を示して拒否される。
#[test]
fn c8_gemm_zero_n_names_the_first_zero_slot() {
    assert_eq!(check_gemm(3, 4, 0), zero_dimension_at(1));
}

/// K=0 は、0 を持つ最初の宣言（A）の `slot` を示して拒否される。
#[test]
fn c8_gemm_zero_k_names_the_first_zero_slot() {
    assert_eq!(check_gemm(3, 0, 2), zero_dimension_at(0));
}

/// 先頭が 0 でなくても、2 番目の次元が 0 の宣言は拒否される。
#[test]
fn c8_zero_second_dimension_is_rejected() {
    let shape = [3u64, 0];
    let r = check(&[spec(0, DType::F32, &shape)], u64::MAX);
    assert_eq!(r, zero_dimension_at(0));
}

/// 対照: どの次元も 0 でない GEMM の宣言は通る。
#[test]
fn c8_gemm_without_zero_dimension_is_accepted() {
    assert_eq!(check_gemm(3, 4, 2), Ok(()));
}

/// 必要バイト数が `u64` をあふれる shape は、panic せず C8 で拒否される（`checked_mul` が `None` を返す）。
#[test]
fn c8_u64_overflow_in_byte_calculation_is_rejected() {
    let shape = [u64::MAX / 2, 4];
    let s = spec(0, DType::F32, &shape);
    assert_eq!(required_bytes(&s), None);
    let r = check(&[s], u64::MAX);
    assert!(is_c8(&r), "{r:?}");
}

/// 必要 4,000 バイトの宣言は、上限が 3,999 なら C8 で拒否される。
/// 巨大な宣言（必要バイト数が約 2^63）でも結果が返ること自体が、バッファを確保せずに判定している証拠になる。
#[test]
fn c8_exceeds_max_buffer_bytes_is_rejected_without_allocating() {
    let shape = [1000u64];
    let s = spec(0, DType::F32, &shape);
    assert_eq!(required_bytes(&s), Some(4000));
    let r = check(&[s], 3999);
    assert!(is_c8(&r), "{r:?}");

    let huge_shape = [u64::MAX / 8];
    let huge = spec(0, DType::F32, &huge_shape);
    let n = required_bytes(&huge).expect("does not overflow u64");
    assert!(n > 0);
    let r = check(&[huge], n - 1);
    assert!(is_c8(&r), "{r:?}");
}

/// 上限が必要バイト数ちょうどなら通る（巨大な宣言でも確保せずに通る）。
#[test]
fn c8_within_max_buffer_bytes_is_accepted() {
    let shape = [1000u64];
    assert_eq!(check(&[spec(0, DType::F32, &shape)], 4000), Ok(()));

    let huge_shape = [u64::MAX / 8];
    let huge = spec(0, DType::F32, &huge_shape);
    let n = required_bytes(&huge).expect("does not overflow u64");
    assert_eq!(check(&[huge], n), Ok(()));
}

/// 容量 16 のバッファに必要 400 バイトの宣言を束縛すると C4 で拒否される（ほかの検査には当たらない入力）。
#[test]
fn c4_buffer_capacity_exceeded_is_rejected() {
    let shape = [100u64];
    let s = spec(0, DType::F32, &shape);
    assert_eq!(required_bytes(&s), Some(400));
    let r = validate_dispatch_operands(
        &[s],
        &[OperandBinding { slot: 0, offset: 0 }],
        &[],
        |_| Some(16),
        u64::MAX,
    );
    assert!(is_rejected_by(&r, "C4"), "{r:?}");
}

/// 必要 16 バイトちょうどの容量なら C4 を通る。
#[test]
fn c4_buffer_capacity_sufficient_is_accepted() {
    let shape = [4u64];
    let s = spec(0, DType::F32, &shape);
    assert_eq!(required_bytes(&s), Some(16));
    let r = validate_dispatch_operands(
        &[s],
        &[OperandBinding { slot: 0, offset: 0 }],
        &[],
        |_| Some(16),
        u64::MAX,
    );
    assert_eq!(r, Ok(()));
}

/// slot 0 に F32 `[n]` を宣言して `offset` で束縛し、容量 `cap` で C4 を流す（alignment 4 で offset は 4 の倍数なので C5 には当たらない）。
fn run_c4(n: u64, offset: u64, cap: Option<u64>) -> Result<(), ContractError> {
    let shape = [n];
    let s = spec(0, DType::F32, &shape);
    assert_eq!(required_bytes(&s), Some(n * 4));
    validate_dispatch_operands(
        &[s],
        &[OperandBinding { slot: 0, offset }],
        &[],
        |_| cap,
        u64::MAX,
    )
}

/// 容量が不明（`None`）の束縛は、必要 400 バイトでも offset 0・4・16・1,000・2,000 のどれでも C4 で拒否されない。
/// 対照として同じ入力を容量 16 で流すと C4 で拒否される。
#[test]
fn c4_unknown_capacity_is_not_checked() {
    for offset in [0u64, 4, 16, 1_000, 2_000] {
        assert_eq!(run_c4(100, offset, None), Ok(()), "offset {offset}");
        let r = run_c4(100, offset, Some(16));
        assert!(is_rejected_by(&r, "C4"), "offset {offset}: {r:?}");
    }
}

/// 容量の不明な束縛だけが C4 を飛ばされ、容量の分かる別の束縛は同じ呼び出しの中で判定される。
#[test]
fn c4_unknown_capacity_binding_is_skipped_per_binding() {
    let big = [100u64];
    let fits = [4u64];
    let over = [5u64];
    let cap = |b: &OperandBinding| if b.slot == 0 { None } else { Some(16) };
    let bindings = [
        OperandBinding { slot: 0, offset: 0 },
        OperandBinding { slot: 1, offset: 0 },
    ];
    let ok = validate_dispatch_operands(
        &[spec(0, DType::F32, &big), spec(1, DType::F32, &fits)],
        &bindings,
        &[],
        cap,
        u64::MAX,
    );
    assert_eq!(ok, Ok(()));
    let ng = validate_dispatch_operands(
        &[spec(0, DType::F32, &big), spec(1, DType::F32, &over)],
        &bindings,
        &[],
        cap,
        u64::MAX,
    );
    assert!(is_rejected_by(&ng, "C4"), "{ng:?}");
}

/// 容量 16 で、残り（容量から offset を引いた値。容量以上の offset では 0）ちょうどは通り、1 要素多いと C4 で拒否される。
/// offset が容量以上でも panic せず、折り返さずに 0 として拒否される。
#[test]
fn c4_offset_reduces_remaining_capacity() {
    // (offset, 通る要素数。None は通る F32 が無い, 拒否される要素数)
    let cases: [(u64, Option<u64>, u64); 5] = [
        (0, Some(4), 5),
        (4, Some(3), 4),
        (16, None, 1),
        (1_000, None, 1),
        (2_000, None, 1),
    ];
    for (offset, pass, reject) in cases {
        if let Some(n) = pass {
            assert_eq!(run_c4(n, offset, Some(16)), Ok(()), "offset {offset}");
        }
        let r = run_c4(reject, offset, Some(16));
        assert!(is_rejected_by(&r, "C4"), "offset {offset}: {r:?}");
    }
    // 残り 0 では 1 バイトの Bool 宣言も拒否される。
    let s = spec(0, DType::Bool, &[]);
    assert_eq!(required_bytes(&s), Some(1));
    let r = validate_dispatch_operands(
        &[s],
        &[OperandBinding {
            slot: 0,
            offset: 16,
        }],
        &[],
        |_| Some(16),
        u64::MAX,
    );
    assert!(is_rejected_by(&r, "C4"), "{r:?}");
}

/// 容量 4,096 に大きな offset を束縛しても、残りちょうどは通り、1 要素多いと C4 で拒否される。
#[test]
fn c4_large_offset_subtracts_from_known_capacity() {
    // (offset, 残りちょうどの要素数)
    for (offset, fit) in [(1_000u64, 774u64), (2_000, 524)] {
        assert_eq!(run_c4(fit, offset, Some(4_096)), Ok(()), "offset {offset}");
        let r = run_c4(fit + 1, offset, Some(4_096));
        assert!(is_rejected_by(&r, "C4"), "offset {offset}: {r:?}");
    }
}

/// alignment 16 の宣言に offset 4 を束縛すると C5 で拒否される（容量は不明にして C4 を避ける）。
#[test]
fn c5_alignment_violation_is_rejected() {
    let shape = [1u64];
    let s = OperandSpec {
        alignment: 16,
        ..spec(0, DType::F32, &shape)
    };
    let r = validate_dispatch_operands(
        &[s],
        &[OperandBinding { slot: 0, offset: 4 }],
        &[],
        |_| None,
        u64::MAX,
    );
    assert!(is_rejected_by(&r, "C5"), "{r:?}");
}

/// 同じ宣言で offset 16 なら alignment を満たし、C5 を通る。
#[test]
fn c5_alignment_satisfied_is_accepted() {
    let shape = [1u64];
    let s = OperandSpec {
        alignment: 16,
        ..spec(0, DType::F32, &shape)
    };
    let r = validate_dispatch_operands(
        &[s],
        &[OperandBinding {
            slot: 0,
            offset: 16,
        }],
        &[],
        |_| None,
        u64::MAX,
    );
    assert_eq!(r, Ok(()));
}

/// alignment 0 の宣言は offset が 0 でなくても C5 を判定せず通る。alignment 16 なら同じ offset で拒否される（TASK-425・BIND-59 のポインタ）。
#[test]
fn c5_zero_alignment_with_nonzero_offset_is_accepted() {
    let shape = [1u64];
    let zero = OperandSpec {
        alignment: 0,
        ..spec(0, DType::F32, &shape)
    };
    for offset in [4u64, 16, 1_000, 2_000] {
        let r = validate_dispatch_operands(
            &[zero],
            &[OperandBinding { slot: 0, offset }],
            &[],
            |_| None,
            u64::MAX,
        );
        assert_eq!(r, Ok(()), "offset {offset} with alignment 0");
    }
    let sixteen = OperandSpec {
        alignment: 16,
        ..zero
    };
    for offset in [4u64, 1_000] {
        let r = validate_dispatch_operands(
            &[sixteen],
            &[OperandBinding { slot: 0, offset }],
            &[],
            |_| None,
            u64::MAX,
        );
        assert!(
            is_rejected_by(&r, "C5"),
            "offset {offset} with alignment 16"
        );
    }
}

/// alignment 0 でも C4・C6 は判定される（C5 だけを飛ばす。TASK-425・BIND-59 のポインタ）。
#[test]
fn c5_zero_alignment_still_applies_other_checks() {
    let shape = [4u64];
    let zero = OperandSpec {
        alignment: 0,
        ..spec(0, DType::F32, &shape)
    };
    let bindings = [OperandBinding { slot: 0, offset: 4 }];
    // C4: 16 バイトに対し offset 4 から残り 12 なら拒否、容量 20 ならちょうど通る。
    assert!(is_rejected_by(
        &run(&[zero], &bindings, &[], Some(16)),
        "C4"
    ));
    assert_eq!(run(&[zero], &bindings, &[], Some(20)), Ok(()));
    // C6: 定数が宣言の必要バイト数と違えば拒否、同じなら通る。
    let c_shape = [3u64];
    let declared = [zero, spec(1, DType::U32, &c_shape)];
    let short = [OperandConstant {
        slot: 1,
        bytes: &[0u8; 8],
    }];
    assert!(is_rejected_by(
        &run(&declared, &bindings, &short, None),
        "C6"
    ));
    let exact = [OperandConstant {
        slot: 1,
        bytes: &[0u8; 12],
    }];
    assert_eq!(run(&declared, &bindings, &exact, None), Ok(()));
}

/// 定数が宣言の必要バイト数（u32 × 3 = 12）より短ければ C6 で拒否される（TASK-423・BIND-44 のポインタ）。
#[test]
fn c6_constant_size_mismatch_is_rejected() {
    let declared = [spec(0, DType::U32, &[3])];
    assert_eq!(required_bytes(&declared[0]), Some(12));
    let consts = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 8],
    }];
    assert!(is_rejected_by(&run(&declared, &[], &consts, None), "C6"));
}

/// 定数が必要バイト数ちょうどなら通る。拒否の原因が長さだけであることを示す。
#[test]
fn c6_constant_size_match_is_accepted() {
    let declared = [spec(0, DType::U32, &[3])];
    let consts = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 12],
    }];
    assert_eq!(run(&declared, &[], &consts, None), Ok(()));
}

// COMP-98
/// 定数が宣言の必要バイト数（u32 × 3 = 12）より長い 16 バイトなら C6 で拒否され、12 バイトなら通る（TASK-771 のポインタ）。
#[test]
fn c6_constant_longer_than_the_declared_bytes_is_rejected() {
    let declared = [spec(0, DType::U32, &[3])];
    assert_eq!(required_bytes(&declared[0]), Some(12));
    let long = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 16],
    }];
    let rejected = run(&declared, &[], &long, None);
    assert!(is_rejected_by(&rejected, "C6"), "{rejected:?}");
    let exact = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 12],
    }];
    assert_eq!(run(&declared, &[], &exact, None), Ok(()));
}

// ART-93
/// 定数が宣言の必要バイト数（u32 × 1 = 4）より長い 8 バイトなら C6 で拒否され、4 バイトなら通る（TASK-475 のポインタ）。
#[test]
fn c6_eight_byte_constant_for_one_u32_is_rejected() {
    let declared = [spec(0, DType::U32, &[1])];
    assert_eq!(required_bytes(&declared[0]), Some(4));
    let long = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 8],
    }];
    let rejected = run(&declared, &[], &long, None);
    assert!(is_rejected_by(&rejected, "C6"), "{rejected:?}");
    let exact = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 4],
    }];
    assert_eq!(run(&declared, &[], &exact, None), Ok(()));
}

/// 宣言に無い `slot` の束縛は C7 で拒否され、宣言の `slot` なら通る（TASK-2952・BIND-38 のポインタ）。
#[test]
fn c7_undeclared_slot_in_bindings_is_rejected() {
    let declared = [spec(0, DType::F32, &[1])];
    let bad = [OperandBinding { slot: 5, offset: 0 }];
    assert!(is_rejected_by(&run(&declared, &bad, &[], None), "C7"));
    let ok = [OperandBinding { slot: 0, offset: 0 }];
    assert_eq!(run(&declared, &ok, &[], None), Ok(()));
}

/// 同じ `slot` の束縛が 2 件あれば C7 で拒否され、1 件なら通る（TASK-2952・BIND-39 のポインタ）。
#[test]
fn c7_duplicate_slot_in_bindings_is_rejected() {
    let declared = [spec(0, DType::F32, &[1])];
    let dup = [
        OperandBinding { slot: 0, offset: 0 },
        OperandBinding { slot: 0, offset: 4 },
    ];
    assert!(is_rejected_by(&run(&declared, &dup, &[], None), "C7"));
    let one = [OperandBinding { slot: 0, offset: 0 }];
    assert_eq!(run(&declared, &one, &[], None), Ok(()));
}

/// 同じ `slot` の定数が 2 件あれば（束縛は空）C7 で拒否され、1 件なら通る（TASK-2952・BIND-41 のポインタ）。
#[test]
fn c7_duplicate_slot_in_consts_is_rejected() {
    let declared = [spec(0, DType::F32, &[1])];
    let dup = [
        OperandConstant {
            slot: 0,
            bytes: &[0u8; 4],
        },
        OperandConstant {
            slot: 0,
            bytes: &[0u8; 4],
        },
    ];
    assert!(is_rejected_by(&run(&declared, &[], &dup, None), "C7"));
    let one = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 4],
    }];
    assert_eq!(run(&declared, &[], &one, None), Ok(()));
}

/// 定数の `slot` が宣言に無ければ（束縛の有無によらず）C7 で拒否され、宣言にある `slot` なら通る（TASK-424・BIND-40 のポインタ）。
#[test]
fn c7_undeclared_slot_in_consts_is_rejected() {
    let declared = [spec(0, DType::F32, &[1]), spec(1, DType::F32, &[1])];
    let bad = [OperandConstant {
        slot: 5,
        bytes: &[0u8; 4],
    }];
    let r = run(&declared, &[], &bad, None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    let b0 = [OperandBinding { slot: 0, offset: 0 }];
    let r = run(&declared, &b0, &bad, None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    let good = [OperandConstant {
        slot: 1,
        bytes: &[0u8; 4],
    }];
    assert_eq!(run(&declared, &b0, &good, None), Ok(()));
    let only0 = [OperandConstant {
        slot: 0,
        bytes: &[0u8; 4],
    }];
    assert_eq!(run(&declared, &[], &only0, None), Ok(()));
}

/// 定数の `slot` が束縛の `slot` と重なれば C7 で拒否され、重ならなければ通る（TASK-424・BIND-57 のポインタ）。
#[test]
fn c7_const_slot_overlapping_binding_slot_is_rejected() {
    let declared = [spec(0, DType::F32, &[1]), spec(1, DType::F32, &[1])];
    let c = |slot: u32| {
        [OperandConstant {
            slot,
            bytes: &[0u8; 4],
        }]
    };
    let b = |slot: u32| OperandBinding { slot, offset: 0 };
    let r = run(&declared, &[b(0)], &c(0), None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    let r = run(&declared, &[b(1)], &c(1), None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    let r = run(&declared, &[b(0), b(1)], &c(1), None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    assert_eq!(run(&declared, &[b(0)], &c(1), None), Ok(()));
}

/// 宣言の試験で使う種類（書き込める storage バッファ）。
fn storage_type() -> BindingType {
    BindingType::buffer(BufferBindingType::Storage { read_only: false })
}

/// 配列でない宣言を作る。
fn single_entry(binding: u32) -> BindingDeclaration {
    BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, storage_type())
}

/// 要素の数 `count` の配列の宣言を作る。
fn array_entry(binding: u32, count: u32) -> BindingDeclaration {
    let count = NonZeroU32::new(count).expect("non-zero");
    BindingDeclaration::array(binding, ShaderStageSet::COMPUTE, storage_type(), count)
}

/// 宣言の並びから配置を作り、各 `binding` の番号を F32 `[1]` の検査の入力に写す。
fn declared_from(entries: &[BindingDeclaration]) -> Vec<OperandSpec<'static>> {
    let desc = BindGroupLayoutDescriptor::new(entries);
    let layout = BindGroupLayout::__backend_new(0, &desc);
    layout
        .entries()
        .iter()
        .map(|d| spec(d.binding, DType::F32, &[1]))
        .collect()
}

// BIND-38
/// `binding` 2・要素 4 の配列では、束縛の `slot` 2 は通り、0・1・3・5 は C7 で拒否される。
#[test]
fn c7_array_element_index_is_not_a_slot() {
    let declared = declared_from(&[array_entry(2, 4)]);
    let at = |slot: u32| run(&declared, &[OperandBinding { slot, offset: 0 }], &[], None);
    assert_eq!(at(2), Ok(()));
    for slot in [0, 1, 3, 5] {
        let r = at(slot);
        assert!(is_rejected_by(&r, "C7"), "slot {slot}: {r:?}");
    }
}

// BIND-39
/// 配列の `binding` 2 を `slot` 2 で 2 件束縛すると C7 で拒否され、1 件なら通る。
#[test]
fn c7_array_binding_passed_twice_is_rejected() {
    let declared = declared_from(&[array_entry(2, 4)]);
    let b = |offset: u64| OperandBinding { slot: 2, offset };
    for second in [0, 4] {
        let r = run(&declared, &[b(0), b(second)], &[], None);
        assert!(is_rejected_by(&r, "C7"), "offset {second}: {r:?}");
    }
    assert_eq!(run(&declared, &[b(0)], &[], None), Ok(()));
}

// BIND-41
/// 配列の `binding` 2 に `slot` 2 の定数を 2 件渡すと C7 で拒否され、1 件なら通る。
#[test]
fn c7_array_slot_in_consts_passed_twice_is_rejected() {
    let declared = declared_from(&[array_entry(2, 4)]);
    let c = || OperandConstant {
        slot: 2,
        bytes: &[0u8; 4],
    };
    let r = run(&declared, &[], &[c(), c()], None);
    assert!(is_rejected_by(&r, "C7"), "{r:?}");
    assert_eq!(run(&declared, &[], &[c()], None), Ok(()));
}

// BIND-38, BIND-39
/// 配列でない宣言と、要素の数 1・4・`u32::MAX` の配列で、同じ束縛の結果が同じになる。
#[test]
fn c7_result_does_not_depend_on_the_element_count() {
    let entries = [
        single_entry(2),
        array_entry(2, 1),
        array_entry(2, 4),
        array_entry(2, u32::MAX),
    ];
    for entry in entries {
        let declared = declared_from(core::slice::from_ref(&entry));
        let b = |slot: u32, offset: u64| OperandBinding { slot, offset };
        let r = run(&declared, &[b(2, 0)], &[], None);
        assert_eq!(r, Ok(()), "{entry:?}");
        for slot in [0, 1, 3, 5] {
            let r = run(&declared, &[b(slot, 0)], &[], None);
            assert!(is_rejected_by(&r, "C7"), "slot {slot} {entry:?}: {r:?}");
        }
        for second in [0, 4] {
            let r = run(&declared, &[b(2, 0), b(2, second)], &[], None);
            assert!(is_rejected_by(&r, "C7"), "offset {second} {entry:?}: {r:?}");
        }
    }
}

/// 戻り値の型が契約のエラー型 `Result<(), ContractError>` であることを署名ごとコンパイル時に固定する（TASK-2951 の 2/2 のポインタ）。
/// 別の型に戻すとこの試験がコンパイルできなくなる。
#[test]
fn contract_error_return_type_is_pinned() {
    type Capacity = fn(&OperandBinding) -> Option<u64>;
    type Signature = fn(
        &[OperandSpec<'_>],
        &[OperandBinding],
        &[OperandConstant<'_>],
        Capacity,
        u64,
    ) -> Result<(), ContractError>;
    let f: Signature = validate_dispatch_operands::<Capacity>;
    let r: Result<(), ContractError> = f(&[], &[], &[], |_| None, u64::MAX);
    assert_eq!(r, Ok(()));
}

/// C4〜C8 のどの拒否も `ContractError::InvalidArgument` で、文言の先頭が各検査名になる（TASK-421・TASK-423 のポインタ）。
/// 入力は各検査の既存の試験と同じ値。
#[test]
fn contract_error_every_check_returns_invalid_argument() {
    let zero = [0u64];
    let overflow = [u64::MAX / 2, 4];
    let thousand = [1000u64];
    let hundred = [100u64];
    let one = [1u64];
    let three = [3u64];
    let aligned = OperandSpec {
        alignment: 16,
        ..spec(0, DType::F32, &one)
    };
    let cases: Vec<(&str, Result<(), ContractError>)> = vec![
        ("C8:", check(&[spec(0, DType::F32, &zero)], u64::MAX)),
        ("C8:", check(&[spec(0, DType::F32, &overflow)], u64::MAX)),
        ("C8:", check(&[spec(0, DType::F32, &thousand)], 3999)),
        (
            "C7:",
            run(
                &[spec(0, DType::F32, &one)],
                &[OperandBinding { slot: 5, offset: 0 }],
                &[],
                None,
            ),
        ),
        (
            "C4:",
            run(
                &[spec(0, DType::F32, &hundred)],
                &[OperandBinding { slot: 0, offset: 0 }],
                &[],
                Some(16),
            ),
        ),
        (
            "C5:",
            run(
                &[aligned],
                &[OperandBinding { slot: 0, offset: 4 }],
                &[],
                None,
            ),
        ),
        (
            "C6:",
            run(
                &[spec(0, DType::U32, &three)],
                &[],
                &[OperandConstant {
                    slot: 0,
                    bytes: &[0u8; 8],
                }],
                None,
            ),
        ),
    ];
    for (prefix, r) in &cases {
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(prefix)),
            "{prefix} {r:?}"
        );
    }
}

/// 拒否は契約の型自身の `Display`（先頭 `invalid argument: `）と `std::error::Error` を使う。文言の全体は照合しない。
#[test]
fn contract_error_display_is_contract_type_display() {
    let zero = [0u64];
    let err = check(&[spec(0, DType::F32, &zero)], u64::MAX).unwrap_err();
    assert!(
        err.to_string().starts_with("invalid argument: C8:"),
        "{err}"
    );
    let boxed: Box<dyn std::error::Error> = Box::new(err);
    assert!(boxed.to_string().starts_with("invalid argument: C8:"));
}

/// 定数の側の C7 は文言の全体で拒否され、束縛の側と主語の語（`constant`）で区別できる（TASK-476・ART-90 のポインタ）。
#[test]
fn c7_const_rejection_messages_name_constant_slot() {
    let declared = [spec(0, DType::F32, &[1]), spec(1, DType::F32, &[1])];
    let c = |slot: u32| {
        [OperandConstant {
            slot,
            bytes: &[0u8; 4],
        }]
    };
    let b = |slot: u32| OperandBinding { slot, offset: 0 };
    let msg = |m: &str| Err(ContractError::InvalidArgument(m.to_owned()));

    assert_eq!(
        run(&declared, &[], &c(5), None),
        msg("C7: slot 5: constant slot is not declared")
    );
    assert_eq!(
        run(&declared, &[b(0)], &c(5), None),
        msg("C7: slot 5: constant slot is not declared")
    );
    assert_eq!(
        run(&declared, &[b(0)], &c(0), None),
        msg("C7: slot 0: constant slot is passed more than once")
    );
    assert_eq!(
        run(&declared, &[b(1)], &c(1), None),
        msg("C7: slot 1: constant slot is passed more than once")
    );

    // 対照: 束縛の側の C7 には `constant` の語が付かない。
    for bindings in [vec![b(5)], vec![b(0), b(0)]] {
        let r = run(&declared, &bindings, &[], None);
        assert!(
            matches!(&r, Err(ContractError::InvalidArgument(m))
                if m.starts_with("C7:") && !m.contains("constant")),
            "{r:?}"
        );
    }
}

/// alignment が 0 でも 16 でもない宣言（4・8・64）は、offset が倍数なら通り、倍数でなければ C5 で拒否される（TASK-476・ART-92 のポインタ）。
/// alignment 0・16 は TASK-423・TASK-425 の試験が持つ。期待はリテラルの表で、剰余の式を使わない。
#[test]
fn c5_nonzero_alignment_other_than_16_checks_multiples() {
    let offsets = [0u64, 4, 16, 1_000, 2_000];
    // (alignment, 各 offset が通るか)
    let table: [(u32, [bool; 5]); 3] = [
        (4, [true, true, true, true, true]),
        (8, [true, false, true, true, true]),
        (64, [true, false, false, false, false]),
    ];
    for (alignment, expected) in table {
        for (offset, ok) in offsets.into_iter().zip(expected) {
            let shape = [1u64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::F32,
                shape: &shape,
                stride: &[],
                alignment,
            }];
            let r = run(&declared, &[OperandBinding { slot: 0, offset }], &[], None);
            if ok {
                assert_eq!(r, Ok(()), "alignment={alignment} offset={offset}");
            } else {
                assert!(
                    is_rejected_by(&r, "C5"),
                    "alignment={alignment} offset={offset}: {r:?}"
                );
            }
        }
    }
}
