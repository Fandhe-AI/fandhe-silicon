//! 表示装置の HDR 情報・提示の時刻・表示先の能力と設定を、外の crate から公開のパスで
//! 当てる公開テスト（TASK-2321）。
//!
//! feature `graphics` の裏でだけ走る。期待値は試験の側で組む。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CompositeAlphaMode, DisplayChromaticity, DisplayCoarseRange, DisplayGamut, DisplayHdrInfo,
    DisplayHeadroom, DisplayLuminance, PresentMode, PresentationTimestamp, SurfaceCapabilities,
    SurfaceColorSpace, SurfaceColorSpaces, SurfaceConfiguration, SurfaceFormatCapabilities,
    clamp_frame_latency, default_surface_configuration, frame_latency_image_count,
    resolve_color_space, validate_surface_format, validate_surface_usage,
    validate_surface_view_formats,
};
use fandhe_silicon_core::texture::TextureUsage;
use fandhe_silicon_core::texture_format::TextureFormat;

const NON_FINITE: [f32; 3] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];

/// 用途の 7 定数。部分集合は添字の bit mask で表す。
const USAGES: [TextureUsage; 7] = [
    TextureUsage::COPY_SRC,
    TextureUsage::COPY_DST,
    TextureUsage::TEXTURE_BINDING,
    TextureUsage::STORAGE_BINDING,
    TextureUsage::RENDER_ATTACHMENT,
    TextureUsage::TRANSIENT_ATTACHMENT,
    TextureUsage::STORAGE_ATOMIC,
];

/// bit mask に当たる用途の集合を作る。
fn usage_set(mask: u8) -> TextureUsage {
    USAGES
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .fold(TextureUsage::empty(), |set, (_, &u)| set | u)
}

/// `InvalidArgument` であることと文言の先頭を確かめる。
fn assert_rejected<T: std::fmt::Debug>(result: Result<T, ContractError>) {
    match result {
        Err(ContractError::InvalidArgument(m)) => {
            assert!(m.starts_with("surface configuration: "), "{m}");
        }
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn capabilities(
    formats: Vec<TextureFormat>,
    present_modes: Vec<PresentMode>,
) -> SurfaceCapabilities {
    SurfaceCapabilities::__backend_new(
        formats,
        Vec::new(),
        present_modes,
        vec![CompositeAlphaMode::Opaque],
        TextureUsage::COPY_SRC,
    )
}

#[test]
fn hdr_info_absent_items_are_none() {
    let luminance = DisplayLuminance::__backend_new(Some(1.0), None, None, None);
    let headroom = DisplayHeadroom::__backend_new(Some(2.0), None, None);
    let chromaticity = DisplayChromaticity::__backend_new(Some([0.1, 0.2]), None, None, None);
    let coarse = DisplayCoarseRange::__backend_new(Some(true), None);

    let none = DisplayHdrInfo::__backend_new(None, None, None, None, None);
    assert_eq!(none.luminance, None);
    assert_eq!(none.headroom, None);
    assert_eq!(none.chromaticity, None);
    assert_eq!(none.coarse, None);
    assert_eq!(none.bits_per_color, None);

    for present in 0..5 {
        let info = DisplayHdrInfo::__backend_new(
            (present == 0).then_some(luminance),
            (present == 1).then_some(headroom),
            (present == 2).then_some(chromaticity),
            (present == 3).then_some(coarse),
            (present == 4).then_some(10),
        );
        assert_eq!(info.luminance, (present == 0).then_some(luminance));
        assert_eq!(info.headroom, (present == 1).then_some(headroom));
        assert_eq!(info.chromaticity, (present == 2).then_some(chromaticity));
        assert_eq!(info.coarse, (present == 3).then_some(coarse));
        assert_eq!(info.bits_per_color, (present == 4).then_some(10));
    }
}

#[test]
fn luminance_non_finite_is_none() {
    let base = [Some(1000.0), Some(600.0), Some(0.5), Some(203.0)];
    for i in 0..base.len() {
        for bad in NON_FINITE {
            let mut input = base;
            input[i] = Some(bad);
            let mut expected = base;
            expected[i] = None;
            let l = DisplayLuminance::__backend_new(input[0], input[1], input[2], input[3]);
            let got = [
                l.max_nits,
                l.max_full_frame_nits,
                l.min_nits,
                l.sdr_white_nits,
            ];
            assert_eq!(got, expected);
        }
    }
}

#[test]
fn headroom_keeps_sdr_value() {
    let sdr = DisplayHeadroom::__backend_new(Some(1.0), Some(1.0), Some(1.0));
    assert_eq!(sdr.current, Some(1.0));
    assert_eq!(sdr.potential, Some(1.0));
    assert_eq!(sdr.reference, Some(1.0));

    let base = [Some(1.0), Some(4.0), Some(2.0)];
    for i in 0..base.len() {
        for bad in NON_FINITE {
            let mut input = base;
            input[i] = Some(bad);
            let mut expected = base;
            expected[i] = None;
            let h = DisplayHeadroom::__backend_new(input[0], input[1], input[2]);
            assert_eq!([h.current, h.potential, h.reference], expected);
        }
    }
}

#[test]
fn chromaticity_partial_non_finite_is_none() {
    let base: [[f32; 2]; 4] = [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06], [0.3127, 0.329]];
    for i in 0..base.len() {
        for component in 0..2 {
            for bad in NON_FINITE {
                let mut input = base.map(Some);
                let mut pair = base[i];
                pair[component] = bad;
                input[i] = Some(pair);
                let mut expected = base.map(Some);
                expected[i] = None;
                let c = DisplayChromaticity::__backend_new(input[0], input[1], input[2], input[3]);
                assert_eq!([c.red, c.green, c.blue, c.white], expected);
            }
        }
    }
}

#[test]
fn coarse_range_keeps_false_and_absent_apart() {
    let gamuts = [
        DisplayGamut::Srgb,
        DisplayGamut::DisplayP3,
        DisplayGamut::Rec2020,
    ];
    for (i, a) in gamuts.iter().enumerate() {
        for (j, b) in gamuts.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
    }
    for hdr in [Some(false), Some(true), None] {
        for gamut in gamuts {
            let range = DisplayCoarseRange::__backend_new(hdr, Some(gamut));
            assert_eq!(range.high_dynamic_range, hdr);
            assert_eq!(range.gamut, Some(gamut));
        }
    }
    let unsupported = DisplayCoarseRange::__backend_new(Some(false), None);
    let absent = DisplayCoarseRange::__backend_new(None, None);
    assert_ne!(unsupported, absent);
    assert_eq!(absent.gamut, None);
}

#[test]
fn default_configuration_values() {
    for first in [TextureFormat::Rgba16Float, TextureFormat::Bgra8Unorm] {
        let caps = capabilities(
            vec![first, TextureFormat::Rgba8Unorm],
            vec![PresentMode::Mailbox, PresentMode::Fifo],
        );
        let c = default_surface_configuration(&caps, 640, 480).unwrap();
        assert_eq!(c.usage, TextureUsage::RENDER_ATTACHMENT);
        assert_eq!(c.format, first);
        assert_eq!(c.color_space, SurfaceColorSpace::Auto);
        assert_eq!(c.width, 640);
        assert_eq!(c.height, 480);
        assert_eq!(c.present_mode, PresentMode::Fifo);
        assert_eq!(c.desired_maximum_frame_latency, 2);
        assert_eq!(c.alpha_mode, CompositeAlphaMode::Auto);
        assert_eq!(c.view_formats, Vec::new());
    }
}

#[test]
fn default_configuration_keeps_size_unchecked() {
    let caps = capabilities(vec![TextureFormat::Bgra8Unorm], Vec::new());
    for width in [0, 1, u32::MAX] {
        for height in [0, 1, u32::MAX] {
            let c = default_surface_configuration(&caps, width, height).unwrap();
            assert_eq!((c.width, c.height), (width, height));
        }
    }
}

#[test]
fn default_configuration_without_formats_is_rejected() {
    let caps = capabilities(Vec::new(), vec![PresentMode::Fifo]);
    assert_rejected(default_surface_configuration(&caps, 1, 1));
}

#[test]
fn usage_outside_the_supported_set_is_rejected() {
    for usage in 0_u8..128 {
        for supported in 0_u8..128 {
            let result = validate_surface_usage(usage_set(usage), usage_set(supported));
            if usage != 0 && usage & !supported == 0 {
                assert!(result.is_ok(), "{usage:#b} in {supported:#b}: {result:?}");
            } else {
                assert_rejected(result);
            }
        }
    }
}

#[test]
fn frame_latency_is_clamped() {
    for requested in 0_u32..=5 {
        for min in 0_u32..=4 {
            for max in 0_u32..=4 {
                // 範囲の中で `requested` に最も近い値。範囲が空なら `None`。
                let expected = (min..=max).min_by_key(|v| v.abs_diff(requested));
                assert_eq!(
                    clamp_frame_latency(requested, min, max),
                    expected,
                    "({requested}, {min}, {max})"
                );
            }
        }
    }

    const M: u32 = u32::MAX;
    for (requested, min, max, expected) in [
        (M, 0, M, Some(M)),
        (M, 1, 3, Some(3)),
        (0, M, M, Some(M)),
        (2, 0, M, Some(2)),
        (0, M, 0, None),
        (M, M, M - 1, None),
    ] {
        assert_eq!(clamp_frame_latency(requested, min, max), expected);
    }

    assert_eq!(frame_latency_image_count(0), Some(1));
    assert_eq!(frame_latency_image_count(2), Some(3));
    assert_eq!(frame_latency_image_count(M - 1), Some(M));
    assert_eq!(frame_latency_image_count(M), None);
}

#[test]
fn view_formats_accept_only_srgb_difference() {
    // sRGB の接尾を外した名前。ASTC はチャネルの名前が同じ置き換えで外れる。
    let names: Vec<(TextureFormat, String)> = TextureFormat::all()
        .iter()
        .map(|&f| (f, format!("{f:?}").replace("UnormSrgb", "Unorm")))
        .collect();

    let mut accepted = 0_usize;
    for (format, base) in &names {
        for (view, view_base) in &names {
            let result = validate_surface_view_formats(*format, &[*view]);
            if format == view || base == view_base {
                assert!(result.is_ok(), "{format:?} {view:?}: {result:?}");
                accepted += 1;
            } else {
                assert_rejected(result);
            }
        }
    }
    // 118 の同じ形式と、sRGB の対 23 組（ASTC 以外 9・ASTC 14）の両向き。
    assert_eq!(names.len(), 118);
    assert_eq!(accepted, 118 + 2 * (9 + 14));
}

#[test]
fn timestamps_compare_and_subtract() {
    let values = [0, 1, 2, u128::MAX];
    for a in values {
        let ta = PresentationTimestamp::from_nanos(a);
        assert_eq!(ta.as_nanos(), a);
        for b in values {
            let tb = PresentationTimestamp::from_nanos(b);
            assert_eq!(ta == tb, a == b);
            assert_eq!(ta.cmp(&tb), a.cmp(&b));
            let expected = if a >= b { Some(a - b) } else { None };
            assert_eq!(ta.checked_duration_since(tb), expected);
        }
    }
}

#[test]
fn configuration_fields_can_be_replaced() {
    let mut c = SurfaceConfiguration::__backend_new(TextureFormat::Bgra8Unorm, 1, 2);
    c.usage = TextureUsage::COPY_DST;
    c.format = TextureFormat::Rgba16Float;
    c.color_space = SurfaceColorSpace::DisplayP3;
    c.width = 3;
    c.height = 4;
    c.present_mode = PresentMode::Immediate;
    c.desired_maximum_frame_latency = 5;
    c.alpha_mode = CompositeAlphaMode::Opaque;
    c.view_formats = vec![TextureFormat::Rgba8Unorm];

    assert_eq!(c.usage, TextureUsage::COPY_DST);
    assert_eq!(c.format, TextureFormat::Rgba16Float);
    assert_eq!(c.color_space, SurfaceColorSpace::DisplayP3);
    assert_eq!(c.width, 3);
    assert_eq!(c.height, 4);
    assert_eq!(c.present_mode, PresentMode::Immediate);
    assert_eq!(c.desired_maximum_frame_latency, 5);
    assert_eq!(c.alpha_mode, CompositeAlphaMode::Opaque);
    assert_eq!(c.view_formats, [TextureFormat::Rgba8Unorm]);
}

/// `Auto` を除く色空間の 7 値。
const NAMED_COLOR_SPACES: [SurfaceColorSpace; 7] = [
    SurfaceColorSpace::Srgb,
    SurfaceColorSpace::ExtendedSrgbLinear,
    SurfaceColorSpace::DisplayP3,
    SurfaceColorSpace::Bt2100Pq,
    SurfaceColorSpace::Bt2100Hlg,
    SurfaceColorSpace::ExtendedSrgb,
    SurfaceColorSpace::ExtendedDisplayP3,
];

/// 形式の 2 つの一覧を指定して能力を作る。
fn format_lists(
    formats: Vec<TextureFormat>,
    format_capabilities: Vec<SurfaceFormatCapabilities>,
) -> SurfaceCapabilities {
    SurfaceCapabilities::__backend_new(
        formats,
        format_capabilities,
        vec![PresentMode::Fifo],
        vec![CompositeAlphaMode::Opaque],
        TextureUsage::RENDER_ATTACHMENT,
    )
}

#[test]
fn format_for_auto_is_looked_up_in_formats() {
    let listed = TextureFormat::Bgra8Unorm;
    let paired = TextureFormat::Rgba16Float;
    let caps = format_lists(
        vec![listed],
        vec![SurfaceFormatCapabilities::__backend_new(
            paired,
            SurfaceColorSpaces::all(),
        )],
    );
    assert_eq!(
        validate_surface_format(listed, SurfaceColorSpace::Auto, &caps),
        Ok(())
    );
    assert_rejected(validate_surface_format(
        paired,
        SurfaceColorSpace::Auto,
        &caps,
    ));
}

#[test]
fn format_for_a_named_color_space_is_looked_up_in_format_capabilities() {
    let listed = TextureFormat::Bgra8Unorm;
    let paired = TextureFormat::Rgba16Float;
    let absent = TextureFormat::Rgba8Unorm;
    let caps = format_lists(
        vec![listed],
        vec![SurfaceFormatCapabilities::__backend_new(
            paired,
            SurfaceColorSpaces::all(),
        )],
    );
    for color_space in NAMED_COLOR_SPACES {
        assert_eq!(validate_surface_format(paired, color_space, &caps), Ok(()));
        assert_rejected(validate_surface_format(listed, color_space, &caps));
        assert_rejected(validate_surface_format(absent, color_space, &caps));
    }
    assert_rejected(validate_surface_format(
        absent,
        SurfaceColorSpace::Auto,
        &caps,
    ));
}

#[test]
fn format_check_does_not_read_the_color_space_set() {
    let format = TextureFormat::Rgba16Float;
    let caps = format_lists(
        Vec::new(),
        vec![SurfaceFormatCapabilities::__backend_new(
            format,
            SurfaceColorSpaces::empty(),
        )],
    );
    for color_space in NAMED_COLOR_SPACES {
        assert_eq!(validate_surface_format(format, color_space, &caps), Ok(()));
    }
}

#[test]
fn format_check_accepts_what_resolve_color_space_accepts() {
    let formats = [TextureFormat::Rgba16Float, TextureFormat::Bgra8Unorm];
    // 1 形式の状態は、`formats` にあるか（2 通り）と、項目なしか集合 3 通りの項目か。
    let states: Vec<(bool, Option<SurfaceColorSpaces>)> = [false, true]
        .into_iter()
        .flat_map(|listed| {
            [
                None,
                Some(SurfaceColorSpaces::empty()),
                Some(SurfaceColorSpaces::DISPLAY_P3),
                Some(SurfaceColorSpaces::all()),
            ]
            .map(|item| (listed, item))
        })
        .collect();
    let requested: Vec<SurfaceColorSpace> = [SurfaceColorSpace::Auto]
        .into_iter()
        .chain(NAMED_COLOR_SPACES)
        .collect();

    let mut combinations = 0_usize;
    let mut resolved = vec![false; requested.len()];
    for first in &states {
        for second in &states {
            let per_format = [(formats[0], *first), (formats[1], *second)];
            let caps = format_lists(
                per_format
                    .iter()
                    .filter(|(_, (listed, _))| *listed)
                    .map(|(format, _)| *format)
                    .collect(),
                per_format
                    .iter()
                    .filter_map(|(format, (_, item))| {
                        item.map(|s| SurfaceFormatCapabilities::__backend_new(*format, s))
                    })
                    .collect(),
            );
            for (format, (_, item)) in per_format {
                let spaces = item.unwrap_or(SurfaceColorSpaces::empty());
                for (i, &color_space) in requested.iter().enumerate() {
                    combinations += 1;
                    if resolve_color_space(color_space, format, &caps.formats, spaces).is_ok() {
                        resolved[i] = true;
                        assert_eq!(
                            validate_surface_format(format, color_space, &caps),
                            Ok(()),
                            "{format:?} {color_space:?} {caps:?}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(combinations, 1024);
    assert_eq!(resolved, vec![true; requested.len()]);
}
