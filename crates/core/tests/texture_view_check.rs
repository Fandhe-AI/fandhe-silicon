//! view の既定の解決と引数の拒否を、別の crate から公開のパスだけで確かめる（TASK-1943）。
//!
//! feature なしで流れる。拒否は `ContractError::InvalidArgument` の種類だけを照らし、文言は照らさない。

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::texture::{
    ResolvedTextureView, TextureAspect, TextureDescriptor, TextureDimension, TextureExtent,
    TextureUsage, TextureViewDescriptor, TextureViewDimension, resolve_texture_view,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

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
