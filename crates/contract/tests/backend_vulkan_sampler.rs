//! Vulkan の背後実装のサンプラーの作成の確認（TASK-404 のポインタ）。
//!
//! 作成の鍵の値、既定の記述子での作成、模擬のロストの後の拒否、拒まれる記述子が識別子を使わないこと、
//! 数の上限での止まり方を、公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 実効の版が 1.3 以上の device が前提で、1.3 未満では `textures()` が `None` になり試験は落ちる。
//! `Profile::Graphics` の request には feature `graphics` が要るので、流すときは足す。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityLevel,
    CapabilityQuery,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::downlevel_key::{
    DOWNLEVEL_ANISOTROPIC_FILTERING, DOWNLEVEL_COMPARISON_SAMPLERS,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::sampler::{
    AddressMode, CompareFunction, FilterMode, MipmapFilterMode, SamplerBorderColor,
    SamplerDescriptor,
};
use fandhe_silicon_core::texture::TextureOps;

/// 上限の試験が確保してよい sampler の数の予算。device の上限がこれより大きいときは試験を見送り、等しいときは次の 1 回で拒否を確かめる。
const SAMPLER_BUDGET: u32 = 65_536;

/// 指定のプロファイルで device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device(profile: Profile) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// `textures()` の口。無ければ落とす。
fn textures(device: &dyn Device) -> &dyn TextureOps {
    match device.textures() {
        Some(ops) => ops,
        None => panic!("textures() must be Some"),
    }
}

/// 既定の記述子を `change` で書き換えた記述子を作る。
fn with(change: impl FnOnce(&mut SamplerDescriptor<'static>)) -> SamplerDescriptor<'static> {
    let mut d = SamplerDescriptor::default();
    change(&mut d);
    d
}

/// 3 つのフィルタを `Linear` にする。
fn all_linear(d: &mut SamplerDescriptor<'static>) {
    d.mag_filter = FilterMode::Linear;
    d.min_filter = FilterMode::Linear;
    d.mipmap_filter = MipmapFilterMode::Linear;
}

/// 既定の記述子で作り、識別子が `expected_id` であることを確かめる。
fn create_default_expecting(ops: &dyn TextureOps, expected_id: u64) {
    match ops.create_sampler(&SamplerDescriptor::default()) {
        Ok(h) => assert_eq!(h.__backend_id(), expected_id),
        Err(e) => panic!("create_sampler must succeed: {e:?}"),
    }
}

/// 2 つのプロファイルで `textures()` があり、作成の鍵 2 つが S2 を返す。
/// `Profile::Graphics` の request には feature `graphics` が要る。
#[test]
#[ignore = "requires a Vulkan device"]
fn both_profiles_have_textures_and_answer_s2_for_both_create_keys() {
    let s2 = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: None,
    };
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert!(device.textures().is_some(), "{profile:?}");
        assert_eq!(
            device.query_ex(API_DEVICE_CREATE_TEXTURE),
            s2,
            "{profile:?}"
        );
        assert_eq!(
            device.query_ex(API_DEVICE_CREATE_SAMPLER),
            s2,
            "{profile:?}"
        );
        assert_eq!(
            device.query(API_DEVICE_CREATE_SAMPLER),
            CapabilityLevel::S2,
            "{profile:?}"
        );
    }
}

/// 既定の記述子で作れ、識別子は 1 で、device の識別子と世代がバッファと等しい。
#[test]
#[ignore = "requires a Vulkan device"]
fn default_descriptor_creates_a_sampler_on_the_same_device() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let buffer = match device.memory().allocate(16, BufferUsage::STORAGE) {
        Ok(b) => b,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    let handle = match ops.create_sampler(&SamplerDescriptor::default()) {
        Ok(h) => h,
        Err(e) => panic!("create_sampler must succeed: {e:?}"),
    };
    assert_eq!(handle.__backend_id(), 1);
    assert_eq!(handle.__backend_device_id(), buffer.__backend_device_id());
    assert_eq!(handle.__backend_generation(), buffer.__backend_generation());
    device.memory().free(buffer);
}

/// 模擬のロストの後の作成は、device の世代の `DeviceLost` で拒まれる。
#[test]
#[ignore = "requires a Vulkan device"]
fn creation_after_a_simulated_loss_is_device_lost() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    create_default_expecting(ops, 1);
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    match ops.create_sampler(&SamplerDescriptor::default()) {
        Err(ContractError::DeviceLost { generation }) => {
            assert_eq!(generation, device.generation());
        }
        other => panic!("expected DeviceLost, got {other:?}"),
    }
}

/// 拒まれる記述子はそれぞれの値を返し、識別子を使わない。
#[test]
#[ignore = "requires a Vulkan device"]
fn rejected_descriptors_return_their_errors_without_skipping_an_identifier() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    create_default_expecting(ops, 1);

    let invalid = [
        ("lod_min_clamp", with(|d| d.lod_min_clamp = f32::NAN)),
        ("lod_max_clamp", with(|d| d.lod_max_clamp = f32::INFINITY)),
        ("lod_min_clamp", with(|d| d.lod_min_clamp = -1.0)),
        (
            "lod_max_clamp",
            with(|d| {
                d.lod_min_clamp = 4.0;
                d.lod_max_clamp = 2.0;
            }),
        ),
        ("anisotropy_clamp", with(|d| d.anisotropy_clamp = 0)),
        ("anisotropy_clamp", with(|d| d.anisotropy_clamp = 17)),
        ("anisotropy_clamp", with(|d| d.anisotropy_clamp = 4)),
    ];
    for (field, d) in &invalid {
        match ops.create_sampler(d) {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.contains(field), "{m} should name {field}");
            }
            other => panic!("expected InvalidArgument for {d:?}, got {other:?}"),
        }
    }

    let insufficient = [
        (
            FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
            with(|d| d.address_mode_u = AddressMode::ClampToBorder),
        ),
        (
            FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
            with(|d| {
                d.address_mode_u = AddressMode::ClampToBorder;
                d.border_color = Some(SamplerBorderColor::Zero);
            }),
        ),
        (
            DOWNLEVEL_ANISOTROPIC_FILTERING,
            with(|d| {
                all_linear(d);
                d.anisotropy_clamp = 2;
            }),
        ),
        (
            DOWNLEVEL_COMPARISON_SAMPLERS,
            with(|d| d.compare = Some(CompareFunction::Less)),
        ),
    ];
    for (feature, d) in &insufficient {
        match ops.create_sampler(d) {
            Err(ContractError::CapabilityInsufficient {
                feature: f,
                required,
                actual,
            }) => {
                assert_eq!(f, *feature, "{d:?}");
                assert_eq!(required, CapabilityLevel::S1, "{d:?}");
                assert_eq!(actual, device.query(*feature), "{d:?}");
            }
            other => panic!("expected CapabilityInsufficient for {d:?}, got {other:?}"),
        }
    }

    create_default_expecting(ops, 2);
}

/// 作れた数がちょうど上限で、上限の後は同じ `CapacityExceeded` を返し続ける。
/// 上限が `SAMPLER_BUDGET` と等しい device では、予算の数だけ作った次の 1 回で拒否を確かめ、
/// 上限が `SAMPLER_BUDGET` を超える device では、確保しきらずに見送る。
#[test]
#[ignore = "requires a Vulkan device"]
fn creation_stops_at_exactly_the_sampler_allocation_limit() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let desc = SamplerDescriptor::default();
    let mut handles = Vec::new();
    let mut stopped = None;
    for _ in 0..SAMPLER_BUDGET {
        match ops.create_sampler(&desc) {
            Ok(h) => handles.push(h),
            Err(ContractError::CapacityExceeded {
                op,
                backend,
                capacity,
            }) => {
                assert_eq!(op, "create_sampler");
                assert_eq!(backend, BackendKind::Vulkan);
                stopped = Some(capacity);
                break;
            }
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    if stopped.is_none() {
        // 予算ちょうどの数だけ作れた。上限が予算と等しければ次の 1 回が拒まれるので、その 1 回で確かめる。
        match ops.create_sampler(&desc) {
            Err(ContractError::CapacityExceeded {
                op,
                backend,
                capacity,
            }) => {
                assert_eq!(op, "create_sampler");
                assert_eq!(backend, BackendKind::Vulkan);
                stopped = Some(capacity);
            }
            Ok(h) => handles.push(h),
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }
    let Some(capacity) = stopped else {
        // 上限が予算より大きい device では境界を確かめられないので見送る（失敗にしない）。
        eprintln!(
            "skipped: the sampler allocation limit exceeds the test budget ({SAMPLER_BUDGET})"
        );
        return;
    };
    assert!(capacity >= 1);
    assert_eq!(handles.len(), capacity as usize);
    match ops.create_sampler(&desc) {
        Err(ContractError::CapacityExceeded { capacity: c, .. }) => assert_eq!(c, capacity),
        other => panic!("expected CapacityExceeded again, got {other:?}"),
    }
}
