//! `InstanceFlags` の 8 つの旗を、256 通りの組み合わせと 24 bit 分の範囲外の値で別の crate から確かめる
//! （TASK-1390 の 4/6 のポインタ）。feature なしで、公開のパスだけを使う。
//!
//! 期待値は生の `u32` の演算と字面の名前で作り、試験対象のメソッドから作らない。
//! 既知の外の bit を保つ値と、列挙・名前の口も確かめる。

use fandhe_silicon_core::instance_flags::InstanceFlags;

/// 定数と、期待する bit の位置の表。
const FLAGS: [(InstanceFlags, u32); 8] = [
    (InstanceFlags::DEBUG, 0),
    (InstanceFlags::VALIDATION, 1),
    (InstanceFlags::DISCARD_HAL_LABELS, 2),
    (InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER, 3),
    (InstanceFlags::GPU_BASED_VALIDATION, 4),
    (InstanceFlags::VALIDATION_INDIRECT_CALL, 5),
    (InstanceFlags::AUTOMATIC_TIMESTAMP_NORMALIZATION, 6),
    (InstanceFlags::STRICT_WEBGPU_COMPLIANCE, 7),
];

/// 既知の 8 bit を全部立てた値。
const ALL_BITS: u32 = 0xFF;

/// 境界の値（空・全部・1 bit の 8 つ）の bit 列。
fn boundary_bits() -> Vec<u32> {
    let mut v = vec![0, ALL_BITS];
    v.extend((0..8).map(|p| 1u32 << p));
    v
}

/// 既知の bit だけから成る値を作る。
fn flags(bits: u32) -> InstanceFlags {
    InstanceFlags::from_bits(bits).expect("known bits only")
}

/// 既知の外の bit の見本（1 bit の 3 つと、その和）。
const UNKNOWN_SAMPLES: [u32; 4] = [1 << 8, 1 << 20, 1 << 31, (1 << 8) | (1 << 20) | (1 << 31)];

/// 既知の外の bit も保つ値を作る。
fn retain(bits: u32) -> InstanceFlags {
    InstanceFlags::from_bits_retain(bits)
}

/// 8 つの定数名（宣言の順）。
fn flag_names() -> [&'static str; 8] {
    [
        "DEBUG",
        "VALIDATION",
        "DISCARD_HAL_LABELS",
        "ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER",
        "GPU_BASED_VALIDATION",
        "VALIDATION_INDIRECT_CALL",
        "AUTOMATIC_TIMESTAMP_NORMALIZATION",
        "STRICT_WEBGPU_COMPLIANCE",
    ]
}

// DEV-219
#[test]
fn each_constant_is_one_distinct_bit() {
    let mut seen = 0u32;
    for (flag, pos) in FLAGS {
        assert_eq!(flag.bits(), 1u32 << pos, "position {pos}");
        assert_eq!(flag.bits().count_ones(), 1, "position {pos}");
        assert_eq!(seen & flag.bits(), 0, "position {pos} overlaps");
        seen |= flag.bits();
    }
    let positions: Vec<u32> = FLAGS.iter().map(|(_, p)| *p).collect();
    assert_eq!(positions, (0..8).collect::<Vec<u32>>());
    assert_eq!(seen, ALL_BITS);
    assert_eq!(InstanceFlags::all().bits(), ALL_BITS);
}

// DEV-234
#[test]
fn strict_constant_is_bit_seven_and_not_in_presets() {
    let strict = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;
    assert_eq!(strict.bits(), 1 << 7);
    assert!(InstanceFlags::all().contains(strict));
    assert!(!InstanceFlags::default().contains(strict));
    assert!(!InstanceFlags::debugging().contains(strict));
    assert!(!InstanceFlags::advanced_debugging().contains(strict));
}

// DEV-219
#[test]
fn all_256_values_round_trip() {
    for b in 0..=ALL_BITS {
        let f = InstanceFlags::from_bits(b);
        assert_eq!(f.map(InstanceFlags::bits), Some(b), "bits {b:#010b}");
        assert_eq!(
            InstanceFlags::from_bits_truncate(b).bits(),
            b,
            "bits {b:#010b}"
        );
        let f = flags(b);
        for (flag, pos) in FLAGS {
            assert_eq!(f.contains(flag), b & (1 << pos) != 0, "bits {b:#010b}");
        }
        assert_eq!(f.is_empty(), b == 0, "bits {b:#010b}");
    }
}

// DEV-219
#[test]
fn bits_outside_known_are_rejected_or_dropped() {
    let mut outside = vec![256u32, u32::MAX];
    outside.extend((8..32).map(|p| 1u32 << p));
    for x in outside {
        assert_eq!(InstanceFlags::from_bits(x), None, "bits {x:#034b}");
        assert_eq!(
            InstanceFlags::from_bits_truncate(x).bits(),
            x & ALL_BITS,
            "bits {x:#034b}"
        );
    }
    for x in (8..32).map(|p| 1u32 << p) {
        for b in 0..=ALL_BITS {
            let v = b | x;
            assert_eq!(InstanceFlags::from_bits(v), None, "bits {v:#034b}");
            assert_eq!(
                InstanceFlags::from_bits_truncate(v).bits(),
                b,
                "bits {v:#034b}"
            );
        }
    }
}

// DEV-219
#[test]
fn default_is_empty() {
    let d = InstanceFlags::default();
    assert_eq!(d.bits(), 0);
    assert_eq!(d, InstanceFlags::empty());
    assert!(d.is_empty());
}

// DEV-219
#[test]
fn presets_have_expected_bits() {
    assert_eq!(InstanceFlags::debugging().bits(), 0b10_0011);
    assert_eq!(InstanceFlags::advanced_debugging().bits(), 0b11_0011);
    assert!(!InstanceFlags::debugging().contains(InstanceFlags::GPU_BASED_VALIDATION));
    assert!(InstanceFlags::advanced_debugging().contains(InstanceFlags::GPU_BASED_VALIDATION));
}

// DEV-219
#[test]
fn effective_over_all_256_values() {
    for b in 0..=ALL_BITS {
        let f = flags(b);
        let expected = if b & 0x10 != 0 { b | 0x02 } else { b };
        assert_eq!(f.effective().bits(), expected, "bits {b:#010b}");
        assert_eq!(f.bits(), b, "bits {b:#010b} changed");
        assert_eq!(f.effective().effective(), f.effective(), "bits {b:#010b}");
    }
}

// DEV-219
#[test]
fn set_operations_at_boundaries() {
    for a in boundary_bits() {
        for b in 0..=ALL_BITS {
            for (x, y) in [(a, b), (b, a)] {
                let (fx, fy) = (flags(x), flags(y));
                let msg = format!("x {x:#010b} y {y:#010b}");
                assert_eq!(fx.union(fy).bits(), x | y, "{msg}");
                assert_eq!(fx.intersection(fy).bits(), x & y, "{msg}");
                assert_eq!(fx.difference(fy).bits(), x & !y, "{msg}");
                assert_eq!(fx.contains(fy), x & y == y, "{msg}");
                assert_eq!(fx.intersects(fy), x & y != 0, "{msg}");
                let mut ins = fx;
                ins.insert(fy);
                assert_eq!(ins.bits(), x | y, "{msg}");
                let mut rem = fx;
                rem.remove(fy);
                assert_eq!(rem.bits(), x & !y, "{msg}");
            }
        }
    }
}

// DEV-219
#[test]
fn from_bits_retain_keeps_every_bit() {
    for b in 0..=ALL_BITS {
        assert_eq!(retain(b).bits(), b, "bits {b:#010b}");
        assert_eq!(
            InstanceFlags::from_bits(b),
            Some(retain(b)),
            "bits {b:#010b}"
        );
        for x in UNKNOWN_SAMPLES {
            assert_eq!(retain(b | x).bits(), b | x, "bits {:#034b}", b | x);
        }
    }
}

// DEV-219
#[test]
fn is_all_ignores_unknown_bits() {
    for b in 0..=ALL_BITS {
        assert_eq!(retain(b).is_all(), b == ALL_BITS, "bits {b:#010b}");
    }
    for x in UNKNOWN_SAMPLES {
        assert!(retain(ALL_BITS | x).is_all(), "unknown {x:#034b}");
        assert!(!retain(x).is_all(), "unknown {x:#034b}");
    }
}

// DEV-219
#[test]
fn is_empty_is_false_for_unknown_bits() {
    for x in UNKNOWN_SAMPLES {
        assert!(!retain(x).is_empty(), "unknown {x:#034b}");
    }
}

// DEV-219
#[test]
fn complement_over_all_256_values() {
    for b in 0..=ALL_BITS {
        let expected = !b & ALL_BITS;
        assert_eq!(retain(b).complement().bits(), expected, "bits {b:#010b}");
        for x in UNKNOWN_SAMPLES {
            let v = b | x;
            assert_eq!(retain(v).complement().bits(), expected, "bits {v:#034b}");
        }
    }
}

// DEV-219
#[test]
fn symmetric_difference_toggle_and_set_match_raw_bits() {
    let extras: Vec<u32> = std::iter::once(0).chain(UNKNOWN_SAMPLES).collect();
    for a in boundary_bits() {
        for b in 0..=ALL_BITS {
            for (p, q) in [(a, b), (b, a)] {
                for (&u, &v) in extras
                    .iter()
                    .flat_map(|u| extras.iter().map(move |v| (u, v)))
                {
                    let (x, y) = (p | u, q | v);
                    let (fx, fy) = (retain(x), retain(y));
                    let msg = format!("x {x:#034b} y {y:#034b}");
                    assert_eq!(fx.symmetric_difference(fy).bits(), x ^ y, "{msg}");
                    let mut on = fx;
                    on.set(fy, true);
                    assert_eq!(on.bits(), x | y, "{msg}");
                    let mut off = fx;
                    off.set(fy, false);
                    assert_eq!(off.bits(), x & !y, "{msg}");
                    let mut t = fx;
                    t.toggle(fy);
                    assert_eq!(t.bits(), x ^ y, "{msg}");
                    t.toggle(fy);
                    assert_eq!(t.bits(), x, "{msg}");
                }
            }
        }
    }
}

// DEV-219
#[test]
fn iter_yields_flags_in_declaration_order() {
    let unknown: u32 = (1 << 8) | (1 << 20);
    for b in 0..=ALL_BITS {
        let mut expected: Vec<u32> = (0..8).map(|p| 1u32 << p).filter(|m| b & m != 0).collect();
        for v in [b, b | unknown] {
            if v != b {
                expected.push(unknown);
            }
            let got: Vec<InstanceFlags> = retain(v).iter().collect();
            let bits: Vec<u32> = got.iter().map(|f| f.bits()).collect();
            assert_eq!(bits, expected, "bits {v:#034b}");
            let joined = got
                .into_iter()
                .fold(InstanceFlags::empty(), InstanceFlags::union);
            assert_eq!(joined.bits(), v, "bits {v:#034b}");
        }
    }
    assert_eq!(InstanceFlags::empty().iter().count(), 0);
}

// DEV-219
#[test]
fn iter_names_pairs_names_with_flags() {
    let expected: Vec<(&str, InstanceFlags)> = flag_names()
        .into_iter()
        .zip(FLAGS.map(|(flag, _)| flag))
        .collect();
    let all: Vec<_> = InstanceFlags::all().iter_names().collect();
    assert_eq!(all, expected);
    for x in UNKNOWN_SAMPLES {
        let got: Vec<_> = retain(ALL_BITS | x).iter_names().collect();
        assert_eq!(got, expected, "unknown {x:#034b}");
        assert_eq!(retain(x).iter_names().count(), 0, "unknown {x:#034b}");
    }
    assert_eq!(InstanceFlags::empty().iter_names().count(), 0);
}

// DEV-219
#[test]
fn from_name_is_exact_and_case_sensitive() {
    for (name, (flag, _)) in flag_names().into_iter().zip(FLAGS) {
        assert_eq!(InstanceFlags::from_name(name), Some(flag), "{name}");
        for other in [name.to_lowercase(), format!(" {name}"), format!("{name} ")] {
            assert_eq!(InstanceFlags::from_name(&other), None, "{other:?}");
        }
    }
    for name in ["", "ALL", "UNKNOWN"] {
        assert_eq!(InstanceFlags::from_name(name), None, "{name:?}");
    }
}
