//! 束縛の種類の宣言と、種類ごとの検査の関数を、外の crate から公開のパスだけで固定する統合テスト（TASK-1999）。
//!
//! 期待は文字列・値のリテラルで書き、製品の関数から作らない。

use std::cell::RefCell;

use fandhe_silicon_core::binding::{
    BindingType, BufferBindingType, SamplerBindingType, TextureSampleType,
    check_acceleration_structure_capability, check_binding_type, check_external_texture_capability,
    check_external_texture_view, check_sampler_binding, check_sampling_pair,
    check_storage_texture_binding, check_texture_binding,
};
use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN, FEATURE_EXPERIMENTAL_RAY_QUERY,
    FEATURE_EXTERNAL_TEXTURE,
};
use fandhe_silicon_core::sampler::{
    CompareFunction, FilterMode, MipmapFilterMode, ResolvedSampler, SamplerDescriptor,
    check_sampler_descriptor,
};
use fandhe_silicon_core::texture::{
    ResolvedTextureView, StorageTextureAccess, TextureAspect, TextureDescriptor, TextureDimension,
    TextureExtent, TextureUsage, TextureViewDescriptor, TextureViewDimension, resolve_texture_view,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const ALL_DIMS: [TextureViewDimension; 6] = [
    TextureViewDimension::D1,
    TextureViewDimension::D2,
    TextureViewDimension::D2Array,
    TextureViewDimension::Cube,
    TextureViewDimension::CubeArray,
    TextureViewDimension::D3,
];

const ALL_SAMPLE_TYPES: [TextureSampleType; 5] = [
    TextureSampleType::Float { filterable: true },
    TextureSampleType::Float { filterable: false },
    TextureSampleType::Depth,
    TextureSampleType::Sint,
    TextureSampleType::Uint,
];

const ALL_SAMPLERS: [SamplerBindingType; 3] = [
    SamplerBindingType::Filtering,
    SamplerBindingType::NonFiltering,
    SamplerBindingType::Comparison,
];

const MSG_MS_2D: &str = "multisampled texture binding must be two-dimensional";
const MSG_MS_FILTERABLE: &str = "multisampled texture binding cannot be filterable";
const MSG_STORAGE_CUBE: &str = "storage texture binding cannot be a cube view";
const MSG_NEAREST: &str = "non-filtering sampler binding requires nearest filters";
const MSG_NEEDS_COMPARE: &str = "comparison sampler binding requires a comparison sampler";
const MSG_NO_COMPARE: &str = "sampler binding does not accept a comparison sampler";
const MSG_SINGLE_ASPECT: &str = "texture view must select a single aspect";
const MSG_SAMPLES: &str = "texture view sample count does not match the binding";
const MSG_KIND: &str = "texture view format does not match the sample type";
const MSG_DIM: &str = "texture view dimension does not match the binding";
const MSG_STORAGE_FORMAT: &str = "storage texture view format does not match the binding";
const MSG_STORAGE_MIP: &str = "storage texture view must have exactly one mip level";
const MSG_EXT_2D: &str = "external texture view must be two-dimensional";
const MSG_EXT_MIP: &str = "external texture view must have exactly one mip level";
const MSG_EXT_SAMPLES: &str = "external texture view must be single-sampled";
const MSG_EXT_FORMAT: &str = "external texture view format is not accepted";
const MSG_EXT_USAGE: &str = "external texture view requires texture binding usage";
const MSG_FILTERING_PAIR: &str = "filtering sampler cannot sample this texture binding";
const MSG_NOT_SAMPLED: &str = "binding type cannot be sampled";

fn bad(msg: &str) -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument(msg.to_string()))
}

fn query(level: CapabilityLevel) -> CapabilityQuery {
    let unsupported_reason = if level == CapabilityLevel::Unsupported {
        Some(UnsupportedReason::NotSupported)
    } else {
        None
    };
    CapabilityQuery {
        level,
        unsupported_reason,
        evidence: None,
    }
}

/// 値を作るための能力。問合せは常に `S2` で、storage 用途の要素だけを持つ。
struct Fixture;

impl Capabilities for Fixture {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S2
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        TextureFormatFeatures::new(
            query(CapabilityLevel::S2),
            &[(
                TextureFormatFeature::UsageStorageBinding,
                query(CapabilityLevel::S2),
            )],
        )
        .unwrap()
    }
}

/// 問合せられた鍵を順に記録し、鍵ごとに決めた段階を返す能力。
struct Counting {
    ray: CapabilityLevel,
    vertex: CapabilityLevel,
    external: CapabilityLevel,
    seen: RefCell<Vec<FeatureId>>,
}

impl Counting {
    fn new(ray: CapabilityLevel, vertex: CapabilityLevel, external: CapabilityLevel) -> Self {
        Self {
            ray,
            vertex,
            external,
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl Capabilities for Counting {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.seen.borrow_mut().push(feature);
        if feature == FEATURE_EXPERIMENTAL_RAY_QUERY {
            self.ray
        } else if feature == FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN {
            self.vertex
        } else if feature == FEATURE_EXTERNAL_TEXTURE {
            self.external
        } else {
            panic!("unexpected feature query");
        }
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// 鍵ごとに違う要求の段階を返す。
fn required(feature: FeatureId) -> CapabilityLevel {
    if feature == FEATURE_EXPERIMENTAL_RAY_QUERY {
        CapabilityLevel::S2
    } else if feature == FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN {
        CapabilityLevel::S3
    } else {
        CapabilityLevel::S1
    }
}

fn sampler(f: impl FnOnce(&mut SamplerDescriptor<'_>)) -> ResolvedSampler {
    let mut d = SamplerDescriptor::default();
    f(&mut d);
    check_sampler_descriptor(&d, &Fixture, |_| CapabilityLevel::S1).unwrap()
}

/// `Filterable` 要素の段階を指定して形式の値を作る。`None` は要素なし。
fn features(filterable: Option<CapabilityLevel>) -> TextureFormatFeatures {
    let list: Vec<(TextureFormatFeature, CapabilityQuery)> = filterable
        .map(|l| (TextureFormatFeature::Filterable, query(l)))
        .into_iter()
        .collect();
    TextureFormatFeatures::new(query(CapabilityLevel::S2), &list).unwrap()
}

fn texture_for(dim: TextureViewDimension, format: TextureFormat) -> TextureDescriptor<'static> {
    let (dimension, width, height, layers) = match dim {
        TextureViewDimension::D1 => (TextureDimension::D1, 8, 1, 1),
        TextureViewDimension::D2 => (TextureDimension::D2, 8, 8, 1),
        TextureViewDimension::D2Array => (TextureDimension::D2, 8, 8, 2),
        TextureViewDimension::Cube => (TextureDimension::D2, 8, 8, 6),
        TextureViewDimension::CubeArray => (TextureDimension::D2, 8, 8, 12),
        TextureViewDimension::D3 => (TextureDimension::D3, 8, 8, 1),
        _ => unreachable!(),
    };
    TextureDescriptor::new(
        dimension,
        TextureExtent {
            width,
            height,
            depth_or_array_layers: layers,
        },
        format,
        TextureUsage::TEXTURE_BINDING | TextureUsage::STORAGE_BINDING | TextureUsage::COPY_SRC,
    )
}

/// 次元と形式を指定し、必要なら記述子を書き換えて view を作る。
fn view_with(
    dim: TextureViewDimension,
    format: TextureFormat,
    edit: impl FnOnce(&mut TextureDescriptor<'static>, &mut TextureViewDescriptor),
) -> ResolvedTextureView {
    let mut tex = texture_for(dim, format);
    let mut vd = TextureViewDescriptor::new();
    vd.dimension = Some(dim);
    edit(&mut tex, &mut vd);
    resolve_texture_view(&tex, &vd, &Fixture).unwrap()
}

fn view(format: TextureFormat) -> ResolvedTextureView {
    view_with(TextureViewDimension::D2, format, |_, _| {})
}

fn tex_binding(ty: TextureSampleType, ms: bool) -> BindingType {
    BindingType::texture(ty, TextureViewDimension::D2, ms)
}

fn check_tex(
    ty: TextureSampleType,
    v: &ResolvedTextureView,
    f: &TextureFormatFeatures,
) -> Result<(), ContractError> {
    check_texture_binding(ty, TextureViewDimension::D2, false, v, 1, f)
}

// BIND-62
#[test]
fn constructors_keep_the_fields() {
    for ty in ALL_SAMPLERS {
        assert!(matches!(BindingType::sampler(ty), BindingType::Sampler { ty: t, .. } if t == ty));
    }
    for ty in ALL_SAMPLE_TYPES {
        for dim in ALL_DIMS {
            for ms in [false, true] {
                let b = BindingType::texture(ty, dim, ms);
                assert!(matches!(
                    b,
                    BindingType::Texture { sample_type, view_dimension, multisampled, .. }
                        if sample_type == ty && view_dimension == dim && multisampled == ms
                ));
            }
        }
    }
    for access in [
        StorageTextureAccess::WriteOnly,
        StorageTextureAccess::ReadOnly,
        StorageTextureAccess::ReadWrite,
        StorageTextureAccess::Atomic,
    ] {
        for dim in ALL_DIMS {
            let b = BindingType::storage_texture(access, TextureFormat::R32Uint, dim);
            assert!(matches!(
                b,
                BindingType::StorageTexture { access: a, format, view_dimension, .. }
                    if a == access && format == TextureFormat::R32Uint && view_dimension == dim
            ));
        }
    }
    for vr in [false, true] {
        assert!(matches!(
            BindingType::acceleration_structure(vr),
            BindingType::AccelerationStructure { vertex_return, .. } if vertex_return == vr
        ));
    }
    assert!(matches!(
        BindingType::external_texture(),
        BindingType::ExternalTexture { .. }
    ));
}

// BIND-64
#[test]
fn multisampled_textures_are_two_dimensional_and_unfilterable() {
    for dim in ALL_DIMS {
        for ms in [false, true] {
            for ty in ALL_SAMPLE_TYPES {
                let got = check_binding_type(&BindingType::texture(ty, dim, ms));
                let want = if !ms {
                    Ok(())
                } else if dim != TextureViewDimension::D2 {
                    bad(MSG_MS_2D)
                } else if ty == (TextureSampleType::Float { filterable: true }) {
                    bad(MSG_MS_FILTERABLE)
                } else {
                    Ok(())
                };
                assert_eq!(got, want, "{dim:?} ms={ms} {ty:?}");
            }
        }
    }
}

// BIND-65
#[test]
fn storage_textures_reject_cube_views() {
    for dim in ALL_DIMS {
        for access in [
            StorageTextureAccess::WriteOnly,
            StorageTextureAccess::ReadOnly,
            StorageTextureAccess::ReadWrite,
            StorageTextureAccess::Atomic,
        ] {
            let got = check_binding_type(&BindingType::storage_texture(
                access,
                TextureFormat::Rgba8Unorm,
                dim,
            ));
            let want = if matches!(
                dim,
                TextureViewDimension::Cube | TextureViewDimension::CubeArray
            ) {
                bad(MSG_STORAGE_CUBE)
            } else {
                Ok(())
            };
            assert_eq!(got, want, "{dim:?} {access:?}");
        }
    }
}

// BIND-62
#[test]
fn buffer_sampler_and_external_declarations_pass() {
    let ok = [
        BindingType::buffer(BufferBindingType::Uniform),
        BindingType::buffer(BufferBindingType::Storage { read_only: true }),
        BindingType::buffer(BufferBindingType::Storage { read_only: false }),
        BindingType::sampler(SamplerBindingType::Filtering),
        BindingType::sampler(SamplerBindingType::NonFiltering),
        BindingType::sampler(SamplerBindingType::Comparison),
        BindingType::acceleration_structure(true),
        BindingType::acceleration_structure(false),
        BindingType::external_texture(),
    ];
    for b in &ok {
        assert_eq!(check_binding_type(b), Ok(()), "{b:?}");
    }
}

// BIND-66
#[test]
fn acceleration_structure_needs_its_features() {
    let ray = FEATURE_EXPERIMENTAL_RAY_QUERY;
    let vtx = FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN;
    let ok = CapabilityLevel::S3;

    let c = Counting::new(ok, ok, ok);
    assert_eq!(
        check_acceleration_structure_capability(false, &c, required),
        Ok(())
    );
    assert_eq!(*c.seen.borrow(), [ray]);

    let c = Counting::new(ok, ok, ok);
    assert_eq!(
        check_acceleration_structure_capability(true, &c, required),
        Ok(())
    );
    assert_eq!(*c.seen.borrow(), [ray, vtx]);

    for actual in [CapabilityLevel::S1, CapabilityLevel::Unsupported] {
        let c = Counting::new(actual, ok, ok);
        assert_eq!(
            check_acceleration_structure_capability(true, &c, required),
            Err(ContractError::CapabilityInsufficient {
                feature: ray,
                required: CapabilityLevel::S2,
                actual,
            })
        );
        assert_eq!(*c.seen.borrow(), [ray]);
    }

    let weak = CapabilityLevel::S2;
    let c = Counting::new(ok, weak, ok);
    assert_eq!(
        check_acceleration_structure_capability(true, &c, required),
        Err(ContractError::CapabilityInsufficient {
            feature: vtx,
            required: CapabilityLevel::S3,
            actual: weak,
        })
    );
    let c = Counting::new(ok, weak, ok);
    assert_eq!(
        check_acceleration_structure_capability(false, &c, required),
        Ok(())
    );
    assert_eq!(*c.seen.borrow(), [ray]);
}

// BIND-67
#[test]
fn external_texture_needs_its_feature() {
    let ext = FEATURE_EXTERNAL_TEXTURE;
    let c = Counting::new(
        CapabilityLevel::S0,
        CapabilityLevel::S0,
        CapabilityLevel::S1,
    );
    assert_eq!(check_external_texture_capability(&c, required), Ok(()));
    assert_eq!(*c.seen.borrow(), [ext]);

    for actual in [CapabilityLevel::S0, CapabilityLevel::Unsupported] {
        let c = Counting::new(CapabilityLevel::S3, CapabilityLevel::S3, actual);
        assert_eq!(
            check_external_texture_capability(&c, required),
            Err(ContractError::CapabilityInsufficient {
                feature: ext,
                required: CapabilityLevel::S1,
                actual,
            })
        );
        assert_eq!(*c.seen.borrow(), [ext]);
    }
}

// BIND-72
#[test]
fn sampler_filters_follow_the_declaration() {
    let modes = [FilterMode::Nearest, FilterMode::Linear];
    let mips = [MipmapFilterMode::Nearest, MipmapFilterMode::Linear];
    for mag in modes {
        for min in modes {
            for mip in mips {
                let s = sampler(|d| {
                    d.mag_filter = mag;
                    d.min_filter = min;
                    d.mipmap_filter = mip;
                });
                let all_nearest = mag == FilterMode::Nearest
                    && min == FilterMode::Nearest
                    && mip == MipmapFilterMode::Nearest;
                let label = format!("{mag:?} {min:?} {mip:?}");
                assert_eq!(
                    check_sampler_binding(SamplerBindingType::Filtering, &s),
                    Ok(()),
                    "{label}"
                );
                let want = if all_nearest {
                    Ok(())
                } else {
                    bad(MSG_NEAREST)
                };
                assert_eq!(
                    check_sampler_binding(SamplerBindingType::NonFiltering, &s),
                    want,
                    "{label}"
                );
                assert_eq!(
                    check_sampler_binding(SamplerBindingType::Comparison, &s),
                    bad(MSG_NEEDS_COMPARE),
                    "{label}"
                );
            }
        }
    }
}

// BIND-73
#[test]
fn sampler_comparison_follows_the_declaration() {
    let plain = sampler(|_| {});
    let cmp = sampler(|d| d.compare = Some(CompareFunction::Less));
    assert_eq!(
        check_sampler_binding(SamplerBindingType::Filtering, &plain),
        Ok(())
    );
    assert_eq!(
        check_sampler_binding(SamplerBindingType::NonFiltering, &plain),
        Ok(())
    );
    assert_eq!(
        check_sampler_binding(SamplerBindingType::Comparison, &plain),
        bad(MSG_NEEDS_COMPARE)
    );
    assert_eq!(
        check_sampler_binding(SamplerBindingType::Filtering, &cmp),
        bad(MSG_NO_COMPARE)
    );
    assert_eq!(
        check_sampler_binding(SamplerBindingType::NonFiltering, &cmp),
        bad(MSG_NO_COMPARE)
    );
    assert_eq!(
        check_sampler_binding(SamplerBindingType::Comparison, &cmp),
        Ok(())
    );
    // フィルタの規則が比較の規則より先に当たる。
    let cmp_linear = sampler(|d| {
        d.compare = Some(CompareFunction::Less);
        d.mag_filter = FilterMode::Linear;
    });
    assert_eq!(
        check_sampler_binding(SamplerBindingType::NonFiltering, &cmp_linear),
        bad(MSG_NEAREST)
    );
}

// BIND-74
#[test]
fn float_declarations_follow_filterability() {
    let filterable = TextureSampleType::Float { filterable: true };
    let unfilterable = TextureSampleType::Float { filterable: false };
    let rgba = view(TextureFormat::Rgba8Unorm);

    assert_eq!(
        check_tex(filterable, &rgba, &features(Some(CapabilityLevel::S2))),
        Ok(())
    );
    for f in [
        Some(CapabilityLevel::S1),
        Some(CapabilityLevel::Unsupported),
        None,
    ] {
        assert_eq!(
            check_tex(filterable, &rgba, &features(f)),
            bad(MSG_KIND),
            "{f:?}"
        );
    }
    let depth = view(TextureFormat::Depth24Plus);
    assert_eq!(
        check_tex(filterable, &depth, &features(Some(CapabilityLevel::S2))),
        bad(MSG_KIND)
    );

    let none = features(None);
    for fmt in [
        TextureFormat::Rgba8Unorm,
        TextureFormat::R32Float,
        TextureFormat::Depth32Float,
    ] {
        assert_eq!(
            check_tex(unfilterable, &view(fmt), &none),
            Ok(()),
            "{fmt:?}"
        );
    }
    for fmt in [TextureFormat::R32Uint, TextureFormat::R32Sint] {
        assert_eq!(
            check_tex(unfilterable, &view(fmt), &none),
            bad(MSG_KIND),
            "{fmt:?}"
        );
    }
    let stencil = view_with(
        TextureViewDimension::D2,
        TextureFormat::Depth24PlusStencil8,
        |_, vd| vd.aspect = TextureAspect::StencilOnly,
    );
    assert_eq!(check_tex(unfilterable, &stencil, &none), bad(MSG_KIND));
}

// BIND-76
#[test]
fn depth_and_integer_declarations() {
    let none = features(None);
    let depth_only = |fmt| {
        view_with(TextureViewDimension::D2, fmt, |_, vd| {
            vd.aspect = TextureAspect::DepthOnly
        })
    };
    let stencil_only = |fmt| {
        view_with(TextureViewDimension::D2, fmt, |_, vd| {
            vd.aspect = TextureAspect::StencilOnly
        })
    };

    let depth_views = [
        view(TextureFormat::Depth16Unorm),
        view(TextureFormat::Depth24Plus),
        view(TextureFormat::Depth32Float),
        depth_only(TextureFormat::Depth24PlusStencil8),
        depth_only(TextureFormat::Depth32FloatStencil8),
    ];
    for v in &depth_views {
        assert_eq!(check_tex(TextureSampleType::Depth, v, &none), Ok(()));
        assert_eq!(check_tex(TextureSampleType::Sint, v, &none), bad(MSG_KIND));
        assert_eq!(check_tex(TextureSampleType::Uint, v, &none), bad(MSG_KIND));
    }
    for fmt in [
        TextureFormat::Rgba8Unorm,
        TextureFormat::R32Uint,
        TextureFormat::R32Sint,
    ] {
        assert_eq!(
            check_tex(TextureSampleType::Depth, &view(fmt), &none),
            bad(MSG_KIND),
            "{fmt:?}"
        );
    }

    for fmt in [
        TextureFormat::R32Sint,
        TextureFormat::Rgba8Sint,
        TextureFormat::Rg16Sint,
    ] {
        let v = view(fmt);
        assert_eq!(check_tex(TextureSampleType::Sint, &v, &none), Ok(()));
        assert_eq!(check_tex(TextureSampleType::Uint, &v, &none), bad(MSG_KIND));
    }
    for fmt in [
        TextureFormat::R32Uint,
        TextureFormat::Rgba8Uint,
        TextureFormat::Rgb10a2Uint,
    ] {
        let v = view(fmt);
        assert_eq!(check_tex(TextureSampleType::Uint, &v, &none), Ok(()));
        assert_eq!(check_tex(TextureSampleType::Sint, &v, &none), bad(MSG_KIND));
    }
    for ty in [
        TextureSampleType::Sint,
        TextureSampleType::Uint,
        TextureSampleType::Depth,
    ] {
        let v = view(TextureFormat::Rgba8Unorm);
        assert_eq!(check_tex(ty, &v, &none), bad(MSG_KIND), "{ty:?}");
    }

    let st = stencil_only(TextureFormat::Depth24PlusStencil8);
    for ty in ALL_SAMPLE_TYPES {
        let want = if ty == TextureSampleType::Uint {
            Ok(())
        } else {
            bad(MSG_KIND)
        };
        assert_eq!(
            check_tex(ty, &st, &features(Some(CapabilityLevel::S2))),
            want,
            "{ty:?}"
        );
    }

    for fmt in [
        TextureFormat::Depth24PlusStencil8,
        TextureFormat::Depth32FloatStencil8,
    ] {
        let v = view(fmt);
        for ty in ALL_SAMPLE_TYPES {
            assert_eq!(
                check_tex(ty, &v, &none),
                bad(MSG_SINGLE_ASPECT),
                "{fmt:?} {ty:?}"
            );
        }
    }
}

// BIND-64
#[test]
fn texture_samples_and_dimension_must_match() {
    let unfilterable = TextureSampleType::Float { filterable: false };
    let rgba = view(TextureFormat::Rgba8Unorm);
    let none = features(None);
    for n in [0u32, 1, 2, 4] {
        for ms in [false, true] {
            let got =
                check_texture_binding(unfilterable, TextureViewDimension::D2, ms, &rgba, n, &none);
            let want = if (n == 1 && !ms) || (n >= 2 && ms) {
                Ok(())
            } else {
                bad(MSG_SAMPLES)
            };
            assert_eq!(got, want, "n={n} ms={ms}");
        }
    }

    for decl in [
        TextureViewDimension::D1,
        TextureViewDimension::D2Array,
        TextureViewDimension::Cube,
        TextureViewDimension::CubeArray,
        TextureViewDimension::D3,
    ] {
        let got = check_texture_binding(unfilterable, decl, false, &rgba, 1, &none);
        assert_eq!(got, bad(MSG_DIM), "{decl:?}");
    }
    let array = view_with(
        TextureViewDimension::D2Array,
        TextureFormat::Rgba8Unorm,
        |_, _| {},
    );
    assert_eq!(
        check_texture_binding(
            unfilterable,
            TextureViewDimension::D2,
            false,
            &array,
            1,
            &none
        ),
        bad(MSG_DIM)
    );
    assert_eq!(
        check_texture_binding(
            unfilterable,
            TextureViewDimension::D2Array,
            false,
            &array,
            1,
            &none
        ),
        Ok(())
    );

    // 標本の数 → 種別 → 次元の順。
    let uint = TextureSampleType::Uint;
    assert_eq!(
        check_texture_binding(uint, TextureViewDimension::D2, false, &rgba, 0, &none),
        bad(MSG_SAMPLES)
    );
    assert_eq!(
        check_texture_binding(uint, TextureViewDimension::D2Array, false, &rgba, 1, &none),
        bad(MSG_KIND)
    );
}

fn storage_view(format: TextureFormat, dim: TextureViewDimension) -> ResolvedTextureView {
    view_with(dim, format, |_, _| {})
}

// BIND-65
#[test]
fn storage_view_must_match() {
    let rgba = TextureFormat::Rgba8Unorm;
    let srgb = TextureFormat::Rgba8UnormSrgb;
    let d2 = TextureViewDimension::D2;
    let v = storage_view(rgba, d2);
    assert_eq!(check_storage_texture_binding(rgba, d2, &v), Ok(()));
    assert_eq!(
        check_storage_texture_binding(rgba, TextureViewDimension::D2Array, &v),
        bad(MSG_DIM)
    );

    // 形式は完全一致で、sRGB の対も違う。
    assert_eq!(
        check_storage_texture_binding(srgb, d2, &v),
        bad(MSG_STORAGE_FORMAT)
    );
    let srgb_view = view_with(d2, rgba, |t, vd| {
        t.view_formats = &[TextureFormat::Rgba8UnormSrgb];
        vd.format = Some(TextureFormat::Rgba8UnormSrgb);
    });
    assert_eq!(check_storage_texture_binding(srgb, d2, &srgb_view), Ok(()));
    assert_eq!(
        check_storage_texture_binding(rgba, d2, &srgb_view),
        bad(MSG_STORAGE_FORMAT)
    );

    // mip の段の数。
    let two_mips = view_with(d2, rgba, |t, _| t.mip_level_count = 2);
    assert_eq!(
        check_storage_texture_binding(rgba, d2, &two_mips),
        bad(MSG_STORAGE_MIP)
    );
    let one_of_two = view_with(d2, rgba, |t, vd| {
        t.mip_level_count = 2;
        vd.mip_level_count = Some(1);
    });
    assert_eq!(check_storage_texture_binding(rgba, d2, &one_of_two), Ok(()));

    // 次元 → 形式 → mip の順。
    assert_eq!(
        check_storage_texture_binding(srgb, TextureViewDimension::D2Array, &two_mips),
        bad(MSG_DIM)
    );
    assert_eq!(
        check_storage_texture_binding(srgb, d2, &two_mips),
        bad(MSG_STORAGE_FORMAT)
    );
}

// BIND-67
#[test]
fn external_texture_view_limits() {
    for fmt in [
        TextureFormat::Rgba8Unorm,
        TextureFormat::Bgra8Unorm,
        TextureFormat::Rgba16Float,
    ] {
        assert_eq!(
            check_external_texture_view(&view(fmt), 1),
            Ok(()),
            "{fmt:?}"
        );
    }
    let rgba = TextureFormat::Rgba8Unorm;
    let d2 = TextureViewDimension::D2;

    let array = view_with(TextureViewDimension::D2Array, rgba, |_, _| {});
    assert_eq!(check_external_texture_view(&array, 1), bad(MSG_EXT_2D));
    let mips = view_with(d2, rgba, |t, _| t.mip_level_count = 2);
    assert_eq!(check_external_texture_view(&mips, 1), bad(MSG_EXT_MIP));
    let ok = view(rgba);
    for n in [0, 4] {
        assert_eq!(
            check_external_texture_view(&ok, n),
            bad(MSG_EXT_SAMPLES),
            "{n}"
        );
    }
    let r8 = view(TextureFormat::R8Unorm);
    assert_eq!(check_external_texture_view(&r8, 1), bad(MSG_EXT_FORMAT));
    let copy_only = view_with(d2, rgba, |t, vd| {
        t.usage = TextureUsage::TEXTURE_BINDING | TextureUsage::COPY_SRC;
        vd.usage = Some(TextureUsage::COPY_SRC);
    });
    assert_eq!(
        check_external_texture_view(&copy_only, 1),
        bad(MSG_EXT_USAGE)
    );

    // 2 つ当たるときは前の規則が先。
    let array_mips = view_with(TextureViewDimension::D2Array, rgba, |t, _| {
        t.mip_level_count = 2
    });
    assert_eq!(check_external_texture_view(&array_mips, 1), bad(MSG_EXT_2D));
    assert_eq!(check_external_texture_view(&mips, 4), bad(MSG_EXT_MIP));
    assert_eq!(check_external_texture_view(&r8, 4), bad(MSG_EXT_SAMPLES));
    let r8_copy = view_with(d2, TextureFormat::R8Unorm, |_, vd| {
        vd.usage = Some(TextureUsage::COPY_SRC)
    });
    assert_eq!(
        check_external_texture_view(&r8_copy, 1),
        bad(MSG_EXT_FORMAT)
    );
}

// BIND-71
#[test]
fn sampling_pairs() {
    for sampler in ALL_SAMPLERS {
        for ty in ALL_SAMPLE_TYPES {
            let rejected = sampler == SamplerBindingType::Filtering
                && matches!(
                    ty,
                    TextureSampleType::Float { filterable: false }
                        | TextureSampleType::Sint
                        | TextureSampleType::Uint
                );
            let want = if rejected {
                bad(MSG_FILTERING_PAIR)
            } else {
                Ok(())
            };
            assert_eq!(
                check_sampling_pair(&tex_binding(ty, false), sampler),
                want,
                "{sampler:?} {ty:?}"
            );
        }
        assert_eq!(
            check_sampling_pair(&BindingType::external_texture(), sampler),
            Ok(())
        );
        let others = [
            BindingType::buffer(BufferBindingType::Uniform),
            BindingType::sampler(SamplerBindingType::Filtering),
            BindingType::storage_texture(
                StorageTextureAccess::WriteOnly,
                TextureFormat::Rgba8Unorm,
                TextureViewDimension::D2,
            ),
            BindingType::acceleration_structure(false),
        ];
        for b in &others {
            assert_eq!(
                check_sampling_pair(b, sampler),
                bad(MSG_NOT_SAMPLED),
                "{b:?}"
            );
        }
    }
}
