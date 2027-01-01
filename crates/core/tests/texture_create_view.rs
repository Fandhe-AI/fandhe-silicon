//! 試験用の device の `TextureOps` で、view を作る操作を確かめる統合テスト（TASK-372）。
//!
//! 公開のパスだけを使う。`backend` は `BackendKind::Vulkan` に固定する。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage,
    TextureViewDescriptor, TextureViewDimension,
};
use fandhe_silicon_core::texture_format::TextureFormat;

fn device(profile: Profile) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

/// 8x8、層 2、mip 3 の 2 次元のテクスチャの記述子。
fn desc() -> TextureDescriptor<'static> {
    let mut desc = TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 2,
        },
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING,
    );
    desc.mip_level_count = 3;
    desc
}

fn create(ops: &dyn TextureOps, desc: &TextureDescriptor<'_>) -> TextureHandle {
    ops.create_texture(desc).expect("texture")
}

fn view_error(
    ops: &dyn TextureOps,
    texture: &TextureHandle,
    desc: &TextureViewDescriptor,
) -> Option<ContractError> {
    ops.create_view(texture, desc).err()
}

fn assert_invalid(error: Option<ContractError>) {
    assert!(
        matches!(error, Some(ContractError::InvalidArgument(_))),
        "{error:?}"
    );
}

fn view_desc(change: impl FnOnce(&mut TextureViewDescriptor)) -> TextureViewDescriptor {
    let mut desc = TextureViewDescriptor::new();
    change(&mut desc);
    desc
}

// TASK-372
#[test]
fn default_descriptor_views_the_given_texture() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let d = device(profile);
        let ops = d.textures().expect("textures");
        let h = create(ops, &desc());
        let first = ops
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        let second = ops
            .create_view(&h, &TextureViewDescriptor::new())
            .expect("view");
        assert!(std::ptr::eq(first.texture(), &h));
        assert_eq!(first.__backend_device_id(), d.generation());
        assert_eq!(first.__backend_generation(), d.generation());
        assert_ne!(first.__backend_id(), second.__backend_id());
    }
}

// TASK-372
#[test]
fn create_destroy_view_then_texture_through_dyn() {
    let d = device(Profile::Graphics);
    let ops: &dyn TextureOps = d.textures().expect("textures");
    let h = create(ops, &desc());
    let v = ops
        .create_view(&h, &TextureViewDescriptor::new())
        .expect("view");
    ops.destroy_view(v);
    ops.destroy_texture(h);
}

// TASK-372
#[test]
fn a_descriptor_that_does_not_fit_the_texture_is_rejected() {
    let d = device(Profile::ComputeOnly);
    let ops = d.textures().expect("textures");
    let h = create(ops, &desc());
    for view in [
        view_desc(|v| v.base_mip_level = 3),
        view_desc(|v| v.mip_level_count = Some(4)),
        view_desc(|v| v.base_array_layer = 2),
        view_desc(|v| v.array_layer_count = Some(3)),
        view_desc(|v| v.dimension = Some(TextureViewDimension::D3)),
        view_desc(|v| v.usage = Some(TextureUsage::COPY_SRC)),
        view_desc(|v| v.format = Some(TextureFormat::Rgba8UnormSrgb)),
    ] {
        assert_invalid(view_error(ops, &h, &view));
    }
}

// TASK-372
#[test]
fn view_formats_recorded_at_creation_are_accepted() {
    let d = device(Profile::ComputeOnly);
    let ops = d.textures().expect("textures");
    let formats = vec![TextureFormat::Rgba8UnormSrgb];
    let h = {
        let mut with_formats = desc();
        with_formats.view_formats = &formats;
        create(ops, &with_formats)
    };
    drop(formats);
    let view = view_desc(|v| v.format = Some(TextureFormat::Rgba8UnormSrgb));
    assert_eq!(view_error(ops, &h, &view), None);
}

// TASK-372
#[test]
fn a_texture_of_another_device_is_a_device_mismatch() {
    let a = device(Profile::ComputeOnly);
    let b = device(Profile::ComputeOnly);
    let h = create(a.textures().expect("textures"), &desc());
    let error = view_error(
        b.textures().expect("textures"),
        &h,
        &TextureViewDescriptor::new(),
    );
    assert_eq!(error, Some(ContractError::DeviceMismatch));
}

// TASK-372
#[test]
fn a_texture_that_is_not_live_is_rejected() {
    let d = device(Profile::ComputeOnly);
    let ops = d.textures().expect("textures");
    let generation = d.generation();
    let h = create(ops, &desc());
    let id = h.__backend_id();
    let view = TextureViewDescriptor::new();
    let unknown = TextureHandle::__backend_new(generation, id + 100, generation, &desc());
    assert_invalid(view_error(ops, &unknown, &view));
    let stale = TextureHandle::__backend_new(generation + 1, id, generation, &desc());
    assert_invalid(view_error(ops, &stale, &view));
    ops.destroy_texture(h);
    let destroyed = TextureHandle::__backend_new(generation, id, generation, &desc());
    assert_invalid(view_error(ops, &destroyed, &view));
}

// TASK-372
#[test]
fn the_values_recorded_at_creation_decide_not_the_handle() {
    let d = device(Profile::ComputeOnly);
    let ops = d.textures().expect("textures");
    let generation = d.generation();
    let narrow = {
        let mut narrow = desc();
        narrow.mip_level_count = 1;
        narrow
    };
    let third_mip = view_desc(|v| v.base_mip_level = 2);

    let real_narrow = create(ops, &narrow);
    let claims_wide =
        TextureHandle::__backend_new(generation, real_narrow.__backend_id(), generation, &desc());
    assert_invalid(view_error(ops, &claims_wide, &third_mip));

    let real_wide = create(ops, &desc());
    let claims_narrow =
        TextureHandle::__backend_new(generation, real_wide.__backend_id(), generation, &narrow);
    assert_eq!(view_error(ops, &claims_narrow, &third_mip), None);
}

// TASK-372
#[test]
fn a_render_or_storage_view_is_refused_and_takes_no_number() {
    let d = device(Profile::Graphics);
    let ops = d.textures().expect("textures");
    let h = create(ops, &desc());
    let first = ops
        .create_view(&h, &TextureViewDescriptor::new())
        .expect("view");
    for usage in [
        TextureUsage::RENDER_ATTACHMENT,
        TextureUsage::STORAGE_BINDING,
    ] {
        let mut target = desc();
        target.usage = TextureUsage::TEXTURE_BINDING | usage;
        let target = create(ops, &target);
        let error = view_error(ops, &target, &TextureViewDescriptor::new());
        assert!(
            matches!(error, Some(ContractError::CapabilityInsufficient { .. })),
            "{error:?}"
        );
    }
    assert_invalid(view_error(ops, &h, &view_desc(|v| v.base_mip_level = 3)));
    let next = ops
        .create_view(&h, &TextureViewDescriptor::new())
        .expect("view");
    assert_eq!(next.__backend_id(), first.__backend_id() + 1);
}
