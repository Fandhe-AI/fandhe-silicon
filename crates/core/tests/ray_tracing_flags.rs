//! 外の crate から見た、加速構造のフラグ・更新の方式・索引の形式の型（TASK-2085）。

use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as Flags, AccelerationStructureGeometryFlags as GeometryFlags,
    AccelerationStructureIndexFormat as IndexFormat, AccelerationStructureUpdateMode as UpdateMode,
};

const FLAGS: [Flags; 7] = [
    Flags::ALLOW_UPDATE,
    Flags::ALLOW_COMPACTION,
    Flags::PREFER_FAST_TRACE,
    Flags::PREFER_FAST_BUILD,
    Flags::LOW_MEMORY,
    Flags::USE_TRANSFORM,
    Flags::ALLOW_RAY_HIT_VERTEX_RETURN,
];

const GEOMETRY_FLAGS: [GeometryFlags; 2] = [
    GeometryFlags::OPAQUE,
    GeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION,
];

#[test]
fn flags_constants_are_distinct_and_do_not_overlap() {
    for (i, a) in FLAGS.into_iter().enumerate() {
        assert!(!a.is_empty());
        for (j, b) in FLAGS.into_iter().enumerate() {
            if i != j {
                assert_ne!(a, b);
                assert!(!a.contains(b));
            }
        }
    }
}

#[test]
fn the_empty_flags_value_holds_nothing_and_is_held_by_all() {
    let empty = Flags::empty();
    assert!(empty.is_empty());
    assert!(empty.contains(Flags::empty()));
    for a in FLAGS {
        assert!(!empty.contains(a));
        assert!(a.contains(empty));
    }
}

#[test]
fn every_subset_of_flags_holds_exactly_its_members() {
    for mask in 0u32..(1 << 7) {
        let value = FLAGS
            .into_iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .fold(Flags::empty(), |acc, (_, a)| acc | a);
        assert_eq!(value.is_empty(), mask == 0);
        assert!(value.contains(Flags::empty()));
        for (i, a) in FLAGS.into_iter().enumerate() {
            assert_eq!(value.contains(a), mask & (1 << i) != 0);
        }
    }
}

#[test]
fn flags_contains_needs_every_member_of_the_argument() {
    let both = Flags::ALLOW_UPDATE | Flags::ALLOW_COMPACTION;
    assert!(both.contains(both));
    assert!(!Flags::ALLOW_UPDATE.contains(both));
    assert!(!Flags::ALLOW_COMPACTION.contains(both));
    assert!(!Flags::empty().contains(both));
    assert!((both | Flags::LOW_MEMORY).contains(both));
    assert!(!(Flags::ALLOW_UPDATE | Flags::LOW_MEMORY).contains(both));
}

#[test]
fn flags_bitor_assign_matches_bitor() {
    for a in FLAGS {
        for b in FLAGS {
            let mut value = a;
            value |= b;
            assert_eq!(value, a | b);
            value |= b;
            assert_eq!(value, a | b);
        }
    }
}

#[test]
fn geometry_flags_constants_are_distinct_and_do_not_overlap() {
    for (i, a) in GEOMETRY_FLAGS.into_iter().enumerate() {
        assert!(!a.is_empty());
        for (j, b) in GEOMETRY_FLAGS.into_iter().enumerate() {
            if i != j {
                assert_ne!(a, b);
                assert!(!a.contains(b));
            }
        }
    }
}

#[test]
fn the_empty_geometry_flags_value_holds_nothing_and_is_held_by_all() {
    let empty = GeometryFlags::empty();
    assert!(empty.is_empty());
    assert!(empty.contains(GeometryFlags::empty()));
    for a in GEOMETRY_FLAGS {
        assert!(!empty.contains(a));
        assert!(a.contains(empty));
    }
}

#[test]
fn every_subset_of_geometry_flags_holds_exactly_its_members() {
    for mask in 0u32..(1 << 2) {
        let value = GEOMETRY_FLAGS
            .into_iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .fold(GeometryFlags::empty(), |acc, (_, a)| acc | a);
        assert_eq!(value.is_empty(), mask == 0);
        assert!(value.contains(GeometryFlags::empty()));
        for (i, a) in GEOMETRY_FLAGS.into_iter().enumerate() {
            assert_eq!(value.contains(a), mask & (1 << i) != 0);
        }
    }
}

#[test]
fn geometry_flags_contains_needs_every_member_of_the_argument() {
    let both = GeometryFlags::OPAQUE | GeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION;
    assert!(both.contains(both));
    assert!(!GeometryFlags::OPAQUE.contains(both));
    assert!(!GeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION.contains(both));
    assert!(!GeometryFlags::empty().contains(both));
}

#[test]
fn geometry_flags_bitor_assign_matches_bitor() {
    for a in GEOMETRY_FLAGS {
        for b in GEOMETRY_FLAGS {
            let mut value = a;
            value |= b;
            assert_eq!(value, a | b);
            value |= b;
            assert_eq!(value, a | b);
        }
    }
}

#[test]
fn the_update_modes_differ() {
    assert_ne!(UpdateMode::Build, UpdateMode::PreferUpdate);
}

#[test]
fn the_index_formats_have_their_byte_sizes() {
    assert_eq!(IndexFormat::Uint16.byte_size(), 2);
    assert_eq!(IndexFormat::Uint32.byte_size(), 4);
}
