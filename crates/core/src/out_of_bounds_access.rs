//! 範囲外のアクセスの結果の保証を問い合わせる鍵と、求める強さを表す階の型（TASK-1586）。
//!
//! 鍵は静的な定数（`FeatureId`）で 5 件ある。能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵の一覧 `OUT_OF_BOUNDS_ACCESS_KEYS` は `feature_key::FEATURE_QUERY_KEYS` とは別で、重ならない。
//! 階の型はバッファ側と画像側の 2 つで、宣言の順が強さの順（弱める値は持たない）。
//! 4 つの入力から有効な階を求める関数、階から要求の並びを作って問合せの値に照らす関数、
//! 鍵の値の規則を調べる関数も持つ。feature の条件なしで公開される。

use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, satisfies};
use crate::error::ContractError;

/// バッファの範囲を超えるアクセスが、そのバッファに結び付いたメモリの範囲に収まるかを問う鍵。
///
/// 束縛した範囲やバッファの大きさに収まることは約束しない。束縛を通さず、アドレスを直接使うアクセスは含まない。
pub const OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED");

/// 束縛した範囲を超えるバッファの読み出しが 0 を返し、書き込みが捨てられるかを問う鍵。
///
/// 範囲の境は、device の丸めの単位まで広がることがある。
pub const OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO");

/// 画像の範囲を超える読み出しが、RGB は 0、A は 0 か 1 になるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO");

/// 資源を結び付けない束縛を device が許すかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING");

/// パイプライン単位の要求を受け付けるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_PER_PIPELINE: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE");

/// 範囲外のアクセスの鍵の一覧。長さ 5 で、上の定数の宣言の順。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::{
///     OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, OUT_OF_BOUNDS_ACCESS_KEYS,
/// };
///
/// assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS.len(), 5);
/// assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS[0], OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED);
/// assert_eq!(
///     OUT_OF_BOUNDS_ACCESS_KEYS[0].0,
///     "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED"
/// );
/// ```
pub const OUT_OF_BOUNDS_ACCESS_KEYS: &[FeatureId] = &[
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
    OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
    OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
    OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
];

/// バッファ側の階。宣言の順が強さの順で、`Baseline` より弱い値は無い。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::BufferOutOfBoundsTier;
///
/// assert!(BufferOutOfBoundsTier::Baseline < BufferOutOfBoundsTier::ZeroOrDiscard);
/// assert!(BufferOutOfBoundsTier::ZeroOrDiscard.is_at_least(BufferOutOfBoundsTier::Baseline));
/// assert!(!BufferOutOfBoundsTier::Baseline.is_at_least(BufferOutOfBoundsTier::ZeroOrDiscard));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BufferOutOfBoundsTier {
    /// 規定の階。
    Baseline,
    /// 束縛した範囲を超える読み出しが 0 を返し、書き込みが捨てられる階。
    ZeroOrDiscard,
}

impl BufferOutOfBoundsTier {
    /// `self` が `floor` 以上の強さなら真。
    #[must_use]
    pub fn is_at_least(self, floor: Self) -> bool {
        self >= floor
    }
}

/// 画像側の階。宣言の順が強さの順で、`Baseline` より弱い値は無い。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::ImageOutOfBoundsTier;
///
/// assert!(ImageOutOfBoundsTier::Baseline < ImageOutOfBoundsTier::ZeroRead);
/// assert!(ImageOutOfBoundsTier::ZeroRead.is_at_least(ImageOutOfBoundsTier::Baseline));
/// assert!(!ImageOutOfBoundsTier::Baseline.is_at_least(ImageOutOfBoundsTier::ZeroRead));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImageOutOfBoundsTier {
    /// 規定の階。
    Baseline,
    /// 範囲を超える読み出しが、RGB は 0、A は 0 か 1 になる階。
    ZeroRead,
}

impl ImageOutOfBoundsTier {
    /// `self` が `floor` 以上の強さなら真。
    #[must_use]
    pub fn is_at_least(self, floor: Self) -> bool {
        self >= floor
    }
}

/// バッファ側と画像側の階の組。2 つは別の軸で、組としての順序は無い。
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::{
///     BufferOutOfBoundsTier, ImageOutOfBoundsTier, OutOfBoundsTiers,
/// };
///
/// assert_eq!(OutOfBoundsTiers::BASELINE.buffer, BufferOutOfBoundsTier::Baseline);
/// assert_eq!(OutOfBoundsTiers::BASELINE.image, ImageOutOfBoundsTier::Baseline);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutOfBoundsTiers {
    /// バッファ側の階。
    pub buffer: BufferOutOfBoundsTier,
    /// 画像側の階。
    pub image: ImageOutOfBoundsTier,
}

impl OutOfBoundsTiers {
    /// 両方が規定の階の組。
    pub const BASELINE: Self = Self {
        buffer: BufferOutOfBoundsTier::Baseline,
        image: ImageOutOfBoundsTier::Baseline,
    };
}

/// 軸ごとに強いほうを取る。
fn strongest(a: OutOfBoundsTiers, b: OutOfBoundsTiers) -> OutOfBoundsTiers {
    OutOfBoundsTiers {
        buffer: a.buffer.max(b.buffer),
        image: a.image.max(b.image),
    }
}

/// 有効な階を求める 4 つの入力。弱める値や引数は無い。
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::{
///     BufferOutOfBoundsTier, OutOfBoundsTierInputs, OutOfBoundsTiers,
/// };
///
/// let mut inputs = OutOfBoundsTierInputs {
///     device_default: OutOfBoundsTiers::BASELINE,
///     declared: OutOfBoundsTiers::BASELINE,
///     pipeline_floor: OutOfBoundsTiers::BASELINE,
///     stage_floor: OutOfBoundsTiers::BASELINE,
/// };
/// inputs.stage_floor.buffer = BufferOutOfBoundsTier::ZeroOrDiscard;
/// assert_eq!(inputs.effective().buffer, BufferOutOfBoundsTier::ZeroOrDiscard);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutOfBoundsTierInputs {
    /// device の既定の階。
    pub device_default: OutOfBoundsTiers,
    /// 呼び出し側が宣言した階。
    pub declared: OutOfBoundsTiers,
    /// パイプライン単位の下限。
    pub pipeline_floor: OutOfBoundsTiers,
    /// ステージ単位の下限。
    pub stage_floor: OutOfBoundsTiers,
}

impl OutOfBoundsTierInputs {
    /// 4 つの入力を軸ごとに比べた最も強い階。
    #[must_use]
    pub fn effective(self) -> OutOfBoundsTiers {
        strongest(
            strongest(self.device_default, self.declared),
            strongest(self.pipeline_floor, self.stage_floor),
        )
    }

    /// 有効な階が、既定と宣言を合わせた階を超える軸の要求を並べる。
    ///
    /// 並びは「バッファの階の鍵、画像の階の鍵、パイプライン単位の鍵」の順で、
    /// どれも `S2` を要る。階の鍵を 1 件でも積んだときだけ、最後にパイプライン単位の鍵を 1 件積む。
    /// 超える軸が無ければ空。
    ///
    /// ```
    /// use fandhe_silicon_core::out_of_bounds_access::{
    ///     BufferOutOfBoundsTier, OutOfBoundsTierInputs, OutOfBoundsTiers,
    ///     OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO, OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
    /// };
    ///
    /// let mut inputs = OutOfBoundsTierInputs {
    ///     device_default: OutOfBoundsTiers::BASELINE,
    ///     declared: OutOfBoundsTiers::BASELINE,
    ///     pipeline_floor: OutOfBoundsTiers::BASELINE,
    ///     stage_floor: OutOfBoundsTiers::BASELINE,
    /// };
    /// assert!(inputs.requirements().is_empty());
    /// inputs.pipeline_floor.buffer = BufferOutOfBoundsTier::ZeroOrDiscard;
    /// let features: Vec<_> = inputs.requirements().iter().map(|r| r.feature).collect();
    /// assert_eq!(
    ///     features,
    ///     [OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO, OUT_OF_BOUNDS_ACCESS_PER_PIPELINE]
    /// );
    /// ```
    #[must_use]
    pub fn requirements(self) -> Vec<Requirement> {
        let held = strongest(self.device_default, self.declared);
        let effective = self.effective();
        let mut out = Vec::new();
        if effective.buffer > held.buffer {
            let feature = match effective.buffer {
                BufferOutOfBoundsTier::Baseline => None,
                BufferOutOfBoundsTier::ZeroOrDiscard => Some(OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO),
            };
            out.extend(feature.map(tier_requirement));
        }
        if effective.image > held.image {
            let feature = match effective.image {
                ImageOutOfBoundsTier::Baseline => None,
                ImageOutOfBoundsTier::ZeroRead => Some(OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO),
            };
            out.extend(feature.map(tier_requirement));
        }
        if !out.is_empty() {
            out.push(tier_requirement(OUT_OF_BOUNDS_ACCESS_PER_PIPELINE));
        }
        out
    }

    /// `requirements` の各要求を `caps` の問合せの値に当てる。
    ///
    /// 並びの順に `query_ex` で引き、満たさない最初の 1 件で `CapabilityInsufficient` を返す。
    /// `actual` は引いた値そのままで、`S0` と `Unsupported` は区別される。要求が空なら問合せない。
    ///
    /// # Errors
    ///
    /// 要求した鍵の値が `S2` 以上でないとき、その鍵・`S2`・引いた値を載せた
    /// `ContractError::CapabilityInsufficient`。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::out_of_bounds_access::{
    ///     BufferOutOfBoundsTier, OutOfBoundsTierInputs, OutOfBoundsTiers,
    ///     OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    /// };
    ///
    /// struct Dev;
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// impl Capabilities for Dev {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::Unsupported
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    /// }
    ///
    /// let inputs = OutOfBoundsTierInputs {
    ///     device_default: OutOfBoundsTiers::BASELINE,
    ///     declared: OutOfBoundsTiers::BASELINE,
    ///     pipeline_floor: OutOfBoundsTiers {
    ///         buffer: BufferOutOfBoundsTier::ZeroOrDiscard,
    ///         ..OutOfBoundsTiers::BASELINE
    ///     },
    ///     stage_floor: OutOfBoundsTiers::BASELINE,
    /// };
    /// assert!(matches!(
    ///     inputs.check(&Dev),
    ///     Err(ContractError::CapabilityInsufficient {
    ///         feature: OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    ///         required: CapabilityLevel::S2,
    ///         actual: CapabilityLevel::Unsupported,
    ///     })
    /// ));
    /// ```
    pub fn check<C: Capabilities + ?Sized>(self, caps: &C) -> Result<(), ContractError> {
        for r in self.requirements() {
            let actual = caps.query_ex(r.feature).level;
            if !satisfies(actual, r.required) {
                return Err(ContractError::CapabilityInsufficient {
                    feature: r.feature,
                    required: r.required,
                    actual,
                });
            }
        }
        Ok(())
    }
}

/// 鍵 1 件に `S2` を要る要求。
fn tier_requirement(feature: FeatureId) -> Requirement {
    Requirement {
        feature,
        required: CapabilityLevel::S2,
    }
}

/// 鍵の値の規則に反する組。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutOfBoundsAccessRuleViolation {
    /// 値が `S0`・`S2`・`Unsupported` のどれでもない。
    UnexpectedLevel {
        /// 値を引いた鍵。
        feature: FeatureId,
        /// 引いた値。
        level: CapabilityLevel,
    },
    /// バッファの 0 の鍵が `S2` なのに、閉じ込めの鍵が `S2` でない。
    BufferZeroWithoutContained {
        /// 閉じ込めの鍵の値。
        contained: CapabilityLevel,
    },
}

/// 5 鍵の値が規則に沿うかを調べ、違反を全部返す。
///
/// 各鍵を一覧の順に `query_ex` で 1 回ずつ引く。値は `S0`・`S2`・`Unsupported` に限り、
/// バッファの 0 の鍵が `S2` なら閉じ込めの鍵も `S2` を要る。違反は鍵ごとのものの後に組のものを並べる。
///
/// # Errors
///
/// 1 件でも違反があれば、その全件。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::out_of_bounds_access::check_out_of_bounds_access_rules;
///
/// struct Dev;
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S2
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
///
/// assert!(check_out_of_bounds_access_rules(&Dev).is_ok());
/// ```
pub fn check_out_of_bounds_access_rules<C: Capabilities + ?Sized>(
    caps: &C,
) -> Result<(), Vec<OutOfBoundsAccessRuleViolation>> {
    let mut violations = Vec::new();
    let mut contained = CapabilityLevel::Unsupported;
    let mut zero = CapabilityLevel::Unsupported;
    for &feature in OUT_OF_BOUNDS_ACCESS_KEYS {
        let level = caps.query_ex(feature).level;
        match level {
            CapabilityLevel::S0 | CapabilityLevel::S2 | CapabilityLevel::Unsupported => {}
            CapabilityLevel::S1
            | CapabilityLevel::S3
            | CapabilityLevel::S4
            | CapabilityLevel::S5
            | CapabilityLevel::S6 => {
                violations.push(OutOfBoundsAccessRuleViolation::UnexpectedLevel { feature, level });
            }
        }
        if feature == OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED {
            contained = level;
        } else if feature == OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO {
            zero = level;
        }
    }
    if zero == CapabilityLevel::S2 && contained != CapabilityLevel::S2 {
        violations.push(OutOfBoundsAccessRuleViolation::BufferZeroWithoutContained { contained });
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_key::FEATURE_QUERY_KEYS;

    #[test]
    fn keys_are_five_distinct() {
        assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS.len(), 5);
        for (i, a) in OUT_OF_BOUNDS_ACCESS_KEYS.iter().enumerate() {
            for b in &OUT_OF_BOUNDS_ACCESS_KEYS[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn keys_have_common_prefix_and_upper_suffix() {
        for key in OUT_OF_BOUNDS_ACCESS_KEYS {
            let rest = key
                .0
                .strip_prefix("cap:OUT_OF_BOUNDS_ACCESS_")
                .expect("prefix");
            assert!(!rest.is_empty());
            assert!(
                rest.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            );
        }
    }

    #[test]
    fn key_strings_are_fixed() {
        let expected = [
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED",
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING",
            "cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE",
        ];
        for (key, want) in OUT_OF_BOUNDS_ACCESS_KEYS.iter().zip(expected) {
            assert_eq!(key.0, want);
        }
    }

    #[test]
    fn keys_do_not_overlap_feature_query_keys() {
        assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
        for key in OUT_OF_BOUNDS_ACCESS_KEYS {
            assert!(!FEATURE_QUERY_KEYS.contains(key));
        }
    }

    #[test]
    fn buffer_tier_order_and_is_at_least() {
        use BufferOutOfBoundsTier::{Baseline, ZeroOrDiscard};
        assert!(Baseline < ZeroOrDiscard);
        assert!(Baseline.is_at_least(Baseline));
        assert!(!Baseline.is_at_least(ZeroOrDiscard));
        assert!(ZeroOrDiscard.is_at_least(Baseline));
        assert!(ZeroOrDiscard.is_at_least(ZeroOrDiscard));
    }

    #[test]
    fn image_tier_order_and_is_at_least() {
        use ImageOutOfBoundsTier::{Baseline, ZeroRead};
        assert!(Baseline < ZeroRead);
        assert!(Baseline.is_at_least(Baseline));
        assert!(!Baseline.is_at_least(ZeroRead));
        assert!(ZeroRead.is_at_least(Baseline));
        assert!(ZeroRead.is_at_least(ZeroRead));
    }

    use crate::capability::LimitsTable;
    use std::cell::RefCell;

    use CapabilityLevel::{S0, S1, S2, S3, Unsupported};

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 鍵ごとの値を返し、`query_ex` で引いた鍵を記録する。`query` は別の値を返す。
    struct Stub {
        rows: Vec<(FeatureId, CapabilityLevel)>,
        calls: RefCell<Vec<FeatureId>>,
    }

    impl Stub {
        fn new(rows: &[(FeatureId, CapabilityLevel)]) -> Self {
            Self {
                rows: rows.to_vec(),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Capabilities for Stub {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_ex(&self, feature: FeatureId) -> crate::capability::CapabilityQuery {
            self.calls.borrow_mut().push(feature);
            let level = self
                .rows
                .iter()
                .find(|(f, _)| *f == feature)
                .map_or(Unsupported, |(_, l)| *l);
            crate::capability::CapabilityQuery {
                level,
                unsupported_reason: None,
                evidence: None,
            }
        }
    }

    const BZ: FeatureId = OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO;
    const IZ: FeatureId = OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO;
    const PP: FeatureId = OUT_OF_BOUNDS_ACCESS_PER_PIPELINE;
    const BC: FeatureId = OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED;

    fn tiers(strong_buffer: bool, strong_image: bool) -> OutOfBoundsTiers {
        OutOfBoundsTiers {
            buffer: if strong_buffer {
                BufferOutOfBoundsTier::ZeroOrDiscard
            } else {
                BufferOutOfBoundsTier::Baseline
            },
            image: if strong_image {
                ImageOutOfBoundsTier::ZeroRead
            } else {
                ImageOutOfBoundsTier::Baseline
            },
        }
    }

    fn inputs(
        d: OutOfBoundsTiers,
        decl: OutOfBoundsTiers,
        p: OutOfBoundsTiers,
        s: OutOfBoundsTiers,
    ) -> OutOfBoundsTierInputs {
        OutOfBoundsTierInputs {
            device_default: d,
            declared: decl,
            pipeline_floor: p,
            stage_floor: s,
        }
    }

    const B0: OutOfBoundsTiers = OutOfBoundsTiers::BASELINE;

    #[test]
    fn effective_is_axiswise_max_for_all_combinations() {
        for mask in 0u32..(1 << 8) {
            let bit = |i: u32| mask & (1 << i) != 0;
            let i = inputs(
                tiers(bit(0), bit(1)),
                tiers(bit(2), bit(3)),
                tiers(bit(4), bit(5)),
                tiers(bit(6), bit(7)),
            );
            let e = i.effective();
            assert_eq!(
                e.buffer == BufferOutOfBoundsTier::ZeroOrDiscard,
                bit(0) || bit(2) || bit(4) || bit(6)
            );
            assert_eq!(
                e.image == ImageOutOfBoundsTier::ZeroRead,
                bit(1) || bit(3) || bit(5) || bit(7)
            );
        }
    }

    #[test]
    fn effective_keeps_declared_over_baseline_floors() {
        let e = inputs(B0, tiers(true, true), B0, B0).effective();
        assert_eq!(e, tiers(true, true));
    }

    #[test]
    fn requirements_empty_when_floors_are_baseline() {
        assert!(inputs(B0, B0, B0, B0).requirements().is_empty());
    }

    #[test]
    fn requirements_order_and_required_level() {
        let feats = |i: OutOfBoundsTierInputs| -> Vec<FeatureId> {
            let r = i.requirements();
            assert!(r.iter().all(|r| r.required == S2));
            r.iter().map(|r| r.feature).collect()
        };
        assert_eq!(feats(inputs(B0, B0, tiers(true, false), B0)), [BZ, PP]);
        assert_eq!(feats(inputs(B0, B0, tiers(false, true), B0)), [IZ, PP]);
        assert_eq!(feats(inputs(B0, B0, tiers(true, true), B0)), [BZ, IZ, PP]);
        assert_eq!(feats(inputs(B0, B0, B0, tiers(true, true))), [BZ, IZ, PP]);
        assert_eq!(
            feats(inputs(B0, B0, tiers(true, false), tiers(false, true))),
            [BZ, IZ, PP]
        );
    }

    #[test]
    fn requirements_skip_axes_already_held() {
        assert!(
            inputs(B0, tiers(true, true), tiers(true, true), B0)
                .requirements()
                .is_empty()
        );
        assert!(
            inputs(tiers(true, true), B0, B0, tiers(true, true))
                .requirements()
                .is_empty()
        );
        let r = inputs(B0, tiers(true, false), tiers(true, true), B0).requirements();
        let feats: Vec<_> = r.iter().map(|r| r.feature).collect();
        assert_eq!(feats, [IZ, PP]);
    }

    fn insufficient(feature: FeatureId, actual: CapabilityLevel) -> Result<(), ContractError> {
        Err(ContractError::CapabilityInsufficient {
            feature,
            required: S2,
            actual,
        })
    }

    #[test]
    fn check_ok_when_all_satisfied() {
        let stub = Stub::new(&[(BZ, S2), (IZ, S2), (PP, S2)]);
        assert_eq!(inputs(B0, B0, tiers(true, true), B0).check(&stub), Ok(()));
    }

    #[test]
    fn check_reports_tier_key_with_actual_value() {
        for actual in [Unsupported, S0, S1] {
            let stub = Stub::new(&[(BZ, actual), (PP, S2)]);
            assert_eq!(
                inputs(B0, B0, tiers(true, false), B0).check(&stub),
                insufficient(BZ, actual)
            );
        }
    }

    #[test]
    fn check_reports_per_pipeline_key_when_tier_key_ok() {
        let stub = Stub::new(&[(IZ, S2), (PP, Unsupported)]);
        assert_eq!(
            inputs(B0, B0, B0, tiers(false, true)).check(&stub),
            insufficient(PP, Unsupported)
        );
    }

    #[test]
    fn check_moves_to_next_shortfall() {
        let i = inputs(B0, B0, tiers(true, true), B0);
        let mut rows = vec![(BZ, Unsupported), (IZ, Unsupported), (PP, Unsupported)];
        let want = [BZ, IZ, PP];
        for (n, f) in want.iter().enumerate() {
            let stub = Stub::new(&rows);
            assert_eq!(i.check(&stub), insufficient(*f, Unsupported));
            rows[n].1 = S2;
        }
        assert_eq!(i.check(&Stub::new(&rows)), Ok(()));
    }

    #[test]
    fn check_does_not_query_for_empty_requirements() {
        let stub = Stub::new(&[]);
        assert_eq!(inputs(B0, B0, B0, B0).check(&stub), Ok(()));
        assert!(stub.calls.borrow().is_empty());
    }

    #[test]
    fn check_uses_query_ex_value() {
        let stub = Stub::new(&[(BZ, Unsupported), (PP, S2)]);
        assert_eq!(stub.query(BZ), S2);
        assert!(inputs(B0, B0, tiers(true, false), B0).check(&stub).is_err());
        assert_eq!(*stub.calls.borrow(), [BZ]);
    }

    fn all_keys(level: CapabilityLevel) -> Vec<(FeatureId, CapabilityLevel)> {
        OUT_OF_BOUNDS_ACCESS_KEYS
            .iter()
            .map(|k| (*k, level))
            .collect()
    }

    #[test]
    fn rules_accept_uniform_levels() {
        for level in [S2, Unsupported, S0] {
            assert_eq!(
                check_out_of_bounds_access_rules(&Stub::new(&all_keys(level))),
                Ok(())
            );
        }
    }

    #[test]
    fn rules_require_contained_for_buffer_zero() {
        for contained in [Unsupported, S0] {
            let stub = Stub::new(&[(BC, contained), (BZ, S2)]);
            assert_eq!(
                check_out_of_bounds_access_rules(&stub),
                Err(vec![
                    OutOfBoundsAccessRuleViolation::BufferZeroWithoutContained { contained }
                ])
            );
        }
        let stub = Stub::new(&[(BC, S2), (BZ, Unsupported)]);
        assert_eq!(check_out_of_bounds_access_rules(&stub), Ok(()));
    }

    #[test]
    fn rules_reject_unexpected_levels_and_collect_all() {
        let stub = Stub::new(&[(BC, S1), (BZ, S2), (IZ, S3)]);
        assert_eq!(
            check_out_of_bounds_access_rules(&stub),
            Err(vec![
                OutOfBoundsAccessRuleViolation::UnexpectedLevel {
                    feature: BC,
                    level: S1
                },
                OutOfBoundsAccessRuleViolation::UnexpectedLevel {
                    feature: IZ,
                    level: S3
                },
                OutOfBoundsAccessRuleViolation::BufferZeroWithoutContained { contained: S1 },
            ])
        );
        assert_eq!(*stub.calls.borrow(), OUT_OF_BOUNDS_ACCESS_KEYS);
    }
}
