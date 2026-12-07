//! Vulkan の背後実装のテクスチャの形式の鍵（`texformat:<形式>`）の値。
//!
//! 形式の鍵は機能の鍵の一覧と別の一覧なので、別の表 `TEXTURE_FORMAT_TABLE` で答える。値は `request` の中で 1 回だけ捕捉した
//! optimal tiling の形式特性と表だけから決め、`query` は下位の API を呼ばない。
//!
//! spec との対応: TASK-1322（ポインタ表記。説明は `docs/vulkan-texture-format-query.md`）。

use ash::vk;
use fandhe_silicon_core::capability::{
    CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_table::{FeatureRow, find_row};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::texture_format_key::{
    TEXFORMAT_BGRA8_UNORM, TEXFORMAT_BGRA8_UNORM_SRGB, TEXFORMAT_R8_SINT, TEXFORMAT_R8_SNORM,
    TEXFORMAT_R8_UINT, TEXFORMAT_R8_UNORM, TEXFORMAT_RG8_SINT, TEXFORMAT_RG8_SNORM,
    TEXFORMAT_RG8_UINT, TEXFORMAT_RG8_UNORM, TEXFORMAT_RGBA8_SINT, TEXFORMAT_RGBA8_SNORM,
    TEXFORMAT_RGBA8_UINT, TEXFORMAT_RGBA8_UNORM, TEXFORMAT_RGBA8_UNORM_SRGB,
};

use super::{api_version_at_least_1_1, effective_api_version};

/// 形式の鍵の行の規則。`ash` の `vk::Format` は `Debug` を持たないので、`Debug` を導出しない。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FormatRule {
    /// optimal tiling の形式特性が `SAMPLED_IMAGE` を含むとき `S2`、含まなければ `Unsupported`。
    SampledImage { format: vk::Format },
}

/// 判定が読む形式特性の bit。捕捉した値はこの bit だけに絞ってから保持する。
pub(super) const FORMAT_FEATURE_BITS: vk::FormatFeatureFlags =
    vk::FormatFeatureFlags::SAMPLED_IMAGE;

/// 形式の鍵の別の表。行の `source` は一次資料の出どころ。
const SOURCE: &str =
    "Vulkan: vkGetPhysicalDeviceFormatProperties2 (optimalTilingFeatures SAMPLED_IMAGE)";

macro_rules! row {
    ($key:expr, $format:expr) => {
        FeatureRow {
            feature: $key,
            rule: FormatRule::SampledImage { format: $format },
            source: SOURCE,
        }
    };
}

/// 8 ビット系 15 形式の行。
pub(super) static TEXTURE_FORMAT_TABLE: [FeatureRow<FormatRule>; 15] = [
    row!(TEXFORMAT_R8_UNORM, vk::Format::R8_UNORM),
    row!(TEXFORMAT_R8_SNORM, vk::Format::R8_SNORM),
    row!(TEXFORMAT_R8_UINT, vk::Format::R8_UINT),
    row!(TEXFORMAT_R8_SINT, vk::Format::R8_SINT),
    row!(TEXFORMAT_RG8_UNORM, vk::Format::R8G8_UNORM),
    row!(TEXFORMAT_RG8_SNORM, vk::Format::R8G8_SNORM),
    row!(TEXFORMAT_RG8_UINT, vk::Format::R8G8_UINT),
    row!(TEXFORMAT_RG8_SINT, vk::Format::R8G8_SINT),
    row!(TEXFORMAT_RGBA8_UNORM, vk::Format::R8G8B8A8_UNORM),
    row!(TEXFORMAT_RGBA8_UNORM_SRGB, vk::Format::R8G8B8A8_SRGB),
    row!(TEXFORMAT_RGBA8_SNORM, vk::Format::R8G8B8A8_SNORM),
    row!(TEXFORMAT_RGBA8_UINT, vk::Format::R8G8B8A8_UINT),
    row!(TEXFORMAT_RGBA8_SINT, vk::Format::R8G8B8A8_SINT),
    row!(TEXFORMAT_BGRA8_UNORM, vk::Format::B8G8R8A8_UNORM),
    row!(TEXFORMAT_BGRA8_UNORM_SRGB, vk::Format::B8G8R8A8_SRGB),
];

/// 保持できる形式の数。表の行数と同じ。
const FORMAT_SLOTS: usize = TEXTURE_FORMAT_TABLE.len();

/// 形式ごとの形式特性（`FORMAT_FEATURE_BITS` に絞った値）。`CapabilitySnapshot` の `Copy`・`Eq` を保つため固定長で持つ。
/// `ash` の flag の型は `Debug` を持たないので、`Debug` を導出しない。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FormatSnapshot {
    entries: [(vk::Format, vk::FormatFeatureFlags); FORMAT_SLOTS],
    len: usize,
}

impl FormatSnapshot {
    fn features_of(&self, format: vk::Format) -> Option<vk::FormatFeatureFlags> {
        self.entries[..self.len]
            .iter()
            .find(|(f, _)| *f == format)
            .map(|(_, flags)| *flags)
    }
}

/// 表の規則が指す `vk::Format` を順に出す。`open_device` が捕捉する形式の一覧に使う。
pub(super) fn table_formats() -> impl Iterator<Item = vk::Format> {
    TEXTURE_FORMAT_TABLE.iter().map(|row| match row.rule {
        FormatRule::SampledImage { format } => format,
    })
}

/// 形式特性の捕捉を作る純粋な部分。実効の版が 1.1 以上のときだけ、同じ `vk::Format` ごとに 1 回 `read` を呼び、
/// 1.1 未満（variant が 0 以外を含む）では呼ばずに `None` を返す。読んだ値は `FORMAT_FEATURE_BITS` に絞って保持する。
/// `open_device` から呼ばれ、下位の呼び出しは `read` が担う。
pub(super) fn capture_format_features(
    instance_version: u32,
    physical_version: u32,
    formats: impl IntoIterator<Item = vk::Format>,
    mut read: impl FnMut(vk::Format) -> vk::FormatFeatureFlags,
) -> Option<FormatSnapshot> {
    if !api_version_at_least_1_1(effective_api_version(instance_version, physical_version)) {
        return None;
    }
    let mut snapshot = FormatSnapshot {
        entries: [(vk::Format::UNDEFINED, vk::FormatFeatureFlags::empty()); FORMAT_SLOTS],
        len: 0,
    };
    for format in formats {
        if snapshot.features_of(format).is_some() || snapshot.len == FORMAT_SLOTS {
            continue;
        }
        snapshot.entries[snapshot.len] = (format, read(format) & FORMAT_FEATURE_BITS);
        snapshot.len += 1;
    }
    Some(snapshot)
}

/// 形式の鍵の値。表に行の無い鍵は `None`。捕捉が無い、または捕捉にその形式が無ければ `S0`（理由・根拠なし）。
/// `vulkan_capability_of` から呼ばれる。下位の API を呼ばない。
pub(super) fn format_query_of(
    formats: Option<&FormatSnapshot>,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    let row = find_row(&TEXTURE_FORMAT_TABLE, feature)?;
    let FormatRule::SampledImage { format } = row.rule;
    let Some(features) = formats.and_then(|s| s.features_of(format)) else {
        return Some(CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        });
    };
    Some(
        if features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE) {
            CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: Some(CapabilityEvidence::RuntimeApi),
            }
        } else {
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: Some(CapabilityEvidence::RuntimeApi),
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use fandhe_silicon_core::feature_key::FEATURE_SUBGROUP;
    use fandhe_silicon_core::texture_format_key::TEXFORMAT_R16_UINT;

    use super::*;

    const V1_0: u32 = 1 << 22;
    const V1_1: u32 = (1 << 22) | (1 << 12);

    fn capture(flags: vk::FormatFeatureFlags) -> FormatSnapshot {
        capture_format_features(V1_1, V1_1, table_formats(), |_| flags).expect("captured")
    }

    #[test]
    fn without_capture_every_row_is_s0() {
        for row in &TEXTURE_FORMAT_TABLE {
            let q = format_query_of(None, row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::S0);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, None);
        }
    }

    #[test]
    fn sampled_image_is_s2_and_its_absence_is_unsupported() {
        let yes = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let no = capture(vk::FormatFeatureFlags::BLIT_SRC);
        for row in &TEXTURE_FORMAT_TABLE {
            let q = format_query_of(Some(&yes), row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::S2);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
            let q = format_query_of(Some(&no), row.feature).expect("row");
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NotSupported));
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
        }
    }

    #[test]
    fn unread_bits_are_dropped_before_keeping() {
        let noisy = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::BLIT_SRC
            | vk::FormatFeatureFlags::COLOR_ATTACHMENT;
        assert!(capture(noisy) == capture(vk::FormatFeatureFlags::SAMPLED_IMAGE));
    }

    #[test]
    fn capture_reads_once_per_format_and_only_from_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::empty()
        };
        assert!(capture_format_features(V1_0, V1_1, table_formats(), read).is_none());
        assert!(capture_format_features(V1_1, V1_0, table_formats(), read).is_none());
        assert!(capture_format_features(V1_1, V1_1 | (1 << 29), table_formats(), read).is_none());
        assert_eq!(calls.get(), 0);
        let doubled = table_formats().chain(table_formats());
        assert!(capture_format_features(V1_1, V1_1, doubled, read).is_some());
        assert_eq!(calls.get(), FORMAT_SLOTS);
    }

    #[test]
    fn keys_without_a_row_return_none() {
        let s = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        assert!(format_query_of(Some(&s), FEATURE_SUBGROUP).is_none());
        assert!(format_query_of(Some(&s), TEXFORMAT_R16_UINT).is_none());
    }
}
