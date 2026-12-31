//! TLAS のインスタンスの検査を、外の crate から公開のパスだけで固定する統合テスト（TASK-2085）。
//!
//! 期待は値のリテラルで書く。断る行に置く外れは 1 つだけ。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, BlasHandle, TlasInstance, check_tlas_instances,
};

type Checked = Result<(), ContractError>;

const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
const RETURN: F = F::ALLOW_RAY_HIT_VERTEX_RETURN;

/// BLAS の識別子 `id` を指す、外れの無いインスタンス。
fn instance(id: u64) -> TlasInstance {
    TlasInstance::new(&BlasHandle::__backend_new(2, id, 1), IDENTITY, 0, 0xff)
}

fn with_custom_data(custom_data: u32) -> TlasInstance {
    let mut i = instance(1);
    i.custom_data = custom_data;
    i
}

fn with_transform(at: usize, value: f32) -> TlasInstance {
    let mut i = instance(1);
    i.transform[at] = value;
    i
}

/// どの BLAS もフラグを持たないとして照らす。
fn check_one(i: TlasInstance) -> Checked {
    check_tlas_instances(F::empty(), &[Some(i)], |_| Ok(F::empty()))
}

fn refused(result: &Checked) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn custom_data_must_fit_in_24_bits() {
    for value in [0, 16_777_215] {
        assert_eq!(check_one(with_custom_data(value)), Ok(()), "{value}");
    }
    for value in [16_777_216, u32::MAX] {
        assert!(refused(&check_one(with_custom_data(value))), "{value}");
    }
}

#[test]
fn every_transform_element_must_be_finite() {
    for at in 0..12 {
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let got = check_one(with_transform(at, value));
            assert!(refused(&got), "at={at} value={value}: {got:?}");
        }
        for value in [f32::MAX, f32::MIN, -0.0] {
            let got = check_one(with_transform(at, value));
            assert_eq!(got, Ok(()), "at={at} value={value}");
        }
    }
}

#[test]
fn vertex_return_of_the_tlas_requires_it_of_the_blas() {
    let rows = [
        (F::empty(), F::empty(), true),
        (F::empty(), RETURN, true),
        (RETURN, RETURN, true),
        (RETURN, F::empty(), false),
        (RETURN, F::ALLOW_UPDATE | F::PREFER_FAST_TRACE, false),
    ];
    for (tlas, blas, accepted) in rows {
        let got = check_tlas_instances(tlas, &[Some(instance(1))], |_| Ok(blas));
        if accepted {
            assert_eq!(got, Ok(()), "tlas={tlas:?} blas={blas:?}");
        } else {
            assert!(refused(&got), "tlas={tlas:?} blas={blas:?}: {got:?}");
        }
    }
}

#[test]
fn empty_slots_are_skipped_without_looking_up_a_blas() {
    for slots in [vec![], vec![None, None, None]] {
        for flags in [F::empty(), RETURN] {
            let got = check_tlas_instances(flags, &slots, |_| Err(ContractError::DeviceMismatch));
            assert_eq!(got, Ok(()));
        }
    }
}

#[test]
fn a_later_instance_is_checked_after_an_empty_slot() {
    let rows = [
        ("custom data", F::empty(), with_custom_data(16_777_216)),
        ("transform", F::empty(), with_transform(11, f32::NAN)),
        ("vertex return", RETURN, instance(2)),
    ];
    for (name, flags, bad) in rows {
        let mut bad = bad;
        bad.set_blas(&BlasHandle::__backend_new(2, 2, 1));
        let slots = [Some(instance(1)), None, Some(bad)];
        let got = check_tlas_instances(flags, &slots, |i| {
            Ok(if i.__backend_blas_id() == 1 {
                RETURN
            } else {
                F::empty()
            })
        });
        assert!(refused(&got), "{name}: {got:?}");
    }
}

#[test]
fn an_error_of_the_blas_lookup_is_returned_as_is() {
    let errors = [
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("unknown BLAS".to_string()),
    ];
    for error in errors {
        for flags in [F::empty(), RETURN] {
            let slots = [None, Some(instance(1))];
            let got = check_tlas_instances(flags, &slots, |_| Err(error.clone()));
            assert_eq!(got, Err(error.clone()), "flags={flags:?}");
        }
    }
}

#[test]
fn any_mask_is_accepted() {
    for mask in [0, 255] {
        let mut i = instance(1);
        i.mask = mask;
        assert_eq!(check_one(i), Ok(()), "{mask}");
    }
}
