//! 外の crate から見た、TLAS の値とインスタンスの管理（TASK-684）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::{BlasHandle, Tlas, TlasInstance};

fn tlas(slots: u32) -> Result<Tlas, ContractError> {
    Tlas::__backend_new(5, 3, 1, slots)
}

const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

fn instance(id: u64) -> TlasInstance {
    TlasInstance::new(&BlasHandle::__backend_new(2, id, 1), IDENTITY, 0, 0xff)
}

fn identity(i: &TlasInstance) -> (u64, u64, u64) {
    (
        i.__backend_blas_generation(),
        i.__backend_blas_id(),
        i.__backend_blas_device_id(),
    )
}

#[test]
fn an_instance_copies_the_identity_of_its_blas() {
    // BLAS の handle がスコープを抜けた後も、写した値は読める。
    let mut i = {
        let first = BlasHandle::__backend_new(5, 3, 1);
        TlasInstance::new(&first, IDENTITY, 0, 0xff)
    };
    assert_eq!(identity(&i), (5, 3, 1));

    {
        let second = BlasHandle::__backend_new(u64::MAX, 0, 7);
        i.set_blas(&second);
    }
    assert_eq!(identity(&i), (u64::MAX, 0, 7));
}

/// 12 か所とも違う値の変換。
const DISTINCT: [f32; 12] = [
    1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5, 9.5, 10.5, 11.5, 12.5,
];

#[test]
fn a_new_instance_keeps_the_given_values() {
    let blas = BlasHandle::__backend_new(5, 3, 1);
    let i = TlasInstance::new(&blas, DISTINCT, 0x00ab_cdef, 0x5a);
    assert_eq!(i.transform, DISTINCT);
    assert_eq!(i.custom_data, 0x00ab_cdef);
    assert_eq!(i.mask, 0x5a);
}

#[test]
fn replacing_the_blas_keeps_the_other_fields() {
    let first = BlasHandle::__backend_new(5, 3, 1);
    let mut i = TlasInstance::new(&first, DISTINCT, 42, 0x0f);
    i.set_blas(&BlasHandle::__backend_new(6, 4, 2));
    assert_eq!(identity(&i), (6, 4, 2));
    assert_eq!(i.transform, DISTINCT);
    assert_eq!(i.custom_data, 42);
    assert_eq!(i.mask, 0x0f);
}

#[test]
fn the_tlas_returns_what_the_backend_gave() -> Result<(), ContractError> {
    for (generation, id, device_id) in [(5, 3, 1), (0, u64::MAX, 7), (u64::MAX, 7, 0)] {
        let t = Tlas::__backend_new(generation, id, device_id, 1)?;
        assert_eq!(t.__backend_generation(), generation);
        assert_eq!(t.__backend_id(), id);
        assert_eq!(t.__backend_device_id(), device_id);
    }
    Ok(())
}

#[test]
fn a_new_tlas_has_only_empty_slots() -> Result<(), ContractError> {
    for n in [0, 1, 3] {
        let t = tlas(n)?;
        let count = n as usize;
        assert_eq!(t.get().len(), count);
        assert!(t.get().iter().all(Option::is_none));
        assert_eq!(t.get().get(count), None);
        assert_eq!(t.lowest_unmodified(), 0);
    }
    Ok(())
}

#[test]
fn one_slot_is_taken_up_to_the_last_and_not_past_it() -> Result<(), ContractError> {
    for n in [1, 3] {
        let mut t = tlas(n)?;
        let count = n as usize;
        assert!(t.get_mut_single(count - 1).is_some());
        assert_eq!(t.lowest_unmodified(), n);
        assert!(t.get_mut_single(count).is_none());
        assert!(t.get_mut_single(usize::MAX).is_none());
        assert_eq!(t.lowest_unmodified(), n);
    }
    Ok(())
}

#[test]
fn a_range_is_taken_up_to_the_end_and_not_past_it() -> Result<(), ContractError> {
    let mut t = tlas(3)?;
    assert!(t.get_mut_slice(0..4).is_none());
    assert!(t.get_mut_slice(4..4).is_none());
    assert!(t.get_mut_slice(0..usize::MAX).is_none());
    assert_eq!(t.lowest_unmodified(), 0);
    assert_eq!(t.get_mut_slice(0..3).map(|s| s.len()), Some(3));
    assert_eq!(t.lowest_unmodified(), 3);
    Ok(())
}

#[test]
fn an_empty_range_raises_the_mark_to_its_end() -> Result<(), ContractError> {
    for k in 0..=3_u32 {
        let mut t = tlas(3)?;
        let at = k as usize;
        assert_eq!(t.get_mut_slice(at..at).map(|s| s.len()), Some(0));
        assert_eq!(t.lowest_unmodified(), k);
    }
    Ok(())
}

#[test]
fn a_reversed_range_is_refused_without_a_panic() -> Result<(), ContractError> {
    let mut t = tlas(3)?;
    if let Some(slot) = t.get_mut_single(0) {
        *slot = Some(instance(9));
    }
    let before = t.get().to_vec();
    let (start, end) = (2, 1);
    assert!(t.get_mut_slice(start..end).is_none());
    assert_eq!(t.get(), before);
    assert_eq!(t.lowest_unmodified(), 1);
    Ok(())
}

#[test]
fn a_position_past_the_end_changes_neither_the_slots_nor_the_mark() -> Result<(), ContractError> {
    let mut t = tlas(3)?;
    if let Some(slot) = t.get_mut_single(0) {
        *slot = Some(instance(9));
    }
    let before = t.get().to_vec();
    for index in [3, usize::MAX] {
        assert!(t.get_mut_single(index).is_none());
        assert_eq!(t.get(), before);
        assert_eq!(t.lowest_unmodified(), 1);
    }
    for range in [0..4, 4..4, 0..usize::MAX] {
        assert!(t.get_mut_slice(range).is_none());
        assert_eq!(t.get(), before);
        assert_eq!(t.lowest_unmodified(), 1);
    }
    Ok(())
}

#[test]
fn the_mark_never_goes_down() -> Result<(), ContractError> {
    let mut t = tlas(4)?;
    assert!(t.get_mut_single(2).is_some());
    assert_eq!(t.lowest_unmodified(), 3);
    assert!(t.get_mut_single(0).is_some());
    assert!(t.get_mut_slice(0..1).is_some());
    assert_eq!(t.lowest_unmodified(), 3);
    Ok(())
}

#[test]
fn an_empty_tlas_takes_only_the_empty_range() -> Result<(), ContractError> {
    let mut t = tlas(0)?;
    assert!(t.get_mut_single(0).is_none());
    assert!(t.get_mut_slice(0..1).is_none());
    assert_eq!(t.get_mut_slice(0..0).map(|s| s.len()), Some(0));
    assert_eq!(t.lowest_unmodified(), 0);
    Ok(())
}

#[test]
fn slots_keep_what_was_written() -> Result<(), ContractError> {
    let mut t = tlas(3)?;
    // TLAS と違う device の識別子を持つ BLAS も、そのまま入る。
    let other = TlasInstance::new(&BlasHandle::__backend_new(2, 11, 99), IDENTITY, 0, 0xff);
    if let Some(slot) = t.get_mut_single(0) {
        *slot = Some(other.clone());
    }
    if let Some([second, third]) = t.get_mut_slice(1..3) {
        *second = Some(instance(12));
        *third = Some(instance(13));
    }
    assert_eq!(
        t.get(),
        [Some(other), Some(instance(12)), Some(instance(13))]
    );
    if let Some(slot) = t.get_mut_single(1) {
        *slot = None;
    }
    assert_eq!(t.get().get(1), Some(&None));
    Ok(())
}

#[test]
fn every_small_range_matches_the_plain_rule() -> Result<(), ContractError> {
    for n in 0..=4_u32 {
        let count = n as usize;
        for mark in 0..=n {
            for start in 0..=count + 1 {
                for end in 0..=count + 1 {
                    let mut t = tlas(n)?;
                    let at = mark as usize;
                    assert!(t.get_mut_slice(at..at).is_some());
                    let taken = t.get_mut_slice(start..end).map(|s| s.len());
                    let accepted = start <= end && end <= count;
                    let case = format!("n={n} mark={mark} {start}..{end}");
                    assert_eq!(taken, accepted.then(|| end - start), "{case}");
                    let raised = if accepted { at.max(end) } else { at };
                    assert_eq!(t.lowest_unmodified() as usize, raised, "{case}");
                }
            }
        }
    }
    Ok(())
}
