//! 背後実装の集合の作る口・読む口を、公開のパスだけで行ごとに確かめる（TASK-139 のポインタ）。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::BackendKind;

const UNKNOWN: u32 = 1 << 20;
const ELEMENTS: [BackendSet; 4] = [
    BackendSet::METAL,
    BackendSet::VULKAN,
    BackendSet::CUDA,
    BackendSet::DX12_COMPUTE,
];

// TASK-139 のポインタ（`all` の行）
#[test]
fn all_has_every_element() {
    const A: BackendSet = BackendSet::all();
    assert_eq!(A.bits(), 0b1111);
    assert!(A.is_all());
    for e in ELEMENTS {
        assert!(A.contains(e));
    }
    assert!(!A.contains(BackendSet::from_bits_retain(UNKNOWN)));
}

// TASK-139 のポインタ（`bits` の行）
#[test]
fn bits_returns_stored_value_including_unknown() {
    const B: u32 = BackendSet::from_bits_retain(0b1010).bits();
    assert_eq!(B, 0b1010);
    assert_eq!(BackendSet::empty().bits(), 0);
    for x in [0, 0b1010, UNKNOWN, 1 | UNKNOWN, u32::MAX] {
        assert_eq!(BackendSet::from_bits_retain(x).bits(), x);
    }
}

// TASK-139 のポインタ（`empty` の行）
#[test]
fn empty_has_no_element() {
    const E: BackendSet = BackendSet::empty();
    assert_eq!(E.bits(), 0);
    assert!(E.is_empty());
    assert!(!E.is_all());
    assert_eq!(BackendSet::from_bits(0), Some(E));
    assert!(E.contains(E));
    assert!(!E.contains(BackendSet::METAL));
    assert!(!BackendSet::all().intersects(E));
}

// TASK-139 のポインタ（`from_bits` の行）
#[test]
fn from_bits_accepts_only_known_bits() {
    for x in [0, 1, 2, 4, 8, 0b1111] {
        assert_eq!(BackendSet::from_bits(x).map(BackendSet::bits), Some(x));
    }
    for x in [1 << 4, UNKNOWN, 1 | UNKNOWN, u32::MAX] {
        assert_eq!(BackendSet::from_bits(x), None);
    }
}

// TASK-139 のポインタ（`from_bits_retain` の行）
#[test]
fn from_bits_retain_keeps_unknown_bits() {
    for x in [UNKNOWN, 1 | UNKNOWN, u32::MAX] {
        let s = BackendSet::from_bits_retain(x);
        assert_eq!(s.bits(), x);
        assert_ne!(s, BackendSet::from_bits_truncate(x));
    }
    for x in [0, 1, 0b1010, 0b1111] {
        assert_eq!(
            BackendSet::from_bits_retain(x),
            BackendSet::from_bits(x).unwrap()
        );
    }
}

// TASK-139 のポインタ（`from_bits_truncate` の行）
#[test]
fn from_bits_truncate_drops_unknown_bits() {
    assert_eq!(
        BackendSet::from_bits_truncate(1 | UNKNOWN),
        BackendSet::METAL
    );
    assert_eq!(BackendSet::from_bits_truncate(UNKNOWN), BackendSet::empty());
    assert_eq!(BackendSet::from_bits_truncate(u32::MAX), BackendSet::all());
    for x in [0, 1, 0b1010, 0b1111] {
        assert_eq!(BackendSet::from_bits_truncate(x).bits(), x);
    }
}

// TASK-139 のポインタ（`contains` の行）
#[test]
fn contains_checks_subset() {
    let all = BackendSet::all();
    for e in ELEMENTS {
        assert!(all.contains(e));
        assert!(!e.contains(all));
        assert!(e.contains(BackendSet::empty()));
    }
    for s in [
        BackendSet::empty(),
        all,
        BackendSet::from_bits_retain(UNKNOWN),
        BackendSet::from_bits_retain(1 | UNKNOWN),
    ] {
        assert!(s.contains(BackendSet::empty()));
    }
    assert!(!BackendSet::empty().contains(BackendSet::METAL));
    let with_unknown = BackendSet::from_bits_retain(1 | UNKNOWN);
    let unknown = BackendSet::from_bits_retain(UNKNOWN);
    assert!(with_unknown.contains(unknown));
    assert!(!unknown.contains(with_unknown));
}

// TASK-139 のポインタ（`intersects` の行）
#[test]
fn intersects_checks_common_element() {
    assert!(BackendSet::all().intersects(BackendSet::VULKAN));
    assert!(!BackendSet::METAL.intersects(BackendSet::VULKAN));
    for s in [BackendSet::all(), BackendSet::METAL, BackendSet::empty()] {
        assert!(!s.intersects(BackendSet::empty()));
        assert!(!BackendSet::empty().intersects(s));
    }
    let unknown = BackendSet::from_bits_retain(UNKNOWN);
    assert!(unknown.intersects(unknown));
    assert!(!unknown.intersects(BackendSet::all()));
}

// TASK-139 のポインタ（`is_all` の行）
#[test]
fn is_all_ignores_unknown_bits() {
    assert!(BackendSet::all().is_all());
    assert!(BackendSet::from_bits_retain(0b1111 | UNKNOWN).is_all());
    assert!(!BackendSet::from_bits_retain(0b0111).is_all());
    assert!(!BackendSet::empty().is_all());
    assert!(!BackendSet::from_bits_retain(UNKNOWN).is_all());
}

// TASK-139 のポインタ（`is_empty` の行）
#[test]
fn is_empty_is_true_only_for_zero_bits() {
    assert!(BackendSet::empty().is_empty());
    assert!(!BackendSet::from_bits_retain(UNKNOWN).is_empty());
    assert!(!BackendSet::METAL.is_empty());
    assert!(BackendSet::from_bits_truncate(UNKNOWN).is_empty());
}

// TASK-139 のポインタ（`from_name` の行）
#[test]
fn from_name_matches_exact_constant_names() {
    let table = [
        ("METAL", BackendSet::METAL),
        ("VULKAN", BackendSet::VULKAN),
        ("CUDA", BackendSet::CUDA),
        ("DX12_COMPUTE", BackendSet::DX12_COMPUTE),
    ];
    for (name, set) in table {
        let got = BackendSet::from_name(name);
        assert_eq!(got, Some(set));
        assert!(got.unwrap().to_kind().is_some());
    }
    for name in ["", "metal", "Metal", " METAL", "METAL ", "DX12", "UNKNOWN"] {
        assert_eq!(BackendSet::from_name(name), None, "{name:?}");
    }
}

// TASK-139 のポインタ（`from_kind`・`to_kind` の橋の行）
#[test]
fn kind_round_trip_and_none_cases() {
    let kinds = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
    ];
    for k in kinds {
        assert_eq!(BackendSet::from_kind(k).to_kind(), Some(k));
    }
    for s in [
        BackendSet::empty(),
        BackendSet::from_bits_retain(1 | 2),
        BackendSet::all(),
        BackendSet::from_bits_retain(UNKNOWN),
        BackendSet::from_bits_retain(1 | UNKNOWN),
    ] {
        assert_eq!(s.to_kind(), None);
    }
}
