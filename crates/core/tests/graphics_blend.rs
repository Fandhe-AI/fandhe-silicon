//! ブレンドの型と検査の関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2236）。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_INDEPENDENT_BLEND;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{FEATURE_DUAL_SOURCE_BLENDING, FEATURE_FLOAT32_BLENDABLE};
use fandhe_silicon_core::graphics::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, ColorTargetState, ColorWrites,
    check_color_targets,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

use BlendFactor::{
    Constant, Dst, DstAlpha, One, OneMinusConstant, OneMinusDst, OneMinusDstAlpha, OneMinusSrc,
    OneMinusSrc1, OneMinusSrc1Alpha, OneMinusSrcAlpha, Src, Src1, Src1Alpha, SrcAlpha,
    SrcAlphaSaturated, Zero,
};
use CapabilityLevel::{S0, S1, S2, S3, S6, Unsupported};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const ALL_FACTORS: [BlendFactor; 17] = [
    Zero,
    One,
    Src,
    OneMinusSrc,
    SrcAlpha,
    OneMinusSrcAlpha,
    Dst,
    OneMinusDst,
    DstAlpha,
    OneMinusDstAlpha,
    SrcAlphaSaturated,
    Constant,
    OneMinusConstant,
    Src1,
    OneMinusSrc1,
    Src1Alpha,
    OneMinusSrc1Alpha,
];

const SECOND_SOURCE: [BlendFactor; 4] = [Src1, OneMinusSrc1, Src1Alpha, OneMinusSrc1Alpha];

const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;

/// 機能ごとの段階と `Blendable` の段階を与え、問合せの数を数える。
struct Dev {
    levels: Vec<(FeatureId, CapabilityLevel)>,
    other: CapabilityLevel,
    blendable: CapabilityLevel,
    calls: Cell<u32>,
}

impl Dev {
    fn new(
        levels: &[(FeatureId, CapabilityLevel)],
        other: CapabilityLevel,
        blendable: CapabilityLevel,
    ) -> Self {
        Self {
            levels: levels.to_vec(),
            other,
            blendable,
            calls: Cell::new(0),
        }
    }

    /// すべて十分な段階で、`Blendable` も `S2`。
    fn full() -> Self {
        Self::new(&[], S6, S2)
    }
}

fn q(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

impl Capabilities for Dev {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.calls.set(self.calls.get() + 1);
        self.levels
            .iter()
            .find(|(f, _)| *f == feature)
            .map_or(self.other, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.calls.set(self.calls.get() + 1);
        match self.blendable {
            S0 => TextureFormatFeatures::new(q(S0), &[]).unwrap(),
            Unsupported => TextureFormatFeatures::new(
                q(S2),
                &[(
                    TextureFormatFeature::Blendable,
                    CapabilityQuery {
                        level: Unsupported,
                        unsupported_reason: Some(UnsupportedReason::NotSupported),
                        evidence: None,
                    },
                )],
            )
            .unwrap(),
            level => {
                TextureFormatFeatures::new(q(level), &[(TextureFormatFeature::Blendable, q(level))])
                    .unwrap()
            }
        }
    }
}

/// 機能ごとに違う段階を返す。
fn required(feature: FeatureId) -> CapabilityLevel {
    if feature == FEATURE_DUAL_SOURCE_BLENDING {
        S2
    } else if feature == FEATURE_FLOAT32_BLENDABLE {
        S3
    } else if feature == DOWNLEVEL_INDEPENDENT_BLEND {
        S1
    } else {
        S2
    }
}

fn target(format: TextureFormat, blend: Option<BlendState>) -> Option<ColorTargetState> {
    let mut t = ColorTargetState::new(format);
    t.blend = blend;
    Some(t)
}

fn masked(format: TextureFormat, blend: BlendState, mask: ColorWrites) -> Option<ColorTargetState> {
    let mut t = ColorTargetState::new(format);
    t.blend = Some(blend);
    t.write_mask = mask;
    Some(t)
}

fn comp(s: BlendFactor, d: BlendFactor, o: BlendOperation) -> BlendComponent {
    BlendComponent {
        src_factor: s,
        dst_factor: d,
        operation: o,
    }
}

/// 4 か所（0: color の src、1: color の dst、2: alpha の src、3: alpha の dst）の 1 つへ係数を置く。
fn with_slot(f: BlendFactor, slot: usize) -> BlendState {
    let mut b = BlendState::REPLACE;
    match slot {
        0 => b.color.src_factor = f,
        1 => b.color.dst_factor = f,
        2 => b.alpha.src_factor = f,
        _ => b.alpha.dst_factor = f,
    }
    b
}

fn inv(msg: &str) -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument(msg.to_string()))
}

const ROW1: &str = "second source blend factor is only allowed in color target 0";
const ROW2: &str = "second source blend factor requires exactly one color target";
const ROW3: &str = "min and max blend operations require both factors to be one";
const ROW4: &str = "color target format is not blendable";

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> Result<(), ContractError> {
    Err(ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    })
}

// REND-137
#[test]
fn factor_queries() {
    let second = [
        false, false, false, false, false, false, false, false, false, false, false, false, false,
        true, true, true, true,
    ];
    let constant = [
        false, false, false, false, false, false, false, false, false, false, false, true, true,
        false, false, false, false,
    ];
    for (i, f) in ALL_FACTORS.iter().enumerate() {
        assert_eq!(f.uses_second_source(), second[i], "{f:?}");
        assert_eq!(f.uses_constant(), constant[i], "{f:?}");
    }
}

// REND-139
#[test]
fn predefined_states_and_defaults() {
    use BlendOperation::Add;
    assert_eq!(BlendComponent::REPLACE, comp(One, Zero, Add));
    assert_eq!(BlendComponent::OVER, comp(One, OneMinusSrcAlpha, Add));
    assert_eq!(BlendComponent::default(), BlendComponent::REPLACE);
    assert_eq!(BlendOperation::default(), Add);
    assert_eq!(ColorWrites::default(), ColorWrites::ALL);

    assert_eq!(BlendState::REPLACE.color, comp(One, Zero, Add));
    assert_eq!(BlendState::REPLACE.alpha, comp(One, Zero, Add));
    assert_eq!(
        BlendState::ALPHA_BLENDING.color,
        comp(SrcAlpha, OneMinusSrcAlpha, Add)
    );
    assert_eq!(
        BlendState::ALPHA_BLENDING.alpha,
        comp(One, OneMinusSrcAlpha, Add)
    );
    assert_eq!(
        BlendState::PREMULTIPLIED_ALPHA_BLENDING.color,
        comp(One, OneMinusSrcAlpha, Add)
    );
    assert_eq!(
        BlendState::PREMULTIPLIED_ALPHA_BLENDING.alpha,
        comp(One, OneMinusSrcAlpha, Add)
    );
    assert_eq!(BlendState::ADDITIVE.color, comp(One, One, Add));
    assert_eq!(BlendState::ADDITIVE.alpha, comp(One, One, Add));

    let t = ColorTargetState::new(RGBA);
    assert_eq!(t.format, RGBA);
    assert_eq!(t.blend, None);
    assert_eq!(t.write_mask, ColorWrites::ALL);
}

// REND-140
#[test]
fn color_writes_bits() {
    assert_eq!(ColorWrites::RED.bits(), 1);
    assert_eq!(ColorWrites::GREEN.bits(), 2);
    assert_eq!(ColorWrites::BLUE.bits(), 4);
    assert_eq!(ColorWrites::ALPHA.bits(), 8);
    assert_eq!(ColorWrites::COLOR.bits(), 7);
    assert_eq!(ColorWrites::ALL.bits(), 15);

    assert_eq!((ColorWrites::RED | ColorWrites::GREEN).bits(), 3);
    assert_eq!((ColorWrites::COLOR | ColorWrites::ALPHA).bits(), 15);
    let mut w = ColorWrites::RED;
    w |= ColorWrites::BLUE;
    assert_eq!(w.bits(), 5);

    assert!(w.contains(ColorWrites::RED));
    assert!(w.contains(ColorWrites::BLUE));
    assert!(!w.contains(ColorWrites::GREEN));
    assert!(!w.contains(ColorWrites::COLOR));
    assert!(ColorWrites::ALL.contains(ColorWrites::COLOR));
    assert!(ColorWrites::ALL.contains(ColorWrites::ALPHA));
    assert!(!ColorWrites::COLOR.contains(ColorWrites::ALL));
    assert!(ColorWrites::COLOR.contains(ColorWrites::GREEN));
}

// REND-137
#[test]
fn second_source_is_limited_to_a_single_target() {
    let dev = Dev::full();
    for f in SECOND_SOURCE {
        for slot in 0..4 {
            let with = with_slot(f, slot);
            let first = [
                target(RGBA, Some(BlendState::REPLACE)),
                target(RGBA, Some(with)),
            ];
            assert_eq!(check_color_targets(&first, &dev, required), inv(ROW1));
            let second = [
                target(RGBA, Some(with)),
                target(RGBA, Some(BlendState::REPLACE)),
            ];
            assert_eq!(check_color_targets(&second, &dev, required), inv(ROW2));
            let none = [target(RGBA, Some(with)), None];
            assert_eq!(check_color_targets(&none, &dev, required), inv(ROW2));
            let single = [target(RGBA, Some(with))];
            assert_eq!(check_color_targets(&single, &dev, required), Ok(()));
        }
    }
}

// REND-138
#[test]
fn min_max_need_one_factors() {
    let dev = Dev::full();
    for op in [BlendOperation::Min, BlendOperation::Max] {
        for on_alpha in [false, true] {
            for on_dst in [false, true] {
                // 両方 One なら通る。
                let mut ok = BlendState::REPLACE;
                let c = comp(One, One, op);
                if on_alpha {
                    ok.alpha = c;
                } else {
                    ok.color = c;
                }
                assert_eq!(
                    check_color_targets(&[target(RGBA, Some(ok))], &dev, required),
                    Ok(())
                );
                for f in ALL_FACTORS {
                    if f == One {
                        continue;
                    }
                    let mut b = ok;
                    let c = if on_dst {
                        comp(One, f, op)
                    } else {
                        comp(f, One, op)
                    };
                    if on_alpha {
                        b.alpha = c;
                    } else {
                        b.color = c;
                    }
                    assert_eq!(
                        check_color_targets(&[target(RGBA, Some(b))], &dev, required),
                        inv(ROW3),
                        "{op:?} {f:?} alpha={on_alpha} dst={on_dst}"
                    );
                }
            }
        }
    }
}

// REND-139
#[test]
fn format_must_be_blendable() {
    let blend = Some(BlendState::REPLACE);
    let dev = Dev::new(&[], S6, S2);
    assert_eq!(
        check_color_targets(&[target(RGBA, blend)], &dev, required),
        Ok(())
    );
    for level in [S1, Unsupported, S0] {
        let dev = Dev::new(&[], S6, level);
        assert_eq!(
            check_color_targets(&[target(RGBA, blend)], &dev, required),
            inv(ROW4),
            "{level:?}"
        );
        assert_eq!(
            check_color_targets(&[target(RGBA, None)], &dev, required),
            Ok(())
        );
    }
}

// REND-137
#[test]
fn feature_shortages() {
    let levels = [
        (FEATURE_DUAL_SOURCE_BLENDING, S1),
        (FEATURE_FLOAT32_BLENDABLE, S2),
        (DOWNLEVEL_INDEPENDENT_BLEND, S0),
    ];
    let weak = Dev::new(&levels, S6, S2);
    let src1 = Some(with_slot(Src1, 0));
    assert_eq!(
        check_color_targets(&[target(RGBA, src1)], &weak, required),
        insufficient(FEATURE_DUAL_SOURCE_BLENDING, S2, S1)
    );

    // 3 形式は Blendable が S0 でも機能の段階で決まる。
    let weak_f32 = Dev::new(&levels, S6, S0);
    let strong_f32 = Dev::new(&[(FEATURE_FLOAT32_BLENDABLE, S3)], S6, S0);
    for format in [
        TextureFormat::R32Float,
        TextureFormat::Rg32Float,
        TextureFormat::Rgba32Float,
    ] {
        let t = [target(format, Some(BlendState::REPLACE))];
        assert_eq!(
            check_color_targets(&t, &weak_f32, required),
            insufficient(FEATURE_FLOAT32_BLENDABLE, S3, S2)
        );
        assert_eq!(check_color_targets(&t, &strong_f32, required), Ok(()));
    }

    let differ = [
        target(RGBA, Some(BlendState::REPLACE)),
        target(RGBA, Some(BlendState::ADDITIVE)),
    ];
    assert_eq!(
        check_color_targets(&differ, &weak, required),
        insufficient(DOWNLEVEL_INDEPENDENT_BLEND, S1, S0)
    );
}

// REND-140
#[test]
fn independent_blend_compares_present_targets() {
    let weak = Dev::new(&[(DOWNLEVEL_INDEPENDENT_BLEND, S0)], S6, S2);
    let strong = Dev::new(&[(DOWNLEVEL_INDEPENDENT_BLEND, S2)], S6, S2);
    let fail = insufficient(DOWNLEVEL_INDEPENDENT_BLEND, S1, S0);

    let blend_differs = [
        target(RGBA, Some(BlendState::REPLACE)),
        target(RGBA, Some(BlendState::ALPHA_BLENDING)),
    ];
    let mask_differs = [
        target(RGBA, Some(BlendState::REPLACE)),
        masked(RGBA, BlendState::REPLACE, ColorWrites::RED),
    ];
    for t in [&blend_differs, &mask_differs] {
        assert_eq!(check_color_targets(t, &weak, required), fail);
        assert_eq!(check_color_targets(t, &strong, required), Ok(()));
    }

    let same = [
        target(RGBA, Some(BlendState::ADDITIVE)),
        target(RGBA, Some(BlendState::ADDITIVE)),
    ];
    assert_eq!(check_color_targets(&same, &weak, required), Ok(()));

    let with_gap = [
        target(RGBA, Some(BlendState::ADDITIVE)),
        None,
        target(RGBA, Some(BlendState::ADDITIVE)),
    ];
    assert_eq!(check_color_targets(&with_gap, &weak, required), Ok(()));

    let format_differs = [
        target(RGBA, Some(BlendState::ADDITIVE)),
        target(TextureFormat::Bgra8Unorm, Some(BlendState::ADDITIVE)),
    ];
    assert_eq!(
        check_color_targets(&format_differs, &weak, required),
        Ok(())
    );
}

#[test]
fn first_failure_is_returned_in_order() {
    let min_bad = BlendState {
        color: comp(Zero, Zero, BlendOperation::Min),
        alpha: BlendComponent::REPLACE,
    };

    // 行 1・2・3
    let dev = Dev::full();
    let t = [
        target(RGBA, Some(min_bad)),
        target(RGBA, Some(with_slot(Src1, 0))),
    ];
    assert_eq!(check_color_targets(&t, &dev, required), inv(ROW1));
    assert_eq!(dev.calls.get(), 0);

    // 行 2・3
    let dev = Dev::full();
    let both = BlendState {
        color: comp(Src1, One, BlendOperation::Min),
        alpha: BlendComponent::REPLACE,
    };
    let t = [target(RGBA, Some(both)), None];
    assert_eq!(check_color_targets(&t, &dev, required), inv(ROW2));
    assert_eq!(dev.calls.get(), 0);

    // 行 3・4
    let dev = Dev::new(&[], S6, S0);
    let t = [target(RGBA, Some(min_bad))];
    assert_eq!(check_color_targets(&t, &dev, required), inv(ROW3));
    assert_eq!(dev.calls.get(), 0);

    // 行 3 と 4 が出力をまたぐ
    let dev = Dev::new(&[], S6, S0);
    let t = [
        target(RGBA, Some(BlendState::REPLACE)),
        target(RGBA, Some(min_bad)),
    ];
    assert_eq!(check_color_targets(&t, &dev, required), inv(ROW3));
    assert_eq!(dev.calls.get(), 0);

    // 行 4・5
    let dev = Dev::new(&[(FEATURE_DUAL_SOURCE_BLENDING, S0)], S6, S0);
    let t = [target(RGBA, Some(with_slot(Src1, 0)))];
    assert_eq!(check_color_targets(&t, &dev, required), inv(ROW4));

    // 行 5・6
    let dev = Dev::new(
        &[
            (FEATURE_DUAL_SOURCE_BLENDING, S0),
            (FEATURE_FLOAT32_BLENDABLE, S0),
        ],
        S6,
        S0,
    );
    let t = [target(TextureFormat::R32Float, Some(with_slot(Src1, 0)))];
    assert_eq!(
        check_color_targets(&t, &dev, required),
        insufficient(FEATURE_DUAL_SOURCE_BLENDING, S2, S0)
    );

    // 行 6・7
    let dev = Dev::new(
        &[
            (FEATURE_FLOAT32_BLENDABLE, S0),
            (DOWNLEVEL_INDEPENDENT_BLEND, S0),
        ],
        S6,
        S0,
    );
    let t = [
        target(TextureFormat::R32Float, Some(BlendState::REPLACE)),
        target(TextureFormat::R32Float, Some(BlendState::ADDITIVE)),
    ];
    assert_eq!(
        check_color_targets(&t, &dev, required),
        insufficient(FEATURE_FLOAT32_BLENDABLE, S3, S0)
    );

    // 問合せが 0 回
    let dev = Dev::new(&[], S0, S0);
    assert_eq!(check_color_targets(&[], &dev, required), Ok(()));
    assert_eq!(check_color_targets(&[None], &dev, required), Ok(()));
    let nones = [target(RGBA, None), None, target(RGBA, None)];
    assert_eq!(check_color_targets(&nones, &dev, required), Ok(()));
    assert_eq!(dev.calls.get(), 0);
}
