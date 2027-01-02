//! `STRICT_WEBGPU_COMPLIANCE` を立てたときの機能 ID の絞り（TASK-1390）。

use crate::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use crate::capability_entries::CapabilityEntries;
use crate::cuda_tile::TileEntry;
use crate::error::UnsupportedReason;
use crate::feature_key::{
    FEATURE_BGRA8UNORM_STORAGE, FEATURE_CLIP_DISTANCES, FEATURE_DEPTH_CLIP_CONTROL,
    FEATURE_DEPTH32FLOAT_STENCIL8, FEATURE_DUAL_SOURCE_BLENDING, FEATURE_FLOAT32_BLENDABLE,
    FEATURE_FLOAT32_FILTERABLE, FEATURE_IMMEDIATES, FEATURE_INDIRECT_FIRST_INSTANCE,
    FEATURE_PRIMITIVE_INDEX, FEATURE_RG11B10UFLOAT_RENDERABLE, FEATURE_SHADER_F16, FEATURE_SURFACE,
    FEATURE_TEXTURE_COMPRESSION_ASTC, FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D,
    FEATURE_TEXTURE_COMPRESSION_BC, FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D,
    FEATURE_TEXTURE_COMPRESSION_ETC2, FEATURE_TIMESTAMP_QUERY,
};
use crate::instance_flags::InstanceFlags;
use crate::limit_value::LimitValueQuery;
use crate::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER;
use crate::texture::{
    TEXTURE_MULTISAMPLE, TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT,
};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeatures;
use crate::value_key::ValueKey;

/// 旗を立てても答えを変えない機能 ID の 18 件。`FEATURE_QUERY_KEYS` の並びの順。
///
/// ```
/// use fandhe_silicon_core::strict_gate::STRICT_ALLOWED_FEATURES;
///
/// assert_eq!(STRICT_ALLOWED_FEATURES.len(), 18);
/// ```
pub const STRICT_ALLOWED_FEATURES: [FeatureId; 18] = [
    FEATURE_DEPTH_CLIP_CONTROL,
    FEATURE_DEPTH32FLOAT_STENCIL8,
    FEATURE_TEXTURE_COMPRESSION_BC,
    FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D,
    FEATURE_TEXTURE_COMPRESSION_ETC2,
    FEATURE_TEXTURE_COMPRESSION_ASTC,
    FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D,
    FEATURE_TIMESTAMP_QUERY,
    FEATURE_INDIRECT_FIRST_INSTANCE,
    FEATURE_SHADER_F16,
    FEATURE_RG11B10UFLOAT_RENDERABLE,
    FEATURE_BGRA8UNORM_STORAGE,
    FEATURE_FLOAT32_FILTERABLE,
    FEATURE_FLOAT32_BLENDABLE,
    FEATURE_DUAL_SOURCE_BLENDING,
    FEATURE_CLIP_DISTANCES,
    FEATURE_IMMEDIATES,
    FEATURE_PRIMITIVE_INDEX,
];

/// `feature` が `STRICT_ALLOWED_FEATURES` に入っているかを返す。
///
/// ```
/// use fandhe_silicon_core::feature_key::{FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC};
/// use fandhe_silicon_core::strict_gate::is_strictly_allowed;
///
/// assert!(is_strictly_allowed(FEATURE_SHADER_F16));
/// assert!(!is_strictly_allowed(FEATURE_SHADER_FLOAT32_ATOMIC));
/// ```
pub fn is_strictly_allowed(feature: FeatureId) -> bool {
    STRICT_ALLOWED_FEATURES.contains(&feature)
}

/// 許可の集合の外で、旗があっても答えを変えない鍵。
const STRICT_PASSTHROUGH: [FeatureId; 5] = [
    FEATURE_SURFACE,
    TEXTURE_RENDER_ATTACHMENT,
    TEXTURE_TRANSIENT_ATTACHMENT,
    TEXTURE_MULTISAMPLE,
    SAMPLER_SEPARATE_MIN_MAG_FILTER,
];

/// 旗があり、`feature` が `feature:` か `cap:` で始まり、
/// 許可の集合にも `STRICT_PASSTHROUGH` にも入らないときに true。問合せの絞りと、包みの device の操作の拒否が同じ判定に使う。
pub(crate) fn is_gated(flags: InstanceFlags, feature: FeatureId) -> bool {
    flags.contains(InstanceFlags::STRICT_WEBGPU_COMPLIANCE)
        && (feature.0.starts_with("feature:") || feature.0.starts_with("cap:"))
        && !is_strictly_allowed(feature)
        && !STRICT_PASSTHROUGH.contains(&feature)
}

const GATED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

/// `flags` に `STRICT_WEBGPU_COMPLIANCE` があるとき、`feature:` か `cap:` で始まる鍵の答えを
/// 非対応（理由 `NotSupported`・根拠なし）に置き換える。それ以外は `answer` をそのまま返す。
///
/// 置き換えない鍵は、許可の集合の 18 件、
/// [`FEATURE_SURFACE`]、
/// [`TEXTURE_RENDER_ATTACHMENT`]、
/// [`TEXTURE_TRANSIENT_ATTACHMENT`]、
/// [`TEXTURE_MULTISAMPLE`]、
/// [`SAMPLER_SEPARATE_MIN_MAG_FILTER`](crate::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER)。
///
/// ```
/// use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
/// use fandhe_silicon_core::feature_key::FEATURE_SHADER_FLOAT32_ATOMIC;
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
/// use fandhe_silicon_core::strict_gate::apply_strict;
///
/// let answer = CapabilityQuery {
///     level: CapabilityLevel::S1,
///     unsupported_reason: None,
///     evidence: None,
/// };
/// let kept = apply_strict(InstanceFlags::empty(), FEATURE_SHADER_FLOAT32_ATOMIC, answer);
/// assert_eq!(kept, answer);
/// let gated = apply_strict(
///     InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
///     FEATURE_SHADER_FLOAT32_ATOMIC,
///     answer,
/// );
/// assert_eq!(gated.level, CapabilityLevel::Unsupported);
/// ```
pub fn apply_strict(
    flags: InstanceFlags,
    feature: FeatureId,
    answer: CapabilityQuery,
) -> CapabilityQuery {
    if is_gated(flags, feature) {
        GATED
    } else {
        answer
    }
}

/// `Capabilities` を包み、`query`・`query_ex`・`query_list` に [`apply_strict`] を当て、`query_entries` も絞られる鍵では内側を呼ばず空の表を返す。
/// `limits`・`texture_format_features`・`query_value`・`query_sync_combination` は包んだ値のまま返す。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::feature_key::FEATURE_SHADER_FLOAT32_ATOMIC;
/// use fandhe_silicon_core::instance_flags::InstanceFlags;
/// use fandhe_silicon_core::strict_gate::StrictFeatureGate;
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::S1
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
///
/// let open = StrictFeatureGate::new(Dev, InstanceFlags::empty());
/// assert_eq!(open.query(FEATURE_SHADER_FLOAT32_ATOMIC), CapabilityLevel::S1);
/// let strict = StrictFeatureGate::new(Dev, InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
/// assert_eq!(
///     strict.query(FEATURE_SHADER_FLOAT32_ATOMIC),
///     CapabilityLevel::Unsupported
/// );
/// ```
#[derive(Debug, Clone)]
pub struct StrictFeatureGate<C> {
    inner: C,
    flags: InstanceFlags,
}

impl<C> StrictFeatureGate<C> {
    /// `inner` を `flags` の絞りで包む。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    /// use fandhe_silicon_core::strict_gate::StrictFeatureGate;
    ///
    /// let gate = StrictFeatureGate::new(7u8, InstanceFlags::DEBUG);
    /// assert_eq!(*gate.inner(), 7);
    /// ```
    pub fn new(inner: C, flags: InstanceFlags) -> Self {
        Self { inner, flags }
    }

    /// 絞りに使う旗を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    /// use fandhe_silicon_core::strict_gate::StrictFeatureGate;
    ///
    /// let gate = StrictFeatureGate::new((), InstanceFlags::DEBUG);
    /// assert_eq!(gate.flags(), InstanceFlags::DEBUG);
    /// ```
    pub fn flags(&self) -> InstanceFlags {
        self.flags
    }

    /// 包んだ値を借りて返す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    /// use fandhe_silicon_core::strict_gate::StrictFeatureGate;
    ///
    /// let gate = StrictFeatureGate::new(5u8, InstanceFlags::empty());
    /// assert_eq!(*gate.inner(), 5);
    /// ```
    pub fn inner(&self) -> &C {
        &self.inner
    }

    /// 包んだ値を取り出す。
    ///
    /// ```
    /// use fandhe_silicon_core::instance_flags::InstanceFlags;
    /// use fandhe_silicon_core::strict_gate::StrictFeatureGate;
    ///
    /// let gate = StrictFeatureGate::new(5u8, InstanceFlags::empty());
    /// assert_eq!(gate.into_inner(), 5);
    /// ```
    pub fn into_inner(self) -> C {
        self.inner
    }
}

impl<C: Capabilities> Capabilities for StrictFeatureGate<C> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        if is_gated(self.flags, feature) {
            CapabilityLevel::Unsupported
        } else {
            self.inner.query(feature)
        }
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        apply_strict(self.flags, feature, self.inner.query_ex(feature))
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.inner
            .query_list(list)
            .into_iter()
            .map(|(key, answer)| (key, apply_strict(self.flags, key, answer)))
            .collect()
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.inner.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        if is_gated(self.flags, key) {
            CapabilityEntries::new(GATED, Vec::new())
                .unwrap_or_else(|_| CapabilityEntries::capture_failed())
        } else {
            self.inner.query_entries(key)
        }
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.inner.query_value(key)
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.inner.tile_entries()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.inner.instance_flags_supported()
    }

    fn query_sync_combination(
        &self,
        combination: crate::compute_extension::SyncCombination,
    ) -> CapabilityQuery {
        self.inner.query_sync_combination(combination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT};
    use crate::capability_entries::{CapabilityElement, CapabilityEntry, NumericType};
    use crate::compute_extension::{MemoryOrder, MemoryScope, SyncCombination, SyncOperation};
    use crate::feature_key::{FEATURE_QUERY_KEYS, FEATURE_SHADER_FLOAT32_ATOMIC};
    use crate::limit_value::LimitValue;
    use crate::texture_format_features::TextureFormatFeature;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 11,
        max_dispatch_dims: [1, 2, 3],
        max_texture_size: 4,
    };

    const OPEN: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: None,
    };
    const NO_API: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NoApi),
        evidence: None,
    };

    fn format_row() -> TextureFormatFeatures {
        TextureFormatFeatures::new(OPEN, &[(TextureFormatFeature::UsageStorageBinding, OPEN)])
            .unwrap()
    }

    struct Dev;
    impl Capabilities for Dev {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_ex(&self, f: FeatureId) -> CapabilityQuery {
            if f == WEBGPU_DEVICE_PORT {
                NO_API
            } else {
                OPEN
            }
        }
        fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
            list.keys().iter().map(|&k| (k, OPEN)).collect()
        }
        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            format_row()
        }
        fn query_sync_combination(&self, _: SyncCombination) -> CapabilityQuery {
            OPEN
        }
    }

    const STRICT: InstanceFlags = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;

    #[test]
    fn allowed_set_has_18_distinct_listed_keys() {
        assert_eq!(STRICT_ALLOWED_FEATURES.len(), 18);
        for (i, k) in STRICT_ALLOWED_FEATURES.iter().enumerate() {
            assert!(FEATURE_QUERY_KEYS.contains(k));
            assert!(!STRICT_ALLOWED_FEATURES[..i].contains(k));
            assert!(is_strictly_allowed(*k));
        }
    }

    #[test]
    fn apply_strict_without_flag_returns_answer() {
        for &k in FEATURE_QUERY_KEYS {
            assert_eq!(apply_strict(InstanceFlags::empty(), k, NO_API), NO_API);
            assert_eq!(apply_strict(InstanceFlags::empty(), k, OPEN), OPEN);
        }
    }

    #[test]
    fn apply_strict_with_flag_gates_only_listed_keys_outside_set() {
        let mut gated = 0;
        for &k in FEATURE_QUERY_KEYS {
            if is_strictly_allowed(k) {
                assert_eq!(apply_strict(STRICT, k, OPEN), OPEN);
            } else {
                gated += 1;
                assert_eq!(apply_strict(STRICT, k, OPEN), GATED);
                assert_eq!(apply_strict(STRICT, k, NO_API), GATED);
            }
        }
        assert_eq!(gated, FEATURE_QUERY_KEYS.len() - 18);
        for k in [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT, FEATURE_SURFACE] {
            assert_eq!(apply_strict(STRICT, k, NO_API), NO_API);
            assert_eq!(apply_strict(STRICT, k, OPEN), OPEN);
        }
    }

    #[test]
    fn other_flags_do_not_gate() {
        let flags = InstanceFlags::all().difference(STRICT);
        for &k in FEATURE_QUERY_KEYS {
            assert_eq!(apply_strict(flags, k, OPEN), OPEN);
        }
    }

    #[test]
    fn gate_query_matches_query_ex_level() {
        for flags in [InstanceFlags::empty(), STRICT, InstanceFlags::all()] {
            let gate = StrictFeatureGate::new(Dev, flags);
            for &k in FEATURE_QUERY_KEYS {
                assert_eq!(gate.query(k), gate.query_ex(k).level);
            }
        }
    }

    #[test]
    fn gate_forwards_limits_and_format_features() {
        for flags in [InstanceFlags::empty(), STRICT] {
            let gate = StrictFeatureGate::new(Dev, flags);
            assert_eq!(*gate.limits(), LIMITS);
            let v = gate.texture_format_features(TextureFormat::Rgba8Unorm);
            assert_eq!(v, format_row());
            assert_eq!(v.format_query(), OPEN);
        }
    }

    #[test]
    fn gate_query_list_forwards_inner_and_gates_features() {
        let gate = StrictFeatureGate::new(Dev, STRICT);
        for (k, a) in gate.query_list(KeyList::Features) {
            let want = if is_strictly_allowed(k) { OPEN } else { GATED };
            assert_eq!(a, want);
        }
        for list in [KeyList::Limits, KeyList::Downlevel, KeyList::TextureFormats] {
            assert_eq!(gate.query_list(list), Dev.query_list(list));
        }
    }

    #[test]
    fn gate_forwards_sync_combination() {
        let combination = SyncCombination {
            operation: SyncOperation::AtomicAccess,
            scope: MemoryScope::Device,
            order: MemoryOrder::Relaxed,
        };
        for flags in [InstanceFlags::empty(), STRICT] {
            let gate = StrictFeatureGate::new(Dev, flags);
            assert_eq!(gate.query_sync_combination(combination), OPEN);
        }
    }

    #[test]
    fn accessors_return_parts() {
        let gate = StrictFeatureGate::new(3u8, STRICT);
        assert_eq!(gate.flags(), STRICT);
        assert_eq!(*gate.inner(), 3);
        assert_eq!(gate.into_inner(), 3);
    }

    /// `query_entries` の呼ばれた回数を数え、要素のある値を返す内側。
    struct Counting(std::cell::Cell<u32>);

    fn counting_row() -> CapabilityEntries {
        let element = CapabilityElement::Numeric {
            numeric: NumericType::Float32,
            usage: None,
        };
        CapabilityEntries::new(
            OPEN,
            vec![CapabilityEntry {
                element,
                query: OPEN,
            }],
        )
        .unwrap()
    }

    impl Capabilities for Counting {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
            self.0.set(self.0.get() + 1);
            counting_row()
        }
    }

    #[test]
    fn query_entries_is_gated_without_calling_inner() {
        let gated = FEATURE_SHADER_FLOAT32_ATOMIC;
        let strict = StrictFeatureGate::new(Counting(std::cell::Cell::new(0)), STRICT);
        let v = strict.query_entries(gated);
        assert_eq!(v.key_query(), GATED);
        assert!(v.entries().is_empty());
        assert_eq!(strict.inner().0.get(), 0);

        let open =
            StrictFeatureGate::new(Counting(std::cell::Cell::new(0)), InstanceFlags::empty());
        assert_eq!(open.query_entries(gated), counting_row());
        assert_eq!(open.inner().0.get(), 1);

        let allowed = *FEATURE_QUERY_KEYS
            .iter()
            .find(|k| is_strictly_allowed(**k))
            .unwrap();
        let strict = StrictFeatureGate::new(Counting(std::cell::Cell::new(0)), STRICT);
        assert_eq!(strict.query_entries(allowed), counting_row());
        let other = strict.query_entries(FeatureId("cap:x"));
        assert_eq!(other.key_query(), GATED);
        assert!(other.entries().is_empty());
        assert_eq!(strict.inner().0.get(), 1);
        assert_eq!(strict.query_entries(FeatureId("x")), counting_row());
        assert_eq!(strict.inner().0.get(), 2);
    }

    #[test]
    fn only_feature_and_cap_prefixes_are_gated() {
        for key in [FeatureId("feature:x"), FeatureId("cap:x")] {
            assert_eq!(apply_strict(STRICT, key, OPEN), GATED, "{key:?}");
            assert_eq!(apply_strict(InstanceFlags::empty(), key, OPEN), OPEN);
        }
        for text in [
            "x",
            "feature",
            "cap",
            "api:x",
            "downlevel:x",
            "limit:x",
            "texformat:x",
        ] {
            for flags in [InstanceFlags::empty(), STRICT] {
                assert_eq!(apply_strict(flags, FeatureId(text), OPEN), OPEN, "{text}");
            }
        }
    }

    /// `query_value` の呼ばれた回数を数え、値を持つ組を返す内側。
    struct ValueCounting(std::cell::Cell<u32>);

    fn value_row() -> LimitValueQuery {
        LimitValueQuery::with_value(CapabilityLevel::S2, None, LimitValue::Integer(7)).unwrap()
    }

    impl Capabilities for ValueCounting {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_value(&self, _: ValueKey) -> LimitValueQuery {
            self.0.set(self.0.get() + 1);
            value_row()
        }
    }

    #[test]
    fn query_value_is_forwarded_to_inner() {
        for flags in [InstanceFlags::empty(), STRICT] {
            let strict = StrictFeatureGate::new(ValueCounting(std::cell::Cell::new(0)), flags);
            assert_eq!(strict.query_value(ValueKey("k")), value_row());
            assert_eq!(strict.inner().0.get(), 1);
        }
    }
}
