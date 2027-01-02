//! compute の拡張の鍵の表（TASK-2061 のポインタ）。
//!
//! 呼び出し元は `vulkan_capability_of` で、能力の表に行の無い鍵をこの表から引く。下位の API を呼ばず、
//! どの拡張も有効にしない。説明は `docs/vulkan-compute-extension-capability.md`。

use fandhe_silicon_core::capability_table::FeatureRow;
use fandhe_silicon_core::compute_extension::{
    ASYNC_MEMORY_BARRIER, ASYNC_MEMORY_BULK_COPY, ASYNC_MEMORY_CLUSTER_STORE, ASYNC_MEMORY_COPY,
    ASYNC_MEMORY_MULTICAST, CLUSTER_LAUNCH_CONTROL, COOPERATIVE_LAUNCH, DEPENDENT_LAUNCH,
    DEVICE_SIDE_LAUNCH, DYNAMIC_SHARED_MEMORY_OPT_IN, WORK_GRAPHS, WORKGROUP_CLUSTER,
};

use super::VulkanRule;

/// 行の出どころの資料の名前。
const SOURCE: &str = "Vulkan registry (VK_HEADER_VERSION 371)";

/// compute の拡張の鍵の表。行の無い鍵は、能力の表と同じく `UNLISTED_FEATURE_QUERY` になる。
///
/// `NoApi` は基盤がこの背後実装で提供しない鍵、`NotSupported` は device の作成で拡張を有効にしていない鍵。
/// どちらも、device が拡張を持つかを読まない。
pub(super) static VULKAN_COMPUTE_EXTENSION_TABLE: [FeatureRow<VulkanRule>; 12] = [
    no_api(DYNAMIC_SHARED_MEMORY_OPT_IN),
    no_api(WORKGROUP_CLUSTER),
    no_api(CLUSTER_LAUNCH_CONTROL),
    not_enabled(ASYNC_MEMORY_BARRIER),
    no_api(ASYNC_MEMORY_COPY),
    no_api(ASYNC_MEMORY_BULK_COPY),
    no_api(ASYNC_MEMORY_CLUSTER_STORE),
    no_api(ASYNC_MEMORY_MULTICAST),
    no_api(DEPENDENT_LAUNCH),
    no_api(COOPERATIVE_LAUNCH),
    not_enabled(WORK_GRAPHS),
    not_enabled(DEVICE_SIDE_LAUNCH),
];

/// 提供しない鍵の行。
const fn no_api(feature: fandhe_silicon_core::capability::FeatureId) -> FeatureRow<VulkanRule> {
    FeatureRow {
        feature,
        rule: VulkanRule::NoApi,
        source: SOURCE,
    }
}

/// 拡張を有効にしていない鍵の行。
const fn not_enabled(
    feature: fandhe_silicon_core::capability::FeatureId,
) -> FeatureRow<VulkanRule> {
    FeatureRow {
        feature,
        rule: VulkanRule::NotSupported { evidence: None },
        source: SOURCE,
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::{
        Capabilities, CapabilityLevel, CapabilityQuery, FeatureId,
    };
    use fandhe_silicon_core::capability_table::{UNLISTED_FEATURE_QUERY, find_row};
    use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
    use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
    use fandhe_silicon_core::launch_attributes::check_group_memory_opt_in;

    use super::super::tests::{Captured, snapshots};
    use super::super::{
        VULKAN_FEATURE_TABLE, VULKAN_SURFACE_TABLE, VulkanRule, vulkan_capability_of,
    };
    use super::VULKAN_COMPUTE_EXTENSION_TABLE;

    /// 提供しない 9 つの鍵。
    const NO_API_KEYS: [FeatureId; 9] = [
        FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN"),
        FeatureId("cap:WORKGROUP_CLUSTER"),
        FeatureId("cap:CLUSTER_LAUNCH_CONTROL"),
        FeatureId("cap:ASYNC_MEMORY_COPY"),
        FeatureId("cap:ASYNC_MEMORY_BULK_COPY"),
        FeatureId("cap:ASYNC_MEMORY_CLUSTER_STORE"),
        FeatureId("cap:ASYNC_MEMORY_MULTICAST"),
        FeatureId("cap:DEPENDENT_LAUNCH"),
        FeatureId("cap:COOPERATIVE_LAUNCH"),
    ];

    /// 拡張を有効にしていない 3 つの鍵。
    const NOT_ENABLED_KEYS: [FeatureId; 3] = [
        FeatureId("cap:ASYNC_MEMORY_BARRIER"),
        FeatureId("cap:WORK_GRAPHS"),
        FeatureId("cap:DEVICE_SIDE_LAUNCH"),
    ];

    /// 行を置かない 11 の鍵。
    const NO_ROW_KEYS: [FeatureId; 11] = [
        FeatureId("cap:SUBGROUP_SIZE_CONTROL"),
        FeatureId("cap:SPLIT_BARRIER"),
        FeatureId("cap:SHARED_MEMORY_LAYOUT_EXPLICIT"),
        FeatureId("cap:SHARED_MEMORY_LAYOUT_VARIABLE_SIZE"),
        FeatureId("cap:COMPUTE_DERIVATIVES"),
        FeatureId("cap:SHADER_CLOCK_SUBGROUP"),
        FeatureId("cap:SHADER_CLOCK_DEVICE"),
        FeatureId("cap:DEVICE_GENERATED_DISPATCH"),
        FeatureId("cap:COMMAND_CAPTURE_REPLAY"),
        FeatureId("cap:EXECUTION_CONTEXT_PARTITION"),
        FeatureId("cap:EXECUTION_CONTEXT_PRIORITY"),
    ];

    const NO_API: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NoApi),
        evidence: None,
    };

    const NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: None,
    };

    const NOT_CAPTURED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    };

    #[test]
    fn the_table_rows_are_fixed_and_apart_from_the_other_tables() {
        const NOT_ENABLED: VulkanRule = VulkanRule::NotSupported { evidence: None };
        let rows: Vec<_> = VULKAN_COMPUTE_EXTENSION_TABLE
            .iter()
            .map(|row| (row.feature.0, row.rule, row.source))
            .collect();
        let source = "Vulkan registry (VK_HEADER_VERSION 371)";
        let expected = [
            ("cap:DYNAMIC_SHARED_MEMORY_OPT_IN", VulkanRule::NoApi),
            ("cap:WORKGROUP_CLUSTER", VulkanRule::NoApi),
            ("cap:CLUSTER_LAUNCH_CONTROL", VulkanRule::NoApi),
            ("cap:ASYNC_MEMORY_BARRIER", NOT_ENABLED),
            ("cap:ASYNC_MEMORY_COPY", VulkanRule::NoApi),
            ("cap:ASYNC_MEMORY_BULK_COPY", VulkanRule::NoApi),
            ("cap:ASYNC_MEMORY_CLUSTER_STORE", VulkanRule::NoApi),
            ("cap:ASYNC_MEMORY_MULTICAST", VulkanRule::NoApi),
            ("cap:DEPENDENT_LAUNCH", VulkanRule::NoApi),
            ("cap:COOPERATIVE_LAUNCH", VulkanRule::NoApi),
            ("cap:WORK_GRAPHS", NOT_ENABLED),
            ("cap:DEVICE_SIDE_LAUNCH", NOT_ENABLED),
        ]
        .map(|(key, rule)| (key, rule, source));
        assert_eq!(rows, expected);
        for row in &VULKAN_COMPUTE_EXTENSION_TABLE {
            let key = row.feature;
            assert!(COMPUTE_EXTENSION_KEYS.contains(&key), "{key:?}");
            assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none(), "{key:?}");
            assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none(), "{key:?}");
        }
    }

    #[test]
    fn the_twelve_keys_answer_from_the_rows() {
        let mut captured = 0;
        let mut missing = 0;
        for (i, s) in snapshots().into_iter().enumerate() {
            let (no_api, not_enabled) = match s {
                Some(_) => {
                    captured += 1;
                    (NO_API, NOT_SUPPORTED)
                }
                None => {
                    missing += 1;
                    (NOT_CAPTURED, NOT_CAPTURED)
                }
            };
            let caps = Captured(s);
            let rows = NO_API_KEYS
                .map(|key| (key, no_api))
                .into_iter()
                .chain(NOT_ENABLED_KEYS.map(|key| (key, not_enabled)));
            for (key, expected) in rows {
                assert_eq!(caps.query_ex(key), expected, "{key:?} #{i}");
                assert_eq!(caps.query(key), expected.level, "{key:?} #{i}");
            }
        }
        assert!(captured > 0 && missing > 0);
    }

    #[test]
    fn the_other_eleven_keys_are_unlisted() {
        // 12 と 11 の和が鍵の一覧の全部。
        let keys: Vec<FeatureId> = NO_API_KEYS
            .into_iter()
            .chain(NOT_ENABLED_KEYS)
            .chain(NO_ROW_KEYS)
            .collect();
        assert_eq!(keys.len(), COMPUTE_EXTENSION_KEYS.len());
        for key in COMPUTE_EXTENSION_KEYS {
            assert!(keys.contains(key), "{key:?}");
        }
        for (i, s) in snapshots().into_iter().enumerate() {
            for key in NO_ROW_KEYS {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), key),
                    UNLISTED_FEATURE_QUERY,
                    "{key:?} #{i}"
                );
            }
        }
    }

    /// 共有メモリの上限の宣言の照らしは、どの材料でも `CapabilityInsufficient` で、`actual` は問合せの段階と同じ。
    #[test]
    fn the_group_memory_declaration_is_short_for_every_capture() {
        for (i, s) in snapshots().into_iter().enumerate() {
            let caps = Captured(s);
            let actual = match caps.0 {
                Some(_) => CapabilityLevel::Unsupported,
                None => CapabilityLevel::S0,
            };
            assert_eq!(
                check_group_memory_opt_in(&caps),
                Err(ContractError::CapabilityInsufficient {
                    feature: FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN"),
                    required: CapabilityLevel::S1,
                    actual,
                }),
                "#{i}"
            );
            assert_eq!(
                caps.query(FeatureId("cap:DYNAMIC_SHARED_MEMORY_OPT_IN")),
                actual,
                "#{i}"
            );
        }
    }

    /// 表は core の共通の規則の検査（鍵の一覧との突き合わせと、問合せの値）を通る。
    #[cfg(feature = "test-support")]
    #[test]
    fn the_table_passes_the_common_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};

        assert_eq!(
            check_table_keys(&VULKAN_COMPUTE_EXTENSION_TABLE, COMPUTE_EXTENSION_KEYS),
            Ok(())
        );
        for s in snapshots() {
            assert_eq!(
                check_table_queries(
                    &VULKAN_COMPUTE_EXTENSION_TABLE,
                    COMPUTE_EXTENSION_KEYS,
                    |rule| super::super::evaluate(rule, s.as_ref())
                ),
                Ok(())
            );
        }
    }
}
