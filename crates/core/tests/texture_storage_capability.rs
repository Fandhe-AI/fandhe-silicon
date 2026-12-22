//! storage texture の束縛の能力の検査と、1 回の dispatch の中のテクスチャの使い方の検査を、別の crate から公開のパスだけで確かめる（TASK-1944 のポインタ）。
//!
//! feature なしで流れる。能力の不足は返しの値の全体を照らし、`InvalidArgument` は種類だけを照らす。

use std::cell::{Cell, RefCell};

use CapabilityLevel::{S0, S1, S2, S3, S6, Unsupported as U};
use StorageTextureAccess as A;
use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::feature_key::FEATURE_TEXTURE_ATOMIC;
use fandhe_silicon_core::texture::*;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{
    TextureFormatFeature as F, TextureFormatFeatures,
};
use fandhe_silicon_core::texture_format_key::TEXFORMAT_R32_FLOAT;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

struct Caps {
    key: Option<(FeatureId, CapabilityLevel)>,
    element: Option<(F, CapabilityLevel)>,
    asked: RefCell<Vec<FeatureId>>,
    formats: Cell<u32>,
}
fn caps(key: Option<(FeatureId, CapabilityLevel)>, element: Option<(F, CapabilityLevel)>) -> Caps {
    Caps {
        key,
        element,
        asked: RefCell::default(),
        formats: Cell::new(0),
    }
}
fn q(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: (level == U).then_some(UnsupportedReason::NotSupported),
        evidence: (level != U).then_some(CapabilityEvidence::RuntimeApi),
    }
}
const FLAGS: [F; 4] = [
    F::StorageWriteOnly,
    F::StorageReadOnly,
    F::StorageReadWrite,
    F::StorageAtomic,
];
impl Capabilities for Caps {
    fn query(&self, f: FeatureId) -> CapabilityLevel {
        self.asked.borrow_mut().push(f);
        match self.key {
            Some((k, l)) if k == f => l,
            _ => S2,
        }
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.formats.set(self.formats.get() + 1);
        let mut all = vec![(F::UsageStorageBinding, q(S2))];
        all.extend(FLAGS.map(|f| {
            (
                f,
                q(match self.element {
                    Some((e, l)) if e == f => l,
                    _ => S2,
                }),
            )
        }));
        TextureFormatFeatures::new(q(S2), &all).unwrap()
    }
}
const ROWS: [(A, Option<FeatureId>, F); 4] = [
    (A::WriteOnly, None, F::StorageWriteOnly),
    (A::ReadOnly, None, F::StorageReadOnly),
    (
        A::ReadWrite,
        Some(STORAGE_TEXTURE_READ_WRITE),
        F::StorageReadWrite,
    ),
    (A::Atomic, Some(FEATURE_TEXTURE_ATOMIC), F::StorageAtomic),
];
fn run(a: A, c: &Caps) -> Result<(), ContractError> {
    validate_storage_texture_capability(a, TextureFormat::R32Float, c)
}

#[test]
fn key_and_element_of_each_access() {
    assert_eq!(
        STORAGE_TEXTURE_READ_WRITE.0,
        "cap:STORAGE_TEXTURE_READ_WRITE"
    );
    for (a, key, own) in ROWS {
        let c = caps(None, None);
        assert_eq!(run(a, &c), Ok(()));
        assert_eq!(*c.asked.borrow(), key.into_iter().collect::<Vec<_>>());
        for e in FLAGS {
            for l in [U, S1, S2, S3, S6] {
                let want = if e == own && !matches!(l, S2 | S3 | S6) {
                    Err(ContractError::CapabilityInsufficient {
                        feature: TEXFORMAT_R32_FLOAT,
                        required: S2,
                        actual: l,
                    })
                } else {
                    Ok(())
                };
                assert_eq!(run(a, &caps(None, Some((e, l)))), want, "{a:?} {e:?} {l:?}");
            }
        }
        for k in [STORAGE_TEXTURE_READ_WRITE, FEATURE_TEXTURE_ATOMIC] {
            for l in [U, S0, S1, S2, S6] {
                let c = caps(Some((k, l)), Some((own, U)));
                let device = key == Some(k) && !matches!(l, S2 | S6);
                let feature = if device { k } else { TEXFORMAT_R32_FLOAT };
                assert_eq!(
                    run(a, &c),
                    Err(ContractError::CapabilityInsufficient {
                        feature,
                        required: S2,
                        actual: if device { l } else { U }
                    })
                );
                assert_eq!(c.formats.get(), u32::from(!device));
            }
        }
    }
}

fn tex(id: u64, generation: u64, device: u64) -> (TextureHandle, TextureDescriptor<'static>) {
    let mut d = TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 16,
            height: 16,
            depth_or_array_layers: 4,
        },
        TextureFormat::R32Float,
        TextureUsage::STORAGE_BINDING | TextureUsage::TEXTURE_BINDING,
    );
    d.mip_level_count = 4;
    (TextureHandle::__backend_new(generation, id, device, &d), d)
}
fn view(
    d: &TextureDescriptor<'_>,
    mip: u32,
    mips: u32,
    layer: u32,
    layers: u32,
) -> ResolvedTextureView {
    let mut v = TextureViewDescriptor::new();
    v.dimension = Some(TextureViewDimension::D2Array);
    v.base_mip_level = mip;
    v.mip_level_count = Some(mips);
    v.base_array_layer = layer;
    v.array_layer_count = Some(layers);
    resolve_texture_view(d, &v, &caps(None, None)).unwrap()
}
#[test]
fn a_written_range_is_used_by_one_binding_only() {
    let (t, d) = tex(1, 1, 1);
    let base = view(&d, 1, 1, 1, 2);
    let ranges = [
        ((1, 1, 1, 2), true),
        ((0, 2, 0, 2), true),
        ((0, 4, 2, 2), true),
        ((0, 1, 1, 2), false),
        ((2, 2, 1, 2), false),
        ((1, 1, 0, 1), false),
        ((1, 1, 3, 1), false),
    ];
    for a in A::ALL {
        for ((m, n, l, k), overlap) in ranges {
            let v = view(&d, m, n, l, k);
            let first = DispatchTextureUse::storage(&t, base, *a);
            let mut others = vec![(DispatchTextureUse::sampled(&t, v), false)];
            others.extend(
                A::ALL
                    .iter()
                    .map(|b| (DispatchTextureUse::storage(&t, v, *b), b.writes())),
            );
            for (o, w) in others {
                let bad = overlap && (a.writes() || w);
                for uses in [[first, o], [o, first]] {
                    let r = validate_dispatch_texture_uses(&uses);
                    assert_eq!(
                        matches!(r, Err(ContractError::InvalidArgument(_))),
                        bad,
                        "{uses:?}"
                    );
                    assert_eq!(r.is_ok(), !bad);
                }
            }
        }
    }
    assert_eq!(validate_dispatch_texture_uses(&[]), Ok(()));
    assert_eq!(
        validate_dispatch_texture_uses(&[DispatchTextureUse::storage(&t, base, A::WriteOnly)]),
        Ok(())
    );
}
#[test]
fn other_textures_do_not_collide_and_order_does_not_matter() {
    let (t, d) = tex(1, 1, 1);
    let v = view(&d, 0, 4, 0, 4);
    let w = DispatchTextureUse::storage(&t, v, A::Atomic);
    for (id, g, dev) in [(2, 1, 1), (1, 2, 1), (1, 1, 2)] {
        let (o, _) = tex(id, g, dev);
        let s = DispatchTextureUse::sampled(&o, v);
        assert_eq!(validate_dispatch_texture_uses(&[s, w, s, s]), Ok(()));
        assert!(
            validate_dispatch_texture_uses(&[w, s, s, DispatchTextureUse::sampled(&t, v)]).is_err()
        );
    }
}
#[test]
fn different_aspects_of_one_range_still_collide() {
    let (_, mut d) = tex(1, 1, 1);
    d.format = TextureFormat::Depth24PlusStencil8;
    let t = TextureHandle::__backend_new(1, 1, 1, &d);
    let [depth, stencil] = [TextureAspect::DepthOnly, TextureAspect::StencilOnly].map(|aspect| {
        let mut v = TextureViewDescriptor::new();
        v.aspect = aspect;
        v.mip_level_count = Some(1);
        v.array_layer_count = Some(1);
        resolve_texture_view(&d, &v, &caps(None, None)).unwrap()
    });
    for (a, b) in [(depth, stencil), (stencil, depth)] {
        let uses = [
            DispatchTextureUse::storage(&t, a, A::WriteOnly),
            DispatchTextureUse::sampled(&t, b),
        ];
        assert!(matches!(
            validate_dispatch_texture_uses(&uses),
            Err(ContractError::InvalidArgument(_))
        ));
    }
}
