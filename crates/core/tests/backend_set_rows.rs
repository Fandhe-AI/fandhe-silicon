//! 背後実装の集合の作る口・読む口を、公開のパスだけで行ごとに確かめる（TASK-139 のポインタ）。

use fandhe_silicon_core::backend_set::BackendSet;
use fandhe_silicon_core::capability::BackendKind;

const UNKNOWN: u32 = 1 << 20;
const ELEMENTS: [BackendSet; 5] = [
    BackendSet::METAL,
    BackendSet::VULKAN,
    BackendSet::CUDA,
    BackendSet::DX12_COMPUTE,
    BackendSet::GL,
];

// TASK-139 のポインタ（`all` の行）
#[test]
fn all_has_every_element() {
    const A: BackendSet = BackendSet::all();
    assert_eq!(A.bits(), 0b1_1111);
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
    for x in [0, 1, 2, 4, 8, 16, 0b1_1111] {
        assert_eq!(BackendSet::from_bits(x).map(BackendSet::bits), Some(x));
    }
    for x in [1 << 5, UNKNOWN, 1 | UNKNOWN, u32::MAX] {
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
    for x in [0, 1, 0b1010, 0b1_1111] {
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
    for x in [0, 1, 0b1010, 0b1_1111] {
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
    assert!(BackendSet::from_bits_retain(0b1_1111 | UNKNOWN).is_all());
    assert!(!BackendSet::from_bits_retain(0b1111).is_all());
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
        ("GL", BackendSet::GL),
    ];
    for (name, set) in table {
        let got = BackendSet::from_name(name);
        assert_eq!(got, Some(set));
        assert!(got.unwrap().to_kind().is_some());
    }
    for name in [
        "", "metal", "Metal", " METAL", "METAL ", "gl", "DX12", "UNKNOWN",
    ] {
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
        BackendKind::Gl,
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

fn s(bits: u32) -> BackendSet {
    BackendSet::from_bits_retain(bits)
}

// TASK-139 のポインタ（`complement` の行）
#[test]
fn complement_flips_known_bits_and_drops_unknown() {
    const C: BackendSet = BackendSet::empty().complement();
    assert_eq!(C, BackendSet::all());
    assert_eq!(BackendSet::all().complement(), BackendSet::empty());
    for e in ELEMENTS {
        assert_eq!(e.complement(), BackendSet::all().difference(e));
        assert_eq!(e.complement().bits(), 0b1_1111 ^ e.bits());
        assert_eq!(e.complement().complement(), e);
    }
    assert_eq!(s(1 | UNKNOWN).complement().bits(), 0b1_1110);
    assert_eq!(s(UNKNOWN).complement(), BackendSet::all());
    assert_eq!(s(u32::MAX).complement(), BackendSet::empty());
    for x in [0, 1 | UNKNOWN, u32::MAX] {
        assert_eq!(s(x).complement().bits() & !0b1_1111, 0);
    }
}

// TASK-139 のポインタ（`difference` の行）
#[test]
fn difference_removes_other_bits_including_unknown() {
    const D: BackendSet = BackendSet::all().difference(BackendSet::METAL);
    assert_eq!(D.bits(), 0b1_1110);
    for x in [0, 0b0101, 0b1_1111, 1 | UNKNOWN] {
        let v = s(x);
        assert_eq!(v.difference(BackendSet::empty()), v);
        assert!(v.difference(v).is_empty());
    }
    assert_eq!(s(1 | UNKNOWN).difference(BackendSet::METAL).bits(), UNKNOWN);
    assert_eq!(s(1 | UNKNOWN).difference(s(UNKNOWN)).bits(), 1);
    assert!(BackendSet::all().difference(s(u32::MAX)).is_empty());
}

// TASK-139 のポインタ（`intersection` の行）
#[test]
fn intersection_keeps_common_bits() {
    const I: BackendSet = BackendSet::METAL.intersection(BackendSet::all());
    assert_eq!(I, BackendSet::METAL);
    let a = BackendSet::METAL.union(BackendSet::VULKAN);
    let b = BackendSet::VULKAN.union(BackendSet::CUDA);
    assert_eq!(a.intersection(b), BackendSet::VULKAN);
    assert_eq!(b.intersection(a), a.intersection(b));
    assert!(a.intersection(BackendSet::empty()).is_empty());
    assert_eq!(a.intersection(BackendSet::all()), a);
    assert_eq!(s(1 | UNKNOWN).intersection(s(UNKNOWN)).bits(), UNKNOWN);
    assert_eq!(
        s(1 | UNKNOWN).intersection(BackendSet::all()),
        BackendSet::METAL
    );
}

// TASK-139 のポインタ（`symmetric_difference` の行）
#[test]
fn symmetric_difference_keeps_exclusive_bits() {
    const X: BackendSet = BackendSet::METAL.symmetric_difference(BackendSet::METAL);
    assert!(X.is_empty());
    let a = BackendSet::METAL.union(BackendSet::VULKAN);
    let b = BackendSet::VULKAN.union(BackendSet::CUDA);
    assert_eq!(a.symmetric_difference(b).bits(), 0b0101);
    assert_eq!(b.symmetric_difference(a), a.symmetric_difference(b));
    assert!(a.symmetric_difference(a).is_empty());
    assert_eq!(a.symmetric_difference(BackendSet::empty()), a);
    assert_eq!(s(3 | UNKNOWN).symmetric_difference(s(UNKNOWN)).bits(), 3);
    assert_eq!(a.symmetric_difference(s(UNKNOWN)).bits(), 3 | UNKNOWN);
}

// TASK-139 のポインタ（`union` の行）
#[test]
fn union_merges_bits_and_keeps_unknown() {
    const U: BackendSet = BackendSet::METAL.union(BackendSet::CUDA);
    assert_eq!(U.bits(), 0b0101);
    let a = BackendSet::METAL.union(BackendSet::VULKAN);
    let b = BackendSet::VULKAN.union(BackendSet::CUDA);
    assert_eq!(a.union(b).bits(), 0b0111);
    assert_eq!(b.union(a), a.union(b));
    assert_eq!(a.union(BackendSet::empty()), a);
    assert_eq!(a.union(s(UNKNOWN)).bits(), 3 | UNKNOWN);
    let all = ELEMENTS
        .into_iter()
        .fold(BackendSet::empty(), BackendSet::union);
    assert_eq!(all, BackendSet::all());
}

fn pairs() -> Vec<(BackendSet, BackendSet)> {
    let samples = [
        BackendSet::empty(),
        BackendSet::METAL,
        BackendSet::all(),
        s(0b0101),
        s(UNKNOWN),
        s(1 | UNKNOWN),
        s(u32::MAX),
    ];
    let mut v = Vec::new();
    for a in samples {
        for b in samples {
            v.push((a, b));
        }
    }
    v
}

// TASK-139 のポインタ（`insert` の行）
#[test]
fn insert_adds_bits() {
    const R: BackendSet = {
        let mut x = BackendSet::METAL;
        x.insert(BackendSet::CUDA);
        x
    };
    assert_eq!(R.bits(), 5);
    let mut m = BackendSet::METAL;
    m.insert(BackendSet::METAL);
    assert_eq!(m, BackendSet::METAL);
    let mut u = BackendSet::METAL;
    u.insert(s(UNKNOWN));
    assert_eq!(u.bits(), 1 | UNKNOWN);
    for (a, b) in pairs() {
        let mut x = a;
        x.insert(b);
        assert_eq!(x, a.union(b));
    }
}

// TASK-139 のポインタ（`remove` の行）
#[test]
fn remove_drops_bits() {
    let mut a = BackendSet::all();
    a.remove(BackendSet::VULKAN);
    assert_eq!(a.bits(), 0b1_1101);
    let mut b = BackendSet::METAL;
    b.remove(BackendSet::CUDA);
    assert_eq!(b, BackendSet::METAL);
    let mut c = s(1 | UNKNOWN);
    c.remove(s(UNKNOWN));
    assert_eq!(c.bits(), 1);
    for (a, o) in pairs() {
        let mut x = a;
        x.remove(o);
        assert_eq!(x, a.difference(o));
    }
}

// TASK-139 のポインタ（`set` の行）
#[test]
fn set_inserts_or_removes_by_flag() {
    for (a, o) in pairs() {
        let mut t = a;
        t.set(o, true);
        let mut i = a;
        i.insert(o);
        assert_eq!(t, i);
        let mut f = a;
        f.set(o, false);
        let mut r = a;
        r.remove(o);
        assert_eq!(f, r);
    }
    let mut x = BackendSet::METAL;
    x.set(BackendSet::METAL, true);
    assert_eq!(x, BackendSet::METAL);
    x.set(BackendSet::CUDA, false);
    assert_eq!(x, BackendSet::METAL);
}

// TASK-139 のポインタ（`toggle` の行）
#[test]
fn toggle_flips_bits() {
    let mut a = BackendSet::METAL;
    a.toggle(BackendSet::CUDA);
    assert_eq!(a.bits(), 5);
    a.toggle(BackendSet::CUDA);
    assert_eq!(a, BackendSet::METAL);
    let mut u = BackendSet::METAL;
    u.toggle(s(UNKNOWN));
    assert_eq!(u.bits(), 1 | UNKNOWN);
    u.toggle(s(UNKNOWN));
    assert_eq!(u, BackendSet::METAL);
    for (a, o) in pairs() {
        let mut x = a;
        x.toggle(o);
        assert_eq!(x, a.symmetric_difference(o));
    }
}

// TASK-139 のポインタ（`iter` の行）
#[test]
fn iter_yields_elements_in_declaration_order_then_unknown() {
    assert_eq!(BackendSet::empty().iter().count(), 0);
    assert_eq!(BackendSet::all().iter().collect::<Vec<_>>(), ELEMENTS);
    for e in ELEMENTS {
        assert_eq!(e.iter().collect::<Vec<_>>(), [e]);
    }
    assert_eq!(
        s(1 | 4 | UNKNOWN).iter().collect::<Vec<_>>(),
        [BackendSet::METAL, BackendSet::CUDA, s(UNKNOWN)]
    );
    assert_eq!(s(UNKNOWN).iter().collect::<Vec<_>>(), [s(UNKNOWN)]);
    let two = s(UNKNOWN | (1 << 21));
    assert_eq!(two.iter().collect::<Vec<_>>(), [two]);
    for x in [0, 0b1010, 1 | UNKNOWN, u32::MAX] {
        let back = s(x).iter().fold(BackendSet::empty(), BackendSet::union);
        assert_eq!(back, s(x));
    }
}

// TASK-139 のポインタ（`iter_names` の行）
#[test]
fn iter_names_yields_named_elements_only() {
    assert_eq!(
        BackendSet::all().iter_names().collect::<Vec<_>>(),
        [
            ("METAL", BackendSet::METAL),
            ("VULKAN", BackendSet::VULKAN),
            ("CUDA", BackendSet::CUDA),
            ("DX12_COMPUTE", BackendSet::DX12_COMPUTE),
            ("GL", BackendSet::GL),
        ]
    );
    assert_eq!(
        s(2 | UNKNOWN).iter_names().collect::<Vec<_>>(),
        [("VULKAN", BackendSet::VULKAN)]
    );
    assert_eq!(s(UNKNOWN).iter_names().count(), 0);
    assert_eq!(BackendSet::empty().iter_names().count(), 0);
    for x in [0b1010, 1 | UNKNOWN, u32::MAX] {
        let v = s(x);
        for (name, set) in v.iter_names() {
            assert_eq!(BackendSet::from_name(name), Some(set));
        }
        let known = v
            .iter()
            .filter(|e| BackendSet::from_bits(e.bits()).is_some())
            .count();
        assert_eq!(v.iter_names().count(), known);
    }
}

// TASK-139 のポインタ（要素の bit の値と宣言の順）
#[test]
fn element_bits_follow_declaration_order() {
    assert_eq!(BackendSet::METAL.bits(), 1);
    assert_eq!(BackendSet::VULKAN.bits(), 2);
    assert_eq!(BackendSet::CUDA.bits(), 4);
    assert_eq!(BackendSet::DX12_COMPUTE.bits(), 8);
    assert_eq!(BackendSet::GL.bits(), 16);
    assert_eq!(BackendSet::all().bits(), 0b1_1111);
    let kinds = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];
    for (i, k) in kinds.into_iter().enumerate() {
        assert_eq!(BackendSet::from_kind(k).bits(), 1 << i);
        assert_eq!(BackendSet::from_kind(k), ELEMENTS[i]);
        assert_eq!(BackendSet::from_bits(1 << i), Some(ELEMENTS[i]));
    }
    let names: Vec<_> = BackendSet::all().iter_names().map(|(_, v)| v).collect();
    assert_eq!(names, ELEMENTS);
}
