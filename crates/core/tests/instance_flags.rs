//! `InstanceFlags` の 8 つの旗を、256 通りの組み合わせと 24 bit 分の範囲外の値で別の crate から確かめる
//! （TASK-1390 の 4/6 のポインタ）。feature なしで、公開のパスだけを使う。
//!
//! 期待値は生の `u32` の演算で作り、試験対象のメソッドから作らない。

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
