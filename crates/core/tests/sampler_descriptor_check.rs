//! サンプラーの記述子の値の規則を、別の crate から公開のパスだけで確かめる（TASK-1945）。
//!
//! feature なしで流れる。拒否は `ContractError::InvalidArgument` の種類と、文言に欄の名前が含まれることを照らす。
//! 能力の不足は `CapabilityInsufficient` の `feature`・`required`・`actual` の全体を照らす。

use std::cell::RefCell;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::downlevel_key::{
    DOWNLEVEL_ANISOTROPIC_FILTERING, DOWNLEVEL_COMPARISON_SAMPLERS,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
};
use fandhe_silicon_core::sampler::{
    AddressMode, CompareFunction, FilterMode, MipmapFilterMode, ResolvedSampler,
    SAMPLER_SEPARATE_MIN_MAG_FILTER, SamplerBorderColor, SamplerDescriptor,
    check_sampler_descriptor,
};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 鍵ごとの段階の表と、`query` を呼んだ鍵の記録を持つ試験の中だけの実装。表に無い鍵は `S6`。
struct Caps {
    table: Vec<(FeatureId, CapabilityLevel)>,
    calls: RefCell<Vec<FeatureId>>,
}

impl Caps {
    /// 全部の鍵を `S6` で返す。
    fn all_s6() -> Self {
        Self {
            table: Vec::new(),
            calls: RefCell::new(Vec::new()),
        }
    }

    /// 指定の鍵だけ `Unsupported` で返す。
    fn unsupported(keys: &[FeatureId]) -> Self {
        Self {
            table: keys
                .iter()
                .map(|&k| (k, CapabilityLevel::Unsupported))
                .collect(),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.borrow().len()
    }
}

impl Capabilities for Caps {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.calls.borrow_mut().push(feature);
        self.table
            .iter()
            .find(|(k, _)| *k == feature)
            .map_or(CapabilityLevel::S6, |&(_, level)| level)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

fn run(desc: &SamplerDescriptor<'_>, caps: &Caps) -> Result<ResolvedSampler, ContractError> {
    check_sampler_descriptor(desc, caps, |_| CapabilityLevel::S1)
}

/// 3 つのフィルタを `Linear` にした記述子。
fn linear() -> SamplerDescriptor<'static> {
    let mut d = SamplerDescriptor::default();
    d.mag_filter = FilterMode::Linear;
    d.min_filter = FilterMode::Linear;
    d.mipmap_filter = MipmapFilterMode::Linear;
    d
}

fn lod(min: f32, max: f32) -> SamplerDescriptor<'static> {
    let mut d = SamplerDescriptor::default();
    d.lod_min_clamp = min;
    d.lod_max_clamp = max;
    d
}

fn aniso(value: u16, mut d: SamplerDescriptor<'static>) -> SamplerDescriptor<'static> {
    d.anisotropy_clamp = value;
    d
}

fn assert_accepted(desc: &SamplerDescriptor<'_>) -> ResolvedSampler {
    let caps = Caps::all_s6();
    let r = run(desc, &caps);
    assert!(r.is_ok(), "Ok を期待したが {r:?}（{desc:?}）");
    r.unwrap()
}

/// 拒否を期待し、`InvalidArgument` の文言を返す。
fn rejected_message(desc: &SamplerDescriptor<'_>) -> String {
    let caps = Caps::all_s6();
    match run(desc, &caps) {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("InvalidArgument を期待したが {other:?}（{desc:?}）"),
    }
}

/// 拒否を期待し、文言に欄の名前が含まれることを照らす。
fn assert_rejected(desc: &SamplerDescriptor<'_>, field: &str) {
    let m = rejected_message(desc);
    assert!(m.contains(field), "文言 {m:?} に {field} が無い");
}

#[test]
fn default_descriptor_is_accepted() {
    let caps = Caps::all_s6();
    let r = run(&SamplerDescriptor::default(), &caps).expect("既定は通る");
    assert_eq!(caps.call_count(), 0);
    assert_eq!(r.address_mode_u(), AddressMode::ClampToEdge);
    assert_eq!(r.address_mode_v(), AddressMode::ClampToEdge);
    assert_eq!(r.address_mode_w(), AddressMode::ClampToEdge);
    assert_eq!(r.mag_filter(), FilterMode::Nearest);
    assert_eq!(r.min_filter(), FilterMode::Nearest);
    assert_eq!(r.mipmap_filter(), MipmapFilterMode::Nearest);
    assert_eq!(r.lod_min_clamp(), 0.0);
    assert_eq!(r.lod_max_clamp(), 32.0);
    assert_eq!(r.compare(), None);
    assert_eq!(r.anisotropy_clamp(), 1);
    assert_eq!(r.border_color(), None);
}

#[test]
fn non_finite_lod_min_is_rejected() {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_rejected(&lod(v, 32.0), "lod_min_clamp");
    }
}

#[test]
fn non_finite_lod_max_is_rejected() {
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_rejected(&lod(0.0, v), "lod_max_clamp");
    }
}

// TEX-93
#[test]
fn negative_lod_min_is_rejected() {
    for v in [-f32::MIN_POSITIVE, -1.0] {
        assert_rejected(&lod(v, 32.0), "lod_min_clamp");
    }
    for v in [-0.0_f32, 0.0] {
        assert_accepted(&lod(v, 32.0));
    }
}

// TEX-94
#[test]
fn lod_max_below_min_is_rejected() {
    assert_rejected(&lod(2.0, 1.0), "lod_max_clamp");
    for (min, max) in [(2.0, 2.0), (0.0, 0.0), (0.0, f32::MAX)] {
        assert_accepted(&lod(min, max));
    }
}

#[test]
fn zero_anisotropy_is_rejected() {
    assert_rejected(&aniso(0, linear()), "anisotropy_clamp");
}

// TEX-95
#[test]
fn anisotropy_above_16_is_rejected() {
    for v in [17, u16::MAX] {
        assert_rejected(&aniso(v, linear()), "anisotropy_clamp");
    }
    let r = assert_accepted(&aniso(16, linear()));
    assert_eq!(r.anisotropy_clamp(), 16);
}

#[test]
fn anisotropy_requires_three_linear_filters() {
    let filters = [FilterMode::Nearest, FilterMode::Linear];
    let mips = [MipmapFilterMode::Nearest, MipmapFilterMode::Linear];
    for value in [2, 16] {
        let mut accepted = 0;
        for mag in filters {
            for min in filters {
                for mip in mips {
                    let mut d = SamplerDescriptor::default();
                    d.mag_filter = mag;
                    d.min_filter = min;
                    d.mipmap_filter = mip;
                    d.anisotropy_clamp = value;
                    let all_linear = mag == FilterMode::Linear
                        && min == FilterMode::Linear
                        && mip == MipmapFilterMode::Linear;
                    if all_linear {
                        assert_accepted(&d);
                        accepted += 1;
                    } else {
                        assert_rejected(&d, "anisotropy_clamp");
                    }
                }
            }
        }
        assert_eq!(accepted, 1);
    }
    for mag in filters {
        for min in filters {
            for mip in mips {
                let mut d = SamplerDescriptor::default();
                d.mag_filter = mag;
                d.min_filter = min;
                d.mipmap_filter = mip;
                d.anisotropy_clamp = 1;
                assert_accepted(&d);
            }
        }
    }
}

// TEX-39
#[test]
fn first_broken_value_rule_is_returned() {
    // 規則を 1 つだけ破る記述子 7 つの文言を期待値にする。
    let expected = [
        rejected_message(&lod(f32::NAN, 32.0)),
        rejected_message(&lod(0.0, f32::INFINITY)),
        rejected_message(&lod(-1.0, 32.0)),
        rejected_message(&lod(2.0, 1.0)),
        rejected_message(&aniso(0, linear())),
        rejected_message(&aniso(17, linear())),
        rejected_message(&aniso(2, SamplerDescriptor::default())),
    ];
    for (i, a) in expected.iter().enumerate() {
        for b in &expected[i + 1..] {
            assert_ne!(a, b, "7 つの文言は互いに違う");
        }
    }
    let [m1, m2, m3, m4, m5, m6, m7] = &expected;

    for (wrong, fixed, wrong_msg) in [(0_u16, 2_u16, m5), (17, 16, m6)] {
        let mut d = SamplerDescriptor::default();
        d.lod_min_clamp = f32::NEG_INFINITY;
        d.lod_max_clamp = f32::NEG_INFINITY;
        d.anisotropy_clamp = wrong;
        assert_eq!(&rejected_message(&d), m1);
        d.lod_min_clamp = -1.0;
        assert_eq!(&rejected_message(&d), m2);
        d.lod_max_clamp = -2.0;
        assert_eq!(&rejected_message(&d), m3);
        d.lod_min_clamp = 0.0;
        assert_eq!(&rejected_message(&d), m4);
        d.lod_max_clamp = 32.0;
        assert_eq!(&rejected_message(&d), wrong_msg);
        d.anisotropy_clamp = fixed;
        assert_eq!(&rejected_message(&d), m7);
        d.mag_filter = FilterMode::Linear;
        d.min_filter = FilterMode::Linear;
        d.mipmap_filter = MipmapFilterMode::Linear;
        assert_accepted(&d);
    }
}

#[test]
fn value_errors_do_not_query_capabilities() {
    let violations = [
        lod(f32::NAN, 32.0),
        lod(0.0, f32::INFINITY),
        lod(-1.0, 32.0),
        lod(2.0, 1.0),
        aniso(0, linear()),
        aniso(17, linear()),
        aniso(2, SamplerDescriptor::default()),
    ];
    for base in violations {
        for color in [SamplerBorderColor::OpaqueBlack, SamplerBorderColor::Zero] {
            let mut d = base.clone();
            if d.anisotropy_clamp == 1 {
                d.anisotropy_clamp = 2;
                d.mag_filter = FilterMode::Linear;
                d.min_filter = FilterMode::Linear;
                d.mipmap_filter = MipmapFilterMode::Linear;
            }
            d.address_mode_u = AddressMode::ClampToBorder;
            d.border_color = Some(color);
            d.compare = Some(CompareFunction::Less);
            let caps = Caps::unsupported(&[
                FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
                FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
                DOWNLEVEL_ANISOTROPIC_FILTERING,
                DOWNLEVEL_COMPARISON_SAMPLERS,
            ]);
            let r = run(&d, &caps);
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "InvalidArgument を期待したが {r:?}（{d:?}）"
            );
            assert_eq!(caps.call_count(), 0, "{d:?}");
        }
    }
}

/// 能力の問合せの検査で使う 5 つの鍵（検査が当てる順）。
const BORDER: FeatureId = FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER;
const ZERO: FeatureId = FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO;
const ANISO: FeatureId = DOWNLEVEL_ANISOTROPIC_FILTERING;
const COMPARE: FeatureId = DOWNLEVEL_COMPARISON_SAMPLERS;
const SEPARATE: FeatureId = SAMPLER_SEPARATE_MIN_MAG_FILTER;
const ALL_KEYS: [FeatureId; 5] = [BORDER, ZERO, ANISO, COMPARE, SEPARATE];

const ALL_COMPARE: [CompareFunction; 8] = [
    CompareFunction::Never,
    CompareFunction::Less,
    CompareFunction::Equal,
    CompareFunction::LessEqual,
    CompareFunction::Greater,
    CompareFunction::NotEqual,
    CompareFunction::GreaterEqual,
    CompareFunction::Always,
];

const ZERO_BORDER_FREE_COLORS: [SamplerBorderColor; 3] = [
    SamplerBorderColor::TransparentBlack,
    SamplerBorderColor::OpaqueBlack,
    SamplerBorderColor::OpaqueWhite,
];

impl Caps {
    /// 指定の鍵に指定の段階を返す。表に無い鍵は `S6`。
    fn with_levels(levels: &[(FeatureId, CapabilityLevel)]) -> Self {
        Self {
            table: levels.to_vec(),
            calls: RefCell::new(Vec::new()),
        }
    }

    /// `query` を呼んだ鍵を呼んだ順に返す。
    fn asked(&self) -> Vec<FeatureId> {
        self.calls.borrow().clone()
    }
}

fn run_with(
    desc: &SamplerDescriptor<'_>,
    caps: &Caps,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<ResolvedSampler, ContractError> {
    check_sampler_descriptor(desc, caps, required_level)
}

/// 不足の 3 欄の全体を照らす。
fn assert_insufficient(
    result: Result<ResolvedSampler, ContractError>,
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) {
    assert_eq!(
        result.map(|_| ()),
        Err(ContractError::CapabilityInsufficient {
            feature,
            required,
            actual
        })
    );
}

fn axis(
    index: usize,
    mode: AddressMode,
    mut d: SamplerDescriptor<'static>,
) -> SamplerDescriptor<'static> {
    match index {
        0 => d.address_mode_u = mode,
        1 => d.address_mode_v = mode,
        _ => d.address_mode_w = mode,
    }
    d
}

#[test]
fn plain_address_modes_need_no_feature() {
    let modes = [
        AddressMode::ClampToEdge,
        AddressMode::Repeat,
        AddressMode::MirrorRepeat,
    ];
    for u in modes {
        for v in modes {
            for w in modes {
                let mut d = SamplerDescriptor::default();
                d.address_mode_u = u;
                d.address_mode_v = v;
                d.address_mode_w = w;
                let caps = Caps::unsupported(&ALL_KEYS);
                let r = run(&d, &caps).expect("通る");
                assert_eq!(caps.call_count(), 0, "{d:?}");
                assert_eq!(r.border_color(), None);
                assert_eq!(
                    (r.address_mode_u(), r.address_mode_v(), r.address_mode_w()),
                    (u, v, w)
                );
            }
        }
    }
}

// TEX-85
#[test]
fn clamp_to_border_needs_border_feature() {
    let colors = [
        None,
        Some(SamplerBorderColor::TransparentBlack),
        Some(SamplerBorderColor::OpaqueBlack),
        Some(SamplerBorderColor::OpaqueWhite),
    ];
    for index in 0..3 {
        for color in colors {
            let mut d = axis(
                index,
                AddressMode::ClampToBorder,
                SamplerDescriptor::default(),
            );
            d.border_color = color;

            let caps = Caps::unsupported(&[BORDER]);
            assert_insufficient(
                run(&d, &caps),
                BORDER,
                CapabilityLevel::S1,
                CapabilityLevel::Unsupported,
            );
            assert_eq!(caps.asked(), [BORDER], "{d:?}");

            let caps = Caps::unsupported(&[ZERO, ANISO, COMPARE]);
            let r = run(&d, &caps).expect("鍵が満たされれば通る");
            assert_eq!(caps.asked(), [BORDER], "{d:?}");
            assert_eq!(
                r.border_color(),
                Some(color.unwrap_or(SamplerBorderColor::TransparentBlack))
            );
        }
    }
}

// TEX-89
#[test]
fn zero_border_needs_only_zero_feature() {
    for with_axis in [true, false] {
        let mut d = SamplerDescriptor::default();
        if with_axis {
            d.address_mode_v = AddressMode::ClampToBorder;
        }
        d.border_color = Some(SamplerBorderColor::Zero);

        let caps = Caps::unsupported(&[ZERO]);
        assert_insufficient(
            run(&d, &caps),
            ZERO,
            CapabilityLevel::S1,
            CapabilityLevel::Unsupported,
        );
        assert_eq!(caps.asked(), [ZERO], "{d:?}");

        let caps = Caps::unsupported(&[BORDER, ANISO, COMPARE]);
        let r = run(&d, &caps).expect("Zero の鍵だけで通る");
        assert_eq!(caps.asked(), [ZERO], "{d:?}");
        assert_eq!(
            r.border_color(),
            with_axis.then_some(SamplerBorderColor::Zero)
        );
    }
}

#[test]
fn border_color_without_border_axis_is_ignored() {
    for color in ZERO_BORDER_FREE_COLORS {
        let mut d = SamplerDescriptor::default();
        d.border_color = Some(color);
        let caps = Caps::unsupported(&ALL_KEYS);
        let r = run(&d, &caps).expect("通る");
        assert_eq!(caps.call_count(), 0, "{d:?}");
        assert_eq!(r.border_color(), None);
    }
}

#[test]
fn anisotropy_needs_feature() {
    for value in 2..=16 {
        let d = aniso(value, linear());
        let caps = Caps::unsupported(&[ANISO]);
        assert_insufficient(
            run(&d, &caps),
            ANISO,
            CapabilityLevel::S1,
            CapabilityLevel::Unsupported,
        );
        assert_eq!(caps.asked(), [ANISO], "{value}");
    }
    let caps = Caps::unsupported(&ALL_KEYS);
    let r = run(&aniso(1, linear()), &caps).expect("1 は通る");
    assert_eq!(caps.call_count(), 0);
    assert_eq!(r.anisotropy_clamp(), 1);
}

#[test]
fn compare_needs_feature() {
    for f in ALL_COMPARE {
        let mut d = SamplerDescriptor::default();
        d.compare = Some(f);
        let caps = Caps::unsupported(&[COMPARE]);
        assert_insufficient(
            run(&d, &caps),
            COMPARE,
            CapabilityLevel::S1,
            CapabilityLevel::Unsupported,
        );
        assert_eq!(caps.asked(), [COMPARE], "{f:?}");

        let caps = Caps::unsupported(&[BORDER, ZERO, ANISO]);
        let r = run(&d, &caps).expect("鍵が満たされれば通る");
        assert_eq!(caps.asked(), [COMPARE]);
        assert_eq!(r.compare(), Some(f));
    }
}

#[test]
fn first_missing_feature_is_returned() {
    for (color, first) in [
        (SamplerBorderColor::OpaqueBlack, BORDER),
        (SamplerBorderColor::Zero, ZERO),
    ] {
        let mut d = aniso(2, linear());
        d.address_mode_u = AddressMode::ClampToBorder;
        d.border_color = Some(color);
        d.compare = Some(CompareFunction::Less);
        let order = [first, ANISO, COMPARE];

        for i in 0..order.len() {
            let caps = Caps::unsupported(&order[i..]);
            assert_insufficient(
                run(&d, &caps),
                order[i],
                CapabilityLevel::S1,
                CapabilityLevel::Unsupported,
            );
            assert_eq!(caps.asked(), order[..=i], "{color:?} 段 {i}");
        }
        let caps = Caps::all_s6();
        run(&d, &caps).expect("全部満たせば通る");
        assert_eq!(caps.asked(), order);
    }
}

fn level_by_key(feature: FeatureId) -> CapabilityLevel {
    if feature == BORDER {
        CapabilityLevel::S2
    } else if feature == ZERO {
        CapabilityLevel::S3
    } else if feature == ANISO {
        CapabilityLevel::S4
    } else if feature == COMPARE {
        CapabilityLevel::S5
    } else if feature == SEPARATE {
        CapabilityLevel::S6
    } else {
        CapabilityLevel::S1
    }
}

#[test]
fn required_level_is_used_and_reported() {
    let mut border = SamplerDescriptor::default();
    border.address_mode_u = AddressMode::ClampToBorder;
    let mut zero = SamplerDescriptor::default();
    zero.border_color = Some(SamplerBorderColor::Zero);
    let mut cmp = SamplerDescriptor::default();
    cmp.compare = Some(CompareFunction::Less);
    let separate = separate_filters(FilterMode::Nearest, FilterMode::Linear);
    let cases = [
        (separate, SEPARATE, CapabilityLevel::S6, CapabilityLevel::S5),
        (border, BORDER, CapabilityLevel::S2, CapabilityLevel::S1),
        (zero, ZERO, CapabilityLevel::S3, CapabilityLevel::S2),
        (
            aniso(2, linear()),
            ANISO,
            CapabilityLevel::S4,
            CapabilityLevel::S3,
        ),
        (cmp, COMPARE, CapabilityLevel::S5, CapabilityLevel::S4),
    ];
    for (d, key, required, below) in cases {
        let caps = Caps::with_levels(&[(key, below)]);
        assert_insufficient(run_with(&d, &caps, level_by_key), key, required, below);
        let caps = Caps::with_levels(&[(key, required)]);
        run_with(&d, &caps, level_by_key).expect("要る段階なら通る");
    }
}

#[test]
fn s0_and_unsupported_are_not_enough() {
    let mut d = SamplerDescriptor::default();
    d.compare = Some(CompareFunction::Less);
    for actual in [CapabilityLevel::S0, CapabilityLevel::Unsupported] {
        let caps = Caps::with_levels(&[(COMPARE, actual)]);
        assert_insufficient(run(&d, &caps), COMPARE, CapabilityLevel::S1, actual);
    }
    fn s0(_: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S0
    }
    fn unsupported(_: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }
    for (required_level, required) in [
        (s0 as fn(FeatureId) -> CapabilityLevel, CapabilityLevel::S0),
        (unsupported, CapabilityLevel::Unsupported),
    ] {
        let caps = Caps::all_s6();
        assert_insufficient(
            run_with(&d, &caps, required_level),
            COMPARE,
            required,
            CapabilityLevel::S6,
        );
    }
}

fn separate_filters(mag: FilterMode, min: FilterMode) -> SamplerDescriptor<'static> {
    let mut d = SamplerDescriptor::default();
    d.mag_filter = mag;
    d.min_filter = min;
    d
}

const SEPARATE_PAIRS: [(FilterMode, FilterMode); 2] = [
    (FilterMode::Nearest, FilterMode::Linear),
    (FilterMode::Linear, FilterMode::Nearest),
];

#[test]
fn separate_filters_need_feature() {
    for (mag, min) in SEPARATE_PAIRS {
        let d = separate_filters(mag, min);
        let caps = Caps::unsupported(&[SEPARATE]);
        assert_insufficient(
            run(&d, &caps),
            SEPARATE,
            CapabilityLevel::S1,
            CapabilityLevel::Unsupported,
        );
        assert_eq!(caps.asked(), [SEPARATE], "{mag:?} {min:?}");

        let caps = Caps::unsupported(&[BORDER, ZERO, ANISO, COMPARE]);
        let r = run(&d, &caps).expect("鍵が満たされれば通る");
        assert_eq!(caps.asked(), [SEPARATE]);
        assert_eq!((r.mag_filter(), r.min_filter()), (mag, min));
    }
}

#[test]
fn equal_filters_do_not_query_separate_filter_feature() {
    for filter in [FilterMode::Nearest, FilterMode::Linear] {
        let d = separate_filters(filter, filter);
        let caps = Caps::unsupported(&ALL_KEYS);
        run(&d, &caps).expect("通る");
        assert_eq!(caps.call_count(), 0, "{filter:?}");
    }
}

#[test]
fn mipmap_filter_alone_does_not_need_separate_filter_feature() {
    let mut d = SamplerDescriptor::default();
    d.mipmap_filter = MipmapFilterMode::Linear;
    let caps = Caps::unsupported(&ALL_KEYS);
    run(&d, &caps).expect("通る");
    assert_eq!(caps.call_count(), 0);
}

#[test]
fn separate_filter_feature_is_checked_last() {
    let mut d = separate_filters(FilterMode::Nearest, FilterMode::Linear);
    d.address_mode_u = AddressMode::ClampToBorder;
    d.compare = Some(CompareFunction::Less);
    for (color, first) in [
        (SamplerBorderColor::OpaqueBlack, BORDER),
        (SamplerBorderColor::Zero, ZERO),
    ] {
        d.border_color = Some(color);
        let order = [first, COMPARE, SEPARATE];
        for i in 0..order.len() {
            let caps = Caps::unsupported(&order[i..]);
            assert_insufficient(
                run(&d, &caps),
                order[i],
                CapabilityLevel::S1,
                CapabilityLevel::Unsupported,
            );
            assert_eq!(caps.asked(), order[..=i], "{color:?} 段 {i}");
        }
    }
}

#[test]
fn value_errors_come_before_separate_filter_feature() {
    let mut d = separate_filters(FilterMode::Nearest, FilterMode::Linear);
    d.anisotropy_clamp = 2;
    let caps = Caps::unsupported(&[SEPARATE]);
    assert!(matches!(
        run(&d, &caps),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(caps.call_count(), 0);
}

#[test]
fn separate_filter_key_string_is_fixed() {
    assert_eq!(SEPARATE.0, "cap:SAMPLER_SEPARATE_MIN_MAG_FILTER");
}

#[test]
fn resolved_values_follow_descriptor() {
    let mut d = SamplerDescriptor::default();
    d.address_mode_u = AddressMode::Repeat;
    d.address_mode_v = AddressMode::MirrorRepeat;
    d.address_mode_w = AddressMode::ClampToBorder;
    d.mag_filter = FilterMode::Linear;
    d.min_filter = FilterMode::Linear;
    d.mipmap_filter = MipmapFilterMode::Linear;
    d.lod_min_clamp = 1.5;
    d.lod_max_clamp = 7.5;
    d.compare = Some(CompareFunction::GreaterEqual);
    d.anisotropy_clamp = 8;
    d.border_color = Some(SamplerBorderColor::OpaqueWhite);
    let r = run(&d, &Caps::all_s6()).expect("通る");
    assert_eq!(r.address_mode_u(), AddressMode::Repeat);
    assert_eq!(r.address_mode_v(), AddressMode::MirrorRepeat);
    assert_eq!(r.address_mode_w(), AddressMode::ClampToBorder);
    assert_eq!(r.mag_filter(), FilterMode::Linear);
    assert_eq!(r.min_filter(), FilterMode::Linear);
    assert_eq!(r.mipmap_filter(), MipmapFilterMode::Linear);
    assert_eq!(r.lod_min_clamp(), 1.5);
    assert_eq!(r.lod_max_clamp(), 7.5);
    assert_eq!(r.compare(), Some(CompareFunction::GreaterEqual));
    assert_eq!(r.anisotropy_clamp(), 8);
    assert_eq!(r.border_color(), Some(SamplerBorderColor::OpaqueWhite));

    let mut d = SamplerDescriptor::default();
    d.address_mode_u = AddressMode::ClampToBorder;
    let r = run(&d, &Caps::all_s6()).expect("通る");
    assert_eq!(r.border_color(), Some(SamplerBorderColor::TransparentBlack));
    d.border_color = Some(SamplerBorderColor::Zero);
    let r = run(&d, &Caps::all_s6()).expect("通る");
    assert_eq!(r.border_color(), Some(SamplerBorderColor::Zero));
}
