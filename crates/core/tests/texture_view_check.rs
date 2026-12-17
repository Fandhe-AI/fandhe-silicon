//! view の既定の解決と引数の拒否を、別の crate から公開のパスだけで確かめる（TASK-1943）。
//!
//! feature なしで流れる。拒否は `ContractError::InvalidArgument` の種類だけを照らし、文言は照らさない。
//! 能力の不足の試験は、返しの値（`feature`・`required`・`actual`）の全体を照らす。

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_CUBE_ARRAY_TEXTURES;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::feature_key::FEATURE_MULTISAMPLE_ARRAY;
use fandhe_silicon_core::texture::{
    ResolvedTextureView, TextureAspect, TextureDescriptor, TextureDimension, TextureExtent,
    TextureUsage, TextureViewDescriptor, TextureViewDimension, resolve_texture_view,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::texture_format_key::{TEXFORMAT_RGBA8_UNORM, TEXFORMAT_RGBA8_UNORM_SRGB};

use std::cell::Cell;

use TextureViewDimension as V;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const S2_RT: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 全部の問合せと、描画先・storage の用途の要素を `S2` で返す試験の中だけの実装。
struct Dev;

impl Capabilities for Dev {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        TextureFormatFeatures::new(
            S2_RT,
            &[
                (TextureFormatFeature::UsageRenderAttachment, S2_RT),
                (TextureFormatFeature::UsageStorageBinding, S2_RT),
            ],
        )
        .expect("valid features")
    }
}

fn ext(width: u32, height: u32, depth_or_array_layers: u32) -> TextureExtent {
    TextureExtent {
        width,
        height,
        depth_or_array_layers,
    }
}

/// 元のテクスチャの記述子。`TEXTURE_BINDING | COPY_SRC`・`Rgba8Unorm`。
fn tex(dim: TextureDimension, size: TextureExtent, mips: u32) -> TextureDescriptor<'static> {
    let mut t = TextureDescriptor::new(
        dim,
        size,
        TextureFormat::Rgba8Unorm,
        TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC,
    );
    t.mip_level_count = mips;
    t
}

/// 基準の元テクスチャ T。`D2` 16x16・層 4・mip 5。
fn base() -> TextureDescriptor<'static> {
    tex(TextureDimension::D2, ext(16, 16, 4), 5)
}

fn layered(layers: u32) -> TextureDescriptor<'static> {
    tex(TextureDimension::D2, ext(16, 16, layers), 1)
}

fn ok(t: &TextureDescriptor<'_>, d: &TextureViewDescriptor) -> ResolvedTextureView {
    match resolve_texture_view(t, d, &Dev) {
        Ok(v) => v,
        Err(e) => panic!("expected Ok, got {e:?} for {t:?} / {d:?}"),
    }
}

fn rejected(t: &TextureDescriptor<'_>, d: &TextureViewDescriptor) {
    let r = resolve_texture_view(t, d, &Dev);
    assert!(
        matches!(r, Err(ContractError::InvalidArgument(_))),
        "expected InvalidArgument, got {r:?} for {t:?} / {d:?}"
    );
}

fn mip(base: u32, count: Option<u32>) -> TextureViewDescriptor {
    let mut d = TextureViewDescriptor::new();
    d.base_mip_level = base;
    d.mip_level_count = count;
    d
}

fn layer(
    dim: Option<TextureViewDimension>,
    base: u32,
    count: Option<u32>,
) -> TextureViewDescriptor {
    let mut d = TextureViewDescriptor::new();
    d.dimension = dim;
    d.base_array_layer = base;
    d.array_layer_count = count;
    d
}

fn dim_only(dim: TextureViewDimension) -> TextureViewDescriptor {
    layer(Some(dim), 0, None)
}

fn layers_of(v: &ResolvedTextureView) -> (u32, u32) {
    (v.base_array_layer(), v.array_layer_count())
}

#[test]
fn defaults_are_resolved() {
    let v = ok(&base(), &TextureViewDescriptor::new());
    assert_eq!(v.format(), TextureFormat::Rgba8Unorm);
    assert_eq!(v.dimension(), V::D2Array);
    assert_eq!(
        v.usage(),
        TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC
    );
    assert_eq!(v.aspect(), TextureAspect::All);
    assert_eq!((v.base_mip_level(), v.mip_level_count()), (0, 5));
    assert_eq!(layers_of(&v), (0, 4));

    let v = ok(&layered(1), &TextureViewDescriptor::new());
    assert_eq!(v.dimension(), V::D2);
    assert_eq!(layers_of(&v), (0, 1));

    let v = ok(
        &tex(TextureDimension::D1, ext(16, 1, 1), 1),
        &TextureViewDescriptor::new(),
    );
    assert_eq!(v.dimension(), V::D1);
    assert_eq!(layers_of(&v), (0, 1));

    let v = ok(
        &tex(TextureDimension::D3, ext(16, 16, 16), 1),
        &TextureViewDescriptor::new(),
    );
    assert_eq!(v.dimension(), V::D3);
    assert_eq!(layers_of(&v), (0, 1));
}

#[test]
fn mip_range() {
    let v = ok(&base(), &mip(2, None));
    assert_eq!((v.base_mip_level(), v.mip_level_count()), (2, 3));
    let v = ok(&base(), &mip(4, Some(1)));
    assert_eq!((v.base_mip_level(), v.mip_level_count()), (4, 1));

    for (b, c) in [
        (5, None),
        (0, Some(0)),
        (0, Some(6)),
        (u32::MAX, Some(1)),
        (1, Some(u32::MAX)),
    ] {
        rejected(&base(), &mip(b, c));
    }
}

#[test]
fn d2_array_layer_range() {
    let v = ok(&base(), &layer(None, 1, None));
    assert_eq!((v.dimension(), layers_of(&v)), (V::D2Array, (1, 3)));
    let v = ok(&base(), &layer(None, 3, Some(1)));
    assert_eq!(layers_of(&v), (3, 1));
    let v = ok(&layered(1), &dim_only(V::D2Array));
    assert_eq!((v.dimension(), layers_of(&v)), (V::D2Array, (0, 1)));

    for (b, c) in [
        (4, None),
        (0, Some(0)),
        (1, Some(4)),
        (u32::MAX, Some(1)),
        (1, Some(u32::MAX)),
    ] {
        rejected(&base(), &layer(Some(V::D2Array), b, c));
    }
}

#[test]
fn d2_single_layer() {
    let v = ok(&base(), &layer(Some(V::D2), 3, None));
    assert_eq!((v.dimension(), layers_of(&v)), (V::D2, (3, 1)));
    rejected(&base(), &layer(Some(V::D2), 4, None));
    rejected(&base(), &layer(Some(V::D2), 0, Some(2)));
}

#[test]
fn cube_layers() {
    let v = ok(&layered(6), &dim_only(V::Cube));
    assert_eq!((v.dimension(), layers_of(&v)), (V::Cube, (0, 6)));
    let v = ok(&layered(12), &layer(Some(V::Cube), 6, None));
    assert_eq!(layers_of(&v), (6, 6));

    rejected(&layered(6), &layer(Some(V::Cube), 1, None));
    rejected(&layered(4), &dim_only(V::Cube));
    rejected(&layered(6), &layer(Some(V::Cube), 0, Some(5)));
    let non_square = tex(TextureDimension::D2, ext(16, 8, 6), 1);
    rejected(&non_square, &dim_only(V::Cube));
}

#[test]
fn cube_array_layers() {
    let v = ok(&layered(12), &dim_only(V::CubeArray));
    assert_eq!((v.dimension(), layers_of(&v)), (V::CubeArray, (0, 12)));
    let v = ok(&layered(12), &layer(Some(V::CubeArray), 6, None));
    assert_eq!(layers_of(&v), (6, 6));

    rejected(&layered(12), &layer(Some(V::CubeArray), 3, None));
    rejected(&layered(12), &layer(Some(V::CubeArray), 12, None));
    rejected(&layered(12), &layer(Some(V::CubeArray), 0, Some(0)));
    rejected(&layered(12), &layer(Some(V::CubeArray), 0, Some(7)));
    let non_square = tex(TextureDimension::D2, ext(16, 8, 12), 1);
    rejected(&non_square, &dim_only(V::CubeArray));
}

#[test]
fn d3_layers() {
    let t = tex(TextureDimension::D3, ext(16, 16, 16), 1);
    let v = ok(&t, &layer(Some(V::D3), 0, Some(1)));
    assert_eq!(layers_of(&v), (0, 1));
    rejected(&t, &layer(Some(V::D3), 1, None));
    rejected(&t, &layer(Some(V::D3), 0, Some(2)));
}

#[test]
fn dimension_pairs() {
    let sources = [
        tex(TextureDimension::D1, ext(16, 1, 1), 1),
        tex(TextureDimension::D2, ext(16, 16, 6), 1),
        tex(TextureDimension::D3, ext(16, 16, 16), 1),
    ];
    let views = [V::D1, V::D2, V::D2Array, V::Cube, V::CubeArray, V::D3];
    const PASSING: [(TextureDimension, TextureViewDimension); 6] = [
        (TextureDimension::D1, V::D1),
        (TextureDimension::D2, V::D2),
        (TextureDimension::D2, V::D2Array),
        (TextureDimension::D2, V::Cube),
        (TextureDimension::D2, V::CubeArray),
        (TextureDimension::D3, V::D3),
    ];
    let mut passed = 0;
    for t in &sources {
        for view in views {
            let allowed = PASSING.contains(&(t.dimension, view));
            if allowed {
                passed += 1;
                assert_eq!(ok(t, &dim_only(view)).dimension(), view);
            } else {
                rejected(t, &dim_only(view));
            }
        }
    }
    assert_eq!(passed, 6);
}

#[test]
fn multisample_dimensions() {
    let mut t = layered(1);
    t.sample_count = 4;
    assert_eq!(ok(&t, &dim_only(V::D2)).dimension(), V::D2);

    let mut t = layered(6);
    t.sample_count = 4;
    rejected(&t, &dim_only(V::Cube));
    rejected(&t, &dim_only(V::CubeArray));
}

#[test]
fn usage_subset() {
    let mut d = TextureViewDescriptor::new();
    d.usage = Some(TextureUsage::COPY_SRC);
    assert_eq!(ok(&base(), &d).usage(), TextureUsage::COPY_SRC);

    d.usage = Some(TextureUsage::empty());
    assert_eq!(
        ok(&base(), &d).usage(),
        TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC
    );

    d.usage = Some(TextureUsage::COPY_SRC | TextureUsage::COPY_DST);
    rejected(&base(), &d);
}

#[test]
fn transient_usage() {
    let both = TextureUsage::TRANSIENT_ATTACHMENT | TextureUsage::RENDER_ATTACHMENT;
    let t = TextureDescriptor::new(
        TextureDimension::D2,
        ext(16, 16, 1),
        TextureFormat::Rgba8Unorm,
        both,
    );
    assert_eq!(ok(&t, &TextureViewDescriptor::new()).usage(), both);
    let mut d = TextureViewDescriptor::new();
    d.usage = Some(both);
    assert_eq!(ok(&t, &d).usage(), both);

    d.usage = Some(TextureUsage::RENDER_ATTACHMENT);
    rejected(&t, &d);
}

fn aspect_tex(format: TextureFormat) -> TextureDescriptor<'static> {
    TextureDescriptor::new(
        TextureDimension::D2,
        ext(16, 16, 1),
        format,
        TextureUsage::TEXTURE_BINDING,
    )
}

fn aspect_desc(aspect: TextureAspect, format: Option<TextureFormat>) -> TextureViewDescriptor {
    let mut d = TextureViewDescriptor::new();
    d.aspect = aspect;
    d.format = format;
    d
}

#[test]
fn aspect_formats() {
    use TextureAspect as A;
    use TextureFormat as F;
    let cases = [
        (A::StencilOnly, F::Stencil8, F::Stencil8),
        (A::StencilOnly, F::Depth24PlusStencil8, F::Stencil8),
        (A::StencilOnly, F::Depth32FloatStencil8, F::Stencil8),
        (A::DepthOnly, F::Depth16Unorm, F::Depth16Unorm),
        (A::DepthOnly, F::Depth24Plus, F::Depth24Plus),
        (A::DepthOnly, F::Depth32Float, F::Depth32Float),
        (A::DepthOnly, F::Depth24PlusStencil8, F::Depth24Plus),
        (A::DepthOnly, F::Depth32FloatStencil8, F::Depth32Float),
        (A::Plane0, F::NV12, F::R8Unorm),
        (A::Plane0, F::P010, F::R16Unorm),
        (A::Plane1, F::NV12, F::Rg8Unorm),
        (A::Plane1, F::P010, F::Rg16Unorm),
    ];
    for (aspect, source, want) in cases {
        let v = ok(&aspect_tex(source), &aspect_desc(aspect, None));
        assert_eq!(v.format(), want, "{aspect:?} of {source:?}");
        assert_eq!(v.aspect(), aspect);
    }

    let bad = [
        (A::StencilOnly, F::Depth32Float, None),
        (A::DepthOnly, F::Stencil8, None),
        (A::StencilOnly, F::Rgba8Unorm, None),
        (A::DepthOnly, F::Rgba8Unorm, None),
        (A::Plane0, F::Rgba8Unorm, None),
        (A::All, F::NV12, None),
        (A::All, F::P010, None),
        (A::Plane2, F::NV12, None),
        (A::Plane2, F::P010, None),
        (
            A::StencilOnly,
            F::Depth32FloatStencil8,
            Some(F::Depth32FloatStencil8),
        ),
        (A::Plane1, F::NV12, Some(F::R8Unorm)),
    ];
    for (aspect, source, format) in bad {
        rejected(&aspect_tex(source), &aspect_desc(aspect, format));
    }
}

#[test]
fn all_aspect_view_formats() {
    let views = [TextureFormat::Rgba8UnormSrgb];
    let mut t = base();
    t.view_formats = &views;
    let mut d = TextureViewDescriptor::new();
    d.format = Some(TextureFormat::Rgba8UnormSrgb);
    assert_eq!(ok(&t, &d).format(), TextureFormat::Rgba8UnormSrgb);

    rejected(&base(), &d);
    d.format = Some(TextureFormat::Bgra8Unorm);
    rejected(&t, &d);
}

/// 段階から問合せの値を作る。`Unsupported` には理由、`S3` 以上には根拠を付ける。
fn query_of(level: CapabilityLevel) -> CapabilityQuery {
    let unsupported_reason =
        (level == CapabilityLevel::Unsupported).then_some(UnsupportedReason::NotSupported);
    let evidence = matches!(level, CapabilityLevel::S3).then_some(CapabilityEvidence::RuntimeApi);
    CapabilityQuery {
        level,
        unsupported_reason,
        evidence,
    }
}

/// 形式の単位を `S2` にし、描画先・storage の用途の要素を段階で与える。`None` は要素を置かない。
fn feats(
    render: Option<CapabilityLevel>,
    storage: Option<CapabilityLevel>,
) -> TextureFormatFeatures {
    let mut v = Vec::new();
    if let Some(l) = render {
        v.push((TextureFormatFeature::UsageRenderAttachment, query_of(l)));
    }
    if let Some(l) = storage {
        v.push((TextureFormatFeature::UsageStorageBinding, query_of(l)));
    }
    TextureFormatFeatures::new(query_of(CapabilityLevel::S2), &v).expect("valid features")
}

/// 形式ごとの用途の要素と鍵ごとの段階を差し替え、呼ばれた回数を数える試験の中だけの実装。
struct Levels {
    formats: Vec<(TextureFormat, TextureFormatFeatures)>,
    keys: Vec<(FeatureId, CapabilityLevel)>,
    calls: Cell<u32>,
}

impl Levels {
    fn new() -> Self {
        Self {
            formats: Vec::new(),
            keys: Vec::new(),
            calls: Cell::new(0),
        }
    }

    fn format(mut self, f: TextureFormat, v: TextureFormatFeatures) -> Self {
        self.formats.push((f, v));
        self
    }

    fn key(mut self, k: FeatureId, l: CapabilityLevel) -> Self {
        self.keys.push((k, l));
        self
    }

    fn calls(&self) -> u32 {
        self.calls.get()
    }

    fn bump(&self) {
        self.calls.set(self.calls.get() + 1);
    }
}

impl Capabilities for Levels {
    fn query(&self, f: FeatureId) -> CapabilityLevel {
        self.bump();
        self.keys
            .iter()
            .find(|(k, _)| *k == f)
            .map_or(CapabilityLevel::S2, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        self.bump();
        &LIMITS
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.bump();
        self.formats
            .iter()
            .find(|(f, _)| *f == format)
            .map_or_else(|| Dev.texture_format_features(format), |(_, v)| *v)
    }
}

fn pass(
    t: &TextureDescriptor<'_>,
    d: &TextureViewDescriptor,
    caps: &Levels,
) -> ResolvedTextureView {
    match resolve_texture_view(t, d, caps) {
        Ok(v) => v,
        Err(e) => panic!("expected Ok, got {e:?} for {t:?} / {d:?}"),
    }
}

fn insufficient(
    t: &TextureDescriptor<'_>,
    d: &TextureViewDescriptor,
    caps: &Levels,
    feature: FeatureId,
    actual: CapabilityLevel,
) {
    assert_eq!(
        resolve_texture_view(t, d, caps),
        Err(ContractError::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
            actual,
        }),
        "{t:?} / {d:?}"
    );
}

const RENDER: TextureUsage = TextureUsage::RENDER_ATTACHMENT;
const STORAGE: TextureUsage = TextureUsage::STORAGE_BINDING;

fn with_usage(usage: TextureUsage) -> TextureDescriptor<'static> {
    let mut t = base();
    t.usage = usage;
    t
}

fn with_format(f: TextureFormat) -> TextureViewDescriptor {
    let mut d = TextureViewDescriptor::new();
    d.format = Some(f);
    d
}

fn with_view_usage(f: Option<TextureFormat>, u: TextureUsage) -> TextureViewDescriptor {
    let mut d = TextureViewDescriptor::new();
    d.format = f;
    d.usage = Some(u);
    d
}

#[test]
fn format_usage_insufficient() {
    use CapabilityLevel as L;
    const SRGB: TextureFormat = TextureFormat::Rgba8UnormSrgb;
    let views = [SRGB];
    for (usage, render, storage) in [
        (STORAGE, Some(L::S2), Some(L::Unsupported)),
        (RENDER, Some(L::Unsupported), Some(L::S2)),
    ] {
        let mut t = with_usage(TextureUsage::TEXTURE_BINDING | usage);
        t.view_formats = &views;
        let caps = Levels::new().format(SRGB, feats(render, storage));

        insufficient(
            &t,
            &with_format(SRGB),
            &caps,
            TEXFORMAT_RGBA8_UNORM_SRGB,
            L::Unsupported,
        );
        let narrowed = with_view_usage(Some(SRGB), TextureUsage::TEXTURE_BINDING);
        assert_eq!(pass(&t, &narrowed, &caps).format(), SRGB);
        // 照らすのは view の形式で、元の形式のままの view は通る。
        assert_eq!(
            pass(&t, &TextureViewDescriptor::new(), &caps).format(),
            TextureFormat::Rgba8Unorm
        );
    }
}

#[test]
fn format_usage_levels() {
    use CapabilityLevel as L;
    for usage in [RENDER, STORAGE] {
        let t = with_usage(TextureUsage::TEXTURE_BINDING | usage);
        let d = TextureViewDescriptor::new();
        let set = |v: Option<CapabilityLevel>| {
            if usage == RENDER {
                feats(v, Some(L::S2))
            } else {
                feats(Some(L::S2), v)
            }
        };
        let dev = |v: TextureFormatFeatures| Levels::new().format(TextureFormat::Rgba8Unorm, v);

        for (level, actual) in [(L::S1, L::S1), (L::Unsupported, L::Unsupported)] {
            insufficient(
                &t,
                &d,
                &dev(set(Some(level))),
                TEXFORMAT_RGBA8_UNORM,
                actual,
            );
        }
        for level in [L::S2, L::S3] {
            pass(&t, &d, &dev(set(Some(level))));
        }
        insufficient(
            &t,
            &d,
            &dev(TextureFormatFeatures::capture_failed()),
            TEXFORMAT_RGBA8_UNORM,
            L::S0,
        );
        insufficient(
            &t,
            &d,
            &dev(set(None)),
            TEXFORMAT_RGBA8_UNORM,
            L::Unsupported,
        );
    }
}

#[test]
fn render_usage_is_checked_before_storage() {
    use CapabilityLevel as L;
    let t = with_usage(TextureUsage::TEXTURE_BINDING | RENDER | STORAGE);
    let d = TextureViewDescriptor::new();
    let dev = |r, s| Levels::new().format(TextureFormat::Rgba8Unorm, feats(Some(r), Some(s)));

    insufficient(
        &t,
        &d,
        &dev(L::Unsupported, L::S1),
        TEXFORMAT_RGBA8_UNORM,
        L::Unsupported,
    );
    insufficient(
        &t,
        &d,
        &dev(L::S1, L::Unsupported),
        TEXFORMAT_RGBA8_UNORM,
        L::S1,
    );
    insufficient(&t, &d, &dev(L::S2, L::S1), TEXFORMAT_RGBA8_UNORM, L::S1);
    pass(&t, &d, &dev(L::S2, L::S2));
}

#[test]
fn multisample_array_level() {
    use CapabilityLevel as L;
    let mut t = layered(2);
    t.sample_count = 4;
    let d = TextureViewDescriptor::new();
    let key = |l| Levels::new().key(FEATURE_MULTISAMPLE_ARRAY, l);

    for l in [L::Unsupported, L::S0, L::S1] {
        insufficient(&t, &d, &key(l), FEATURE_MULTISAMPLE_ARRAY, l);
    }
    assert_eq!(pass(&t, &d, &key(L::S2)).dimension(), V::D2Array);

    let caps = key(L::Unsupported);
    let mut single = layered(1);
    single.sample_count = 4;
    assert_eq!(pass(&single, &dim_only(V::D2), &caps).dimension(), V::D2);
    assert_eq!(pass(&layered(2), &d, &caps).dimension(), V::D2Array);
}

#[test]
fn cube_array_level() {
    use CapabilityLevel as L;
    let t = layered(12);
    let d = dim_only(V::CubeArray);
    let key = |l| Levels::new().key(DOWNLEVEL_CUBE_ARRAY_TEXTURES, l);

    for l in [L::Unsupported, L::S0, L::S1] {
        insufficient(&t, &d, &key(l), DOWNLEVEL_CUBE_ARRAY_TEXTURES, l);
    }
    assert_eq!(pass(&t, &d, &key(L::S2)).dimension(), V::CubeArray);
    assert_eq!(
        pass(&layered(6), &dim_only(V::Cube), &key(L::Unsupported)).dimension(),
        V::Cube
    );
}

#[test]
fn format_usage_is_checked_before_cube_array() {
    use CapabilityLevel as L;
    let mut t = layered(12);
    t.usage = TextureUsage::TEXTURE_BINDING | RENDER;
    let caps = Levels::new()
        .format(
            TextureFormat::Rgba8Unorm,
            feats(Some(L::Unsupported), Some(L::S2)),
        )
        .key(DOWNLEVEL_CUBE_ARRAY_TEXTURES, L::Unsupported);
    insufficient(
        &t,
        &dim_only(V::CubeArray),
        &caps,
        TEXFORMAT_RGBA8_UNORM,
        L::Unsupported,
    );
}

#[test]
fn invalid_argument_comes_before_capability() {
    use CapabilityLevel as L;
    let t = with_usage(TextureUsage::TEXTURE_BINDING | RENDER);
    let caps = Levels::new().format(
        TextureFormat::Rgba8Unorm,
        feats(Some(L::Unsupported), Some(L::S2)),
    );
    let r = resolve_texture_view(&t, &mip(0, Some(6)), &caps);
    assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
    insufficient(
        &t,
        &mip(0, Some(5)),
        &caps,
        TEXFORMAT_RGBA8_UNORM,
        L::Unsupported,
    );
}

#[test]
fn capabilities_are_not_called_on_invalid_argument() {
    use CapabilityLevel as L;
    let all_usage = TextureUsage::TEXTURE_BINDING | RENDER | STORAGE;
    let dead = || {
        Levels::new()
            .format(
                TextureFormat::Rgba8Unorm,
                feats(Some(L::Unsupported), Some(L::Unsupported)),
            )
            .key(FEATURE_MULTISAMPLE_ARRAY, L::Unsupported)
            .key(DOWNLEVEL_CUBE_ARRAY_TEXTURES, L::Unsupported)
    };
    let source = || {
        let mut t = layered(6);
        t.mip_level_count = 5;
        t.usage = all_usage;
        t
    };

    let mut cases: Vec<(&str, TextureDescriptor<'static>, TextureViewDescriptor)> = Vec::new();
    cases.push((
        "usage",
        source(),
        with_view_usage(None, TextureUsage::COPY_DST),
    ));
    let mut transient = source();
    transient.usage = TextureUsage::TRANSIENT_ATTACHMENT | RENDER;
    cases.push(("transient", transient, with_view_usage(None, RENDER)));
    let mut aspect = TextureViewDescriptor::new();
    aspect.aspect = TextureAspect::Plane0;
    cases.push(("aspect", source(), aspect));
    cases.push((
        "format-all",
        source(),
        with_format(TextureFormat::Bgra8Unorm),
    ));
    let mut stencil = TextureDescriptor::new(
        TextureDimension::D2,
        ext(16, 16, 1),
        TextureFormat::Depth32FloatStencil8,
        RENDER,
    );
    stencil.mip_level_count = 1;
    let mut d = TextureViewDescriptor::new();
    d.aspect = TextureAspect::StencilOnly;
    d.format = Some(TextureFormat::Depth32FloatStencil8);
    cases.push(("format-aspect", stencil, d));
    let mut ms = source();
    ms.sample_count = 4;
    cases.push(("multisample", ms, dim_only(V::Cube)));
    cases.push(("dimension", source(), dim_only(V::D1)));
    cases.push((
        "array_layer_count",
        source(),
        layer(Some(V::D2), 0, Some(2)),
    ));
    let mut wide = source();
    wide.size = ext(16, 8, 6);
    cases.push(("cube", wide, dim_only(V::Cube)));
    cases.push(("mip_range", source(), mip(5, None)));
    cases.push(("layer_range", source(), layer(Some(V::D2Array), 6, None)));

    for (name, t, d) in &cases {
        let caps = dead();
        let r = resolve_texture_view(t, d, &caps);
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{name}: {r:?}"
        );
        assert_eq!(caps.calls(), 0, "{name}");
    }

    // 引数が正しければ同じ device の能力を呼ぶ。
    let caps = dead();
    let r = resolve_texture_view(&source(), &TextureViewDescriptor::new(), &caps);
    assert!(
        matches!(r, Err(ContractError::CapabilityInsufficient { .. })),
        "{r:?}"
    );
    assert!(caps.calls() >= 1);
}

#[test]
fn exhaustive_ranges_do_not_panic() {
    const EDGES: [u32; 7] = [0, 1, 5, 6, 7, u32::MAX - 1, u32::MAX];
    let counts: Vec<Option<u32>> = std::iter::once(None)
        .chain(EDGES.iter().copied().map(Some))
        .collect();
    let views = [V::D1, V::D2, V::D2Array, V::Cube, V::CubeArray, V::D3];
    let caps = Levels::new();
    let mut passed = [0u32; 6];

    for layers in [1, 4, 6, 12] {
        let mut t = layered(layers);
        t.mip_level_count = 5;
        for (vi, &view) in views.iter().enumerate() {
            for &bm in &EDGES {
                for &cm in &counts {
                    for &bl in &EDGES {
                        for &cl in &counts {
                            let mut d = layer(Some(view), bl, cl);
                            d.base_mip_level = bm;
                            d.mip_level_count = cm;
                            let first = resolve_texture_view(&t, &d, &caps);
                            assert_eq!(first, resolve_texture_view(&t, &d, &caps));
                            match first {
                                Ok(v) => {
                                    passed[vi] += 1;
                                    assert_eq!(v.dimension(), view);
                                    assert!(v.mip_level_count() >= 1);
                                    assert!(v.array_layer_count() >= 1);
                                    assert_eq!(v.base_mip_level(), bm);
                                    assert_eq!(v.base_array_layer(), bl);
                                    assert!(u64::from(bm) + u64::from(v.mip_level_count()) <= 5);
                                    assert!(
                                        u64::from(bl) + u64::from(v.array_layer_count())
                                            <= u64::from(layers)
                                    );
                                    if let Some(c) = cm {
                                        assert_eq!(v.mip_level_count(), c);
                                    }
                                    if let Some(c) = cl {
                                        assert_eq!(v.array_layer_count(), c);
                                    }
                                }
                                Err(e) => {
                                    assert!(
                                        matches!(e, ContractError::InvalidArgument(_)),
                                        "{e:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // 添字は `views` の順: D1・D2・D2Array・Cube・CubeArray・D3。
    assert_eq!(passed[0], 0);
    assert_eq!(passed[5], 0);
    for i in 1..=4 {
        assert!(passed[i] >= 1, "{:?}", views[i]);
    }
}
