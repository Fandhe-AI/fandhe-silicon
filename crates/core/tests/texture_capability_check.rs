//! テクスチャの作成の能力の検査を、別の crate から公開のパスだけで項目ごとに確かめる（TASK-1942 のポインタ）。
//!
//! feature なしで流れる。能力の不足は返しの値の全体を照らし、`InvalidArgument` は種類だけを照らす。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_VIEW_FORMATS;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_MULTISAMPLE_ARRAY, FEATURE_TEXTURE_ATOMIC, FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D,
    FEATURE_TEXTURE_COMPRESSION_BC, FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D,
};
use fandhe_silicon_core::texture::{
    TEXTURE_MULTISAMPLE, TEXTURE_RENDER_ATTACHMENT, TEXTURE_TRANSIENT_ATTACHMENT,
    TextureDescriptor, TextureDimension, TextureExtent, TextureUsage,
    validate_texture_capabilities, validate_texture_descriptor,
};
use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::texture_format_key::{TEXFORMAT_R32_UINT, TEXFORMAT_RGBA8_UNORM};

use CapabilityLevel::{S1, Unsupported as U};
use TextureFormatFeature as F;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 鍵・`feature:` の鍵・形式の要素の段階を差し替えられる `Capabilities`。既定は全部 `S2`。
struct Caps {
    keys: Vec<(FeatureId, CapabilityLevel)>,
    all_features: Option<CapabilityLevel>,
    elements: Vec<(F, CapabilityLevel)>,
    calls: Cell<u32>,
}

impl Caps {
    fn new() -> Self {
        Self {
            keys: Vec::new(),
            all_features: None,
            elements: Vec::new(),
            calls: Cell::new(0),
        }
    }

    fn key(mut self, k: FeatureId, l: CapabilityLevel) -> Self {
        self.keys.push((k, l));
        self
    }

    fn element(mut self, e: F, l: CapabilityLevel) -> Self {
        self.elements.push((e, l));
        self
    }

    fn all_feature_keys(mut self, l: CapabilityLevel) -> Self {
        self.all_features = Some(l);
        self
    }
}

fn q(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: (level == U).then_some(UnsupportedReason::NotSupported),
        evidence: None,
    }
}

impl Capabilities for Caps {
    fn query(&self, key: FeatureId) -> CapabilityLevel {
        self.calls.set(self.calls.get() + 1);
        if let Some((_, l)) = self.keys.iter().find(|(k, _)| *k == key) {
            return *l;
        }
        match self.all_features {
            Some(l) if key.0.starts_with("feature:") => l,
            _ => CapabilityLevel::S2,
        }
    }

    fn limits(&self) -> &LimitsTable {
        self.calls.set(self.calls.get() + 1);
        &LIMITS
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.calls.set(self.calls.get() + 1);
        let all: Vec<_> = F::ALL
            .iter()
            .map(|&f| {
                let l = self
                    .elements
                    .iter()
                    .find(|(e, _)| *e == f)
                    .map_or(CapabilityLevel::S2, |(_, l)| *l);
                (f, q(l))
            })
            .collect();
        TextureFormatFeatures::new(q(CapabilityLevel::S2), &all).unwrap()
    }
}

const RA: TextureUsage = TextureUsage::RENDER_ATTACHMENT;
const TB: TextureUsage = TextureUsage::TEXTURE_BINDING;

fn desc(
    dim: TextureDimension,
    w: u32,
    h: u32,
    layers: u32,
    format: TextureFormat,
    usage: TextureUsage,
) -> TextureDescriptor<'static> {
    TextureDescriptor::new(
        dim,
        TextureExtent {
            width: w,
            height: h,
            depth_or_array_layers: layers,
        },
        format,
        usage,
    )
}

fn d2(format: TextureFormat, usage: TextureUsage) -> TextureDescriptor<'static> {
    desc(TextureDimension::D2, 16, 16, 1, format, usage)
}

fn ms(mut d: TextureDescriptor<'static>, n: u32) -> TextureDescriptor<'static> {
    d.sample_count = n;
    d
}

fn bc3d() -> TextureDescriptor<'static> {
    desc(
        TextureDimension::D3,
        8,
        8,
        2,
        TextureFormat::Bc1RgbaUnorm,
        TB,
    )
}

fn astc() -> TextureFormat {
    TextureFormat::Astc {
        block: AstcBlock::B6x6,
        channel: AstcChannel::Unorm,
    }
}

fn atomic() -> TextureDescriptor<'static> {
    d2(
        TextureFormat::R32Uint,
        TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC,
    )
}

fn transient() -> TextureDescriptor<'static> {
    d2(
        TextureFormat::Rgba8Unorm,
        TextureUsage::TRANSIENT_ATTACHMENT | RA,
    )
}

fn views(view_formats: &'static [TextureFormat]) -> TextureDescriptor<'static> {
    let mut d = d2(TextureFormat::Rgba8Unorm, TB);
    d.view_formats = view_formats;
    d
}

/// 記述子の検査が通る入力だけを能力の検査に渡す。
fn run(d: &TextureDescriptor<'_>, caps: &Caps) -> Result<(), ContractError> {
    assert_eq!(
        validate_texture_descriptor(d, 4096, 8192, 1024, 256),
        Ok(())
    );
    validate_texture_capabilities(d, caps)
}

/// 記述子の検査を先に呼び、通ったときだけ能力の検査を呼ぶ。
fn describe_then_capabilities(d: &TextureDescriptor<'_>, caps: &Caps) -> Result<(), ContractError> {
    validate_texture_descriptor(d, 4096, 8192, 1024, 256)?;
    validate_texture_capabilities(d, caps)
}

fn ci(feature: FeatureId, actual: CapabilityLevel) -> Result<(), ContractError> {
    Err(ContractError::CapabilityInsufficient {
        feature,
        required: CapabilityLevel::S2,
        actual,
    })
}

/// TEX-59: 形式そのものが要る機能を先に照らす。
#[test]
fn format_required_feature_is_checked() {
    let mut d = d2(TextureFormat::Bc1RgbaUnorm, TB);
    d.size.width = 8;
    d.size.height = 8;
    let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_BC, U);
    assert_eq!(run(&d, &caps), ci(FEATURE_TEXTURE_COMPRESSION_BC, U));

    // 形式の機能が要らない形式は、どの機能の鍵が使えなくても通る。
    let plain = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_SRC | TB);
    let caps = Caps::new()
        .all_feature_keys(U)
        .key(TEXTURE_RENDER_ATTACHMENT, U)
        .key(TEXTURE_TRANSIENT_ATTACHMENT, U)
        .key(TEXTURE_MULTISAMPLE, U);
    assert_eq!(run(&plain, &caps), Ok(()));
}

/// TEX-62: 3 次元の圧縮形式は 3 次元の機能を求め、圧縮でない形式は求めない。
#[test]
fn sliced_3d_compression_is_checked() {
    let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, S1);
    assert_eq!(
        run(&bc3d(), &caps),
        ci(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, S1)
    );

    let a = desc(TextureDimension::D3, 12, 12, 2, astc(), TB);
    let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U);
    assert_eq!(
        run(&a, &caps),
        ci(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U)
    );

    let caps = Caps::new()
        .key(FEATURE_TEXTURE_COMPRESSION_BC, U)
        .key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U);
    assert_eq!(run(&bc3d(), &caps), ci(FEATURE_TEXTURE_COMPRESSION_BC, U));

    let plain = desc(
        TextureDimension::D3,
        16,
        16,
        2,
        TextureFormat::Rgba8Unorm,
        TB,
    );
    let caps = Caps::new()
        .key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U)
        .key(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U);
    assert_eq!(run(&plain, &caps), Ok(()));
}

/// TEX-61: 層が 2 以上のマルチサンプルだけが配列の機能を求める。
#[test]
fn multisample_array_is_checked() {
    let layered = ms(
        desc(
            TextureDimension::D2,
            16,
            16,
            2,
            TextureFormat::Rgba8Unorm,
            RA,
        ),
        4,
    );
    let caps = Caps::new().key(FEATURE_MULTISAMPLE_ARRAY, U);
    assert_eq!(run(&layered, &caps), ci(FEATURE_MULTISAMPLE_ARRAY, U));

    let single = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
    assert_eq!(run(&single, &caps), Ok(()));

    let caps = Caps::new()
        .key(FEATURE_MULTISAMPLE_ARRAY, U)
        .element(F::Multisample4, U);
    assert_eq!(run(&layered, &caps), ci(FEATURE_MULTISAMPLE_ARRAY, U));
}

/// TEX-54・TEX-56・TEX-64: device の鍵の段階が足りない作成を拒む。鍵の文字列も固定する。
#[test]
fn device_texture_keys_are_checked() {
    assert_eq!(TEXTURE_RENDER_ATTACHMENT.0, "cap:TEXTURE_RENDER_ATTACHMENT");
    assert_eq!(
        TEXTURE_TRANSIENT_ATTACHMENT.0,
        "cap:TEXTURE_TRANSIENT_ATTACHMENT"
    );
    assert_eq!(TEXTURE_MULTISAMPLE.0, "cap:TEXTURE_MULTISAMPLE");

    let m = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
    let caps = Caps::new().key(TEXTURE_MULTISAMPLE, S1);
    assert_eq!(run(&m, &caps), ci(TEXTURE_MULTISAMPLE, S1));

    let r = d2(TextureFormat::Rgba8Unorm, RA);
    let caps = Caps::new().key(TEXTURE_RENDER_ATTACHMENT, U);
    assert_eq!(run(&r, &caps), ci(TEXTURE_RENDER_ATTACHMENT, U));

    let caps = Caps::new().key(TEXTURE_TRANSIENT_ATTACHMENT, U);
    assert_eq!(
        run(&transient(), &caps),
        ci(TEXTURE_TRANSIENT_ATTACHMENT, U)
    );
}

/// TEX-64: サンプル数ごとの形式の要素を照らし、2・4・8・16 以外は常に拒む。
#[test]
fn format_sample_counts_are_checked() {
    let m = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
    let caps = Caps::new().element(F::Multisample4, U);
    assert_eq!(run(&m, &caps), ci(TEXFORMAT_RGBA8_UNORM, U));

    let odd = ms(d2(TextureFormat::Rgba8Unorm, RA), 32);
    assert_eq!(
        validate_texture_descriptor(&odd, 4096, 8192, 1024, 256),
        Ok(())
    );
    assert_eq!(
        validate_texture_capabilities(&odd, &Caps::new()),
        ci(TEXFORMAT_RGBA8_UNORM, U)
    );

    let caps = Caps::new()
        .key(TEXTURE_MULTISAMPLE, U)
        .element(F::Multisample4, U);
    assert_eq!(run(&m, &caps), ci(TEXTURE_MULTISAMPLE, U));
}

/// TEX-58: テクスチャの atomic の用途は機能の鍵を求め、その鍵が先に照らされる。
#[test]
fn texture_atomic_is_checked() {
    let caps = Caps::new().key(FEATURE_TEXTURE_ATOMIC, U);
    assert_eq!(run(&atomic(), &caps), ci(FEATURE_TEXTURE_ATOMIC, U));

    let caps = Caps::new()
        .element(F::UsageStorageAtomic, U)
        .element(F::StorageAtomic, U);
    assert_eq!(run(&atomic(), &caps), ci(TEXFORMAT_R32_UINT, U));

    let caps = Caps::new()
        .key(FEATURE_TEXTURE_ATOMIC, U)
        .element(F::UsageStorageAtomic, U)
        .element(F::StorageAtomic, U);
    assert_eq!(run(&atomic(), &caps), ci(FEATURE_TEXTURE_ATOMIC, U));
}

/// TEX-53・TEX-58・TEX-59: 用途ごとの形式の要素を宣言の順に照らす。
#[test]
fn format_usages_are_checked() {
    let caps = Caps::new()
        .element(F::UsageStorageAtomic, U)
        .element(F::StorageAtomic, U);
    assert_eq!(run(&atomic(), &caps), ci(TEXFORMAT_R32_UINT, U));

    let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::COPY_SRC | TB);
    let caps = Caps::new()
        .element(F::UsageCopySrc, S1)
        .element(F::UsageTextureBinding, U);
    assert_eq!(run(&d, &caps), ci(TEXFORMAT_RGBA8_UNORM, S1));

    let caps = Caps::new().element(F::UsageTextureBinding, U);
    assert_eq!(run(&views(&[]), &caps), ci(TEXFORMAT_RGBA8_UNORM, U));
}

/// TEX-65: 元と違う形式の `view_formats` だけが下位の鍵を求める。
#[test]
fn view_formats_capability_is_checked() {
    let caps = Caps::new().key(DOWNLEVEL_VIEW_FORMATS, U);
    assert_eq!(
        run(&views(&[TextureFormat::Rgba8UnormSrgb]), &caps),
        ci(DOWNLEVEL_VIEW_FORMATS, U)
    );
    assert_eq!(run(&views(&[TextureFormat::Rgba8Unorm]), &caps), Ok(()));

    let caps = Caps::new()
        .key(DOWNLEVEL_VIEW_FORMATS, U)
        .element(F::UsageTextureBinding, U);
    assert_eq!(
        run(&views(&[TextureFormat::Rgba8UnormSrgb]), &caps),
        ci(TEXFORMAT_RGBA8_UNORM, U)
    );
}

/// TEX-59: 複数が足りないとき、固定した順の最初の 1 件を返す。
#[test]
fn capability_order_is_fixed() {
    // 形式の機能が 3 次元の機能より先。
    let caps = Caps::new()
        .key(FEATURE_TEXTURE_COMPRESSION_BC, U)
        .key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U);
    assert_eq!(run(&bc3d(), &caps), ci(FEATURE_TEXTURE_COMPRESSION_BC, U));

    // 配列の機能がサンプル数の要素より先。
    let layered = ms(
        desc(
            TextureDimension::D2,
            16,
            16,
            2,
            TextureFormat::Rgba8Unorm,
            RA,
        ),
        4,
    );
    let caps = Caps::new()
        .key(FEATURE_MULTISAMPLE_ARRAY, U)
        .element(F::Multisample4, U);
    assert_eq!(run(&layered, &caps), ci(FEATURE_MULTISAMPLE_ARRAY, U));

    let m = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
    // マルチサンプルの鍵がサンプル数の要素より先。
    let caps = Caps::new()
        .key(TEXTURE_MULTISAMPLE, U)
        .element(F::Multisample4, U);
    assert_eq!(run(&m, &caps), ci(TEXTURE_MULTISAMPLE, U));
    // マルチサンプルの鍵が描画先の鍵より先。
    let caps = Caps::new()
        .key(TEXTURE_MULTISAMPLE, U)
        .key(TEXTURE_RENDER_ATTACHMENT, U)
        .key(TEXTURE_TRANSIENT_ATTACHMENT, U);
    assert_eq!(run(&m, &caps), ci(TEXTURE_MULTISAMPLE, U));
    // サンプル数の要素が描画先の鍵より先。
    let caps = Caps::new()
        .key(TEXTURE_RENDER_ATTACHMENT, U)
        .element(F::Multisample4, U);
    assert_eq!(run(&m, &caps), ci(TEXFORMAT_RGBA8_UNORM, U));

    // atomic の鍵が用途の要素・描画先の鍵より先。
    let caps = Caps::new()
        .key(FEATURE_TEXTURE_ATOMIC, U)
        .element(F::UsageStorageAtomic, U)
        .element(F::StorageAtomic, U);
    assert_eq!(run(&atomic(), &caps), ci(FEATURE_TEXTURE_ATOMIC, U));
    let both = d2(
        TextureFormat::R32Uint,
        TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC | RA,
    );
    let caps = Caps::new()
        .key(FEATURE_TEXTURE_ATOMIC, U)
        .key(TEXTURE_RENDER_ATTACHMENT, U);
    assert_eq!(run(&both, &caps), ci(FEATURE_TEXTURE_ATOMIC, U));

    // 描画先の鍵が一時的な描画先の鍵より先、一時的な描画先の鍵が用途の要素より先。
    let caps = Caps::new()
        .key(TEXTURE_RENDER_ATTACHMENT, U)
        .key(TEXTURE_TRANSIENT_ATTACHMENT, U);
    assert_eq!(run(&transient(), &caps), ci(TEXTURE_RENDER_ATTACHMENT, U));
    let caps = Caps::new()
        .key(TEXTURE_TRANSIENT_ATTACHMENT, U)
        .element(F::UsageRenderAttachment, U);
    assert_eq!(
        run(&transient(), &caps),
        ci(TEXTURE_TRANSIENT_ATTACHMENT, U)
    );

    // 用途の要素が view_formats の鍵より先。
    let caps = Caps::new()
        .key(DOWNLEVEL_VIEW_FORMATS, U)
        .element(F::UsageTextureBinding, U);
    assert_eq!(
        run(&views(&[TextureFormat::Rgba8UnormSrgb]), &caps),
        ci(TEXFORMAT_RGBA8_UNORM, U)
    );
}

/// TEX-59: 記述子の誤りは能力の問合せより先に返り、能力は 1 度も問われない。
#[test]
fn descriptor_errors_come_before_capabilities() {
    // mip が上限を超える 3 次元の BC。
    let mut f1 = bc3d();
    f1.mip_level_count = 5;
    let c1 = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U);
    // mip が 2 以上のマルチサンプル配列。
    let mut f2 = ms(
        desc(
            TextureDimension::D2,
            16,
            16,
            2,
            TextureFormat::Rgba8Unorm,
            RA,
        ),
        4,
    );
    f2.mip_level_count = 2;
    let c2 = Caps::new().key(FEATURE_MULTISAMPLE_ARRAY, U);
    // マルチサンプルに storage の用途。
    let f3 = ms(
        d2(
            TextureFormat::Rgba8Unorm,
            TextureUsage::STORAGE_BINDING | RA,
        ),
        4,
    );
    let c3 = Caps::new().element(F::Multisample4, U);
    // 互換でない view_formats。
    let f4 = views(&[TextureFormat::Bgra8Unorm]);
    let c4 = Caps::new()
        .key(DOWNLEVEL_VIEW_FORMATS, U)
        .element(F::UsageTextureBinding, U);

    for (d, caps) in [(&f1, &c1), (&f2, &c2), (&f3, &c3), (&f4, &c4)] {
        assert!(matches!(
            describe_then_capabilities(d, caps),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(caps.calls.get(), 0);
    }

    // 通る記述子なら能力が問われ、0 回が意味を持つ。
    let ok = d2(TextureFormat::Rgba8Unorm, TB);
    let caps = Caps::new();
    assert_eq!(describe_then_capabilities(&ok, &caps), Ok(()));
    assert!(caps.calls.get() > 0);
}

/// TEX-59: 同じ引数なら同じ返しになる。
#[test]
fn capability_rejection_is_repeatable() {
    let m = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
    let caps = Caps::new().key(TEXTURE_MULTISAMPLE, U);
    let first = run(&m, &caps);
    assert_eq!(first, ci(TEXTURE_MULTISAMPLE, U));
    assert_eq!(run(&m, &caps), first);

    let plain = d2(TextureFormat::Rgba8Unorm, TB);
    let caps = Caps::new();
    assert_eq!(run(&plain, &caps), Ok(()));
    assert_eq!(run(&plain, &caps), Ok(()));
}
