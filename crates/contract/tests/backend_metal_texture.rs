//! Metal の背後実装のテクスチャの作成と、handle の 9 つの問い合わせの確認（TASK-385 のポインタ）。
//!
//! `textures()` の口と作成の鍵の値、作ったテクスチャの問い合わせが記述子の値を返すこと、受けない記述子が
//! 識別子を使わずに拒まれること、模擬のロストの後の作成の拒否を確かめる。
//! どの試験も Metal の device に触るので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。
//! どの試験も Apple の GPU family を持つ device（Apple Silicon の Mac）を前提にする。Apple の family の無い
//! device では作成の鍵が `Unsupported` を返すので（`backend_metal` の `create_key_tests` が device 無しで確かめる）、
//! 実機の回はこの前提を満たす機材で流す。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityEvidence,
    CapabilityLevel, CapabilityQuery,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::feature_key::{FEATURE_EXTERNAL_TEXTURE, FEATURE_TEXTURE_ATOMIC};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TEXTURE_MULTISAMPLE,
    TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT, TextureDescriptor, TextureDimension,
    TextureExtent, TextureHandle, TextureOps, TextureUsage, TextureView, TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily};

/// 指定のプロファイルで device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device(profile: Profile) -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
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
#[ignore = "touches the Metal device; run only in a dedicated device session"]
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
                CapabilityLevel::S2,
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

/// 実機の要件: Apple の GPU family を持つ device。family の無い device の `Unsupported` は
/// `backend_metal::create_key_tests` が device 無しで確かめる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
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
            UNLISTED_FEATURE_QUERY,
            "{profile:?}"
        );
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn queries_return_the_creation_values_for_every_kind() {
    let device = new_device(Profile::Graphics);
    let ops = textures(device.as_ref());
    let srgb = [TextureFormat::Rgba8UnormSrgb];
    let mut viewed = desc(
        TextureDimension::D2,
        (32, 32, 1),
        1,
        1,
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING,
    );
    viewed.view_formats = &srgb;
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
            TextureFormat::Bgra8Unorm,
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
            TextureFormat::Depth24PlusStencil8,
            TextureUsage::RENDER_ATTACHMENT,
        ),
        desc(
            TextureDimension::D2,
            (128, 128, 1),
            1,
            1,
            TextureFormat::Rgba8Unorm,
            TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT,
        ),
        viewed,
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
                backend: BackendKind::Metal,
            })
        );
        let plane = TextureView::__backend_new(&handle, 1, 1, 1);
        let external = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        let refused = ops.create_external_texture(&external, &[&plane]).err();
        assert_eq!(
            refused,
            Some(ContractError::Unsupported {
                op: "create_external_texture",
                backend: BackendKind::Metal,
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

const PROVIDED_BASE: [TextureFormat; 42] = [
    TextureFormat::R8Unorm,
    TextureFormat::R8Snorm,
    TextureFormat::R8Uint,
    TextureFormat::R8Sint,
    TextureFormat::R16Uint,
    TextureFormat::R16Sint,
    TextureFormat::R16Float,
    TextureFormat::Rg8Unorm,
    TextureFormat::Rg8Snorm,
    TextureFormat::Rg8Uint,
    TextureFormat::Rg8Sint,
    TextureFormat::R32Uint,
    TextureFormat::R32Sint,
    TextureFormat::R32Float,
    TextureFormat::Rg16Uint,
    TextureFormat::Rg16Sint,
    TextureFormat::Rg16Float,
    TextureFormat::Rgba8Unorm,
    TextureFormat::Rgba8UnormSrgb,
    TextureFormat::Rgba8Snorm,
    TextureFormat::Rgba8Uint,
    TextureFormat::Rgba8Sint,
    TextureFormat::Bgra8Unorm,
    TextureFormat::Bgra8UnormSrgb,
    TextureFormat::Rgb9e5Ufloat,
    TextureFormat::Rgb10a2Uint,
    TextureFormat::Rgb10a2Unorm,
    TextureFormat::Rg11b10Ufloat,
    TextureFormat::Rg32Uint,
    TextureFormat::Rg32Sint,
    TextureFormat::Rg32Float,
    TextureFormat::Rgba16Uint,
    TextureFormat::Rgba16Sint,
    TextureFormat::Rgba16Float,
    TextureFormat::Rgba32Uint,
    TextureFormat::Rgba32Sint,
    TextureFormat::Rgba32Float,
    TextureFormat::Stencil8,
    TextureFormat::Depth16Unorm,
    TextureFormat::Depth24Plus,
    TextureFormat::Depth24PlusStencil8,
    TextureFormat::Depth32Float,
];

const PROVIDED_DEPTH_STENCIL: [TextureFormat; 1] = [TextureFormat::Depth32FloatStencil8];

const PROVIDED_16BIT_NORM: [TextureFormat; 6] = [
    TextureFormat::R16Unorm,
    TextureFormat::R16Snorm,
    TextureFormat::Rg16Unorm,
    TextureFormat::Rg16Snorm,
    TextureFormat::Rgba16Unorm,
    TextureFormat::Rgba16Snorm,
];

const PROVIDED_BC: [TextureFormat; 14] = [
    TextureFormat::Bc1RgbaUnorm,
    TextureFormat::Bc1RgbaUnormSrgb,
    TextureFormat::Bc2RgbaUnorm,
    TextureFormat::Bc2RgbaUnormSrgb,
    TextureFormat::Bc3RgbaUnorm,
    TextureFormat::Bc3RgbaUnormSrgb,
    TextureFormat::Bc4RUnorm,
    TextureFormat::Bc4RSnorm,
    TextureFormat::Bc5RgUnorm,
    TextureFormat::Bc5RgSnorm,
    TextureFormat::Bc6hRgbUfloat,
    TextureFormat::Bc6hRgbFloat,
    TextureFormat::Bc7RgbaUnorm,
    TextureFormat::Bc7RgbaUnormSrgb,
];

const PROVIDED_ETC2_EAC: [TextureFormat; 10] = [
    TextureFormat::Etc2Rgb8Unorm,
    TextureFormat::Etc2Rgb8UnormSrgb,
    TextureFormat::Etc2Rgb8A1Unorm,
    TextureFormat::Etc2Rgb8A1UnormSrgb,
    TextureFormat::Etc2Rgba8Unorm,
    TextureFormat::Etc2Rgba8UnormSrgb,
    TextureFormat::EacR11Unorm,
    TextureFormat::EacR11Snorm,
    TextureFormat::EacRg11Unorm,
    TextureFormat::EacRg11Snorm,
];

const ASTC_BLOCKS: [AstcBlock; 14] = [
    AstcBlock::B4x4,
    AstcBlock::B5x4,
    AstcBlock::B5x5,
    AstcBlock::B6x5,
    AstcBlock::B6x6,
    AstcBlock::B8x5,
    AstcBlock::B8x6,
    AstcBlock::B8x8,
    AstcBlock::B10x5,
    AstcBlock::B10x6,
    AstcBlock::B10x8,
    AstcBlock::B10x10,
    AstcBlock::B12x10,
    AstcBlock::B12x12,
];
const ASTC_CHANNELS: [AstcChannel; 3] =
    [AstcChannel::Unorm, AstcChannel::UnormSrgb, AstcChannel::Hdr];

/// ブロックが外側、チャネルが内側の 42 通り。
const PROVIDED_ASTC: [TextureFormat; 42] = {
    let mut out = [TextureFormat::R8Unorm; 42];
    let mut i = 0;
    while i < 42 {
        out[i] = TextureFormat::Astc {
            block: ASTC_BLOCKS[i / 3],
            channel: ASTC_CHANNELS[i % 3],
        };
        i += 1;
    }
    out
};

fn is_hdr(f: &TextureFormat) -> bool {
    matches!(
        f,
        TextureFormat::Astc {
            channel: AstcChannel::Hdr,
            ..
        }
    )
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn every_provided_format_creates_a_2d_texture() {
    let mtl = MTLCreateSystemDefaultDevice()
        .expect("the default Metal device must exist in this session");
    let bc = mtl.supportsBCTextureCompression();
    let apple2 = mtl.supportsFamily(MTLGPUFamily::Apple2);
    let apple6 = mtl.supportsFamily(MTLGPUFamily::Apple6);
    let provided = |f: &TextureFormat| {
        PROVIDED_BASE.contains(f)
            || PROVIDED_16BIT_NORM.contains(f)
            || (bc && PROVIDED_BC.contains(f))
            || (apple2
                && (PROVIDED_ETC2_EAC.contains(f) || (PROVIDED_ASTC.contains(f) && !is_hdr(f))))
            || (apple6 && PROVIDED_ASTC.contains(f) && is_hdr(f))
            || (apple2 && PROVIDED_DEPTH_STENCIL.contains(f))
    };
    let device = new_device(Profile::ComputeOnly);
    let ops = textures(device.as_ref());
    let usage = TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC | TextureUsage::COPY_DST;
    let mut created = Vec::new();
    for &format in TextureFormat::all() {
        let (w, h) = format.block_dimensions();
        let d = desc(TextureDimension::D2, (w * 4, h * 4, 1), 1, 1, format, usage);
        let result = ops.create_texture(&d);
        if provided(&format) {
            match result {
                Ok(handle) => {
                    created.push(format);
                    assert_queries(&handle, &d);
                    ops.destroy_texture(handle);
                }
                Err(e) => panic!("create_texture must succeed for {format:?}: {e:?}"),
            }
        } else {
            assert_eq!(
                result.err(),
                Some(ContractError::Unsupported {
                    op: "create_texture",
                    backend: BackendKind::Metal,
                }),
                "{format:?}"
            );
            assert!(format.required_feature().is_some(), "{format:?}");
        }
    }
    let expected: Vec<TextureFormat> = TextureFormat::all()
        .iter()
        .copied()
        .filter(|f| provided(f))
        .collect();
    assert_eq!(created, expected);
    assert_eq!(
        created.len(),
        48 + if bc { 14 } else { 0 } + if apple2 { 39 } else { 0 } + if apple6 { 14 } else { 0 }
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn rejected_descriptors_do_not_use_an_identifier() {
    let device = new_device(Profile::Graphics);
    let ops = textures(device.as_ref());
    let unsupported = Some(ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Metal,
    });
    let bind = TextureUsage::TEXTURE_BINDING;
    let rt = TextureUsage::RENDER_ATTACHMENT;
    let d2 =
        |format, usage, samples| desc(TextureDimension::D2, (8, 8, 1), 1, samples, format, usage);
    for d in [
        d2(TextureFormat::R8Snorm, rt, 1),
        d2(TextureFormat::Rgba8Unorm, rt, 8),
        d2(TextureFormat::R32Uint, rt, 4),
    ] {
        assert_eq!(ops.create_texture(&d).err(), unsupported, "{d:?}");
    }
    for d in [
        d2(TextureFormat::Rgba8Unorm, TextureUsage::empty(), 1),
        desc(
            TextureDimension::D3,
            (2049, 1, 1),
            1,
            1,
            TextureFormat::Rgba8Unorm,
            bind,
        ),
        desc(
            TextureDimension::D2,
            (8, 8, 2049),
            1,
            1,
            TextureFormat::Rgba8Unorm,
            bind,
        ),
    ] {
        assert!(
            matches!(
                ops.create_texture(&d),
                Err(ContractError::InvalidArgument(_))
            ),
            "{d:?}"
        );
    }
    let first = match ops.create_texture(&d2(TextureFormat::Rgba8Unorm, bind, 1)) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    assert_eq!(first.__backend_id(), 1);
    ops.destroy_texture(first);
    let second = match ops.create_texture(&d2(TextureFormat::Rgba8Unorm, bind, 1)) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    assert_eq!(second.__backend_id(), 2);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn creation_after_a_simulated_loss_is_device_lost() {
    let device = new_device(Profile::Graphics);
    let ops = textures(device.as_ref());
    let d = desc(
        TextureDimension::D2,
        (8, 8, 1),
        1,
        1,
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING,
    );
    let before = match ops.create_texture(&d) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    let generation = before.__backend_generation();
    if let Err(e) = inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    ) {
        panic!("loss must be injected: {e:?}");
    }
    match ops.create_texture(&d) {
        Err(ContractError::DeviceLost { generation: g }) => assert_ne!(g, generation),
        other => panic!(
            "expected DeviceLost, got {:?}",
            other.map(|h| h.__backend_id())
        ),
    }
    assert_queries(&before, &d);
}

/// 3 形式の `STORAGE_ATOMIC` の作成の可否が、能力の問合せの値と Apple の family の世代に従うことを照らす
/// （TASK-1951 のポインタ）。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn storage_atomic_textures_are_created_by_family_and_match_the_feature_key() {
    let mtl = MTLCreateSystemDefaultDevice()
        .expect("the default Metal device must exist in this session");
    let apple6 = mtl.supportsFamily(MTLGPUFamily::Apple6);
    let apple8 = mtl.supportsFamily(MTLGPUFamily::Apple8);
    let device = new_device(Profile::Graphics);
    let query = device.query_ex(FEATURE_TEXTURE_ATOMIC);
    let available = query
        == CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        };
    assert!(!available || apple6, "{query:?}");
    let ops = textures(device.as_ref());
    let unsupported = ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Metal,
    };
    let usages = [
        TextureUsage::STORAGE_ATOMIC,
        TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC | TextureUsage::COPY_SRC,
    ];
    let shapes = [
        (TextureDimension::D2, (16, 16, 1)),
        (TextureDimension::D3, (8, 8, 4)),
    ];
    let mut mismatches = Vec::new();
    let mut created = Vec::new();
    for (format, expected) in [
        (TextureFormat::R32Uint, available),
        (TextureFormat::R32Sint, available),
        (TextureFormat::Rg32Uint, available && apple8),
    ] {
        for usage in usages {
            for (dimension, size) in shapes {
                let d = desc(dimension, size, 1, 1, format, usage);
                match ops.create_texture(&d) {
                    Ok(handle) => {
                        if !expected {
                            mismatches.push(format!(
                                "{format:?} {dimension:?} {usage:?}: expected Unsupported, got Ok"
                            ));
                        }
                        created.push((handle, d));
                    }
                    Err(e) => {
                        if expected || e != unsupported {
                            mismatches.push(format!(
                                "{format:?} {dimension:?} {usage:?}: expected ok = {expected}, got {e:?}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "unexpected create_texture results (query {query:?}, apple8 = {apple8}): {mismatches:#?}"
    );
    for (handle, d) in created {
        assert_queries(&handle, &d);
        ops.destroy_texture(handle);
    }
}

/// 3 形式の外の `STORAGE_ATOMIC` が `Unsupported` で、識別子を使わないことを照らす
/// （TASK-1951 のポインタ）。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn storage_atomic_is_rejected_for_other_formats() {
    let device = new_device(Profile::Graphics);
    let ops = textures(device.as_ref());
    let unsupported = Some(ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Metal,
    });
    let d2 = |format, usage| desc(TextureDimension::D2, (8, 8, 1), 1, 1, format, usage);
    for format in [
        TextureFormat::R32Float,
        TextureFormat::Rgba8Unorm,
        TextureFormat::R64Uint,
        TextureFormat::Rg32Sint,
    ] {
        for usage in [
            TextureUsage::STORAGE_ATOMIC,
            TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC,
        ] {
            let d = d2(format, usage);
            assert_eq!(ops.create_texture(&d).err(), unsupported, "{d:?}");
        }
    }
    let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
    let first = match ops.create_texture(&d) {
        Ok(h) => h,
        Err(e) => panic!("create_texture must succeed: {e:?}"),
    };
    assert_eq!(first.__backend_id(), 1);
    ops.destroy_texture(first);
}
