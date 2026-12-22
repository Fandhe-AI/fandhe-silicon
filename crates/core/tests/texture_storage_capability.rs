//! storage texture の束縛の能力の検査を、別の crate から公開のパスだけで確かめる（TASK-1944 のポインタ）。
//!
//! feature なしで流れる。能力の不足は返しの値の全体を照らす。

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
