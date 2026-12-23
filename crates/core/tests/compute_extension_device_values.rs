//! compute の拡張の device の値・属性の集合と鍵の行の一致・パイプラインに依る値を、
//! 公開のパスだけで確かめる（TASK-2041 のポインタ）。
//!
//! 期待はリテラルで書く。一致の検査は試験の中の純粋関数で、`src` には持たない。

#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::compute_extension::ComputeExtensionValues;
use fandhe_silicon_core::compute_extension::{
    COMPUTE_EXTENSION_KEYS, COOPERATIVE_LAUNCH, DEPENDENT_LAUNCH, LaunchAttributeKind,
    LaunchAttributeKinds, PipelineExtensionValues, WORKGROUP_CLUSTER,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{
    BindingLayout, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::stub_device::StubDevice;

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

fn request(backend: BackendKind) -> DeviceRequest {
    DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn plain() -> StubDevice {
    StubDevice::new(request(BackendKind::Vulkan))
}

fn with_values(values: ComputeExtensionValues) -> StubDevice {
    plain().with_compute_extension_values(values)
}

fn read(device: &StubDevice) -> ComputeExtensionValues {
    device
        .compute()
        .expect("compute")
        .compute_extension_values()
}

fn pipeline(device: &StubDevice) -> PipelineHandle {
    device
        .compute()
        .expect("compute")
        .create_pipeline(
            PipelineInput::Msl {
                source: "",
                entry_point: "main",
            },
            &BindingLayout::new(vec![]),
        )
        .expect("pipeline")
}

// ---- device の値 ----

fn full_values() -> ComputeExtensionValues {
    ComputeExtensionValues::new()
        .with_max_opt_in_dynamic_shared_memory_bytes(101_376)
        .with_max_cluster_size(16)
        .with_clock_period_nanoseconds(2.5)
        .with_launch_attribute_kinds(
            LaunchAttributeKinds::empty()
                .with(LaunchAttributeKind::ClusterSize)
                .with(LaunchAttributeKind::SyncPolicy),
        )
}

#[test]
fn four_fields_read_back_as_configured() {
    let v = read(&with_values(full_values()));
    assert_eq!(v.max_opt_in_dynamic_shared_memory_bytes(), Some(101_376));
    assert_eq!(v.max_cluster_size(), Some(16));
    assert_eq!(v.clock_period_nanoseconds(), Some(2.5));
    let kinds = v.launch_attribute_kinds();
    assert!(kinds.contains(LaunchAttributeKind::ClusterSize));
    assert!(kinds.contains(LaunchAttributeKind::SyncPolicy));
    assert!(!kinds.contains(LaunchAttributeKind::DependentLaunch));
    assert!(!kinds.contains(LaunchAttributeKind::CooperativeLaunch));
}

#[test]
fn unconfigured_device_has_no_values_and_empty_set() {
    let v = read(&plain());
    assert_eq!(v.max_opt_in_dynamic_shared_memory_bytes(), None);
    assert_eq!(v.max_cluster_size(), None);
    assert_eq!(v.clock_period_nanoseconds(), None);
    assert!(v.launch_attribute_kinds().is_empty());
}

#[test]
fn setting_one_field_leaves_the_others_absent() {
    let one = [
        ComputeExtensionValues::new().with_max_opt_in_dynamic_shared_memory_bytes(7),
        ComputeExtensionValues::new().with_max_cluster_size(8),
        ComputeExtensionValues::new().with_clock_period_nanoseconds(0.25),
        ComputeExtensionValues::new().with_launch_attribute_kinds(
            LaunchAttributeKinds::empty().with(LaunchAttributeKind::AccessRange),
        ),
    ];
    for (i, values) in one.into_iter().enumerate() {
        let v = read(&with_values(values));
        assert_eq!(
            v.max_opt_in_dynamic_shared_memory_bytes(),
            (i == 0).then_some(7),
            "case {i}"
        );
        assert_eq!(v.max_cluster_size(), (i == 1).then_some(8), "case {i}");
        assert_eq!(
            v.clock_period_nanoseconds(),
            (i == 2).then_some(0.25),
            "case {i}"
        );
        assert_eq!(
            v.launch_attribute_kinds()
                .contains(LaunchAttributeKind::AccessRange),
            i == 3,
            "case {i}"
        );
        assert_eq!(v.launch_attribute_kinds().is_empty(), i != 3, "case {i}");
    }
}

#[test]
fn zero_is_distinct_from_absent() {
    let zero = read(&with_values(
        ComputeExtensionValues::new()
            .with_max_opt_in_dynamic_shared_memory_bytes(0)
            .with_max_cluster_size(0)
            .with_clock_period_nanoseconds(0.0),
    ));
    assert_eq!(zero.max_opt_in_dynamic_shared_memory_bytes(), Some(0));
    assert_eq!(zero.max_cluster_size(), Some(0));
    assert_eq!(zero.clock_period_nanoseconds(), Some(0.0));
    let none = read(&plain());
    assert_ne!(
        zero.max_opt_in_dynamic_shared_memory_bytes(),
        none.max_opt_in_dynamic_shared_memory_bytes()
    );
    assert_ne!(zero.max_cluster_size(), none.max_cluster_size());
    assert_ne!(
        zero.clock_period_nanoseconds(),
        none.clock_period_nanoseconds()
    );
    assert_ne!(zero, none);
}

#[test]
fn configuring_values_does_not_change_the_key_rows() {
    let before = plain();
    let after = with_values(full_values());
    assert_eq!(COMPUTE_EXTENSION_KEYS.len(), 23);
    for key in COMPUTE_EXTENSION_KEYS {
        assert_eq!(after.query_ex(*key), before.query_ex(*key), "{}", key.0);
        assert_eq!(after.query(*key), before.query(*key), "{}", key.0);
        assert_eq!(after.query_ex(*key), UNLISTED_FEATURE_QUERY, "{}", key.0);
    }
}

// ---- 属性の集合と鍵の行の一致 ----

/// 集合の種類と鍵の対。
const PAIRS: [(LaunchAttributeKind, FeatureId); 3] = [
    (LaunchAttributeKind::ClusterSize, WORKGROUP_CLUSTER),
    (LaunchAttributeKind::DependentLaunch, DEPENDENT_LAUNCH),
    (LaunchAttributeKind::CooperativeLaunch, COOPERATIVE_LAUNCH),
];

/// 集合に入る種類と、行が S1 以上の鍵が食い違う対の一覧を返す。
fn mismatches(kinds: LaunchAttributeKinds, caps: &dyn Capabilities) -> Vec<LaunchAttributeKind> {
    PAIRS
        .iter()
        .filter(|(kind, key)| {
            kinds.contains(*kind) != satisfies(caps.query_ex(*key).level, CapabilityLevel::S1)
        })
        .map(|(kind, _)| *kind)
        .collect()
}

fn kinds_of(mask: u32) -> LaunchAttributeKinds {
    PAIRS
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .fold(LaunchAttributeKinds::empty(), |acc, (_, (kind, _))| {
            acc.with(*kind)
        })
}

fn row(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    }
}

fn table_of(mask: u32, level: CapabilityLevel) -> CapabilityTable {
    PAIRS
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .fold(
            CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY),
            |t, (_, (_, key))| t.with(*key, row(level)),
        )
}

fn set_of_device(mask: u32) -> LaunchAttributeKinds {
    read(&with_values(
        ComputeExtensionValues::new().with_launch_attribute_kinds(kinds_of(mask)),
    ))
    .launch_attribute_kinds()
}

#[test]
fn kinds_set_and_key_rows_agree_over_all_64_assignments() {
    let mut compared = 0;
    for set_mask in 0..8u32 {
        let kinds = set_of_device(set_mask);
        for row_mask in 0..8u32 {
            let table = table_of(row_mask, CapabilityLevel::S1);
            let expected: Vec<_> = PAIRS
                .iter()
                .enumerate()
                .filter(|(i, _)| (set_mask ^ row_mask) & (1 << i) != 0)
                .map(|(_, (kind, _))| *kind)
                .collect();
            assert_eq!(mismatches(kinds, &table), expected, "{set_mask} {row_mask}");
            assert_eq!(expected.is_empty(), set_mask == row_mask);
            compared += 1;
        }
    }
    assert_eq!(compared, 64);
}

#[test]
fn every_provided_level_counts_as_a_row() {
    let levels = [
        CapabilityLevel::S1,
        CapabilityLevel::S2,
        CapabilityLevel::S3,
        CapabilityLevel::S4,
        CapabilityLevel::S5,
        CapabilityLevel::S6,
    ];
    for level in levels {
        let table = table_of(0b111, level);
        assert!(
            mismatches(set_of_device(0b111), &table).is_empty(),
            "{level:?}"
        );
        assert_eq!(mismatches(set_of_device(0), &table).len(), 3, "{level:?}");
    }
}

#[test]
fn non_provided_rows_disagree_with_a_member_kind() {
    let non_rows = [
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        },
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::FieldRecord),
        },
        UNLISTED_FEATURE_QUERY,
    ];
    for non_row in non_rows {
        let table = PAIRS.iter().fold(
            CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY),
            |t, (_, key)| t.with(*key, non_row),
        );
        assert_eq!(
            mismatches(set_of_device(0b111), &table).len(),
            3,
            "{non_row:?}"
        );
        assert!(
            mismatches(set_of_device(0), &table).is_empty(),
            "{non_row:?}"
        );
    }
}

#[test]
fn other_kinds_do_not_change_the_agreement() {
    let others = [
        LaunchAttributeKind::ClusterPlacementPreference,
        LaunchAttributeKind::NoEffect,
        LaunchAttributeKind::AccessRange,
        LaunchAttributeKind::SyncPolicy,
        LaunchAttributeKind::SyncPartition,
        LaunchAttributeKind::CacheResidency,
    ];
    let table = table_of(0b001, CapabilityLevel::S2);
    for extra in others {
        let kinds = kinds_of(0b001).with(extra);
        assert!(mismatches(kinds, &table).is_empty(), "{extra:?}");
        let alone = LaunchAttributeKinds::empty().with(extra);
        assert_eq!(mismatches(alone, &table).len(), 1, "{extra:?}");
    }
}

// ---- パイプラインに依る値 ----

const CONFIGURED: PipelineExtensionValues = PipelineExtensionValues::new()
    .with_max_cooperative_groups(132)
    .with_max_cluster_size(8);

fn pipeline_device() -> StubDevice {
    plain().with_compute_pipeline_extension_values(CONFIGURED)
}

fn query(
    device: &StubDevice,
    pipe: &PipelineHandle,
    axes: [u32; 3],
    memory: &[ThreadgroupMemory],
) -> Result<PipelineExtensionValues, ContractError> {
    device
        .compute()
        .expect("compute")
        .compute_pipeline_extension_values(pipe, axes, memory)
}

fn permutations(axes: [u32; 3]) -> [[u32; 3]; 6] {
    let [a, b, c] = axes;
    [
        [a, b, c],
        [a, c, b],
        [b, a, c],
        [b, c, a],
        [c, a, b],
        [c, b, a],
    ]
}

fn assert_invalid(r: Result<PipelineExtensionValues, ContractError>, name: &str, ctx: &str) {
    match r {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.contains(name), "{ctx}: {message}");
            assert!(
                !message.chars().any(|c| c.is_ascii_digit()),
                "{ctx}: {message}"
            );
        }
        other => panic!("{ctx}: {other:?}"),
    }
}

#[test]
fn configured_values_come_back_unchanged() {
    let device = pipeline_device();
    let pipe = pipeline(&device);
    let v = query(&device, &pipe, [8, 8, 1], &[]).unwrap();
    assert_eq!(v, CONFIGURED);
    assert_eq!(v.max_cooperative_groups(), Some(132));
    assert_eq!(v.max_cluster_size(), Some(8));
}

#[test]
fn one_field_and_zero_stay_distinct() {
    let cases = [
        (
            PipelineExtensionValues::new().with_max_cooperative_groups(0),
            Some(0),
            None,
        ),
        (
            PipelineExtensionValues::new().with_max_cluster_size(0),
            None,
            Some(0),
        ),
        (
            PipelineExtensionValues::new().with_max_cooperative_groups(5),
            Some(5),
            None,
        ),
        (
            PipelineExtensionValues::new().with_max_cluster_size(6),
            None,
            Some(6),
        ),
    ];
    for (values, groups, cluster) in cases {
        let device = plain().with_compute_pipeline_extension_values(values);
        let pipe = pipeline(&device);
        let v = query(&device, &pipe, [1, 1, 1], &[]).unwrap();
        assert_eq!(v.max_cooperative_groups(), groups);
        assert_eq!(v.max_cluster_size(), cluster);
        assert_ne!(v, PipelineExtensionValues::new());
    }
}

#[test]
fn unconfigured_device_is_unsupported_for_every_backend() {
    for backend in BACKENDS {
        let device = StubDevice::new(request(backend));
        let pipe = pipeline(&device);
        for axes in [[1, 1, 1], [u32::MAX; 3]] {
            for memory in [
                vec![],
                vec![
                    ThreadgroupMemory::new(0, u32::MAX),
                    ThreadgroupMemory::new(1, 1),
                ],
            ] {
                match query(&device, &pipe, axes, &memory) {
                    Err(ContractError::Unsupported { op, backend: b }) => {
                        assert_eq!(op, "compute_pipeline_extension_values");
                        assert_eq!(b, backend);
                    }
                    other => panic!("{backend:?}: {other:?}"),
                }
            }
        }
    }
}

#[test]
fn product_boundary_is_exact_for_all_axis_orders() {
    let device = pipeline_device();
    let pipe = pipeline(&device);
    for axes in permutations([u32::MAX, 641, 6_700_417]) {
        assert_eq!(query(&device, &pipe, axes, &[]), Ok(CONFIGURED), "{axes:?}");
    }
    for axes in permutations([1 << 31, 1 << 31, 4]) {
        assert_invalid(
            query(&device, &pipe, axes, &[]),
            "threads_per_threadgroup",
            "+1",
        );
    }
    assert_invalid(
        query(&device, &pipe, [u32::MAX; 3], &[]),
        "threads_per_threadgroup",
        "max",
    );
    for axes in permutations([65_536, 65_536, 1]) {
        assert_eq!(query(&device, &pipe, axes, &[]), Ok(CONFIGURED), "{axes:?}");
    }
}

#[test]
fn shared_memory_total_boundary_is_exact() {
    let device = pipeline_device();
    let pipe = pipeline(&device);
    let m = ThreadgroupMemory::new;
    assert_eq!(query(&device, &pipe, [1, 1, 1], &[]), Ok(CONFIGURED));
    assert_eq!(
        query(&device, &pipe, [1, 1, 1], &[m(0, u32::MAX)]),
        Ok(CONFIGURED)
    );
    assert_eq!(
        query(&device, &pipe, [1, 1, 1], &[m(0, u32::MAX - 1), m(1, 1)]),
        Ok(CONFIGURED)
    );
    assert_invalid(
        query(&device, &pipe, [1, 1, 1], &[m(0, u32::MAX), m(1, 1)]),
        "threadgroup_memory",
        "forward",
    );
    assert_invalid(
        query(&device, &pipe, [1, 1, 1], &[m(0, 1), m(1, u32::MAX)]),
        "threadgroup_memory",
        "reverse",
    );
}

#[test]
fn a_device_recovers_after_an_overflow() {
    let device = pipeline_device();
    let pipe = pipeline(&device);
    assert!(query(&device, &pipe, [u32::MAX; 3], &[]).is_err());
    assert_eq!(query(&device, &pipe, [2, 2, 2], &[]), Ok(CONFIGURED));
    let m = ThreadgroupMemory::new;
    assert!(query(&device, &pipe, [1, 1, 1], &[m(0, u32::MAX), m(1, 1)]).is_err());
    assert_eq!(
        query(&device, &pipe, [2, 2, 2], &[m(0, 16)]),
        Ok(CONFIGURED)
    );
}
