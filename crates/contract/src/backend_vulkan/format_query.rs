//! Vulkan の背後実装のテクスチャの形式の鍵（`texformat:<形式>`）の値。
//!
//! 形式の鍵は機能の鍵の一覧と別の一覧なので、別の表 `TEXTURE_FORMAT_TABLE` で答える。値は `request` の中で 1 回だけ捕捉した
//! optimal tiling の形式特性と表だけから決め、`query` は下位の API を呼ばない。
//!
//! spec との対応: TASK-1322・TASK-1323・TASK-1324（ポインタ表記。説明は `docs/vulkan-texture-format-query.md`）。

use ash::vk;
use fandhe_silicon_core::capability::{
    CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_table::{FeatureRow, find_row};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::texture_format_key::{
    TEXFORMAT_BGRA8_UNORM, TEXFORMAT_BGRA8_UNORM_SRGB, TEXFORMAT_R8_SINT, TEXFORMAT_R8_SNORM,
    TEXFORMAT_R8_UINT, TEXFORMAT_R8_UNORM, TEXFORMAT_R16_FLOAT, TEXFORMAT_R16_SINT,
    TEXFORMAT_R16_SNORM, TEXFORMAT_R16_UINT, TEXFORMAT_R16_UNORM, TEXFORMAT_R32_FLOAT,
    TEXFORMAT_R32_SINT, TEXFORMAT_R32_UINT, TEXFORMAT_RG8_SINT, TEXFORMAT_RG8_SNORM,
    TEXFORMAT_RG8_UINT, TEXFORMAT_RG8_UNORM, TEXFORMAT_RG11B10_UFLOAT, TEXFORMAT_RG16_FLOAT,
    TEXFORMAT_RG16_SINT, TEXFORMAT_RG16_SNORM, TEXFORMAT_RG16_UINT, TEXFORMAT_RG16_UNORM,
    TEXFORMAT_RG32_FLOAT, TEXFORMAT_RG32_SINT, TEXFORMAT_RG32_UINT, TEXFORMAT_RGB9E5_UFLOAT,
    TEXFORMAT_RGB10A2_UINT, TEXFORMAT_RGB10A2_UNORM, TEXFORMAT_RGBA8_SINT, TEXFORMAT_RGBA8_SNORM,
    TEXFORMAT_RGBA8_UINT, TEXFORMAT_RGBA8_UNORM, TEXFORMAT_RGBA8_UNORM_SRGB,
    TEXFORMAT_RGBA16_FLOAT, TEXFORMAT_RGBA16_SINT, TEXFORMAT_RGBA16_SNORM, TEXFORMAT_RGBA16_UINT,
    TEXFORMAT_RGBA16_UNORM, TEXFORMAT_RGBA32_FLOAT, TEXFORMAT_RGBA32_SINT, TEXFORMAT_RGBA32_UINT,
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

/// 8 ビット系 15 形式・16 ビット系 15 形式・32 ビット系 9 形式・詰め形式 4 形式の行。
pub(super) static TEXTURE_FORMAT_TABLE: [FeatureRow<FormatRule>; 43] = [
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
    row!(TEXFORMAT_R16_UINT, vk::Format::R16_UINT),
    row!(TEXFORMAT_R16_SINT, vk::Format::R16_SINT),
    row!(TEXFORMAT_R16_UNORM, vk::Format::R16_UNORM),
    row!(TEXFORMAT_R16_SNORM, vk::Format::R16_SNORM),
    row!(TEXFORMAT_R16_FLOAT, vk::Format::R16_SFLOAT),
    row!(TEXFORMAT_RG16_UINT, vk::Format::R16G16_UINT),
    row!(TEXFORMAT_RG16_SINT, vk::Format::R16G16_SINT),
    row!(TEXFORMAT_RG16_UNORM, vk::Format::R16G16_UNORM),
    row!(TEXFORMAT_RG16_SNORM, vk::Format::R16G16_SNORM),
    row!(TEXFORMAT_RG16_FLOAT, vk::Format::R16G16_SFLOAT),
    row!(TEXFORMAT_RGBA16_UINT, vk::Format::R16G16B16A16_UINT),
    row!(TEXFORMAT_RGBA16_SINT, vk::Format::R16G16B16A16_SINT),
    row!(TEXFORMAT_RGBA16_UNORM, vk::Format::R16G16B16A16_UNORM),
    row!(TEXFORMAT_RGBA16_SNORM, vk::Format::R16G16B16A16_SNORM),
    row!(TEXFORMAT_RGBA16_FLOAT, vk::Format::R16G16B16A16_SFLOAT),
    row!(TEXFORMAT_R32_UINT, vk::Format::R32_UINT),
    row!(TEXFORMAT_R32_SINT, vk::Format::R32_SINT),
    row!(TEXFORMAT_R32_FLOAT, vk::Format::R32_SFLOAT),
    row!(TEXFORMAT_RG32_UINT, vk::Format::R32G32_UINT),
    row!(TEXFORMAT_RG32_SINT, vk::Format::R32G32_SINT),
    row!(TEXFORMAT_RG32_FLOAT, vk::Format::R32G32_SFLOAT),
    row!(TEXFORMAT_RGBA32_UINT, vk::Format::R32G32B32A32_UINT),
    row!(TEXFORMAT_RGBA32_SINT, vk::Format::R32G32B32A32_SINT),
    row!(TEXFORMAT_RGBA32_FLOAT, vk::Format::R32G32B32A32_SFLOAT),
    row!(TEXFORMAT_RGB9E5_UFLOAT, vk::Format::E5B9G9R9_UFLOAT_PACK32),
    row!(TEXFORMAT_RGB10A2_UINT, vk::Format::A2B10G10R10_UINT_PACK32),
    row!(
        TEXFORMAT_RGB10A2_UNORM,
        vk::Format::A2B10G10R10_UNORM_PACK32
    ),
    row!(
        TEXFORMAT_RG11B10_UFLOAT,
        vk::Format::B10G11R11_UFLOAT_PACK32
    ),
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

    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_SUBGROUP;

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
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let s = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        assert!(format_query_of(Some(&s), FEATURE_SUBGROUP).is_none());
        let missing = TEXTURE_FORMAT_QUERY_KEYS
            .iter()
            .copied()
            .find(|k| find_row(&TEXTURE_FORMAT_TABLE, *k).is_none())
            .expect("a key without a row");
        assert!(format_query_of(Some(&s), missing).is_none());
    }

    type CoreFormat = fandhe_silicon_core::texture_format::TextureFormat;

    /// 鍵は `TextureFormat::all()` と `TEXTURE_FORMAT_QUERY_KEYS` を同じ順に突き合わせて引く。
    fn keys_of(wanted: &[CoreFormat]) -> Vec<(CoreFormat, FeatureId)> {
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let pairs: Vec<_> = CoreFormat::all()
            .iter()
            .copied()
            .zip(TEXTURE_FORMAT_QUERY_KEYS.iter().copied())
            .collect();
        wanted
            .iter()
            .map(|f| {
                let (_, key) = pairs.iter().find(|(g, _)| g == f).expect("format key");
                (*f, *key)
            })
            .collect()
    }

    /// 8 ビット系 15 形式。
    fn eight_bit_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R8Unorm,
            F::R8Snorm,
            F::R8Uint,
            F::R8Sint,
            F::Rg8Unorm,
            F::Rg8Snorm,
            F::Rg8Uint,
            F::Rg8Sint,
            F::Rgba8Unorm,
            F::Rgba8UnormSrgb,
            F::Rgba8Snorm,
            F::Rgba8Uint,
            F::Rgba8Sint,
            F::Bgra8Unorm,
            F::Bgra8UnormSrgb,
        ])
    }

    /// 16 ビット系 15 形式。
    fn sixteen_bit_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R16Uint,
            F::R16Sint,
            F::R16Unorm,
            F::R16Snorm,
            F::R16Float,
            F::Rg16Uint,
            F::Rg16Sint,
            F::Rg16Unorm,
            F::Rg16Snorm,
            F::Rg16Float,
            F::Rgba16Uint,
            F::Rgba16Sint,
            F::Rgba16Unorm,
            F::Rgba16Snorm,
            F::Rgba16Float,
        ])
    }

    /// 32 ビット系 9 形式と詰め形式 4 形式。
    fn thirty_two_bit_and_packed_formats() -> Vec<(CoreFormat, FeatureId)> {
        use CoreFormat as F;
        keys_of(&[
            F::R32Uint,
            F::R32Sint,
            F::R32Float,
            F::Rg32Uint,
            F::Rg32Sint,
            F::Rg32Float,
            F::Rgba32Uint,
            F::Rgba32Sint,
            F::Rgba32Float,
            F::Rgb9e5Ufloat,
            F::Rgb10a2Uint,
            F::Rgb10a2Unorm,
            F::Rg11b10Ufloat,
        ])
    }

    fn table_core_formats() -> Vec<(CoreFormat, FeatureId)> {
        let mut all = eight_bit_formats();
        all.extend(sixteen_bit_formats());
        all.extend(thirty_two_bit_and_packed_formats());
        all
    }

    fn s0() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn s2() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }

    fn unsupported() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }

    #[test]
    fn table_keys_are_the_listed_formats() {
        use std::collections::HashSet;
        let sixteen: HashSet<FeatureId> = sixteen_bit_formats().iter().map(|(_, k)| *k).collect();
        let wide: HashSet<FeatureId> = thirty_two_bit_and_packed_formats()
            .iter()
            .map(|(_, k)| *k)
            .collect();
        let expected: HashSet<FeatureId> = table_core_formats().iter().map(|(_, k)| *k).collect();
        let listed: HashSet<FeatureId> = TEXTURE_FORMAT_TABLE.iter().map(|r| r.feature).collect();
        assert_eq!(TEXTURE_FORMAT_TABLE.len(), 43);
        assert_eq!(sixteen.len(), 15);
        assert_eq!(wide.len(), 13);
        assert_eq!(expected.len(), 43);
        assert!(listed == expected);
        for key in sixteen.iter().chain(wide.iter()) {
            let count = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == *key)
                .count();
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn table_formats_match_the_creation_table() {
        use super::super::texture::FORMATS;
        // `FORMATS` に行の無い 16 ビット正規化 6 形式の期待の対応。
        let not_created = [
            (CoreFormat::R16Unorm, vk::Format::R16_UNORM),
            (CoreFormat::R16Snorm, vk::Format::R16_SNORM),
            (CoreFormat::Rg16Unorm, vk::Format::R16G16_UNORM),
            (CoreFormat::Rg16Snorm, vk::Format::R16G16_SNORM),
            (CoreFormat::Rgba16Unorm, vk::Format::R16G16B16A16_UNORM),
            (CoreFormat::Rgba16Snorm, vk::Format::R16G16B16A16_SNORM),
        ];
        let by_key = table_core_formats();
        let mut without_creation_row = Vec::new();
        for row in &TEXTURE_FORMAT_TABLE {
            let FormatRule::SampledImage { format } = row.rule;
            let (core_format, _) = by_key
                .iter()
                .find(|(_, k)| *k == row.feature)
                .expect("key of the row");
            match FORMATS.iter().find(|(f, _, _)| f == core_format) {
                Some((_, created, _)) => {
                    assert_eq!(created.as_raw(), format.as_raw(), "{core_format:?}");
                }
                None => {
                    let (_, expected) = not_created
                        .iter()
                        .find(|(f, _)| f == core_format)
                        .unwrap_or_else(|| panic!("no expected format for {core_format:?}"));
                    assert_eq!(expected.as_raw(), format.as_raw(), "{core_format:?}");
                    without_creation_row.push(*core_format);
                }
            }
        }
        assert_eq!(without_creation_row.len(), not_created.len());
        for (f, _) in &not_created {
            assert!(without_creation_row.contains(f), "{f:?}");
        }
    }

    #[test]
    fn only_the_read_format_is_s2_when_a_single_format_has_the_bit() {
        for row in &TEXTURE_FORMAT_TABLE {
            let FormatRule::SampledImage { format: target } = row.rule;
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for other in &TEXTURE_FORMAT_TABLE {
                let expected = if other.feature == row.feature {
                    s2()
                } else {
                    unsupported()
                };
                let q = format_query_of(Some(&snapshot), other.feature).expect("row");
                assert_eq!(q, expected);
            }
        }
    }

    fn without_sampled_image() -> vk::FormatFeatureFlags {
        vk::FormatFeatureFlags::from_raw(!vk::FormatFeatureFlags::SAMPLED_IMAGE.as_raw())
    }

    #[test]
    fn bits_other_than_sampled_image_are_unsupported_for_every_key() {
        let snapshot = capture(without_sampled_image());
        for row in &TEXTURE_FORMAT_TABLE {
            assert_eq!(
                format_query_of(Some(&snapshot), row.feature),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn narrowing_does_not_change_the_answers() {
        let all = capture(vk::FormatFeatureFlags::from_raw(!0));
        let only = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        assert!(all == only);
        let others = capture(without_sampled_image());
        assert!(others == capture(vk::FormatFeatureFlags::empty()));
        for row in &TEXTURE_FORMAT_TABLE {
            assert_eq!(format_query_of(Some(&all), row.feature), Some(s2()));
            assert_eq!(
                format_query_of(Some(&others), row.feature),
                Some(unsupported())
            );
            assert_eq!(format_query_of(None, row.feature), Some(s0()));
        }
    }

    #[test]
    fn capture_gate_covers_versions_and_reads_each_format_once_in_table_order() {
        use std::cell::RefCell;
        let read_log = RefCell::new(Vec::<i32>::new());
        let read = |f: vk::Format| {
            read_log.borrow_mut().push(f.as_raw());
            vk::FormatFeatureFlags::empty()
        };
        let denied = [
            (V1_0, V1_0),
            (V1_0, V1_1),
            (V1_1, V1_0),
            (V1_1 | (1 << 29), V1_1),
            (V1_1, V1_1 | (1 << 29)),
        ];
        for (i, p) in denied {
            assert!(capture_format_features(i, p, table_formats(), read).is_none());
        }
        assert!(read_log.borrow().is_empty());
        let v1_2 = (1 << 22) | (2 << 12);
        let v1_3 = (1 << 22) | (3 << 12) | 9;
        for (i, p) in [
            (V1_1, V1_1),
            (v1_2, v1_2),
            (v1_3, v1_3),
            (V1_1 | 7, V1_1 | 7),
        ] {
            read_log.borrow_mut().clear();
            let doubled = table_formats().chain(table_formats());
            assert!(capture_format_features(i, p, doubled, read).is_some());
            let expected: Vec<i32> = table_formats().map(|f| f.as_raw()).collect();
            assert_eq!(*read_log.borrow(), expected);
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn common_table_checks_pass_for_every_capture_state() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        assert!(check_table_keys(&TEXTURE_FORMAT_TABLE, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
        ];
        for state in &states {
            let result = check_table_queries(
                &TEXTURE_FORMAT_TABLE,
                TEXTURE_FORMAT_QUERY_KEYS,
                |rule: &FormatRule| {
                    let row = TEXTURE_FORMAT_TABLE
                        .iter()
                        .find(|r| r.rule == *rule)
                        .expect("row of the rule");
                    format_query_of(state.as_ref(), row.feature).expect("row")
                },
            );
            assert!(result.is_ok());
        }
    }

    fn sixteen_bit_keys() -> Vec<FeatureId> {
        sixteen_bit_formats().iter().map(|(_, k)| *k).collect()
    }

    /// 作成の表に行のある 16 ビット系 9 形式。
    fn created_sixteen_bit_formats() -> [CoreFormat; 9] {
        use CoreFormat as F;
        [
            F::R16Uint,
            F::R16Sint,
            F::R16Float,
            F::Rg16Uint,
            F::Rg16Sint,
            F::Rg16Float,
            F::Rgba16Uint,
            F::Rgba16Sint,
            F::Rgba16Float,
        ]
    }

    #[test]
    fn sixteen_bit_keys_are_the_fifteen_constants() {
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let expected_pairs = [
            (k::TEXFORMAT_R16_UINT, vk::Format::R16_UINT),
            (k::TEXFORMAT_R16_SINT, vk::Format::R16_SINT),
            (k::TEXFORMAT_R16_UNORM, vk::Format::R16_UNORM),
            (k::TEXFORMAT_R16_SNORM, vk::Format::R16_SNORM),
            (k::TEXFORMAT_R16_FLOAT, vk::Format::R16_SFLOAT),
            (k::TEXFORMAT_RG16_UINT, vk::Format::R16G16_UINT),
            (k::TEXFORMAT_RG16_SINT, vk::Format::R16G16_SINT),
            (k::TEXFORMAT_RG16_UNORM, vk::Format::R16G16_UNORM),
            (k::TEXFORMAT_RG16_SNORM, vk::Format::R16G16_SNORM),
            (k::TEXFORMAT_RG16_FLOAT, vk::Format::R16G16_SFLOAT),
            (k::TEXFORMAT_RGBA16_UINT, vk::Format::R16G16B16A16_UINT),
            (k::TEXFORMAT_RGBA16_SINT, vk::Format::R16G16B16A16_SINT),
            (k::TEXFORMAT_RGBA16_UNORM, vk::Format::R16G16B16A16_UNORM),
            (k::TEXFORMAT_RGBA16_SNORM, vk::Format::R16G16B16A16_SNORM),
            (k::TEXFORMAT_RGBA16_FLOAT, vk::Format::R16G16B16A16_SFLOAT),
        ];
        let keys: HashSet<FeatureId> = sixteen_bit_keys().into_iter().collect();
        let expected: HashSet<FeatureId> = expected_pairs.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), 15);
        assert!(keys == expected);
        for (key, format) in expected_pairs {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            let FormatRule::SampledImage { format: got } = rows[0].rule;
            assert_eq!(got.as_raw(), format.as_raw(), "{key:?}");
        }
    }

    #[test]
    fn sixteen_bit_values_follow_the_capture_state() {
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let empty = capture(vk::FormatFeatureFlags::empty());
        let other_bits = capture(without_sampled_image());
        let blit_only = capture(vk::FormatFeatureFlags::BLIT_SRC);
        assert_ne!(s0(), unsupported());
        assert_ne!(s0().level, unsupported().level);
        assert_ne!(s0().unsupported_reason, unsupported().unsupported_reason);
        assert_ne!(s0().evidence, unsupported().evidence);
        for key in sixteen_bit_keys() {
            assert_eq!(format_query_of(None, key), Some(s0()), "{key:?}");
            assert_eq!(format_query_of(Some(&with), key), Some(s2()), "{key:?}");
            for state in [&empty, &other_bits, &blit_only] {
                assert_eq!(
                    format_query_of(Some(state), key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn sixteen_bit_values_are_s0_below_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::SAMPLED_IMAGE
        };
        for (i, p) in [(V1_0, V1_1), (V1_1, V1_0), (V1_1 | (1 << 29), V1_1)] {
            let snapshot = capture_format_features(i, p, table_formats(), read);
            assert!(snapshot.is_none());
            for key in sixteen_bit_keys() {
                assert_eq!(format_query_of(snapshot.as_ref(), key), Some(s0()));
            }
        }
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn each_sixteen_bit_format_follows_its_own_capture() {
        let keys = sixteen_bit_keys();
        for target_key in &keys {
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == *target_key)
                .expect("row");
            let FormatRule::SampledImage { format: target } = row.rule;
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for key in &keys {
                let expected = if key == target_key {
                    s2()
                } else {
                    unsupported()
                };
                assert_eq!(format_query_of(Some(&snapshot), *key), Some(expected));
            }
        }
    }

    #[test]
    fn created_sixteen_bit_formats_are_the_nine_with_a_creation_row() {
        use super::super::texture::FORMATS;
        let created = created_sixteen_bit_formats();
        for (format, _) in sixteen_bit_formats() {
            let has_row = FORMATS.iter().any(|(f, _, _)| *f == format);
            assert_eq!(has_row, created.contains(&format), "{format:?}");
        }
        assert_eq!(created.len(), 9);
        assert_eq!(
            sixteen_bit_formats()
                .iter()
                .filter(|(f, _)| !created.contains(f))
                .count(),
            6
        );
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn sixteen_bit_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let keys = sixteen_bit_keys();
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 15);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture(without_sampled_image())),
        ];
        for state in &states {
            let result = check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                let row = TEXTURE_FORMAT_TABLE
                    .iter()
                    .find(|r| r.rule == *rule)
                    .expect("row of the rule");
                format_query_of(state.as_ref(), row.feature).expect("row")
            });
            assert!(result.is_ok());
        }
    }

    fn thirty_two_bit_and_packed_keys() -> Vec<FeatureId> {
        thirty_two_bit_and_packed_formats()
            .iter()
            .map(|(_, k)| *k)
            .collect()
    }

    #[test]
    fn thirty_two_bit_and_packed_keys_are_the_thirteen_constants() {
        use fandhe_silicon_core::texture_format_key::{self as k, TEXTURE_FORMAT_QUERY_KEYS};
        use std::collections::HashSet;
        let expected_pairs = [
            (k::TEXFORMAT_R32_UINT, vk::Format::R32_UINT),
            (k::TEXFORMAT_R32_SINT, vk::Format::R32_SINT),
            (k::TEXFORMAT_R32_FLOAT, vk::Format::R32_SFLOAT),
            (k::TEXFORMAT_RG32_UINT, vk::Format::R32G32_UINT),
            (k::TEXFORMAT_RG32_SINT, vk::Format::R32G32_SINT),
            (k::TEXFORMAT_RG32_FLOAT, vk::Format::R32G32_SFLOAT),
            (k::TEXFORMAT_RGBA32_UINT, vk::Format::R32G32B32A32_UINT),
            (k::TEXFORMAT_RGBA32_SINT, vk::Format::R32G32B32A32_SINT),
            (k::TEXFORMAT_RGBA32_FLOAT, vk::Format::R32G32B32A32_SFLOAT),
            (
                k::TEXFORMAT_RGB9E5_UFLOAT,
                vk::Format::E5B9G9R9_UFLOAT_PACK32,
            ),
            (
                k::TEXFORMAT_RGB10A2_UINT,
                vk::Format::A2B10G10R10_UINT_PACK32,
            ),
            (
                k::TEXFORMAT_RGB10A2_UNORM,
                vk::Format::A2B10G10R10_UNORM_PACK32,
            ),
            (
                k::TEXFORMAT_RG11B10_UFLOAT,
                vk::Format::B10G11R11_UFLOAT_PACK32,
            ),
        ];
        let keys: HashSet<FeatureId> = thirty_two_bit_and_packed_keys().into_iter().collect();
        let expected: HashSet<FeatureId> = expected_pairs.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys.len(), 13);
        assert!(keys == expected);
        for (key, format) in expected_pairs {
            assert!(TEXTURE_FORMAT_QUERY_KEYS.contains(&key), "{key:?}");
            let rows: Vec<_> = TEXTURE_FORMAT_TABLE
                .iter()
                .filter(|r| r.feature == key)
                .collect();
            assert_eq!(rows.len(), 1, "{key:?}");
            let FormatRule::SampledImage { format: got } = rows[0].rule;
            assert_eq!(got.as_raw(), format.as_raw(), "{key:?}");
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_values_follow_the_capture_state() {
        let with = capture(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let empty = capture(vk::FormatFeatureFlags::empty());
        let other_bits = capture(without_sampled_image());
        let blit_only = capture(vk::FormatFeatureFlags::BLIT_SRC);
        assert_ne!(s0(), unsupported());
        assert_ne!(s0().level, unsupported().level);
        assert_ne!(s0().unsupported_reason, unsupported().unsupported_reason);
        assert_ne!(s0().evidence, unsupported().evidence);
        for key in thirty_two_bit_and_packed_keys() {
            assert_eq!(format_query_of(None, key), Some(s0()), "{key:?}");
            assert_eq!(format_query_of(Some(&with), key), Some(s2()), "{key:?}");
            for state in [&empty, &other_bits, &blit_only] {
                assert_eq!(
                    format_query_of(Some(state), key),
                    Some(unsupported()),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_values_are_s0_below_1_1() {
        let calls = Cell::new(0);
        let read = |_| {
            calls.set(calls.get() + 1);
            vk::FormatFeatureFlags::SAMPLED_IMAGE
        };
        for (i, p) in [(V1_0, V1_1), (V1_1, V1_0), (V1_1 | (1 << 29), V1_1)] {
            let snapshot = capture_format_features(i, p, table_formats(), read);
            assert!(snapshot.is_none());
            for key in thirty_two_bit_and_packed_keys() {
                assert_eq!(format_query_of(snapshot.as_ref(), key), Some(s0()));
            }
        }
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn each_thirty_two_bit_and_packed_format_follows_its_own_capture() {
        let keys = thirty_two_bit_and_packed_keys();
        for target_key in &keys {
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == *target_key)
                .expect("row");
            let FormatRule::SampledImage { format: target } = row.rule;
            let snapshot = capture_format_features(V1_1, V1_1, table_formats(), |f| {
                if f == target {
                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                } else {
                    vk::FormatFeatureFlags::empty()
                }
            })
            .expect("captured");
            for key in &keys {
                let expected = if key == target_key {
                    s2()
                } else {
                    unsupported()
                };
                assert_eq!(format_query_of(Some(&snapshot), *key), Some(expected));
            }
        }
    }

    #[test]
    fn thirty_two_bit_and_packed_formats_match_the_creation_table() {
        use super::super::texture::FORMATS;
        let mut matched = 0;
        for (format, key) in thirty_two_bit_and_packed_formats() {
            let created = FORMATS
                .iter()
                .find(|(f, _, _)| *f == format)
                .expect("creation row");
            let row = TEXTURE_FORMAT_TABLE
                .iter()
                .find(|r| r.feature == key)
                .expect("query row");
            let FormatRule::SampledImage { format: queried } = row.rule;
            assert_eq!(queried.as_raw(), created.1.as_raw(), "{format:?}");
            matched += 1;
        }
        assert_eq!(matched, 13);
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn thirty_two_bit_and_packed_keys_pass_the_common_table_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let keys = thirty_two_bit_and_packed_keys();
        let rows: Vec<FeatureRow<FormatRule>> = TEXTURE_FORMAT_TABLE
            .iter()
            .filter(|r| keys.contains(&r.feature))
            .copied()
            .collect();
        assert_eq!(rows.len(), 13);
        assert!(check_table_keys(&rows, TEXTURE_FORMAT_QUERY_KEYS).is_ok());
        let states = [
            None,
            Some(capture(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
            Some(capture(vk::FormatFeatureFlags::BLIT_SRC)),
            Some(capture(without_sampled_image())),
        ];
        for state in &states {
            let result = check_table_queries(&TEXTURE_FORMAT_TABLE, &keys, |rule: &FormatRule| {
                let row = TEXTURE_FORMAT_TABLE
                    .iter()
                    .find(|r| r.rule == *rule)
                    .expect("row of the rule");
                format_query_of(state.as_ref(), row.feature).expect("row")
            });
            assert!(result.is_ok());
        }
    }
}
