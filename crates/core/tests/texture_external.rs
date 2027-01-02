//! 試験用の device の外部テクスチャの作成と破棄（TASK-373）。公開のパスだけを使う。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TextureAspect, TextureDescriptor,
    TextureDimension, TextureExtent, TextureHandle, TextureOps, TextureUsage, TextureView,
    TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;

const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;
const R: TextureFormat = TextureFormat::R8Unorm;
const RG: TextureFormat = TextureFormat::Rg8Unorm;

fn device() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn descriptor(format: TextureFormat) -> TextureDescriptor<'static> {
    TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        format,
        TextureUsage::TEXTURE_BINDING,
    )
}

fn texture(ops: &dyn TextureOps, format: TextureFormat) -> TextureHandle {
    ops.create_texture(&descriptor(format)).expect("texture")
}

fn view<'t>(ops: &dyn TextureOps, texture: &'t TextureHandle) -> TextureView<'t> {
    ops.create_view(texture, &TextureViewDescriptor::new())
        .expect("view")
}

/// `source` を元と名乗る、`like` と同じ番号の view の値。
fn forged<'t>(like: &TextureView<'_>, source: &'t TextureHandle) -> TextureView<'t> {
    TextureView::__backend_new(
        source,
        like.__backend_generation(),
        like.__backend_id(),
        like.__backend_device_id(),
    )
}

fn external_desc(format: ExternalTextureFormat) -> ExternalTextureDescriptor<'static> {
    ExternalTextureDescriptor::new(format)
}

fn create<'v>(
    ops: &dyn TextureOps,
    format: ExternalTextureFormat,
    planes: &[&'v TextureView<'v>],
) -> Result<u64, ContractError> {
    let external = ops.create_external_texture(&external_desc(format), planes)?;
    let id = external.__backend_id();
    ops.destroy_external_texture(external);
    Ok(id)
}

fn invalid(result: Result<u64, ContractError>) -> String {
    match result {
        Err(ContractError::InvalidArgument(s)) => s,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn each_format_is_created_from_matching_planes() {
    let device = device();
    let ops = device.textures().expect("textures");
    let (rgba, r, rg) = (texture(ops, RGBA), texture(ops, R), texture(ops, RG));
    let (rgba, r, rg) = (view(ops, &rgba), view(ops, &r), view(ops, &rg));
    use ExternalTextureFormat as E;
    assert_eq!(create(ops, E::Rgba, &[&rgba]), Ok(1));
    assert_eq!(create(ops, E::Nv12, &[&r, &rg]), Ok(2));
    assert_eq!(create(ops, E::Yu12, &[&r, &r, &r]), Ok(3));
}

#[test]
fn nv12_plane_views_of_one_texture_are_accepted() {
    let device = device();
    let ops = device.textures().expect("textures");
    let nv12 = texture(ops, TextureFormat::NV12);
    let plane = |aspect| {
        let mut desc = TextureViewDescriptor::new();
        desc.aspect = aspect;
        ops.create_view(&nv12, &desc).expect("plane view")
    };
    let (y, uv) = (plane(TextureAspect::Plane0), plane(TextureAspect::Plane1));
    assert_eq!(create(ops, ExternalTextureFormat::Nv12, &[&y, &uv]), Ok(1));
}

#[test]
fn each_unfit_plane_is_refused_without_taking_a_number() {
    let device = device();
    let ops = device.textures().expect("textures");
    let good = texture(ops, RGBA);
    let good = view(ops, &good);

    let mut multisampled = descriptor(RGBA);
    multisampled.sample_count = 4;
    let mut array = descriptor(RGBA);
    array.size.depth_or_array_layers = 2;
    let mut copy_only = descriptor(RGBA);
    copy_only.usage = TextureUsage::COPY_DST;
    let float = "external texture plane 0 must have a filterable float format";
    let cases = [
        (
            multisampled,
            "external texture plane 0 must be single-sampled",
        ),
        (array, "external texture plane 0 must be two-dimensional"),
        (
            descriptor(RG),
            "external texture plane 0 has the wrong number of components",
        ),
        (descriptor(TextureFormat::Rgba8Uint), float),
        (descriptor(TextureFormat::Depth32Float), float),
        (
            copy_only,
            "external texture plane 0 requires texture binding usage",
        ),
    ];
    for (desc, message) in cases {
        let source = ops.create_texture(&desc).expect("texture");
        let bad = view(ops, &source);
        let result = create(ops, ExternalTextureFormat::Rgba, &[&bad]);
        assert_eq!(invalid(result), message);
    }
    assert_eq!(
        invalid(create(ops, ExternalTextureFormat::Rgba, &[&good, &good])),
        "external texture format needs 1 planes, got 2"
    );
    assert_eq!(create(ops, ExternalTextureFormat::Rgba, &[&good]), Ok(1));
}

#[test]
fn device_mismatch_and_descriptor_errors_come_first() {
    let (here, there) = (device(), device());
    let ops = here.textures().expect("textures");
    let other = there.textures().expect("textures");
    let foreign = texture(other, RGBA);
    let foreign = view(other, &foreign);
    let wrong = texture(ops, RG);
    let wrong = view(ops, &wrong);
    let mut desc = external_desc(ExternalTextureFormat::Rgba);
    desc.width = 1;

    assert_eq!(
        ops.create_external_texture(&desc, &[&foreign]).map(drop),
        Err(ContractError::DeviceMismatch)
    );
    // view が自 device を名乗っても、元が別の device なら同じ。
    let claimed = TextureView::__backend_new(
        foreign.texture(),
        wrong.__backend_generation(),
        wrong.__backend_id(),
        wrong.__backend_device_id(),
    );
    assert_eq!(
        ops.create_external_texture(&desc, &[&claimed]).map(drop),
        Err(ContractError::DeviceMismatch)
    );
    assert_eq!(
        ops.create_external_texture(&desc, &[&wrong]).map(drop),
        Err(ContractError::InvalidArgument(
            "external texture width and height must be both zero or both non-zero".to_string()
        ))
    );
}

#[test]
fn views_that_are_not_live_are_refused() {
    let device = device();
    let ops = device.textures().expect("textures");
    let (first, second) = (texture(ops, RGBA), texture(ops, RGBA));
    let gone_source = texture(ops, RGBA);
    let rgba = ExternalTextureFormat::Rgba;
    let not_live = "texture view is not live";

    let destroyed = view(ops, &first);
    let stale = forged(&destroyed, &first);
    ops.destroy_view(destroyed);
    assert_eq!(invalid(create(ops, rgba, &[&stale])), not_live);

    let orphan = view(ops, &gone_source);
    let numbers = (
        orphan.__backend_generation(),
        orphan.__backend_id(),
        orphan.__backend_device_id(),
    );
    let claim = TextureHandle::__backend_new(
        gone_source.__backend_generation(),
        gone_source.__backend_id(),
        gone_source.__backend_device_id(),
        &descriptor(RGBA),
    );
    ops.destroy_texture(gone_source);
    let orphan = TextureView::__backend_new(&claim, numbers.0, numbers.1, numbers.2);
    assert_eq!(invalid(create(ops, rgba, &[&orphan])), not_live);

    let live = view(ops, &first);
    let unknown = TextureView::__backend_new(
        &first,
        live.__backend_generation(),
        live.__backend_id() + 100,
        live.__backend_device_id(),
    );
    assert_eq!(invalid(create(ops, rgba, &[&unknown])), not_live);
    let other_source = forged(&live, &second);
    assert_eq!(invalid(create(ops, rgba, &[&other_source])), not_live);
    // view と元のテクスチャの世代は、どちらか一方だけが違っても断る。
    let old_view = TextureView::__backend_new(
        &first,
        live.__backend_generation() + 1,
        live.__backend_id(),
        live.__backend_device_id(),
    );
    assert_eq!(invalid(create(ops, rgba, &[&old_view])), not_live);
    let old_handle = TextureHandle::__backend_new(
        first.__backend_generation() + 1,
        first.__backend_id(),
        first.__backend_device_id(),
        &descriptor(RGBA),
    );
    let old_source = forged(&live, &old_handle);
    assert_eq!(invalid(create(ops, rgba, &[&old_source])), not_live);
    // 表の照らしは、記述子の値の照らしより先。
    let mut bad_desc = external_desc(rgba);
    bad_desc.width = 1;
    assert_eq!(
        ops.create_external_texture(&bad_desc, &[&unknown])
            .map(drop),
        Err(ContractError::InvalidArgument(not_live.to_string()))
    );
    assert_eq!(create(ops, rgba, &[&live]), Ok(1));
}

#[test]
fn the_record_made_at_creation_decides_not_the_handle() {
    let device = device();
    let ops = device.textures().expect("textures");
    let rgba = ExternalTextureFormat::Rgba;
    let lie = |real: &TextureHandle, desc: &TextureDescriptor<'_>| {
        TextureHandle::__backend_new(
            real.__backend_generation(),
            real.__backend_id(),
            real.__backend_device_id(),
            desc,
        )
    };

    let mut unfit = descriptor(RGBA);
    unfit.usage = TextureUsage::COPY_DST;
    unfit.sample_count = 4;
    let bad = ops.create_texture(&unfit).expect("texture");
    let bad_view = view(ops, &bad);
    let claims_good = lie(&bad, &descriptor(RGBA));
    let disguised = forged(&bad_view, &claims_good);
    assert_eq!(
        invalid(create(ops, rgba, &[&disguised])),
        "external texture plane 0 must be single-sampled"
    );

    let good = texture(ops, RGBA);
    let good_view = view(ops, &good);
    let claims_bad = lie(&good, &unfit);
    let disguised = forged(&good_view, &claims_bad);
    assert_eq!(create(ops, rgba, &[&disguised]), Ok(1));
}

#[test]
fn destroying_keeps_the_plane_view_and_texture() {
    let device = device();
    let ops = device.textures().expect("textures");
    let source = texture(ops, RGBA);
    let plane = view(ops, &source);
    assert_eq!(create(ops, ExternalTextureFormat::Rgba, &[&plane]), Ok(1));
    assert_eq!(create(ops, ExternalTextureFormat::Rgba, &[&plane]), Ok(2));
    ops.destroy_view(plane);
    ops.destroy_texture(source);
}
