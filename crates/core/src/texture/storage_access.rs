//! storage texture の束縛のアクセスの値の型の置き場（TASK-1944）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 値だけを扱う型で、背後実装の API は呼ばない。
//! 書く・読むの問いは [`StorageTextureAccess::writes`]・[`StorageTextureAccess::reads`] が返す。
//! 束縛の用途と、配置とシェーダーの形式・アクセスの照合を値だけで照らす純粋関数も置く。
//! 1 回の dispatch の中の束縛どうしの範囲の重なりを照らす関数も置く。

use super::{
    ResolvedTextureView, TextureHandle, TextureUsage, TextureUsageRole,
    validate_texture_usage_for_role,
};
use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
use crate::error::ContractError;
use crate::feature_key::FEATURE_TEXTURE_ATOMIC;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, format_key};

/// storage texture を `ReadWrite` で束縛できるかを問う鍵。
pub const STORAGE_TEXTURE_READ_WRITE: FeatureId = FeatureId("cap:STORAGE_TEXTURE_READ_WRITE");

/// storage texture の束縛のアクセス。書く・読むは `writes`・`reads` で問う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StorageTextureAccess {
    /// 書き込むだけ（TEX-78）。
    WriteOnly,
    /// 読むだけ（TEX-79）。
    ReadOnly,
    /// 読みと書き込み（TEX-80）。
    ReadWrite,
    /// atomic の操作（TEX-81）。
    Atomic,
}

impl StorageTextureAccess {
    /// 4 値を宣言の順に並べた一覧。
    pub const ALL: &'static [Self] = &[
        Self::WriteOnly,
        Self::ReadOnly,
        Self::ReadWrite,
        Self::Atomic,
    ];

    /// 書き込みを含むなら真。
    ///
    /// ```
    /// use fandhe_silicon_core::texture::StorageTextureAccess;
    /// assert!(StorageTextureAccess::WriteOnly.writes());
    /// assert!(!StorageTextureAccess::ReadOnly.writes());
    /// ```
    pub const fn writes(self) -> bool {
        match self {
            Self::WriteOnly | Self::ReadWrite | Self::Atomic => true,
            Self::ReadOnly => false,
        }
    }

    /// 読みを含むなら真。
    ///
    /// ```
    /// use fandhe_silicon_core::texture::StorageTextureAccess;
    /// assert!(StorageTextureAccess::ReadOnly.reads());
    /// assert!(!StorageTextureAccess::WriteOnly.reads());
    /// ```
    pub const fn reads(self) -> bool {
        match self {
            Self::ReadOnly | Self::ReadWrite | Self::Atomic => true,
            Self::WriteOnly => false,
        }
    }
}

/// storage texture の束縛に要る用途が、申告した用途にそろっているかを判定する。
///
/// `declared` は作成の時に記録した用途を渡す。`Atomic` のときは atomic の用途も要る。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{StorageTextureAccess, TextureUsage, validate_storage_texture_usage};
///
/// let u = TextureUsage::STORAGE_BINDING;
/// assert!(validate_storage_texture_usage(u, StorageTextureAccess::ReadWrite).is_ok());
/// assert!(matches!(
///     validate_storage_texture_usage(u, StorageTextureAccess::Atomic),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// let both = TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC;
/// assert!(validate_storage_texture_usage(both, StorageTextureAccess::Atomic).is_ok());
/// ```
///
/// # Errors
///
/// 要る用途が無いとき `ContractError::InvalidArgument`。
pub fn validate_storage_texture_usage(
    declared: TextureUsage,
    access: StorageTextureAccess,
) -> Result<(), ContractError> {
    validate_texture_usage_for_role(declared, TextureUsageRole::StorageBinding)?;
    if access == StorageTextureAccess::Atomic {
        validate_texture_usage_for_role(declared, TextureUsageRole::StorageAtomic)?;
    }
    Ok(())
}

/// 配置側の形式・アクセスとシェーダー側の形式・アクセスを照合する。
///
/// 形式は完全一致だけを通す。アクセスは同じ値、または配置が `ReadWrite` でシェーダーが `WriteOnly` のときだけ通す。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{StorageTextureAccess as A, validate_storage_texture_shader_access};
/// use fandhe_silicon_core::texture_format::TextureFormat as F;
///
/// assert!(validate_storage_texture_shader_access(F::R32Float, A::ReadWrite, F::R32Float, A::WriteOnly).is_ok());
/// assert!(matches!(
///     validate_storage_texture_shader_access(F::R32Float, A::ReadOnly, F::R32Float, A::WriteOnly),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// assert!(matches!(
///     validate_storage_texture_shader_access(F::R32Float, A::WriteOnly, F::R32Uint, A::WriteOnly),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 形式の不一致、または許さないアクセスの組のとき `ContractError::InvalidArgument`。
pub fn validate_storage_texture_shader_access(
    layout_format: TextureFormat,
    layout_access: StorageTextureAccess,
    shader_format: TextureFormat,
    shader_access: StorageTextureAccess,
) -> Result<(), ContractError> {
    if layout_format != shader_format {
        return Err(ContractError::InvalidArgument(format!(
            "C2: shader format {shader_format:?} does not match layout format {layout_format:?}"
        )));
    }
    if layout_access == shader_access
        || matches!(
            (layout_access, shader_access),
            (
                StorageTextureAccess::ReadWrite,
                StorageTextureAccess::WriteOnly
            )
        )
    {
        return Ok(());
    }
    Err(ContractError::InvalidArgument(format!(
        "C2: shader access {shader_access:?} is not allowed for layout access {layout_access:?}"
    )))
}

/// 宣言したアクセスと形式を、device の能力の問合せの値に照らす。
///
/// ```
/// use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev;
/// impl Capabilities for Dev {
///     fn query(&self, _: FeatureId) -> CapabilityLevel {
///         CapabilityLevel::Unsupported
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
/// }
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{
///     STORAGE_TEXTURE_READ_WRITE, StorageTextureAccess, validate_storage_texture_capability,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let r = validate_storage_texture_capability(
///     StorageTextureAccess::ReadWrite,
///     TextureFormat::R32Float,
///     &Dev,
/// );
/// assert_eq!(
///     r,
///     Err(ContractError::CapabilityInsufficient {
///         feature: STORAGE_TEXTURE_READ_WRITE,
///         required: CapabilityLevel::S2,
///         actual: CapabilityLevel::Unsupported,
///     })
/// );
/// ```
///
/// # Errors
///
/// 次の順に照らし、最初に当たった 1 件を返す。どれも要る段階は `S2`。
///
/// 1. `ReadWrite` で `STORAGE_TEXTURE_READ_WRITE` が、`Atomic` でテクスチャの atomic の機能が足りない:
///    `ContractError::CapabilityInsufficient`（`feature` はその鍵）。
/// 2. 形式の、そのアクセスの要素が足りない: `ContractError::CapabilityInsufficient`
///    （`feature` は形式の鍵、`actual` は要素の段階）。形式の鍵が無い形式は `ContractError::InvalidArgument`。
pub fn validate_storage_texture_capability<C: Capabilities + ?Sized>(
    access: StorageTextureAccess,
    format: TextureFormat,
    caps: &C,
) -> Result<(), ContractError> {
    let (key, element) = match access {
        StorageTextureAccess::WriteOnly => (None, TextureFormatFeature::StorageWriteOnly),
        StorageTextureAccess::ReadOnly => (None, TextureFormatFeature::StorageReadOnly),
        StorageTextureAccess::ReadWrite => (
            Some(STORAGE_TEXTURE_READ_WRITE),
            TextureFormatFeature::StorageReadWrite,
        ),
        StorageTextureAccess::Atomic => (
            Some(FEATURE_TEXTURE_ATOMIC),
            TextureFormatFeature::StorageAtomic,
        ),
    };
    if let Some(feature) = key {
        check_requirements(
            caps,
            &[Requirement {
                feature,
                required: CapabilityLevel::S2,
            }],
        )?;
    }
    let feature = format_key(format).ok_or_else(|| {
        ContractError::InvalidArgument(format!(
            "storage texture [format]: texture format {format:?} has no capability key"
        ))
    })?;
    let actual = caps.texture_format_features(format).feature(element).level;
    if satisfies(actual, CapabilityLevel::S2) {
        Ok(())
    } else {
        Err(ContractError::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
            actual,
        })
    }
}

/// 1 回の dispatch で使うテクスチャの束縛 1 つ。
#[derive(Debug, Clone, Copy)]
pub struct DispatchTextureUse<'a> {
    texture: &'a TextureHandle,
    view: ResolvedTextureView,
    writes: bool,
}

impl<'a> DispatchTextureUse<'a> {
    /// storage texture の束縛。書き込むかは `access` で決まる。
    #[must_use]
    pub const fn storage(
        texture: &'a TextureHandle,
        view: ResolvedTextureView,
        access: StorageTextureAccess,
    ) -> Self {
        Self {
            texture,
            view,
            writes: access.writes(),
        }
    }

    /// 標本化するテクスチャの束縛。
    #[must_use]
    pub const fn sampled(texture: &'a TextureHandle, view: ResolvedTextureView) -> Self {
        Self {
            texture,
            view,
            writes: false,
        }
    }

    /// 同じテクスチャの束縛をまとめる値。
    fn key(&self) -> (u64, u64, u64) {
        (
            self.texture.__backend_device_id(),
            self.texture.__backend_generation(),
            self.texture.__backend_id(),
        )
    }
}

/// 始まりと数で表した 2 つの範囲が重なるか。
fn ranges_overlap(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.0.saturating_add(b.1) && b.0 < a.0.saturating_add(a.1)
}

/// 書き込むアクセスで束縛した範囲（mip の段と層）を、同じ dispatch の別の束縛が使わないことを照らす。
///
/// `uses` は、その dispatch が使う全部の組の、全部のテクスチャの束縛（配列の束縛は要素ごと）を渡す。
/// 書き込む束縛どうしの重なりも拒む。読むだけの束縛どうしの重なりは通す。
/// 面の違いは見ない（同じ段と層なら重なりと扱う）。
///
/// # Errors
///
/// 重なりがあれば `ContractError::InvalidArgument`。
pub fn validate_dispatch_texture_uses(
    uses: &[DispatchTextureUse<'_>],
) -> Result<(), ContractError> {
    let mut sorted: Vec<&DispatchTextureUse<'_>> = uses.iter().collect();
    sorted.sort_by_key(|u| u.key());
    for group in sorted.chunk_by(|a, b| a.key() == b.key()) {
        for (i, written) in group.iter().enumerate().filter(|(_, u)| u.writes) {
            let overlaps = |other: &DispatchTextureUse<'_>| {
                let (a, b) = (&written.view, &other.view);
                ranges_overlap(
                    (a.base_mip_level(), a.mip_level_count()),
                    (b.base_mip_level(), b.mip_level_count()),
                ) && ranges_overlap(
                    (a.base_array_layer(), a.array_layer_count()),
                    (b.base_array_layer(), b.array_layer_count()),
                )
            };
            if group
                .iter()
                .enumerate()
                .any(|(j, other)| i != j && overlaps(other))
            {
                return Err(ContractError::InvalidArgument(
                    "texture subresource written by one binding is used by another binding in the same dispatch"
                        .to_string(),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::StorageTextureAccess::{self, *};
    use super::*;

    fn is_invalid<T: std::fmt::Debug>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn storage_access_usage_table() {
        let b = TextureUsage::STORAGE_BINDING;
        let a = TextureUsage::STORAGE_ATOMIC;
        let all = TextureUsage::COPY_SRC
            | TextureUsage::COPY_DST
            | TextureUsage::TEXTURE_BINDING
            | b
            | TextureUsage::RENDER_ATTACHMENT
            | TextureUsage::TRANSIENT_ATTACHMENT
            | a;
        let declared = [
            (b, true, false),
            (b | a, true, true),
            (a, false, false),
            (TextureUsage::empty(), false, false),
            (all, true, true),
        ];
        for (d, non_atomic_ok, atomic_ok) in declared {
            for acc in StorageTextureAccess::ALL {
                let want = if *acc == Atomic {
                    atomic_ok
                } else {
                    non_atomic_ok
                };
                let r = validate_storage_texture_usage(d, *acc);
                assert_eq!(r.is_ok(), want, "{d:?} {acc:?}");
                if !want {
                    assert!(is_invalid(r));
                }
            }
        }
    }

    #[test]
    fn storage_access_shader_access_table() {
        let f = TextureFormat::R32Float;
        for l in StorageTextureAccess::ALL {
            for s in StorageTextureAccess::ALL {
                let r = validate_storage_texture_shader_access(f, *l, f, *s);
                let ok = l == s || (*l == ReadWrite && *s == WriteOnly);
                assert_eq!(r.is_ok(), ok, "{l:?} {s:?}");
                if !ok {
                    assert!(is_invalid(r));
                }
            }
        }
    }

    #[test]
    fn storage_access_shader_format_mismatch() {
        for (x, y) in [
            (TextureFormat::R32Float, TextureFormat::R32Uint),
            (TextureFormat::Rgba8Unorm, TextureFormat::Rgba8UnormSrgb),
        ] {
            assert!(is_invalid(validate_storage_texture_shader_access(
                x, WriteOnly, y, WriteOnly
            )));
        }
    }

    #[test]
    fn storage_access_rejection_messages_start_with_c2() {
        let f = TextureFormat::R32Float;
        for r in [
            validate_storage_texture_shader_access(f, ReadOnly, f, WriteOnly),
            validate_storage_texture_shader_access(f, ReadOnly, TextureFormat::R32Uint, ReadOnly),
        ] {
            match r {
                Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with("C2:"), "{m}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn storage_access_all_has_four_distinct_values() {
        let all = StorageTextureAccess::ALL;
        assert_eq!(all.len(), 4);
        for i in 0..all.len() {
            for j in (i + 1)..all.len() {
                assert_ne!(all[i], all[j]);
            }
        }
        assert_eq!(all, &[WriteOnly, ReadOnly, ReadWrite, Atomic]);
    }

    #[test]
    fn storage_access_writes_reads_table() {
        let table = [
            (WriteOnly, true, false),
            (ReadOnly, false, true),
            (ReadWrite, true, true),
            (Atomic, true, true),
        ];
        for (a, w, r) in table {
            assert_eq!(a.writes(), w, "{a:?} writes");
            assert_eq!(a.reads(), r, "{a:?} reads");
        }
    }

    #[test]
    fn storage_access_every_value_reads_or_writes() {
        for a in StorageTextureAccess::ALL {
            assert!(a.writes() || a.reads(), "{a:?}");
        }
    }
}
