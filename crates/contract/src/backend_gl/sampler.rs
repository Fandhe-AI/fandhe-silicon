//! 共通の検査を通ったサンプラーの値を、GL の sampler object に設定する値へ写す子モジュール（TASK-2653 のポインタ）。
//!
//! GL は呼ばない。`Current` を受け取らないので、断ったサンプラーは GL に届かない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "sampler parameters have no caller in product code"
    )
)]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::sampler::{
    AddressMode, CompareFunction, FilterMode, MipmapFilterMode, ResolvedSampler, SamplerBorderColor,
};

const GL_COMPARE_REF_TO_TEXTURE: i32 = 0x884E;

/// 整数で設定する項目。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum IntegerParameter {
    /// `GL_TEXTURE_MAG_FILTER`。
    MagFilter = 0x2800,
    /// `GL_TEXTURE_MIN_FILTER`。
    MinFilter = 0x2801,
    /// `GL_TEXTURE_WRAP_S`。u 軸。
    WrapS = 0x2802,
    /// `GL_TEXTURE_WRAP_T`。v 軸。
    WrapT = 0x2803,
    /// `GL_TEXTURE_WRAP_R`。w 軸。
    WrapR = 0x8072,
    /// `GL_TEXTURE_MAX_ANISOTROPY`。
    MaxAnisotropy = 0x84FE,
    /// `GL_TEXTURE_COMPARE_MODE`。
    CompareMode = 0x884C,
    /// `GL_TEXTURE_COMPARE_FUNC`。
    CompareFunc = 0x884D,
}

/// 浮動小数点で設定する項目。値は GL の番号。GL が読む値が 4 つ以下の項目に限る（5 つ以上読む項目を足すと、
/// `Current::set_sampler` が 4 つの並びの後ろまで読ませる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum FloatParameter {
    /// `GL_TEXTURE_BORDER_COLOR`。4 つの値を読む。
    BorderColor = 0x1004,
    /// `GL_TEXTURE_MIN_LOD`。先頭の 1 つだけを読む。
    MinLod = 0x813A,
    /// `GL_TEXTURE_MAX_LOD`。先頭の 1 つだけを読む。
    MaxLod = 0x813B,
}

/// sampler object に設定する項目 1 つと、その値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Setting {
    /// 整数の値。
    Integer(IntegerParameter, i32),
    /// 浮動小数点の値。GL が読まない要素は 0。
    Float(FloatParameter, [f32; 4]),
}

/// 作った直後の sampler object に設定する値を、設定する順に並べる。
///
/// - 境界色は `ClampToBorder` の軸があるとき、異方性の上限は 1 でないとき、比較は比較関数があるときだけ入る。
/// - LOD の偏りは設定しない。
/// - エラー: 写し方の無い値は `Unsupported`。
pub(super) fn settings(sampler: &ResolvedSampler) -> Result<Vec<Setting>, ContractError> {
    use {FloatParameter as Float, IntegerParameter as Integer};

    let min = min_filter(sampler.min_filter(), sampler.mipmap_filter())?;
    let mag = mag_filter(sampler.mag_filter())?;
    let mut settings = vec![
        Setting::Integer(Integer::MinFilter, min),
        Setting::Integer(Integer::MagFilter, mag),
        Setting::Integer(Integer::WrapS, wrap(sampler.address_mode_u())?),
        Setting::Integer(Integer::WrapT, wrap(sampler.address_mode_v())?),
        Setting::Integer(Integer::WrapR, wrap(sampler.address_mode_w())?),
    ];
    if let Some(color) = sampler.border_color() {
        settings.push(Setting::Float(Float::BorderColor, border(color)?));
    }
    for (parameter, lod) in [
        (Float::MinLod, sampler.lod_min_clamp()),
        (Float::MaxLod, sampler.lod_max_clamp()),
    ] {
        settings.push(Setting::Float(parameter, [lod, 0.0, 0.0, 0.0]));
    }
    if sampler.anisotropy_clamp() != 1 {
        let clamp = i32::from(sampler.anisotropy_clamp());
        settings.push(Setting::Integer(Integer::MaxAnisotropy, clamp));
    }
    if let Some(function) = sampler.compare() {
        settings.extend([
            Setting::Integer(Integer::CompareMode, GL_COMPARE_REF_TO_TEXTURE),
            Setting::Integer(Integer::CompareFunc, compare(function)?),
        ]);
    }
    Ok(settings)
}

/// 縮小側と mip の段の間の filter の組の番号。
fn min_filter(min: FilterMode, mipmap: MipmapFilterMode) -> Result<i32, ContractError> {
    use {FilterMode as Min, MipmapFilterMode as Mipmap};
    match (min, mipmap) {
        // `GL_NEAREST_MIPMAP_NEAREST`。
        (Min::Nearest, Mipmap::Nearest) => Ok(0x2700),
        // `GL_LINEAR_MIPMAP_NEAREST`。
        (Min::Linear, Mipmap::Nearest) => Ok(0x2701),
        // `GL_NEAREST_MIPMAP_LINEAR`。
        (Min::Nearest, Mipmap::Linear) => Ok(0x2702),
        // `GL_LINEAR_MIPMAP_LINEAR`。
        (Min::Linear, Mipmap::Linear) => Ok(0x2703),
        _ => Err(unsupported()),
    }
}

/// 拡大側の filter の番号。
fn mag_filter(mag: FilterMode) -> Result<i32, ContractError> {
    match mag {
        // `GL_NEAREST`。
        FilterMode::Nearest => Ok(0x2600),
        // `GL_LINEAR`。
        FilterMode::Linear => Ok(0x2601),
        _ => Err(unsupported()),
    }
}

/// アドレスモードの番号。
fn wrap(mode: AddressMode) -> Result<i32, ContractError> {
    match mode {
        // `GL_CLAMP_TO_EDGE`。
        AddressMode::ClampToEdge => Ok(0x812F),
        // `GL_REPEAT`。
        AddressMode::Repeat => Ok(0x2901),
        // `GL_MIRRORED_REPEAT`。
        AddressMode::MirrorRepeat => Ok(0x8370),
        // `GL_CLAMP_TO_BORDER`。
        AddressMode::ClampToBorder => Ok(0x812D),
        _ => Err(unsupported()),
    }
}

/// 境界色の赤・緑・青・アルファ。
fn border(color: SamplerBorderColor) -> Result<[f32; 4], ContractError> {
    match color {
        SamplerBorderColor::TransparentBlack | SamplerBorderColor::Zero => Ok([0.0; 4]),
        SamplerBorderColor::OpaqueBlack => Ok([0.0, 0.0, 0.0, 1.0]),
        SamplerBorderColor::OpaqueWhite => Ok([1.0; 4]),
        _ => Err(unsupported()),
    }
}

/// 比較関数の番号。
fn compare(function: CompareFunction) -> Result<i32, ContractError> {
    match function {
        // `GL_NEVER`。
        CompareFunction::Never => Ok(0x0200),
        // `GL_LESS`。
        CompareFunction::Less => Ok(0x0201),
        // `GL_EQUAL`。
        CompareFunction::Equal => Ok(0x0202),
        // `GL_LEQUAL`。
        CompareFunction::LessEqual => Ok(0x0203),
        // `GL_GREATER`。
        CompareFunction::Greater => Ok(0x0204),
        // `GL_NOTEQUAL`。
        CompareFunction::NotEqual => Ok(0x0205),
        // `GL_GEQUAL`。
        CompareFunction::GreaterEqual => Ok(0x0206),
        // `GL_ALWAYS`。
        CompareFunction::Always => Ok(0x0207),
        _ => Err(unsupported()),
    }
}

/// 写し方の無い値を渡されたときのエラー。
fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: "create_sampler",
        backend: BackendKind::Gl,
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
    use fandhe_silicon_core::sampler::{SamplerDescriptor, check_sampler_descriptor};

    use super::Setting::{Float, Integer};
    use super::*;
    use {FloatParameter as F, IntegerParameter as I};

    /// どの機能も持つ device。
    struct Everything;
    impl Capabilities for Everything {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    /// 既定の記述子を `change` で書き換え、共通の検査を通してから写した値。
    #[track_caller]
    fn settings_of(change: impl FnOnce(&mut SamplerDescriptor<'_>)) -> Vec<Setting> {
        let mut desc = SamplerDescriptor::default();
        change(&mut desc);
        let resolved =
            check_sampler_descriptor(&desc, &Everything, |_| CapabilityLevel::S1).unwrap();
        settings(&resolved).unwrap()
    }

    /// 既定の記述子の値。
    fn defaults() -> Vec<Setting> {
        vec![
            Integer(I::MinFilter, 0x2700),
            Integer(I::MagFilter, 0x2600),
            Integer(I::WrapS, 0x812F),
            Integer(I::WrapT, 0x812F),
            Integer(I::WrapR, 0x812F),
            Float(F::MinLod, [0.0; 4]),
            Float(F::MaxLod, [32.0, 0.0, 0.0, 0.0]),
        ]
    }

    // GL-205・GL-209
    #[test]
    fn a_default_sampler_sets_only_filters_wraps_and_the_lod_range() {
        assert_eq!(settings_of(|_| {}), defaults());
    }

    // GL-205
    #[test]
    fn the_min_filter_combines_with_the_mipmap_filter() {
        use FilterMode::{Linear, Nearest};
        use MipmapFilterMode as Mipmap;
        for (min, mipmap, number) in [
            (Nearest, Mipmap::Nearest, 0x2700),
            (Linear, Mipmap::Nearest, 0x2701),
            (Nearest, Mipmap::Linear, 0x2702),
            (Linear, Mipmap::Linear, 0x2703),
        ] {
            for (mag, mag_number) in [(Nearest, 0x2600), (Linear, 0x2601)] {
                let mut expected = defaults();
                expected[0] = Integer(I::MinFilter, number);
                expected[1] = Integer(I::MagFilter, mag_number);
                let settings = settings_of(|desc| {
                    desc.min_filter = min;
                    desc.mipmap_filter = mipmap;
                    desc.mag_filter = mag;
                });
                assert_eq!(settings, expected, "{min:?} {mipmap:?} {mag:?}");
            }
        }
    }

    // GL-205
    #[test]
    fn each_axis_keeps_its_address_mode() {
        use AddressMode::{ClampToEdge, MirrorRepeat, Repeat};
        for modes in [
            [
                (Repeat, 0x2901),
                (MirrorRepeat, 0x8370),
                (ClampToEdge, 0x812F),
            ],
            [
                (ClampToEdge, 0x812F),
                (Repeat, 0x2901),
                (MirrorRepeat, 0x8370),
            ],
        ] {
            let mut expected = defaults();
            for (index, name) in [I::WrapS, I::WrapT, I::WrapR].into_iter().enumerate() {
                expected[2 + index] = Integer(name, modes[index].1);
            }
            let settings = settings_of(|desc| {
                [
                    desc.address_mode_u,
                    desc.address_mode_v,
                    desc.address_mode_w,
                ] = modes.map(|(mode, _)| mode);
            });
            assert_eq!(settings, expected, "{modes:?}");
        }
    }

    // GL-205
    #[test]
    fn the_lod_range_is_passed_unchanged() {
        let mut expected = defaults();
        expected[5] = Float(F::MinLod, [1.25, 0.0, 0.0, 0.0]);
        expected[6] = Float(F::MaxLod, [7.5, 0.0, 0.0, 0.0]);
        let settings = settings_of(|desc| {
            desc.lod_min_clamp = 1.25;
            desc.lod_max_clamp = 7.5;
        });
        assert_eq!(settings, expected);
    }

    // GL-206
    #[test]
    fn a_border_axis_sets_the_border_color() {
        use SamplerBorderColor::{OpaqueBlack, OpaqueWhite, TransparentBlack, Zero};
        for (color, values) in [
            (None, [0.0; 4]),
            (Some(TransparentBlack), [0.0; 4]),
            (Some(Zero), [0.0; 4]),
            (Some(OpaqueBlack), [0.0, 0.0, 0.0, 1.0]),
            (Some(OpaqueWhite), [1.0; 4]),
        ] {
            let mut expected = defaults();
            expected[3] = Integer(I::WrapT, 0x812D);
            expected.insert(5, Float(F::BorderColor, values));
            let settings = settings_of(|desc| {
                desc.address_mode_v = AddressMode::ClampToBorder;
                desc.border_color = color;
            });
            assert_eq!(settings, expected, "{color:?}");

            // 境界を使う軸が無ければ、色の指定があっても設定しない。
            assert_eq!(settings_of(|desc| desc.border_color = color), defaults());
        }
    }

    // GL-207
    #[test]
    fn anisotropy_is_set_only_above_one() {
        for clamp in [1, 2, 16] {
            let mut expected = defaults();
            expected[0] = Integer(I::MinFilter, 0x2703);
            expected[1] = Integer(I::MagFilter, 0x2601);
            if clamp != 1 {
                expected.push(Integer(I::MaxAnisotropy, i32::from(clamp)));
            }
            let settings = settings_of(|desc| {
                desc.min_filter = FilterMode::Linear;
                desc.mag_filter = FilterMode::Linear;
                desc.mipmap_filter = MipmapFilterMode::Linear;
                desc.anisotropy_clamp = clamp;
            });
            assert_eq!(settings, expected, "{clamp}");
        }
    }

    // GL-208
    #[test]
    fn a_comparison_sets_the_mode_and_the_function() {
        for (function, number) in [
            (CompareFunction::Never, 0x0200),
            (CompareFunction::Less, 0x0201),
            (CompareFunction::Equal, 0x0202),
            (CompareFunction::LessEqual, 0x0203),
            (CompareFunction::Greater, 0x0204),
            (CompareFunction::NotEqual, 0x0205),
            (CompareFunction::GreaterEqual, 0x0206),
            (CompareFunction::Always, 0x0207),
        ] {
            let mut expected = defaults();
            expected.push(Integer(I::CompareMode, 0x884E));
            expected.push(Integer(I::CompareFunc, number));
            let settings = settings_of(|desc| desc.compare = Some(function));
            assert_eq!(settings, expected, "{function:?}");
        }
    }

    #[test]
    fn parameters_have_the_gl_numbers() {
        for (parameter, number) in [
            (I::MagFilter, 0x2800),
            (I::MinFilter, 0x2801),
            (I::WrapS, 0x2802),
            (I::WrapT, 0x2803),
            (I::WrapR, 0x8072),
            (I::MaxAnisotropy, 0x84FE),
            (I::CompareMode, 0x884C),
            (I::CompareFunc, 0x884D),
        ] {
            assert_eq!(parameter as u32, number);
        }
        for (parameter, number) in [
            (F::BorderColor, 0x1004),
            (F::MinLod, 0x813A),
            (F::MaxLod, 0x813B),
        ] {
            assert_eq!(parameter as u32, number);
        }
    }
}
