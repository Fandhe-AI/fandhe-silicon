//! サンプラーの記述子の検査と、検査を通った値の型（TASK-1945）。
//!
//! `sampler` モジュールの一部で、公開のパスは `fandhe_silicon_core::sampler::…`。
//! 記述子と能力を受け、値の誤りと能力の不足を `Result` で返す。背後実装の API は呼ばない。

use super::{
    AddressMode, CompareFunction, FilterMode, MipmapFilterMode, SAMPLER_SEPARATE_MIN_MAG_FILTER,
    SamplerBorderColor, SamplerDescriptor,
};
use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements};
use crate::downlevel_key::{DOWNLEVEL_ANISOTROPIC_FILTERING, DOWNLEVEL_COMPARISON_SAMPLERS};
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
};

/// 異方性の上限の最大値。
const MAX_ANISOTROPY: u16 = 16;

/// 検査を通ったサンプラーの値。欄は非公開で、読み出しの関数で読む。
///
/// [`check_sampler_descriptor`] だけが作る。外の crate は構造体式で組めない。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::sampler::{
///     AddressMode, FilterMode, MipmapFilterMode, ResolvedSampler,
/// };
///
/// let _ = ResolvedSampler {
///     address_mode_u: AddressMode::ClampToEdge,
///     address_mode_v: AddressMode::ClampToEdge,
///     address_mode_w: AddressMode::ClampToEdge,
///     mag_filter: FilterMode::Nearest,
///     min_filter: FilterMode::Nearest,
///     mipmap_filter: MipmapFilterMode::Nearest,
///     lod_min_clamp: 0.0,
///     lod_max_clamp: 32.0,
///     compare: None,
///     anisotropy_clamp: 1,
///     border_color: None,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSampler {
    address_mode_u: AddressMode,
    address_mode_v: AddressMode,
    address_mode_w: AddressMode,
    mag_filter: FilterMode,
    min_filter: FilterMode,
    mipmap_filter: MipmapFilterMode,
    lod_min_clamp: f32,
    lod_max_clamp: f32,
    compare: Option<CompareFunction>,
    anisotropy_clamp: u16,
    border_color: Option<SamplerBorderColor>,
}

impl ResolvedSampler {
    /// u 軸のアドレスモード。
    #[must_use]
    pub const fn address_mode_u(&self) -> AddressMode {
        self.address_mode_u
    }

    /// v 軸のアドレスモード。
    #[must_use]
    pub const fn address_mode_v(&self) -> AddressMode {
        self.address_mode_v
    }

    /// w 軸のアドレスモード。
    #[must_use]
    pub const fn address_mode_w(&self) -> AddressMode {
        self.address_mode_w
    }

    /// 拡大側のフィルタ。
    #[must_use]
    pub const fn mag_filter(&self) -> FilterMode {
        self.mag_filter
    }

    /// 縮小側のフィルタ。
    #[must_use]
    pub const fn min_filter(&self) -> FilterMode {
        self.min_filter
    }

    /// mip の段の間のフィルタ。
    #[must_use]
    pub const fn mipmap_filter(&self) -> MipmapFilterMode {
        self.mipmap_filter
    }

    /// LOD の下限。
    #[must_use]
    pub const fn lod_min_clamp(&self) -> f32 {
        self.lod_min_clamp
    }

    /// LOD の上限。
    #[must_use]
    pub const fn lod_max_clamp(&self) -> f32 {
        self.lod_max_clamp
    }

    /// 比較関数。
    #[must_use]
    pub const fn compare(&self) -> Option<CompareFunction> {
        self.compare
    }

    /// 異方性の上限。
    #[must_use]
    pub const fn anisotropy_clamp(&self) -> u16 {
        self.anisotropy_clamp
    }

    /// 境界色。`ClampToBorder` の軸が無いときは `None`、軸があり指定が無いときは `TransparentBlack`。
    #[must_use]
    pub const fn border_color(&self) -> Option<SamplerBorderColor> {
        self.border_color
    }
}

/// アドレスモードが `ClampToBorder` か。
const fn is_clamp_to_border(mode: AddressMode) -> bool {
    match mode {
        AddressMode::ClampToBorder => true,
        AddressMode::ClampToEdge | AddressMode::Repeat | AddressMode::MirrorRepeat => false,
    }
}

/// フィルタが `Linear` か。
const fn is_linear_filter(mode: FilterMode) -> bool {
    match mode {
        FilterMode::Linear => true,
        FilterMode::Nearest => false,
    }
}

/// mip のフィルタが `Linear` か。
const fn is_linear_mipmap(mode: MipmapFilterMode) -> bool {
    match mode {
        MipmapFilterMode::Linear => true,
        MipmapFilterMode::Nearest => false,
    }
}

/// 境界色の指定が `Zero` か（指定なしは `false`）。
const fn is_zero_border(color: Option<SamplerBorderColor>) -> bool {
    match color {
        Some(SamplerBorderColor::Zero) => true,
        Some(
            SamplerBorderColor::TransparentBlack
            | SamplerBorderColor::OpaqueBlack
            | SamplerBorderColor::OpaqueWhite,
        )
        | None => false,
    }
}

/// 値の規則を上から照らす。能力は問い合わせない。
fn check_values(desc: &SamplerDescriptor<'_>) -> Result<(), ContractError> {
    let invalid = |msg: &str| Err(ContractError::InvalidArgument(msg.to_string()));
    if !desc.lod_min_clamp.is_finite() {
        return invalid("sampler lod_min_clamp must be finite");
    }
    if !desc.lod_max_clamp.is_finite() {
        return invalid("sampler lod_max_clamp must be finite");
    }
    if desc.lod_min_clamp < 0.0 {
        return invalid("sampler lod_min_clamp must be at least 0");
    }
    if desc.lod_max_clamp < desc.lod_min_clamp {
        return invalid("sampler lod_max_clamp must be at least lod_min_clamp");
    }
    if desc.anisotropy_clamp == 0 {
        return invalid("sampler anisotropy_clamp must be at least 1");
    }
    if desc.anisotropy_clamp > MAX_ANISOTROPY {
        return invalid("sampler anisotropy_clamp must be at most 16");
    }
    if desc.anisotropy_clamp != 1
        && !(is_linear_filter(desc.mag_filter)
            && is_linear_filter(desc.min_filter)
            && is_linear_mipmap(desc.mipmap_filter))
    {
        return invalid(
            "sampler anisotropy_clamp above 1 requires linear mag, min and mipmap filters",
        );
    }
    Ok(())
}

/// サンプラーの記述子を検査し、検査を通った値を返す。
///
/// 値の規則を全部照らし終えてから、能力を当てる。値の誤りでは `caps` を呼ばない。
/// 範囲外の値は寄せずに拒む。`required_level` は、要る段階を鍵ごとに返す関数。
/// `S1`〜`S6` 以外を返すと、その鍵は常に満たされない。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::sampler::{check_sampler_descriptor, FilterMode, SamplerDescriptor};
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
///
/// let sampler =
///     check_sampler_descriptor(&SamplerDescriptor::default(), &Dev, |_| CapabilityLevel::S1)
///         .unwrap();
/// assert_eq!(sampler.mag_filter(), FilterMode::Nearest);
/// assert_eq!(sampler.lod_max_clamp(), 32.0);
/// assert_eq!(sampler.anisotropy_clamp(), 1);
/// assert_eq!(sampler.border_color(), None);
/// ```
///
/// LOD の順の誤りは拒む。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{check_sampler_descriptor, SamplerDescriptor};
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
///
/// let mut desc = SamplerDescriptor::default();
/// desc.lod_min_clamp = 2.0;
/// desc.lod_max_clamp = 1.0;
/// assert!(matches!(
///     check_sampler_descriptor(&desc, &Dev, |_| CapabilityLevel::S1),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を返す。
///
/// 1. `lod_min_clamp` が有限でない: `InvalidArgument`
/// 2. `lod_max_clamp` が有限でない: `InvalidArgument`
/// 3. `lod_min_clamp` が 0 より小さい（`-0.0` は通る）: `InvalidArgument`
/// 4. `lod_max_clamp` が `lod_min_clamp` より小さい（等しいのは通る）: `InvalidArgument`
/// 5. `anisotropy_clamp` が 0: `InvalidArgument`
/// 6. `anisotropy_clamp` が 16 を超える: `InvalidArgument`
/// 7. `anisotropy_clamp` が 1 でなく、3 つのフィルタのどれかが `Linear` でない: `InvalidArgument`
/// 8. どれかの軸が `ClampToBorder` で、境界色が `Zero` でない（無いを含む）:
///    [`FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER`] の不足
/// 9. 境界色が `Zero`（軸の有無を問わない）: [`FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO`] の不足。
///    境界色が `Zero` のときは 8 を照らさず、9 の鍵だけを照らす
/// 10. `anisotropy_clamp` が 2 以上: [`DOWNLEVEL_ANISOTROPIC_FILTERING`] の不足
/// 11. 比較関数がある: [`DOWNLEVEL_COMPARISON_SAMPLERS`] の不足
/// 12. `mag_filter` と `min_filter` が違う: [`SAMPLER_SEPARATE_MIN_MAG_FILTER`] の不足
///
/// 8〜12 の不足は `CapabilityInsufficient`。当たる行の鍵だけを問い合わせる。
///
/// [`FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER`]: crate::feature_key::FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER
/// [`FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO`]: crate::feature_key::FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO
/// [`DOWNLEVEL_ANISOTROPIC_FILTERING`]: crate::downlevel_key::DOWNLEVEL_ANISOTROPIC_FILTERING
/// [`DOWNLEVEL_COMPARISON_SAMPLERS`]: crate::downlevel_key::DOWNLEVEL_COMPARISON_SAMPLERS
/// [`SAMPLER_SEPARATE_MIN_MAG_FILTER`]: crate::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER
pub fn check_sampler_descriptor<C: Capabilities + ?Sized>(
    desc: &SamplerDescriptor<'_>,
    caps: &C,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Result<ResolvedSampler, ContractError> {
    check_values(desc)?;

    let need = |feature: FeatureId| {
        check_requirements(
            caps,
            &[Requirement {
                feature,
                required: required_level(feature),
            }],
        )
    };
    let has_border_axis = is_clamp_to_border(desc.address_mode_u)
        || is_clamp_to_border(desc.address_mode_v)
        || is_clamp_to_border(desc.address_mode_w);
    let zero_border = is_zero_border(desc.border_color);
    if has_border_axis && !zero_border {
        need(FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER)?;
    }
    if zero_border {
        need(FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO)?;
    }
    if desc.anisotropy_clamp >= 2 {
        need(DOWNLEVEL_ANISOTROPIC_FILTERING)?;
    }
    if desc.compare.is_some() {
        need(DOWNLEVEL_COMPARISON_SAMPLERS)?;
    }
    if desc.mag_filter != desc.min_filter {
        need(SAMPLER_SEPARATE_MIN_MAG_FILTER)?;
    }

    let border_color = if has_border_axis {
        Some(
            desc.border_color
                .unwrap_or(SamplerBorderColor::TransparentBlack),
        )
    } else {
        None
    };
    Ok(ResolvedSampler {
        address_mode_u: desc.address_mode_u,
        address_mode_v: desc.address_mode_v,
        address_mode_w: desc.address_mode_w,
        mag_filter: desc.mag_filter,
        min_filter: desc.min_filter,
        mipmap_filter: desc.mipmap_filter,
        lod_min_clamp: desc.lod_min_clamp,
        lod_max_clamp: desc.lod_max_clamp,
        compare: desc.compare,
        anisotropy_clamp: desc.anisotropy_clamp,
        border_color,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::LimitsTable;
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 問合せの回数を数え、全部の鍵に同じ段階を返す。
    struct Caps {
        calls: Cell<u32>,
    }

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            self.calls.set(self.calls.get() + 1);
            CapabilityLevel::S6
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn check(desc: &SamplerDescriptor<'_>) -> Result<ResolvedSampler, ContractError> {
        let caps = Caps {
            calls: Cell::new(0),
        };
        check_sampler_descriptor(desc, &caps, |_| CapabilityLevel::S1)
    }

    fn message(desc: &SamplerDescriptor<'_>) -> String {
        match check(desc) {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("InvalidArgument を期待したが {other:?}"),
        }
    }

    #[test]
    fn value_rule_messages_match() {
        let base = SamplerDescriptor::default();
        let linear = SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..SamplerDescriptor::default()
        };
        let cases = [
            (
                SamplerDescriptor {
                    lod_min_clamp: f32::NAN,
                    ..base.clone()
                },
                "sampler lod_min_clamp must be finite",
            ),
            (
                SamplerDescriptor {
                    lod_max_clamp: f32::INFINITY,
                    ..base.clone()
                },
                "sampler lod_max_clamp must be finite",
            ),
            (
                SamplerDescriptor {
                    lod_min_clamp: -1.0,
                    ..base.clone()
                },
                "sampler lod_min_clamp must be at least 0",
            ),
            (
                SamplerDescriptor {
                    lod_min_clamp: 2.0,
                    lod_max_clamp: 1.0,
                    ..base.clone()
                },
                "sampler lod_max_clamp must be at least lod_min_clamp",
            ),
            (
                SamplerDescriptor {
                    anisotropy_clamp: 0,
                    ..linear.clone()
                },
                "sampler anisotropy_clamp must be at least 1",
            ),
            (
                SamplerDescriptor {
                    anisotropy_clamp: 17,
                    ..linear.clone()
                },
                "sampler anisotropy_clamp must be at most 16",
            ),
            (
                SamplerDescriptor {
                    anisotropy_clamp: 2,
                    ..base.clone()
                },
                "sampler anisotropy_clamp above 1 requires linear mag, min and mipmap filters",
            ),
        ];
        for (desc, expected) in &cases {
            assert_eq!(message(desc), *expected);
        }
    }

    #[test]
    fn border_color_resolution() {
        let colors = [
            None,
            Some(SamplerBorderColor::TransparentBlack),
            Some(SamplerBorderColor::OpaqueBlack),
            Some(SamplerBorderColor::OpaqueWhite),
            Some(SamplerBorderColor::Zero),
        ];
        for color in colors {
            for with_axis in [false, true] {
                let desc = SamplerDescriptor {
                    address_mode_v: if with_axis {
                        AddressMode::ClampToBorder
                    } else {
                        AddressMode::Repeat
                    },
                    border_color: color,
                    ..SamplerDescriptor::default()
                };
                let resolved = check(&desc).unwrap();
                let expected = match (with_axis, color) {
                    (false, _) => None,
                    (true, None) => Some(SamplerBorderColor::TransparentBlack),
                    (true, Some(c)) => Some(c),
                };
                assert_eq!(resolved.border_color(), expected);
            }
        }
    }
}

#[cfg(test)]
mod capability_tests {
    use super::*;
    use crate::capability::LimitsTable;
    use std::cell::RefCell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 問い合わせた鍵を順に記録し、全部の鍵に同じ段階を返す。
    struct Recording {
        level: CapabilityLevel,
        asked: RefCell<Vec<FeatureId>>,
    }

    impl Recording {
        fn new(level: CapabilityLevel) -> Self {
            Self {
                level,
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl Capabilities for Recording {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.asked.borrow_mut().push(feature);
            self.level
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn run(
        desc: &SamplerDescriptor<'_>,
        caps: &Recording,
    ) -> Result<ResolvedSampler, ContractError> {
        check_sampler_descriptor(desc, caps, |_| CapabilityLevel::S2)
    }

    fn linear() -> SamplerDescriptor<'static> {
        SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..SamplerDescriptor::default()
        }
    }

    /// 不足の 1 件を返し、問い合わせた鍵がその鍵だけで、`actual` が問合せの値のままであること。
    fn assert_shortage(desc: &SamplerDescriptor<'_>, key: FeatureId) {
        let caps = Recording::new(CapabilityLevel::S1);
        match run(desc, &caps) {
            Err(ContractError::CapabilityInsufficient {
                feature,
                required,
                actual,
            }) => {
                assert_eq!(feature, key);
                assert_eq!(required, CapabilityLevel::S2);
                assert_eq!(actual, CapabilityLevel::S1);
            }
            other => panic!("CapabilityInsufficient を期待したが {other:?}"),
        }
        assert_eq!(*caps.asked.borrow(), vec![key]);
    }

    #[test]
    fn border_shortage_queries_only_border_key() {
        let desc = SamplerDescriptor {
            address_mode_u: AddressMode::ClampToBorder,
            ..SamplerDescriptor::default()
        };
        assert_shortage(&desc, FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER);
    }

    #[test]
    fn zero_border_without_axis_queries_only_zero_key() {
        let desc = SamplerDescriptor {
            border_color: Some(SamplerBorderColor::Zero),
            ..SamplerDescriptor::default()
        };
        assert_shortage(&desc, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO);
    }

    #[test]
    fn border_axes_v_and_w_query_border_key() {
        for (v, w) in [
            (AddressMode::ClampToBorder, AddressMode::Repeat),
            (AddressMode::Repeat, AddressMode::ClampToBorder),
        ] {
            let desc = SamplerDescriptor {
                address_mode_v: v,
                address_mode_w: w,
                ..SamplerDescriptor::default()
            };
            assert_shortage(&desc, FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER);
        }
    }

    /// Zero の鍵だけ満たし、境界の鍵は `Unsupported`、他は `S1` を返す。
    struct ZeroOnly {
        asked: RefCell<Vec<FeatureId>>,
    }

    impl Capabilities for ZeroOnly {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.asked.borrow_mut().push(feature);
            if feature == FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO {
                CapabilityLevel::S2
            } else if feature == FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER {
                CapabilityLevel::Unsupported
            } else {
                CapabilityLevel::S1
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    #[test]
    fn border_axis_with_zero_color_queries_only_the_zero_key() {
        let desc = SamplerDescriptor {
            address_mode_w: AddressMode::ClampToBorder,
            border_color: Some(SamplerBorderColor::Zero),
            ..SamplerDescriptor::default()
        };
        // Zero の鍵が不足なら Zero の鍵の不足を返し、問い合わせは Zero の鍵だけ。
        assert_shortage(&desc, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO);
        // 境界の鍵が `Unsupported` でも、Zero の鍵が足りていれば通り、境界の鍵は問い合わせない。
        let caps = ZeroOnly {
            asked: RefCell::new(Vec::new()),
        };
        let resolved = check_sampler_descriptor(&desc, &caps, |_| CapabilityLevel::S2)
            .expect("Zero の鍵が足りていれば通る");
        assert_eq!(resolved.border_color, Some(SamplerBorderColor::Zero));
        assert_eq!(
            *caps.asked.borrow(),
            vec![FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO]
        );
    }

    #[test]
    fn negative_zero_and_equal_lod_clamps_are_accepted() {
        let caps = Recording::new(CapabilityLevel::S2);
        for (min, max) in [(-0.0_f32, 0.0_f32), (2.0, 2.0)] {
            let desc = SamplerDescriptor {
                lod_min_clamp: min,
                lod_max_clamp: max,
                ..SamplerDescriptor::default()
            };
            assert!(run(&desc, &caps).is_ok());
        }
    }

    #[test]
    fn anisotropy_rejects_each_single_nearest_filter() {
        let caps = Recording::new(CapabilityLevel::S2);
        let cases = [
            SamplerDescriptor {
                mag_filter: FilterMode::Nearest,
                ..linear()
            },
            SamplerDescriptor {
                min_filter: FilterMode::Nearest,
                ..linear()
            },
            SamplerDescriptor {
                mipmap_filter: MipmapFilterMode::Nearest,
                ..linear()
            },
        ];
        for base in cases {
            let desc = SamplerDescriptor {
                anisotropy_clamp: 2,
                ..base
            };
            assert!(matches!(
                run(&desc, &caps),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        assert!(caps.asked.borrow().is_empty());
    }

    #[test]
    fn anisotropy_shortage_queries_only_anisotropy_key() {
        let desc = SamplerDescriptor {
            anisotropy_clamp: 2,
            ..linear()
        };
        assert_shortage(&desc, DOWNLEVEL_ANISOTROPIC_FILTERING);
    }

    #[test]
    fn compare_shortage_queries_only_compare_key() {
        let desc = SamplerDescriptor {
            compare: Some(CompareFunction::Less),
            ..SamplerDescriptor::default()
        };
        assert_shortage(&desc, DOWNLEVEL_COMPARISON_SAMPLERS);
    }

    #[test]
    fn separate_filter_shortage_queries_only_its_key() {
        let desc = SamplerDescriptor {
            min_filter: FilterMode::Linear,
            ..SamplerDescriptor::default()
        };
        assert_shortage(&desc, SAMPLER_SEPARATE_MIN_MAG_FILTER);
    }

    #[test]
    fn earlier_row_shortage_stops_before_later_keys() {
        let desc = SamplerDescriptor {
            address_mode_u: AddressMode::ClampToBorder,
            compare: Some(CompareFunction::Less),
            anisotropy_clamp: 2,
            ..linear()
        };
        assert_shortage(&desc, FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER);
    }

    #[test]
    fn value_error_does_not_query_caps() {
        let desc = SamplerDescriptor {
            lod_min_clamp: -1.0,
            address_mode_u: AddressMode::ClampToBorder,
            compare: Some(CompareFunction::Less),
            ..SamplerDescriptor::default()
        };
        let caps = Recording::new(CapabilityLevel::Unsupported);
        assert!(matches!(
            run(&desc, &caps),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(caps.asked.borrow().is_empty());
    }

    #[test]
    fn no_conditions_queries_nothing() {
        let caps = Recording::new(CapabilityLevel::Unsupported);
        assert!(run(&SamplerDescriptor::default(), &caps).is_ok());
        assert!(caps.asked.borrow().is_empty());
    }
}
