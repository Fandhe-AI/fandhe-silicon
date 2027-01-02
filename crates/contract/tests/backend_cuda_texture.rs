//! CUDA の背後実装のテクスチャの作成と、handle の 9 つの問い合わせの確認（TASK-409 のポインタ）。
//!
//! `textures()` の口と作成の鍵の値、作ったテクスチャの問い合わせが記述子の値を返すこと、作らない形が
//! 識別子を使わずに拒まれること、模擬のロストの後の作成の拒否を、公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityLevel,
    CapabilityQuery,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::feature_key::FEATURE_EXTERNAL_TEXTURE;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TextureDescriptor, TextureDimension,
    TextureExtent, TextureHandle, TextureOps, TextureUsage, TextureView, TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;

/// 計算専用の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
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

/// `create_texture` が返す `Unsupported`。
fn unsupported() -> Option<ContractError> {
    Some(ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Cuda,
    })
}

/// 記述子を作る。mip の段数・サンプル数は引数の値にする。
fn desc(
    dimension: TextureDimension,
    size: (u32, u32, u32),
    mip_level_count: u32,
    sample_count: u32,
    format: TextureFormat,
    usage: TextureUsage,
) -> TextureDescriptor<'static> {
    let mut d = TextureDescriptor::new(
        dimension,
        TextureExtent {
            width: size.0,
            height: size.1,
            depth_or_array_layers: size.2,
        },
        format,
        usage,
    );
    d.mip_level_count = mip_level_count;
    d.sample_count = sample_count;
    d
}

/// 2 次元・mip 1・サンプル 1 の記述子を作る。
fn d2(
    size: (u32, u32, u32),
    format: TextureFormat,
    usage: TextureUsage,
) -> TextureDescriptor<'static> {
    desc(TextureDimension::D2, size, 1, 1, format, usage)
}

/// 作成が成功することを求めて handle を返す。
fn create(ops: &dyn TextureOps, d: &TextureDescriptor<'_>) -> TextureHandle {
    match ops.create_texture(d) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed for {d:?}: {e:?}"),
    }
}

/// handle の 9 つの問い合わせが記述子の値と等しいことを照らす。
fn assert_queries(handle: &TextureHandle, d: &TextureDescriptor<'_>) {
    assert_eq!(handle.size(), d.size, "{d:?}");
    assert_eq!(handle.width(), d.size.width, "{d:?}");
    assert_eq!(handle.height(), d.size.height, "{d:?}");
    assert_eq!(
        handle.depth_or_array_layers(),
        d.size.depth_or_array_layers,
        "{d:?}"
    );
    assert_eq!(handle.mip_level_count(), d.mip_level_count, "{d:?}");
    assert_eq!(handle.sample_count(), d.sample_count, "{d:?}");
    assert_eq!(handle.dimension(), d.dimension, "{d:?}");
    assert_eq!(handle.format(), d.format, "{d:?}");
    assert_eq!(handle.usage(), d.usage, "{d:?}");
}

/// `textures()` が `Some` で、作成の鍵が S2、サンプラーの鍵が表に無い行の値になる。
#[test]
#[ignore = "requires a CUDA device"]
fn compute_only_device_has_textures_and_answers_the_create_texture_key() {
    let device = new_device();
    assert!(device.textures().is_some());
    #[cfg(feature = "graphics")]
    assert!(device.graphics().is_none());
    assert_eq!(
        device.query_ex(API_DEVICE_CREATE_TEXTURE),
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        }
    );
    assert_eq!(device.query(API_DEVICE_CREATE_TEXTURE), CapabilityLevel::S2);
    assert_eq!(
        device.query_ex(API_DEVICE_CREATE_SAMPLER),
        UNLISTED_FEATURE_QUERY
    );
}

/// 模擬のロストの後の作成は `DeviceLost` で、ロストの前の handle の問い合わせは変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn creation_after_a_simulated_loss_is_device_lost() {
    let device = new_device();
    let ops = textures(device.as_ref());
    let d = d2(
        (8, 8, 1),
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING,
    );
    let before = create(ops, &d);
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    assert_eq!(
        ops.create_texture(&d).err(),
        Some(ContractError::DeviceLost {
            generation: device.generation()
        })
    );
    assert_queries(&before, &d);
    ops.destroy_texture(before);
}

/// 作る 30 形式で 2 次元のテクスチャを作り、9 つの問い合わせを照らす。
#[test]
#[ignore = "requires a CUDA device"]
fn the_thirty_formats_create_a_2d_texture_and_answer_the_queries() {
    use TextureFormat as F;
    let formats = [
        F::R8Unorm,
        F::R8Snorm,
        F::R8Uint,
        F::R8Sint,
        F::Rg8Unorm,
        F::Rg8Snorm,
        F::Rg8Uint,
        F::Rg8Sint,
        F::Rgba8Unorm,
        F::Rgba8Snorm,
        F::Rgba8Uint,
        F::Rgba8Sint,
        F::R16Uint,
        F::R16Sint,
        F::R16Float,
        F::Rg16Uint,
        F::Rg16Sint,
        F::Rg16Float,
        F::Rgba16Uint,
        F::Rgba16Sint,
        F::Rgba16Float,
        F::R32Uint,
        F::R32Sint,
        F::R32Float,
        F::Rg32Uint,
        F::Rg32Sint,
        F::Rg32Float,
        F::Rgba32Uint,
        F::Rgba32Sint,
        F::Rgba32Float,
    ];
    assert_eq!(formats.len(), 30);
    let device = new_device();
    let ops = textures(device.as_ref());
    let usage = TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC | TextureUsage::COPY_DST;
    for format in formats {
        let d = d2((16, 16, 1), format, usage);
        let handle = create(ops, &d);
        assert_queries(&handle, &d);
        ops.destroy_texture(handle);
    }
}

/// 次元・層ごとに作り、9 つの問い合わせと識別子を照らす。
#[test]
#[ignore = "requires a CUDA device"]
fn queries_return_the_creation_values_for_each_dimension() {
    let device = new_device();
    let ops = textures(device.as_ref());
    let cases = [
        desc(
            TextureDimension::D1,
            (256, 1, 1),
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_DST,
        ),
        d2(
            (16, 16, 6),
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        ),
        desc(
            TextureDimension::D3,
            (16, 8, 4),
            1,
            1,
            TextureFormat::Rgba16Float,
            TextureUsage::TEXTURE_BINDING,
        ),
        d2(
            (32, 32, 1),
            TextureFormat::R32Float,
            TextureUsage::STORAGE_BINDING | TextureUsage::COPY_SRC,
        ),
        desc(
            TextureDimension::D3,
            (8, 8, 8),
            1,
            1,
            TextureFormat::R32Uint,
            TextureUsage::STORAGE_BINDING,
        ),
    ];
    let buffer = match device.memory().allocate(16, BufferUsage::STORAGE) {
        Ok(b) => b,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    for (i, d) in cases.iter().enumerate() {
        let handle = create(ops, d);
        assert_queries(&handle, d);
        assert_eq!(handle.__backend_id(), i as u64 + 1, "{d:?}");
        assert_eq!(handle.__backend_device_id(), buffer.__backend_device_id());
        assert_eq!(handle.__backend_generation(), buffer.__backend_generation());
        assert_eq!(
            ops.create_view(&handle, &TextureViewDescriptor::new())
                .err(),
            Some(ContractError::Unsupported {
                op: "create_view",
                backend: BackendKind::Cuda,
            })
        );
        let plane = TextureView::__backend_new(&handle, 1, 1, 1);
        let external = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        let refused = ops.create_external_texture(&external, &[&plane]).err();
        assert_eq!(
            refused,
            Some(ContractError::Unsupported {
                op: "create_external_texture",
                backend: BackendKind::Cuda,
            })
        );
        // 作成を断ることと、鍵が使えないと答えることを突き合わせる（TASK-373）。
        let level = device.query_ex(FEATURE_EXTERNAL_TEXTURE).level;
        assert_eq!(
            matches!(refused, Some(ContractError::Unsupported { .. })),
            matches!(level, CapabilityLevel::S0 | CapabilityLevel::Unsupported),
            "{refused:?} {level:?}"
        );
        ops.destroy_texture(handle);
    }
    device.memory().free(buffer);
}

/// 作らない形は識別子を使わずに拒まれる。
#[test]
#[ignore = "requires a CUDA device"]
fn shapes_that_are_not_created_are_rejected_without_using_an_identifier() {
    use TextureFormat as F;
    let device = new_device();
    let ops = textures(device.as_ref());
    let bind = TextureUsage::TEXTURE_BINDING;
    let rgba = F::Rgba8Unorm;
    let copy_bind = bind | TextureUsage::COPY_DST;
    let mut cases = Vec::new();
    for format in [
        F::Bgra8Unorm,
        F::Bgra8UnormSrgb,
        F::Rgba8UnormSrgb,
        F::Rgb9e5Ufloat,
        F::Rgb10a2Uint,
        F::Rgb10a2Unorm,
        F::Rg11b10Ufloat,
        F::R64Uint,
    ] {
        cases.push(d2((8, 8, 1), format, copy_bind));
    }
    cases.push(d2((8, 8, 1), rgba, TextureUsage::RENDER_ATTACHMENT | bind));
    cases.push(desc(TextureDimension::D2, (8, 8, 1), 2, 1, rgba, bind));
    cases.push(desc(
        TextureDimension::D2,
        (8, 8, 1),
        1,
        4,
        rgba,
        TextureUsage::RENDER_ATTACHMENT,
    ));
    for d in &cases {
        assert_eq!(ops.create_texture(d).err(), unsupported(), "{d:?}");
    }
    let ok = d2((8, 8, 1), rgba, bind);
    let first = create(ops, &ok);
    assert_eq!(first.__backend_id(), 1);
    ops.destroy_texture(first);
    let second = create(ops, &ok);
    assert_eq!(second.__backend_id(), 2);
    ops.destroy_texture(second);
}
