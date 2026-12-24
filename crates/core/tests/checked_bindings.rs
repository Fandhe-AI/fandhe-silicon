//! 照らしを通った組の型 `CheckedBindings` を、外の crate から作って読む統合テスト（TASK-428 のポインタ）。
//!
//! 渡した組と作った時点の値がそのまま読めること、容量の関数を呼ぶ順と回数、`Err` の優先の順、
//! `validate_dispatch_operands` と同じ結果になることを固定する。背後実装は使わない。
//! 借用の間の解放と書き換えが拒まれることは、型の rustdoc の `compile_fail` の例が確かめる。

use std::cell::RefCell;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, CheckedBindings, ConstantBinding, DType, OperandBinding, OperandConstant, OperandSpec,
    PipelineHandle, validate_dispatch_operands,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

const LIMIT: u64 = 4096;

fn pipeline() -> PipelineHandle {
    PipelineHandle::__backend_new(3, 7)
}

fn buffer(id: u64, size: u64) -> BufferHandle {
    BufferHandle::__backend_new(1, id, 7, size, BufferUsage::STORAGE)
}

/// F32 の 1 次元の宣言。必要バイト数は `shape` の 4 倍。
fn spec(slot: u32, shape: &[u64], alignment: u32) -> OperandSpec<'_> {
    OperandSpec {
        slot,
        dtype: DType::F32,
        shape,
        stride: &[1],
        alignment,
    }
}

/// 容量の関数が受けた `slot` を記録しながら作る。値は `Debug` を持たないので、作れたときは `Ok(())` にする。
fn check(
    declared: &[OperandSpec<'_>],
    bindings: &[Binding<'_>],
    consts: &[ConstantBinding<'_>],
    capacity: impl Fn(&Binding<'_>) -> Result<u64, ContractError>,
) -> (Result<(), ContractError>, Vec<u32>) {
    let seen = RefCell::new(Vec::new());
    let pipeline = pipeline();
    let result = CheckedBindings::__backend_check(
        &pipeline,
        bindings,
        consts,
        declared,
        |b| {
            seen.borrow_mut().push(b.slot);
            capacity(b)
        },
        LIMIT,
    )
    .map(|_| ());
    (result, seen.into_inner())
}

fn assert_id(result: &Result<(), ContractError>, id: &str) {
    match result {
        Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with(id), "{id}: {m}"),
        other => panic!("{id}: unexpected {other:?}"),
    }
}

#[test]
fn checked_bindings_returns_what_was_passed_and_the_values_at_creation() {
    let pipeline = pipeline();
    let (a, b) = (buffer(1, 64), buffer(2, 32));
    // slot の順と並びの順を変え、容量が並びの位置で引けることを見る。
    let bindings = [Binding::new(5, &a, 16), Binding::new(2, &b, 0)];
    let bytes = [1u8, 2, 3, 4];
    let consts = [ConstantBinding::new(9, &bytes)];
    let declared = [spec(2, &[8], 0), spec(5, &[4], 16), spec(9, &[1], 0)];
    let Ok(checked) = CheckedBindings::__backend_check(
        &pipeline,
        &bindings,
        &consts,
        &declared,
        |b| Ok(b.buffer.size()),
        LIMIT,
    ) else {
        panic!("a valid declaration must pass");
    };
    assert!(std::ptr::eq(checked.pipeline(), &pipeline));
    assert!(std::ptr::eq(checked.bindings(), &bindings[..]));
    assert!(std::ptr::eq(checked.constants(), &consts[..]));
    assert_eq!(checked.__backend_device_id(), 7);
    assert_eq!(checked.__backend_max_buffer_bytes(), LIMIT);
    assert_eq!(checked.__backend_capacity(0), Some(64));
    assert_eq!(checked.__backend_capacity(1), Some(32));
    assert_eq!(checked.__backend_capacity(2), None);
}

/// device の識別子はパイプラインのもので、束縛のバッファの device とは比べない。
#[test]
fn checked_bindings_takes_the_device_from_the_pipeline() {
    let pipeline = pipeline();
    let other = BufferHandle::__backend_new(1, 1, 8, 16, BufferUsage::STORAGE);
    let bindings = [Binding::new(0, &other, 0)];
    let Ok(checked) = CheckedBindings::__backend_check(
        &pipeline,
        &bindings,
        &[],
        &[spec(0, &[4], 0)],
        |b| Ok(b.buffer.size()),
        LIMIT,
    ) else {
        panic!("a valid declaration must pass");
    };
    assert_eq!(checked.__backend_device_id(), 7);
}

/// 読み出した借用は、値そのものより長く使える。
#[test]
fn checked_bindings_readers_return_the_original_borrows() {
    let pipeline = pipeline();
    let a = buffer(1, 16);
    let bindings = [Binding::new(0, &a, 0)];
    let (read_pipeline, read_bindings, read_consts) = {
        let Ok(checked) = CheckedBindings::__backend_check(
            &pipeline,
            &bindings,
            &[],
            &[spec(0, &[4], 0)],
            |b| Ok(b.buffer.size()),
            LIMIT,
        ) else {
            panic!("a valid declaration must pass");
        };
        (checked.pipeline(), checked.bindings(), checked.constants())
    };
    assert_eq!(read_pipeline.__backend_id(), 3);
    assert_eq!(read_bindings.len(), 1);
    assert!(read_consts.is_empty());
}

#[test]
fn checked_bindings_accepts_an_empty_set() {
    let (result, seen) = check(&[], &[], &[], |_| Err(ContractError::DeviceMismatch));
    assert_eq!(result, Ok(()));
    assert!(seen.is_empty());
}

#[test]
fn checked_bindings_looks_up_each_binding_once_in_order() {
    let a = buffer(1, 16);
    let bindings = [
        Binding::new(5, &a, 0),
        Binding::new(2, &a, 0),
        Binding::new(3, &a, 0),
    ];
    let declared = [spec(2, &[4], 0), spec(3, &[4], 0), spec(5, &[4], 0)];
    let (result, seen) = check(&declared, &bindings, &[], |b| Ok(b.buffer.size()));
    assert_eq!(result, Ok(()));
    assert_eq!(seen, vec![5, 2, 3]);
}

#[test]
fn checked_bindings_rejects_c8_and_c7_without_a_lookup() {
    let a = buffer(1, 16);
    let four = [0u8; 4];
    let one = [Binding::new(0, &a, 0)];
    let undeclared = [Binding::new(0, &a, 0), Binding::new(4, &a, 0)];
    let twice = [Binding::new(0, &a, 0), Binding::new(0, &a, 0)];
    let shared_slot = [ConstantBinding::new(0, &four)];
    let over = [LIMIT / 4 + 1];
    let cases: [(
        &str,
        OperandSpec<'_>,
        &[Binding<'_>],
        &[ConstantBinding<'_>],
    ); 6] = [
        ("C8:", spec(0, &[0], 0), &one, &[]),
        ("C8:", spec(0, &[u64::MAX], 0), &one, &[]),
        ("C8:", spec(0, &over, 0), &one, &[]),
        ("C7:", spec(0, &[4], 0), &undeclared, &[]),
        ("C7:", spec(0, &[4], 0), &twice, &[]),
        ("C7:", spec(0, &[1], 0), &one, &shared_slot),
    ];
    for (id, declared, bindings, consts) in cases {
        let (result, seen) = check(&[declared], bindings, consts, |_| {
            Err(ContractError::DeviceMismatch)
        });
        assert_id(&result, id);
        assert!(seen.is_empty(), "{id}: {seen:?}");
    }
}

#[test]
fn checked_bindings_returns_the_lookup_error_unchanged_and_stops_there() {
    let a = buffer(1, 16);
    let bindings = [
        Binding::new(0, &a, 0),
        Binding::new(1, &a, 0),
        Binding::new(2, &a, 0),
    ];
    let declared = [spec(0, &[4], 0), spec(1, &[4], 0), spec(2, &[4], 0)];
    for error in [
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("lookup".into()),
    ] {
        let (result, seen) = check(&declared, &bindings, &[], |b| match b.slot {
            0 => Ok(16),
            1 => Err(error.clone()),
            _ => Err(ContractError::Timeout),
        });
        assert_eq!(result, Err(error));
        assert_eq!(seen, vec![0, 1]);
    }
}

/// 前の束縛の C4 は後の束縛の `Err` より先に、束縛の `Err` は C5・C6 より先に返る。
#[test]
fn checked_bindings_orders_the_lookup_error_between_c4_and_c5() {
    let a = buffer(1, 16);
    let bindings = [Binding::new(0, &a, 4), Binding::new(1, &a, 0)];
    let short = [0u8; 2];
    let consts = [ConstantBinding::new(2, &short)];
    let lookup = |b: &Binding<'_>| match b.slot {
        0 => Ok(b.buffer.size()),
        _ => Err(ContractError::DeviceMismatch),
    };

    let c4_first = [spec(0, &[4], 0), spec(1, &[4], 0), spec(2, &[1], 0)];
    let (result, seen) = check(&c4_first, &bindings, &consts, lookup);
    assert_id(&result, "C4:");
    assert_eq!(seen, vec![0]);

    // slot 0 は offset 4 が 16 の倍数でなく（C5）、定数は 2 バイト足りない（C6）。
    let c5_and_c6 = [spec(0, &[1], 16), spec(1, &[4], 0), spec(2, &[1], 0)];
    let (result, seen) = check(&c5_and_c6, &bindings, &consts, lookup);
    assert_eq!(result, Err(ContractError::DeviceMismatch));
    assert_eq!(seen, vec![0, 1]);
}

/// 容量の関数が `Err` を返さない入力では、`validate_dispatch_operands` と値まで同じ結果になる。
#[test]
fn checked_bindings_matches_the_plain_check() {
    let a = buffer(1, 16);
    let four = [0u8; 4];
    let consts = [ConstantBinding::new(1, &four)];
    let mut ids = Vec::new();
    for shape in [[0u64], [1], [2], [4], [LIMIT / 4], [LIMIT / 4 + 1]] {
        for offset in [0u64, 4, 8, 16, 1000] {
            for alignment in [0u32, 4, 16] {
                for const_shape in [[1u64], [2]] {
                    let bindings = [Binding::new(0, &a, offset)];
                    // slot 0 の宣言は 2 件。C4 は後の、C5 は先の宣言を使う。
                    let declared = [
                        spec(0, &[1], alignment),
                        spec(0, &shape, 0),
                        spec(1, &const_shape, 0),
                    ];
                    let (result, _) = check(&declared, &bindings, &consts, |b| Ok(b.buffer.size()));
                    let plain = validate_dispatch_operands(
                        &declared,
                        &[OperandBinding { slot: 0, offset }],
                        &[OperandConstant {
                            slot: 1,
                            bytes: &four,
                        }],
                        |_| Some(a.size()),
                        LIMIT,
                    );
                    assert_eq!(result, plain);
                    ids.push(match result {
                        Ok(()) => "ok".to_owned(),
                        Err(ContractError::InvalidArgument(m)) => m.chars().take(2).collect(),
                        Err(other) => panic!("unexpected {other:?}"),
                    });
                }
            }
        }
    }
    for id in ["ok", "C8", "C4", "C5", "C6"] {
        assert!(ids.iter().any(|x| x == id), "{id} is not covered");
    }
}
