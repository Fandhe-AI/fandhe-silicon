//! Vulkan の背後実装のテクスチャの作成と、handle の 9 つの問い合わせの確認（TASK-400 のポインタ）。
//!
//! `textures()` の口と作成の鍵の値、作ったテクスチャの問い合わせが記述子の値を返すこと、受けない記述子が
//! 識別子を使わずに拒まれること、模擬のロストの後の作成の拒否を、公開の口だけで確かめる。
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。
//! 実効の版が 1.3 以上の device が前提で、1.3 未満では `textures()` が `None` になり試験は落ちる。
//! `Profile::Graphics` の request には feature `graphics` が要るので、流すときは足す。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityLevel,
    CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::feature_key::FEATURE_EXTERNAL_TEXTURE;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TEXTURE_MULTISAMPLE,
    TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT, TextureDescriptor, TextureDimension,
    TextureExtent, TextureHandle, TextureOps, TextureUsage, TextureView, TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_key as keys;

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

/// `create_texture` が返す `Unsupported`。
fn unsupported() -> Option<ContractError> {
    Some(ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Vulkan,
    })
}

/// 深度・ステンシルの 3 形式（`Stencil8`・`Depth24Plus`・`Depth24PlusStencil8`）と形式の鍵の組。
/// どれも device が `open_device` で選んだ形式があるときだけ作れる。
const SELECTABLE_DEPTH: [(TextureFormat, FeatureId); 3] = [
    (TextureFormat::Stencil8, keys::TEXFORMAT_STENCIL8),
    (TextureFormat::Depth24Plus, keys::TEXFORMAT_DEPTH24_PLUS),
    (
        TextureFormat::Depth24PlusStencil8,
        keys::TEXFORMAT_DEPTH24_PLUS_STENCIL8,
    ),
];

/// 形式の鍵の問合せが `S2` なら作れる（`true`）、`Unsupported` なら作れない（`false`）。
/// どちらでもない値は、選びの記録と問合せの読みが食い違っているので落とす。
fn depth_is_selected(device: &dyn Device, format: TextureFormat) -> bool {
    let key = match SELECTABLE_DEPTH.iter().find(|&&(f, _)| f == format) {
        Some(&(_, key)) => key,
        None => panic!("{format:?} is not a selectable depth-stencil format"),
    };
    match device.query_ex(key).level {
        CapabilityLevel::S2 => true,
        CapabilityLevel::Unsupported => false,
        other => panic!("{format:?} unexpected level {other:?}"),
    }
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

/// 描画先の用途・一時的な描画先の用途・マルチサンプルの 3 つの鍵の答えと、その形のテクスチャを作れるかが、どちらのプロファイルでも揃う。
#[test]
#[ignore = "requires a Vulkan device"]
fn texture_kind_keys_agree_with_what_create_texture_makes() {
    let rt = TextureUsage::RENDER_ATTACHMENT;
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        let ops = textures(device.as_ref());
        for (key, usage, samples, expected) in [
            (TEXTURE_RENDER_ATTACHMENT, rt, 1, CapabilityLevel::S2),
            (
                TEXTURE_TRANSIENT_ATTACHMENT,
                rt | TextureUsage::TRANSIENT_ATTACHMENT,
                1,
                CapabilityLevel::Unsupported,
            ),
            (TEXTURE_MULTISAMPLE, rt, 4, CapabilityLevel::S2),
        ] {
            assert_eq!(device.query(key), expected, "{profile:?} {key:?}");
            let d = desc(
                TextureDimension::D2,
                (8, 8, 1),
                1,
                samples,
                TextureFormat::Rgba8Unorm,
                usage,
            );
            let made = ops.create_texture(&d);
            assert_eq!(
                made.is_ok(),
                expected == CapabilityLevel::S2,
                "{profile:?} {key:?}"
            );
            if let Ok(handle) = made {
                assert_queries(&handle, &d);
                ops.destroy_texture(handle);
            }
        }
    }
}

/// 2 つのプロファイルで `textures()` が `Some` で、作成の鍵が S2 になる。
/// `Profile::Graphics` の request には feature `graphics` が要る。
#[test]
#[ignore = "requires a Vulkan device"]
fn both_profiles_have_textures_and_answer_s2_for_the_create_texture_key() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = new_device(profile);
        assert!(device.textures().is_some(), "{profile:?}");
        assert_eq!(
            device.query_ex(API_DEVICE_CREATE_TEXTURE),
            CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: None,
            },
            "{profile:?}"
        );
        assert_eq!(
            device.query(API_DEVICE_CREATE_TEXTURE),
            CapabilityLevel::S2,
            "{profile:?}"
        );
        assert_eq!(
            device.query_ex(API_DEVICE_CREATE_SAMPLER),
            CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: None,
            },
            "{profile:?}"
        );
    }
}

/// 模擬のロストの後の作成は `DeviceLost` で、ロストの前の handle の問い合わせは変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn creation_after_a_simulated_loss_is_device_lost() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let d = d2(
        (8, 8, 1),
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING,
    );
    let before = match ops.create_texture(&d) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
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

/// 形式の表にある形式は 2 次元で作れるか `Unsupported`、表に無い形式は `Unsupported`。
/// 深度・ステンシルの 3 形式は形式の鍵の問合せ（`S2` か `Unsupported`）と作成の結果が一致する。
#[test]
#[ignore = "requires a Vulkan device"]
fn formats_in_the_table_create_a_2d_texture_and_others_are_unsupported() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let usage = TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC | TextureUsage::COPY_DST;
    let selectable: Vec<TextureFormat> = SELECTABLE_DEPTH.iter().map(|&(f, _)| f).collect();
    let (mut inside, mut created) = (0, 0);
    for &format in TextureFormat::all() {
        if selectable.contains(&format) {
            // 選びの記録にあれば作れて問い合わせが一致し、無ければ下位を呼ばずに `Unsupported`。
            let d = d2((4, 4, 1), format, TextureUsage::RENDER_ATTACHMENT);
            let result = ops.create_texture(&d);
            if depth_is_selected(device.as_ref(), format) {
                match result {
                    Ok(handle) => {
                        assert_queries(&handle, &d);
                        ops.destroy_texture(handle);
                    }
                    Err(e) => panic!("{format:?} is selected but not created: {e:?}"),
                }
            } else {
                assert_eq!(result.err(), unsupported(), "{format:?}");
            }
            continue;
        }
        let (w, h) = format.block_dimensions();
        let d = d2((w * 4, h * 4, 1), format, usage);
        let result = ops.create_texture(&d);
        if format.required_feature().is_none() {
            inside += 1;
            match result {
                Ok(handle) => {
                    created += 1;
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => assert_eq!(Some(e), unsupported(), "{format:?}"),
            }
        } else {
            assert_eq!(result.err(), unsupported(), "{format:?}");
        }
    }
    assert_eq!(inside, 39);
    assert!(created >= 1);
    let rgba = d2((4, 4, 1), TextureFormat::Rgba8Unorm, usage);
    match ops.create_texture(&rgba) {
        Ok(handle) => ops.destroy_texture(handle),
        Err(e) => panic!("Rgba8Unorm must be created: {e:?}"),
    }
}

/// 次元・層・mip・サンプル数の種類ごとに作り、9 つの問い合わせと識別子を照らす。
#[test]
#[ignore = "requires a Vulkan device"]
fn queries_return_the_creation_values_for_every_kind() {
    let device = new_device(Profile::ComputeOnly);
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
        desc(
            TextureDimension::D2,
            (64, 32, 1),
            7,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
        ),
        desc(
            TextureDimension::D2,
            (16, 16, 6),
            1,
            1,
            TextureFormat::R32Float,
            TextureUsage::STORAGE_BINDING | TextureUsage::COPY_SRC,
        ),
        desc(
            TextureDimension::D2,
            (64, 64, 1),
            1,
            4,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_ATTACHMENT,
        ),
        desc(
            TextureDimension::D3,
            (16, 8, 4),
            3,
            1,
            TextureFormat::Rgba16Float,
            TextureUsage::TEXTURE_BINDING,
        ),
        desc(
            TextureDimension::D2,
            (128, 128, 1),
            1,
            1,
            TextureFormat::Depth16Unorm,
            TextureUsage::RENDER_ATTACHMENT,
        ),
    ];
    let buffer = match device.memory().allocate(16, BufferUsage::STORAGE) {
        Ok(b) => b,
        Err(e) => panic!("allocate must succeed: {e:?}"),
    };
    for (i, d) in cases.iter().enumerate() {
        let handle = match ops.create_texture(d) {
            Ok(h) => h,
            Err(e) => panic!("create_texture must succeed for {d:?}: {e:?}"),
        };
        assert_queries(&handle, d);
        assert_eq!(handle.__backend_id(), i as u64 + 1, "{d:?}");
        assert_eq!(handle.__backend_device_id(), buffer.__backend_device_id());
        assert_eq!(handle.__backend_generation(), buffer.__backend_generation());
        assert_eq!(
            ops.create_view(&handle, &TextureViewDescriptor::new())
                .err(),
            Some(ContractError::Unsupported {
                op: "create_view",
                backend: BackendKind::Vulkan,
            })
        );
        let plane = TextureView::__backend_new(&handle, 1, 1, 1);
        let external = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        let refused = ops.create_external_texture(&external, &[&plane]).err();
        assert_eq!(
            refused,
            Some(ContractError::Unsupported {
                op: "create_external_texture",
                backend: BackendKind::Vulkan,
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

/// 受けない記述子は識別子を使わずに拒まれる。
#[test]
#[ignore = "requires a Vulkan device"]
fn rejected_descriptors_do_not_use_an_identifier() {
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let bind = TextureUsage::TEXTURE_BINDING;
    let rt = TextureUsage::RENDER_ATTACHMENT;
    let rgba = TextureFormat::Rgba8Unorm;
    let sampled = |size, samples| desc(TextureDimension::D2, size, 1, samples, rgba, rt);
    let srgb = [TextureFormat::Rgba8UnormSrgb];
    let mut srgb_view = d2((8, 8, 1), rgba, bind);
    srgb_view.view_formats = &srgb;
    for d in [
        d2((8, 8, 1), rgba, TextureUsage::TRANSIENT_ATTACHMENT | rt),
        d2(
            (8, 8, 1),
            TextureFormat::R32Uint,
            TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC,
        ),
        srgb_view,
        sampled((8, 8, 1), 8),
        sampled((8, 8, 2), 4),
    ] {
        assert_eq!(ops.create_texture(&d).err(), unsupported(), "{d:?}");
    }
    // 選びの記録に形式が無い深度・ステンシルの形式は拒まれる。あるときの作成は形式の表の試験が確かめる。
    for &(format, _) in &SELECTABLE_DEPTH {
        if !depth_is_selected(device.as_ref(), format) {
            let d = d2((8, 8, 1), format, TextureUsage::RENDER_ATTACHMENT);
            assert_eq!(ops.create_texture(&d).err(), unsupported(), "{d:?}");
        }
    }
    let too_wide = match device.limits().max_texture_size.checked_add(1) {
        Some(w) => w,
        None => panic!("max_texture_size must leave room for one more"),
    };
    for d in [
        d2((8, 8, 1), rgba, TextureUsage::empty()),
        d2((too_wide, 1, 1), rgba, bind),
        d2((8, 8, u32::MAX), rgba, bind),
    ] {
        assert!(
            matches!(
                ops.create_texture(&d),
                Err(ContractError::InvalidArgument(_))
            ),
            "{d:?}"
        );
    }
    let ok = d2((8, 8, 1), rgba, bind);
    let first = match ops.create_texture(&ok) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    assert_eq!(first.__backend_id(), 1);
    ops.destroy_texture(first);
    let second = match ops.create_texture(&ok) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    assert_eq!(second.__backend_id(), 2);
    ops.destroy_texture(second);
}
