//! 値の鍵の一覧を能力の表の枠に載せ、リテラルとの一致と網羅・重なりの検出を外の crate から公開のパスだけで確かめる公開テスト（TASK-2543）。

use std::collections::HashSet;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_extension_check::{
    RowlessCapabilityKey, check_rowless_capability_keys,
};
use fandhe_silicon_core::capability_rule::CapabilityTable;
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY};
use fandhe_silicon_core::capability_table_check::{
    KeyTableViolation, check_key_list, check_table_keys,
};
use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_QUERY_KEYS;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::limit_key::LIMIT_MAX_BUFFER_SIZE;
use fandhe_silicon_core::limit_value::{
    __BACKEND_ARRAY_LAYOUT_CONSTRAINTS, LIMIT_CAPABILITY_KEYS, SHADER_MODEL_KEYS,
    UNLISTED_LIMIT_VALUE_QUERY, XLIMIT_VALUE_KEYS,
};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::value_key::LIMIT_VALUE_KEYS;

const EXPECTED_XLIMIT: [&str; 66] = [
    "xlimit:subgroup_min_size",
    "xlimit:subgroup_max_size",
    "xlimit:max_threadgroup_memory_argument_entries",
    "xlimit:max_function_constants",
    "xlimit:max_explicit_imageblock_bytes",
    "xlimit:max_implicit_imageblock_bytes",
    "xlimit:max_tile_extent_samples_1",
    "xlimit:max_tile_extent_samples_2",
    "xlimit:max_tile_extent_samples_4",
    "xlimit:max_tile_extent_samples_8",
    "xlimit:max_render_pass_samples",
    "xlimit:max_tessellation_factor",
    "xlimit:max_viewports_and_scissors",
    "xlimit:max_raster_order_groups",
    "xlimit:max_point_size",
    "xlimit:max_visibility_query_offset_bytes",
    "xlimit:max_residency_sets_per_queue",
    "xlimit:max_residency_sets_per_command_buffer",
    "xlimit:max_indirect_command_buffer_commands",
    "xlimit:max_fences",
    "xlimit:max_io_commands_per_command_buffer",
    "xlimit:max_counter_sample_buffer_length",
    "xlimit:max_counter_sample_buffers",
    "xlimit:max_performance_counter_heaps_per_process",
    "xlimit:max_texture_view_pool_entries",
    "xlimit:min_texture_to_buffer_copy_alignment",
    "xlimit:max_texture_buffer_width",
    "xlimit:min_intersection_function_buffer_alignment",
    "xlimit:min_intersection_function_stride_alignment",
    "xlimit:max_intersection_function_stride",
    "xlimit:max_per_stage_resources",
    "xlimit:max_layout_storage_buffers",
    "xlimit:max_layout_uniform_buffers",
    "xlimit:max_push_descriptors",
    "xlimit:max_inline_uniform_total_bytes",
    "xlimit:max_per_set_descriptors",
    "xlimit:max_memory_allocation_bytes",
    "xlimit:max_sampler_lod_bias",
    "xlimit:sub_texel_precision_bits",
    "xlimit:max_layout_dynamic_buffers_total",
    "xlimit:compute_unit_count",
    "xlimit:simd_width",
    "xlimit:shared_memory_banks",
    "xlimit:last_level_cache_bytes",
    "xlimit:max_resident_threads",
    "xlimit:max_linear_dispatch_workgroups",
    "xlimit:max_linear_mesh_dispatch_workgroups",
    "xlimit:max_descriptor_heap_entries",
    "xlimit:array_layout_int2",
    "xlimit:array_layout_uint2",
    "xlimit:array_layout_float4_e2m1",
    "xlimit:array_layout_int4",
    "xlimit:array_layout_uint4",
    "xlimit:array_layout_float8_e5m2",
    "xlimit:array_layout_float8_e4m3",
    "xlimit:array_layout_int8",
    "xlimit:array_layout_uint8",
    "xlimit:array_layout_float16",
    "xlimit:array_layout_bfloat16",
    "xlimit:array_layout_int16",
    "xlimit:array_layout_uint16",
    "xlimit:array_layout_float32",
    "xlimit:array_layout_int32",
    "xlimit:array_layout_uint32",
    "xlimit:array_layout_float8_ue8m0",
    "xlimit:min_map_offset_alignment",
];

const EXPECTED_SHADER_MODEL: [&str; 3] = [
    "downlevel:SHADER_MODEL_SM2",
    "downlevel:SHADER_MODEL_SM4",
    "downlevel:SHADER_MODEL_SM5",
];

const EXPECTED_LIMIT_CAPABILITY: [&str; 2] = ["cap:HOST_TEXTURE_COPY", "cap:SHADER_INDEX_64BIT"];

/// 行の無い値とは理由だけが違う値。
const NO_API_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

fn feature_ids() -> Vec<FeatureId> {
    XLIMIT_VALUE_KEYS.iter().map(|k| FeatureId(k.0)).collect()
}

fn stage_keys() -> Vec<FeatureId> {
    let mut keys = SHADER_MODEL_KEYS.to_vec();
    keys.extend_from_slice(LIMIT_CAPABILITY_KEYS);
    keys
}

fn rowless_table() -> CapabilityTable {
    CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY)
}

fn backends() -> [BackendKind; 5] {
    [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ]
}

fn profiles() -> [Profile; 3] {
    [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics]
}

fn stub(backend: BackendKind, profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

fn unit_row(feature: FeatureId) -> FeatureRow<()> {
    FeatureRow {
        feature,
        rule: (),
        source: "test",
    }
}

fn full_table(keys: &[FeatureId]) -> Vec<FeatureRow<()>> {
    keys.iter().map(|k| unit_row(*k)).collect()
}

// COVL-269
#[test]
fn xlimit_value_keys_match_literals() {
    assert_eq!(XLIMIT_VALUE_KEYS.len(), 66);
    let actual: Vec<&str> = XLIMIT_VALUE_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(actual, EXPECTED_XLIMIT.to_vec());
}

#[test]
fn xlimit_value_keys_pass_the_key_list_check() {
    let keys = feature_ids();
    assert_eq!(check_key_list(&keys), Ok(()));
    assert_eq!(check_table_keys(&full_table(&keys), &keys), Ok(()));
}

#[test]
fn missing_or_extra_value_key_is_detected() {
    let keys = feature_ids();
    let full = full_table(&keys);

    let removed = keys[0];
    let reduced: Vec<FeatureId> = keys.iter().copied().filter(|k| *k != removed).collect();
    assert_eq!(reduced.len(), 65);
    assert_eq!(
        check_table_keys(&full, &reduced),
        Err(vec![KeyTableViolation::RowKeyNotInList { key: removed }])
    );

    for extra_key in [FeatureId("xlimit:not_in_list"), LIMIT_MAX_BUFFER_SIZE] {
        let mut extra = full_table(&keys);
        extra.push(unit_row(extra_key));
        assert_eq!(
            check_table_keys(&extra, &keys),
            Err(vec![KeyTableViolation::RowKeyNotInList { key: extra_key }])
        );
    }

    let dup_key = keys[0];
    let mut dup = full_table(&keys);
    dup.push(unit_row(dup_key));
    assert_eq!(
        check_table_keys(&dup, &keys),
        Err(vec![KeyTableViolation::DuplicateRowKey { key: dup_key }])
    );

    let mut doubled = keys.clone();
    doubled.push(dup_key);
    assert_eq!(
        check_key_list(&doubled),
        Err(vec![KeyTableViolation::DuplicateKey { key: dup_key }])
    );
}

#[test]
fn xlimit_value_keys_are_disjoint_from_limit_value_keys() {
    assert_eq!(LIMIT_VALUE_KEYS.len(), 57);
    let limit: HashSet<&str> = LIMIT_VALUE_KEYS.iter().map(|k| k.0).collect();
    for k in XLIMIT_VALUE_KEYS {
        assert!(!limit.contains(k.0), "{}", k.0);
        assert!(k.0.starts_with("xlimit:"), "{}", k.0);
        assert!(!k.0.starts_with("limit:"), "{}", k.0);
    }
}

#[test]
fn stage_storage_limit_names_have_no_value_key() {
    let names = [
        "xlimit:max_storage_buffers_in_vertex_stage",
        "xlimit:max_storage_buffers_in_fragment_stage",
        "xlimit:max_storage_textures_in_vertex_stage",
        "xlimit:max_storage_textures_in_fragment_stage",
    ];
    for name in names {
        assert!(XLIMIT_VALUE_KEYS.iter().all(|k| k.0 != name), "{name}");
    }
}

// COVL-261
#[test]
fn shader_model_and_capability_keys_match_literals() {
    assert_eq!(SHADER_MODEL_KEYS.len(), 3);
    assert_eq!(LIMIT_CAPABILITY_KEYS.len(), 2);
    let sm: Vec<&str> = SHADER_MODEL_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(sm, EXPECTED_SHADER_MODEL.to_vec());
    let cap: Vec<&str> = LIMIT_CAPABILITY_KEYS.iter().map(|k| k.0).collect();
    assert_eq!(cap, EXPECTED_LIMIT_CAPABILITY.to_vec());
}

#[test]
fn shader_model_keys_are_outside_the_downlevel_list() {
    let downlevel: HashSet<&str> = DOWNLEVEL_QUERY_KEYS.iter().map(|k| k.0).collect();
    for k in SHADER_MODEL_KEYS {
        assert!(k.0.starts_with("downlevel:"), "{}", k.0);
        assert!(!downlevel.contains(k.0), "{}", k.0);
    }

    let mut table = full_table(DOWNLEVEL_QUERY_KEYS);
    assert_eq!(check_table_keys(&table, DOWNLEVEL_QUERY_KEYS), Ok(()));
    table.extend(SHADER_MODEL_KEYS.iter().map(|k| unit_row(*k)));
    let expected: Vec<KeyTableViolation> = SHADER_MODEL_KEYS
        .iter()
        .map(|k| KeyTableViolation::RowKeyNotInList { key: *k })
        .collect();
    assert_eq!(
        check_table_keys(&table, DOWNLEVEL_QUERY_KEYS),
        Err(expected)
    );
}

// COVL-277
#[test]
fn rowless_stage_keys_are_unknown_not_no_api() {
    let keys = stage_keys();
    assert_eq!(keys.len(), 5);
    for list in [&keys[..], SHADER_MODEL_KEYS, LIMIT_CAPABILITY_KEYS] {
        assert_eq!(
            check_rowless_capability_keys(&rowless_table(), list),
            Ok(())
        );
    }
    let mut count = 0;
    for backend in backends() {
        for profile in profiles() {
            let d = stub(backend, profile);
            assert_eq!(check_rowless_capability_keys(&d, &keys), Ok(()));
            count += 1;
        }
    }
    assert_eq!(count, 15);
}

#[test]
fn rowless_stage_check_reports_every_mismatch() {
    let keys = stage_keys();

    let all_no_api = CapabilityTable::new().with_default(NO_API_QUERY);
    let err = check_rowless_capability_keys(&all_no_api, &keys).unwrap_err();
    assert_eq!(err.len(), 5);
    assert_eq!(err.iter().map(|r| r.key).collect::<Vec<_>>(), keys);
    for r in &err {
        assert_eq!(r.level, CapabilityLevel::Unsupported);
        assert_eq!(r.query, NO_API_QUERY);
    }

    let one = LIMIT_CAPABILITY_KEYS[0];
    let t = rowless_table().with(one, NO_API_QUERY);
    assert_eq!(
        check_rowless_capability_keys(&t, &keys),
        Err(vec![RowlessCapabilityKey {
            key: one,
            level: CapabilityLevel::Unsupported,
            query: NO_API_QUERY,
        }])
    );
}

/// (鍵, rank の下限, 上限, extent の倍数, stride の倍数, offset の倍数, block scaling)
type ArrayLayoutRow = (&'static str, u32, u32, u64, u64, u64, bool);

const EXPECTED_ARRAY_LAYOUT: [ArrayLayoutRow; 16] = [
    ("xlimit:array_layout_int2", 1, 16, 32, 512, 128, true),
    ("xlimit:array_layout_uint2", 1, 16, 32, 512, 128, true),
    ("xlimit:array_layout_float4_e2m1", 1, 16, 32, 256, 128, true),
    ("xlimit:array_layout_int4", 1, 16, 32, 256, 128, true),
    ("xlimit:array_layout_uint4", 1, 16, 32, 256, 128, true),
    ("xlimit:array_layout_float8_e5m2", 1, 16, 32, 128, 128, true),
    ("xlimit:array_layout_float8_e4m3", 1, 16, 32, 128, 128, true),
    ("xlimit:array_layout_int8", 0, 16, 1, 1, 1, true),
    ("xlimit:array_layout_uint8", 0, 16, 1, 1, 1, true),
    ("xlimit:array_layout_float16", 0, 16, 1, 1, 2, false),
    ("xlimit:array_layout_bfloat16", 0, 16, 1, 1, 2, false),
    ("xlimit:array_layout_int16", 0, 16, 1, 1, 2, false),
    ("xlimit:array_layout_uint16", 0, 16, 1, 1, 2, false),
    ("xlimit:array_layout_float32", 0, 16, 1, 1, 4, false),
    ("xlimit:array_layout_int32", 0, 16, 1, 1, 4, false),
    ("xlimit:array_layout_uint32", 0, 16, 1, 1, 4, false),
];

#[test]
fn array_layout_constraints_match_literals() {
    let actual: Vec<ArrayLayoutRow> = __BACKEND_ARRAY_LAYOUT_CONSTRAINTS
        .iter()
        .map(|(key, c)| {
            (
                key.0,
                c.min_rank(),
                c.max_rank(),
                c.extent_multiple().get(),
                c.stride_multiple().get(),
                c.offset_multiple().get(),
                c.allows_block_scaling(),
            )
        })
        .collect();
    assert_eq!(actual, EXPECTED_ARRAY_LAYOUT.to_vec());
    for (key, c) in __BACKEND_ARRAY_LAYOUT_CONSTRAINTS {
        assert_ne!(key.0, "xlimit:array_layout_float8_ue8m0");
        assert!(XLIMIT_VALUE_KEYS.contains(key), "{}", key.0);
        assert!(c.min_rank() <= c.max_rank(), "{}", key.0);
        assert!(c.max_rank() <= 16, "{}", key.0);
    }
}

#[test]
fn array_layout_keys_are_unlisted_on_every_stub_device() {
    let keys: Vec<_> = XLIMIT_VALUE_KEYS
        .iter()
        .filter(|k| k.0.starts_with("xlimit:array_layout_"))
        .collect();
    assert_eq!(keys.len(), 17);
    let mut devices = 0;
    for backend in backends() {
        for profile in profiles() {
            let d = stub(backend, profile);
            for key in &keys {
                assert_eq!(
                    d.query_value(**key),
                    UNLISTED_LIMIT_VALUE_QUERY,
                    "{backend:?} {profile:?} {key:?}"
                );
            }
            devices += 1;
        }
    }
    assert_eq!(devices, 15);
}
