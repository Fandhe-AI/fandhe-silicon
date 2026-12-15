//! 色空間の関数を、外の crate から公開のパスで全組当てる公開テスト（TASK-2320）。
//!
//! feature `graphics` の裏でだけ走る。期待値は試験の側で独立に組む。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    SurfaceColorSpace, SurfaceColorSpaces, auto_color_space, resolve_color_space,
};
use fandhe_silicon_core::texture_format::TextureFormat;

/// 具体の 7 値と、試験の側で組んだ対応する bit。
const CONCRETE: [(SurfaceColorSpace, u8); 7] = [
    (SurfaceColorSpace::Srgb, 1 << 0),
    (SurfaceColorSpace::ExtendedSrgbLinear, 1 << 1),
    (SurfaceColorSpace::DisplayP3, 1 << 2),
    (SurfaceColorSpace::Bt2100Pq, 1 << 3),
    (SurfaceColorSpace::Bt2100Hlg, 1 << 4),
    (SurfaceColorSpace::ExtendedSrgb, 1 << 5),
    (SurfaceColorSpace::ExtendedDisplayP3, 1 << 6),
];
const ALL_SPACES: [SurfaceColorSpace; 8] = [
    SurfaceColorSpace::Auto,
    SurfaceColorSpace::Srgb,
    SurfaceColorSpace::ExtendedSrgbLinear,
    SurfaceColorSpace::DisplayP3,
    SurfaceColorSpace::Bt2100Pq,
    SurfaceColorSpace::Bt2100Hlg,
    SurfaceColorSpace::ExtendedSrgb,
    SurfaceColorSpace::ExtendedDisplayP3,
];
const FORMATS: [TextureFormat; 3] = [
    TextureFormat::Rgba16Float,
    TextureFormat::Bgra8Unorm,
    TextureFormat::Rgb10a2Unorm,
];
const SRGB: u8 = 1 << 0;
const LINEAR: u8 = 1 << 1;

fn set(mask: u8) -> SurfaceColorSpaces {
    SurfaceColorSpaces::from_bits(mask).expect("mask within the 7 known bits")
}

/// bit mask に当たる部分集合を配列の順で返す。
fn subset<T: Copy>(all: &[T], mask: usize) -> Vec<T> {
    all.iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, &v)| v)
        .collect()
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

fn invalid_message<T: std::fmt::Debug>(r: Result<T, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

/// `auto_color_space` の期待を独立に組む。
fn expected_auto(format: TextureFormat, mask: u8) -> Option<SurfaceColorSpace> {
    if format == TextureFormat::Rgba16Float && mask & LINEAR != 0 {
        Some(SurfaceColorSpace::ExtendedSrgbLinear)
    } else if mask & SRGB != 0 {
        Some(SurfaceColorSpace::Srgb)
    } else {
        None
    }
}

// HDR の判定は 8 値すべてで、真が 5 値・偽が 3 値。
#[test]
fn is_hdr_all_values() {
    let hdr = [
        SurfaceColorSpace::ExtendedSrgbLinear,
        SurfaceColorSpace::ExtendedSrgb,
        SurfaceColorSpace::ExtendedDisplayP3,
        SurfaceColorSpace::Bt2100Pq,
        SurfaceColorSpace::Bt2100Hlg,
    ];
    let mut counts = (0, 0);
    for space in ALL_SPACES {
        assert_eq!(space.is_hdr(), hdr.contains(&space), "{space:?}");
        if space.is_hdr() {
            counts.0 += 1;
        } else {
            counts.1 += 1;
        }
    }
    assert_eq!(counts, (5, 3));
}

// 具体の 7 値は互いに異なる 1 bit に写り、`Auto` には写らない。
#[test]
fn flag_maps_concrete_values_to_distinct_bits() {
    let mut sum = 0u8;
    for (space, bit) in CONCRETE {
        let flag = space.flag().expect("concrete value has a flag");
        assert_eq!(flag.bits().count_ones(), 1, "{space:?}");
        assert_eq!(flag.bits(), bit, "{space:?}");
        assert_eq!(sum & flag.bits(), 0, "{space:?} overlaps");
        sum |= flag.bits();
    }
    assert_eq!(sum, SurfaceColorSpaces::all().bits());
    assert_eq!(SurfaceColorSpace::Auto.flag(), None);
}

// 集合の作成・和・包含・空と全体の判定を全値で照らす。
#[test]
fn set_operations() {
    for b in 0..=255u8 {
        match SurfaceColorSpaces::from_bits(b) {
            None => assert_ne!(b & !0x7f, 0, "{b:#x}"),
            Some(s) => {
                assert_eq!(b & !0x7f, 0, "{b:#x}");
                assert_eq!(s.bits(), b);
                assert_eq!(s.is_empty(), b == 0);
            }
        }
    }
    assert_eq!(SurfaceColorSpaces::all().bits(), 0x7f);
    assert_eq!(SurfaceColorSpaces::empty().bits(), 0);
    assert!(SurfaceColorSpaces::empty().is_empty());
    assert!(!SurfaceColorSpaces::all().is_empty());
    for (space, _) in CONCRETE {
        assert!(!space.flag().unwrap().is_empty());
    }
    for a in 0..128u8 {
        for b in 0..128u8 {
            assert_eq!(set(a).union(set(b)).bits(), a | b);
            assert_eq!(set(a).contains(set(b)), a & b == b, "{a:#x} {b:#x}");
        }
        assert!(set(a).contains(SurfaceColorSpaces::empty()));
        assert!(SurfaceColorSpaces::all().contains(set(a)));
    }
}

// `Auto` の選び方を 3 形式 x 128 集合で照らし、選ばれない値も確かめる。
#[test]
fn auto_color_space_all_formats_and_sets() {
    for format in FORMATS {
        for mask in 0..128u8 {
            let got = auto_color_space(format, set(mask));
            assert_eq!(got, expected_auto(format, mask), "{format:?} {mask:#x}");
            assert!(matches!(
                got,
                None | Some(SurfaceColorSpace::Srgb | SurfaceColorSpace::ExtendedSrgbLinear)
            ));
        }
    }
    // 線形の bit だけの集合は、`Rgba16Float` 以外では何も選ばれない。
    assert_eq!(
        auto_color_space(TextureFormat::Bgra8Unorm, set(LINEAR)),
        None
    );
    assert_eq!(
        auto_color_space(TextureFormat::Rgba16Float, SurfaceColorSpaces::all()),
        Some(SurfaceColorSpace::ExtendedSrgbLinear)
    );
}

// 具体の値は集合だけで決まり、形式と形式の一覧に依らない。
#[test]
fn resolve_concrete_all_sets() {
    let mut without_p3 = 0;
    for (space, bit) in CONCRETE {
        for mask in 0..128u8 {
            for format in FORMATS {
                for fmask in 0..8usize {
                    let formats = subset(&FORMATS, fmask);
                    let got = resolve_color_space(space, format, &formats, set(mask));
                    if mask & bit != 0 {
                        assert_eq!(got, Ok(space), "{space:?} {mask:#x}");
                    } else {
                        assert!(is_invalid(&got), "{space:?} {mask:#x}");
                        if space == SurfaceColorSpace::ExtendedDisplayP3
                            && format == FORMATS[0]
                            && fmask == 7
                        {
                            without_p3 += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(without_p3, 64);
}

// `Auto` は形式が一覧にあるときだけ `auto_color_space` の結果になる。
#[test]
fn resolve_auto_all_inputs() {
    for format in FORMATS {
        for fmask in 0..8usize {
            let formats = subset(&FORMATS, fmask);
            for mask in 0..128u8 {
                let got = resolve_color_space(SurfaceColorSpace::Auto, format, &formats, set(mask));
                match (formats.contains(&format), expected_auto(format, mask)) {
                    (true, Some(v)) => assert_eq!(got, Ok(v), "{format:?} {fmask} {mask:#x}"),
                    _ => assert!(is_invalid(&got), "{format:?} {fmask} {mask:#x}"),
                }
            }
        }
    }
}

// 拒否の文は英語（ASCII）で、操作の名前で始まり、指定した色空間と形式の名前を含む。
#[test]
fn resolve_reject_message() {
    let mut rejected = 0;
    for requested in ALL_SPACES {
        for format in FORMATS {
            for fmask in 0..8usize {
                let formats = subset(&FORMATS, fmask);
                for mask in 0..128u8 {
                    let got = resolve_color_space(requested, format, &formats, set(mask));
                    if got.is_ok() {
                        continue;
                    }
                    rejected += 1;
                    let m = invalid_message(got);
                    assert!(m.is_ascii(), "{m}");
                    assert!(m.starts_with("resolve_color_space"), "{m}");
                    assert!(m.contains(&format!("color space {requested:?} ")), "{m}");
                    assert!(m.contains(&format!("format {format:?}")), "{m}");
                }
            }
        }
    }
    assert!(rejected > 0);
}

// 古い集合で選んだ具体の値は、新しい集合に無ければ通らない。
#[test]
fn stale_set_entry_is_rejected() {
    let old = SurfaceColorSpaces::all();
    let new = set(SRGB);
    for (space, bit) in CONCRETE {
        let chosen = resolve_color_space(space, FORMATS[1], &FORMATS, old);
        assert_eq!(chosen, Ok(space));
        for formats in [&FORMATS[..], &[][..]] {
            let got = resolve_color_space(space, FORMATS[1], formats, new);
            assert_eq!(is_invalid(&got), bit != SRGB, "{space:?}");
        }
    }
}

// 既定値は `Auto`。
#[test]
fn default_is_auto() {
    assert_eq!(SurfaceColorSpace::default(), SurfaceColorSpace::Auto);
}

// 同じ入力で 2 回呼ぶと同じ結果になり、渡した並びは変わらない。
#[test]
fn calls_are_pure() {
    let formats = FORMATS.to_vec();
    for requested in ALL_SPACES {
        for format in FORMATS {
            for mask in 0..128u8 {
                let a = resolve_color_space(requested, format, &formats, set(mask));
                let b = resolve_color_space(requested, format, &formats, set(mask));
                assert_eq!(a, b);
                assert_eq!(
                    auto_color_space(format, set(mask)),
                    auto_color_space(format, set(mask))
                );
            }
        }
    }
    assert_eq!(formats, FORMATS.to_vec());
}
