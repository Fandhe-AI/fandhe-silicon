//! テクスチャの作成の記述子を能力の問合せの値に照らす純粋関数と、その関数が照らす device の鍵の定数（TASK-1942）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばず、`Capabilities` の問合せを呼ぶだけ。

use super::{TextureDescriptor, TextureDimension, TextureUsage};
use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements, satisfies};
use crate::downlevel_key::DOWNLEVEL_VIEW_FORMATS;
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_MULTISAMPLE_ARRAY, FEATURE_TEXTURE_ATOMIC, FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D,
    FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D,
};
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, format_key};

/// 描画先の用途のテクスチャを作れるかを問う鍵。描けるかは `Device::graphics` で見る。
pub const TEXTURE_RENDER_ATTACHMENT: FeatureId = FeatureId("cap:TEXTURE_RENDER_ATTACHMENT");

/// 一時的な描画先の用途のテクスチャを作れるかを問う鍵。描けるかは `Device::graphics` で見る。
pub const TEXTURE_TRANSIENT_ATTACHMENT: FeatureId = FeatureId("cap:TEXTURE_TRANSIENT_ATTACHMENT");

/// サンプル数が 1 より大きいテクスチャを作れるかを問う鍵。描けるかは `Device::graphics` で見る。
pub const TEXTURE_MULTISAMPLE: FeatureId = FeatureId("cap:TEXTURE_MULTISAMPLE");

/// 用途のビットと形式ごとの用途の要素の対応（`TextureUsage` の宣言の順）。
const USAGE_ELEMENTS: [(TextureUsage, TextureFormatFeature); 7] = [
    (TextureUsage::COPY_SRC, TextureFormatFeature::UsageCopySrc),
    (TextureUsage::COPY_DST, TextureFormatFeature::UsageCopyDst),
    (
        TextureUsage::TEXTURE_BINDING,
        TextureFormatFeature::UsageTextureBinding,
    ),
    (
        TextureUsage::STORAGE_BINDING,
        TextureFormatFeature::UsageStorageBinding,
    ),
    (
        TextureUsage::RENDER_ATTACHMENT,
        TextureFormatFeature::UsageRenderAttachment,
    ),
    (
        TextureUsage::TRANSIENT_ATTACHMENT,
        TextureFormatFeature::UsageTransientAttachment,
    ),
    (
        TextureUsage::STORAGE_ATOMIC,
        TextureFormatFeature::UsageStorageAtomic,
    ),
];

/// BC 圧縮形式か。
const fn is_bc(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Bc1RgbaUnorm
            | TextureFormat::Bc1RgbaUnormSrgb
            | TextureFormat::Bc2RgbaUnorm
            | TextureFormat::Bc2RgbaUnormSrgb
            | TextureFormat::Bc3RgbaUnorm
            | TextureFormat::Bc3RgbaUnormSrgb
            | TextureFormat::Bc4RUnorm
            | TextureFormat::Bc4RSnorm
            | TextureFormat::Bc5RgUnorm
            | TextureFormat::Bc5RgSnorm
            | TextureFormat::Bc6hRgbUfloat
            | TextureFormat::Bc6hRgbFloat
            | TextureFormat::Bc7RgbaUnorm
            | TextureFormat::Bc7RgbaUnormSrgb
    )
}

/// 機能の鍵が `S2` を満たすことを求める。
fn require<C: Capabilities + ?Sized>(caps: &C, feature: FeatureId) -> Result<(), ContractError> {
    check_requirements(
        caps,
        &[Requirement {
            feature,
            required: CapabilityLevel::S2,
        }],
    )
}

/// 作成の記述子を能力の問合せの値に上から照らし、最初に足りない 1 件を `CapabilityInsufficient` で返す。
///
/// `validate_texture_descriptor` が `Ok` を返した記述子に使う。`label` と上限は読まない。
///
/// ```
/// use fandhe_silicon_core::capability::{
///     Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
/// };
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::texture::{
///     validate_texture_capabilities, TextureDescriptor, TextureDimension, TextureExtent,
///     TextureUsage, TEXTURE_MULTISAMPLE,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
///
/// static LIMITS: LimitsTable = LimitsTable {
///     max_buffer_bytes: 0,
///     max_dispatch_dims: [0, 0, 0],
///     max_texture_size: 0,
/// };
/// struct Dev(Option<FeatureId>);
/// impl Capabilities for Dev {
///     fn query(&self, key: FeatureId) -> CapabilityLevel {
///         if self.0 == Some(key) {
///             CapabilityLevel::Unsupported
///         } else {
///             CapabilityLevel::S2
///         }
///     }
///     fn limits(&self) -> &LimitsTable {
///         &LIMITS
///     }
///     fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
///         let s2 = CapabilityQuery {
///             level: CapabilityLevel::S2,
///             unsupported_reason: None,
///             evidence: None,
///         };
///         let all: Vec<_> = TextureFormatFeature::ALL.iter().map(|&f| (f, s2)).collect();
///         TextureFormatFeatures::new(s2, &all).unwrap()
///     }
/// }
///
/// let size = TextureExtent { width: 16, height: 16, depth_or_array_layers: 1 };
/// let plain = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// assert_eq!(validate_texture_capabilities(&plain, &Dev(None)), Ok(()));
///
/// let mut ms = TextureDescriptor::new(
///     TextureDimension::D2,
///     size,
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::RENDER_ATTACHMENT,
/// );
/// ms.sample_count = 4;
/// assert_eq!(
///     validate_texture_capabilities(&ms, &Dev(Some(TEXTURE_MULTISAMPLE))),
///     Err(ContractError::CapabilityInsufficient {
///         feature: TEXTURE_MULTISAMPLE,
///         required: CapabilityLevel::S2,
///         actual: CapabilityLevel::Unsupported,
///     }),
/// );
/// ```
///
/// # Errors
///
/// 次を上から順に照らし、最初に当たった 1 件を返す。どれも要る段階は `S2`。
///
/// 1. 形式そのものが要る機能がある形式で、その機能が足りない: `CapabilityInsufficient`（`feature` はその機能）。
/// 2. 3 次元で BC 形式なら BC の 3 次元の機能、ASTC 形式なら ASTC の 3 次元の機能が足りない:
///    `CapabilityInsufficient`（`feature` はその機能）。
/// 3. サンプル数が 1 より大きく、層が 2 以上で、マルチサンプルの配列の機能が足りない:
///    `CapabilityInsufficient`。
/// 4. サンプル数が 1 より大きく、`TEXTURE_MULTISAMPLE` が足りない: `CapabilityInsufficient`。
/// 5. サンプル数が 1 より大きく、形式ごとのそのサンプル数の要素が足りない
///    （2・4・8・16 以外の数は常に足りない扱い）: `CapabilityInsufficient`
///    （`feature` は形式の鍵、`actual` は要素の段階か `Unsupported`）。
///    形式の鍵が無い形式は `InvalidArgument`。
/// 6. 用途に `STORAGE_ATOMIC` を含み、テクスチャの atomic の機能が足りない: `CapabilityInsufficient`。
/// 7. 用途に `RENDER_ATTACHMENT` を含み、`TEXTURE_RENDER_ATTACHMENT` が足りない: `CapabilityInsufficient`。
/// 8. 用途に `TRANSIENT_ATTACHMENT` を含み、`TEXTURE_TRANSIENT_ATTACHMENT` が足りない: `CapabilityInsufficient`。
/// 9. 用途に含まれるビットごとの形式の用途の要素（`TextureUsage` の宣言の順）が足りない:
///    `CapabilityInsufficient`（`feature` は形式の鍵、`actual` は要素の段階）。
///    形式の鍵が無い形式は `InvalidArgument`。
/// 10. `view_formats` に元の形式と違う形式があり、`DOWNLEVEL_VIEW_FORMATS` が足りない: `CapabilityInsufficient`。
pub fn validate_texture_capabilities<C: Capabilities + ?Sized>(
    desc: &TextureDescriptor<'_>,
    caps: &C,
) -> Result<(), ContractError> {
    if let Some(f) = desc.format.required_feature() {
        require(caps, f)?;
    }
    if desc.dimension == TextureDimension::D3 {
        if is_bc(desc.format) {
            require(caps, FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D)?;
        } else if matches!(desc.format, TextureFormat::Astc { .. }) {
            require(caps, FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D)?;
        }
    }
    if desc.sample_count > 1 {
        if desc.size.depth_or_array_layers > 1 {
            require(caps, FEATURE_MULTISAMPLE_ARRAY)?;
        }
        require(caps, TEXTURE_MULTISAMPLE)?;
        check_sample_count(desc, caps)?;
    }
    if desc.usage.contains(TextureUsage::STORAGE_ATOMIC) {
        require(caps, FEATURE_TEXTURE_ATOMIC)?;
    }
    if desc.usage.contains(TextureUsage::RENDER_ATTACHMENT) {
        require(caps, TEXTURE_RENDER_ATTACHMENT)?;
    }
    if desc.usage.contains(TextureUsage::TRANSIENT_ATTACHMENT) {
        require(caps, TEXTURE_TRANSIENT_ATTACHMENT)?;
    }
    check_usages(desc, caps)?;
    if desc.view_formats.iter().any(|f| *f != desc.format) {
        require(caps, DOWNLEVEL_VIEW_FORMATS)?;
    }
    Ok(())
}

/// 形式の鍵を引く。無ければ `InvalidArgument`。
fn format_key_or_err(format: TextureFormat) -> Result<FeatureId, ContractError> {
    format_key(format).ok_or_else(|| {
        ContractError::InvalidArgument(format!(
            "texture capability [format]: texture format {format:?} has no capability key"
        ))
    })
}

/// 用途に含まれるビットごとの形式の用途の要素が `S2` を満たすことを求める。
fn check_usages<C: Capabilities + ?Sized>(
    desc: &TextureDescriptor<'_>,
    caps: &C,
) -> Result<(), ContractError> {
    if desc.usage.is_empty() {
        return Ok(());
    }
    let key = format_key_or_err(desc.format)?;
    let features = caps.texture_format_features(desc.format);
    for (bit, element) in USAGE_ELEMENTS {
        if !desc.usage.contains(bit) {
            continue;
        }
        let actual = features.feature(element).level;
        if !satisfies(actual, CapabilityLevel::S2) {
            return Err(ContractError::CapabilityInsufficient {
                feature: key,
                required: CapabilityLevel::S2,
                actual,
            });
        }
    }
    Ok(())
}

/// 形式ごとのサンプル数の要素が `S2` を満たすことを求める。
fn check_sample_count<C: Capabilities + ?Sized>(
    desc: &TextureDescriptor<'_>,
    caps: &C,
) -> Result<(), ContractError> {
    let key = format_key_or_err(desc.format)?;
    let element = match desc.sample_count {
        2 => Some(TextureFormatFeature::Multisample2),
        4 => Some(TextureFormatFeature::Multisample4),
        8 => Some(TextureFormatFeature::Multisample8),
        16 => Some(TextureFormatFeature::Multisample16),
        _ => None,
    };
    let actual = match element {
        Some(e) => caps.texture_format_features(desc.format).feature(e).level,
        None => CapabilityLevel::Unsupported,
    };
    if satisfies(actual, CapabilityLevel::S2) {
        Ok(())
    } else {
        Err(ContractError::CapabilityInsufficient {
            feature: key,
            required: CapabilityLevel::S2,
            actual,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityQuery, LimitsTable};
    use crate::error::UnsupportedReason;
    use crate::feature_key::FEATURE_TEXTURE_COMPRESSION_BC;
    use crate::texture::{TextureExtent, validate_texture_descriptor};
    use crate::texture_format::{AstcBlock, AstcChannel};
    use crate::texture_format_features::TextureFormatFeatures;
    use crate::texture_format_key::{TEXFORMAT_R32_UINT, TEXFORMAT_RGBA8_UNORM};

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 鍵と要素の段階を差し替えられる `Capabilities`。既定は全部 `S2`。
    struct Caps {
        keys: Vec<(FeatureId, CapabilityLevel)>,
        all_features: Option<CapabilityLevel>,
        elements: Vec<(TextureFormatFeature, CapabilityLevel)>,
    }

    impl Caps {
        fn new() -> Self {
            Self {
                keys: Vec::new(),
                all_features: None,
                elements: Vec::new(),
            }
        }

        fn key(mut self, k: FeatureId, l: CapabilityLevel) -> Self {
            self.keys.push((k, l));
            self
        }

        fn element(mut self, e: TextureFormatFeature, l: CapabilityLevel) -> Self {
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
            unsupported_reason: (level == CapabilityLevel::Unsupported)
                .then_some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    }

    impl Capabilities for Caps {
        fn query(&self, key: FeatureId) -> CapabilityLevel {
            if let Some((_, l)) = self.keys.iter().find(|(k, _)| *k == key) {
                return *l;
            }
            match self.all_features {
                Some(l) if key.0.starts_with("feature:") => l,
                _ => CapabilityLevel::S2,
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            let all: Vec<_> = TextureFormatFeature::ALL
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

    fn run(d: &TextureDescriptor<'_>, caps: &Caps) -> Result<(), ContractError> {
        assert_eq!(
            validate_texture_descriptor(d, 4096, 8192, 1024, 256),
            Ok(())
        );
        validate_texture_capabilities(d, caps)
    }

    fn ci(feature: FeatureId, actual: CapabilityLevel) -> Result<(), ContractError> {
        Err(ContractError::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
            actual,
        })
    }

    const U: CapabilityLevel = CapabilityLevel::Unsupported;
    const S1: CapabilityLevel = CapabilityLevel::S1;
    const RA: TextureUsage = TextureUsage::RENDER_ATTACHMENT;

    fn bc3d() -> TextureDescriptor<'static> {
        desc(
            TextureDimension::D3,
            8,
            8,
            2,
            TextureFormat::Bc1RgbaUnorm,
            TextureUsage::TEXTURE_BINDING,
        )
    }

    fn astc() -> TextureFormat {
        TextureFormat::Astc {
            block: AstcBlock::B6x6,
            channel: AstcChannel::Unorm,
        }
    }

    #[test]
    fn capability_check_plain_texture_is_ok() {
        let d = d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING);
        assert_eq!(run(&d, &Caps::new()), Ok(()));
    }

    #[test]
    fn capability_check_format_feature_missing() {
        let d = desc(
            TextureDimension::D2,
            8,
            8,
            1,
            TextureFormat::Bc1RgbaUnorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_BC, U);
        assert_eq!(run(&d, &caps), ci(FEATURE_TEXTURE_COMPRESSION_BC, U));
    }

    #[test]
    fn capability_check_sliced_3d_bc() {
        let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, S1);
        assert_eq!(
            run(&bc3d(), &caps),
            ci(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, S1)
        );
    }

    #[test]
    fn capability_check_sliced_3d_astc() {
        let d = desc(
            TextureDimension::D3,
            12,
            12,
            2,
            astc(),
            TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new().key(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U);
        assert_eq!(
            run(&d, &caps),
            ci(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U)
        );
    }

    #[test]
    fn capability_check_format_feature_before_sliced_3d() {
        let caps = Caps::new()
            .key(FEATURE_TEXTURE_COMPRESSION_BC, U)
            .key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U);
        assert_eq!(run(&bc3d(), &caps), ci(FEATURE_TEXTURE_COMPRESSION_BC, U));
    }

    #[test]
    fn capability_check_uncompressed_3d_skips_sliced_keys() {
        let d = desc(
            TextureDimension::D3,
            16,
            16,
            2,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new()
            .key(FEATURE_TEXTURE_COMPRESSION_BC_SLICED_3D, U)
            .key(FEATURE_TEXTURE_COMPRESSION_ASTC_SLICED_3D, U);
        assert_eq!(run(&d, &caps), Ok(()));
    }

    #[test]
    fn capability_check_multisample_array() {
        let d = ms(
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
        assert_eq!(run(&d, &caps), ci(FEATURE_MULTISAMPLE_ARRAY, U));
    }

    #[test]
    fn capability_check_multisample_single_layer_skips_array_key() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new().key(FEATURE_MULTISAMPLE_ARRAY, U);
        assert_eq!(run(&d, &caps), Ok(()));
    }

    #[test]
    fn capability_check_multisample_key() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new().key(TEXTURE_MULTISAMPLE, S1);
        assert_eq!(run(&d, &caps), ci(TEXTURE_MULTISAMPLE, S1));
    }

    #[test]
    fn capability_check_multisample_element() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new().element(TextureFormatFeature::Multisample4, U);
        assert_eq!(run(&d, &caps), ci(TEXFORMAT_RGBA8_UNORM, U));
    }

    #[test]
    fn capability_check_multisample_count_without_element() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 32);
        assert_eq!(run(&d, &Caps::new()), ci(TEXFORMAT_RGBA8_UNORM, U));
    }

    #[test]
    fn capability_check_texture_atomic() {
        let d = d2(
            TextureFormat::R32Uint,
            TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC,
        );
        let caps = Caps::new().key(FEATURE_TEXTURE_ATOMIC, U);
        assert_eq!(run(&d, &caps), ci(FEATURE_TEXTURE_ATOMIC, U));
        assert_eq!(run(&d, &Caps::new()), Ok(()));
    }

    #[test]
    fn capability_check_array_key_before_element() {
        let d = ms(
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
            .element(TextureFormatFeature::Multisample4, U);
        assert_eq!(run(&d, &caps), ci(FEATURE_MULTISAMPLE_ARRAY, U));
    }

    #[test]
    fn capability_check_multisample_key_before_element() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new()
            .key(TEXTURE_MULTISAMPLE, U)
            .element(TextureFormatFeature::Multisample4, U);
        assert_eq!(run(&d, &caps), ci(TEXTURE_MULTISAMPLE, U));
    }

    #[test]
    fn capability_check_unrelated_rows_do_not_match() {
        let d = d2(
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_SRC | TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new()
            .all_feature_keys(U)
            .key(TEXTURE_RENDER_ATTACHMENT, U)
            .key(TEXTURE_TRANSIENT_ATTACHMENT, U)
            .key(TEXTURE_MULTISAMPLE, U);
        assert_eq!(run(&d, &caps), Ok(()));
    }

    fn e12() -> TextureDescriptor<'static> {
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

    fn with_views(
        mut d: TextureDescriptor<'static>,
        v: &'static [TextureFormat],
    ) -> TextureDescriptor<'static> {
        d.view_formats = v;
        d
    }

    #[test]
    fn capability_check_render_attachment_key() {
        let d = d2(TextureFormat::Rgba8Unorm, RA);
        let caps = Caps::new().key(TEXTURE_RENDER_ATTACHMENT, U);
        assert_eq!(run(&d, &caps), ci(TEXTURE_RENDER_ATTACHMENT, U));
    }

    #[test]
    fn capability_check_transient_attachment_key() {
        let caps = Caps::new().key(TEXTURE_TRANSIENT_ATTACHMENT, U);
        assert_eq!(
            run(&transient(), &caps),
            ci(TEXTURE_TRANSIENT_ATTACHMENT, U)
        );
    }

    #[test]
    fn capability_check_storage_atomic_usage_element() {
        let caps = Caps::new().element(TextureFormatFeature::UsageStorageAtomic, U);
        assert_eq!(run(&e12(), &caps), ci(TEXFORMAT_R32_UINT, U));
    }

    #[test]
    fn capability_check_atomic_key_before_usage_element() {
        let caps = Caps::new()
            .key(FEATURE_TEXTURE_ATOMIC, U)
            .element(TextureFormatFeature::UsageStorageAtomic, U);
        assert_eq!(run(&e12(), &caps), ci(FEATURE_TEXTURE_ATOMIC, U));
    }

    #[test]
    fn capability_check_usage_elements_follow_bit_order() {
        let d = d2(
            TextureFormat::Rgba8Unorm,
            TextureUsage::COPY_SRC | TextureUsage::TEXTURE_BINDING,
        );
        let caps = Caps::new()
            .element(TextureFormatFeature::UsageCopySrc, S1)
            .element(TextureFormatFeature::UsageTextureBinding, U);
        assert_eq!(run(&d, &caps), ci(TEXFORMAT_RGBA8_UNORM, S1));
    }

    #[test]
    fn capability_check_view_formats_key() {
        let d = with_views(
            d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING),
            &[TextureFormat::Rgba8UnormSrgb],
        );
        let caps = Caps::new().key(DOWNLEVEL_VIEW_FORMATS, U);
        assert_eq!(run(&d, &caps), ci(DOWNLEVEL_VIEW_FORMATS, U));
    }

    #[test]
    fn capability_check_same_view_format_skips_key() {
        let d = with_views(
            d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING),
            &[TextureFormat::Rgba8Unorm],
        );
        let caps = Caps::new().key(DOWNLEVEL_VIEW_FORMATS, U);
        assert_eq!(run(&d, &caps), Ok(()));
    }

    #[test]
    fn capability_check_usage_element_before_view_formats_key() {
        let d = with_views(
            d2(TextureFormat::Rgba8Unorm, TextureUsage::TEXTURE_BINDING),
            &[TextureFormat::Rgba8UnormSrgb],
        );
        let caps = Caps::new()
            .key(DOWNLEVEL_VIEW_FORMATS, U)
            .element(TextureFormatFeature::UsageTextureBinding, U);
        assert_eq!(run(&d, &caps), ci(TEXFORMAT_RGBA8_UNORM, U));
    }

    #[test]
    fn capability_check_multisample_key_before_render_attachment_key() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new()
            .key(TEXTURE_RENDER_ATTACHMENT, U)
            .key(TEXTURE_TRANSIENT_ATTACHMENT, U)
            .key(TEXTURE_MULTISAMPLE, U);
        assert_eq!(run(&d, &caps), ci(TEXTURE_MULTISAMPLE, U));
    }

    #[test]
    fn capability_check_sample_element_before_render_attachment_key() {
        let d = ms(d2(TextureFormat::Rgba8Unorm, RA), 4);
        let caps = Caps::new()
            .key(TEXTURE_RENDER_ATTACHMENT, U)
            .element(TextureFormatFeature::Multisample4, U);
        assert_eq!(run(&d, &caps), ci(TEXFORMAT_RGBA8_UNORM, U));
    }

    #[test]
    fn capability_check_atomic_key_before_render_attachment_key() {
        let d = d2(
            TextureFormat::R32Uint,
            TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC | RA,
        );
        let caps = Caps::new()
            .key(FEATURE_TEXTURE_ATOMIC, U)
            .key(TEXTURE_RENDER_ATTACHMENT, U);
        assert_eq!(run(&d, &caps), ci(FEATURE_TEXTURE_ATOMIC, U));
    }

    #[test]
    fn capability_check_render_key_before_transient_key() {
        let caps = Caps::new()
            .key(TEXTURE_RENDER_ATTACHMENT, U)
            .key(TEXTURE_TRANSIENT_ATTACHMENT, U);
        assert_eq!(run(&transient(), &caps), ci(TEXTURE_RENDER_ATTACHMENT, U));
    }

    #[test]
    fn capability_check_transient_key_before_usage_element() {
        let caps = Caps::new()
            .key(TEXTURE_TRANSIENT_ATTACHMENT, U)
            .element(TextureFormatFeature::UsageRenderAttachment, U);
        assert_eq!(
            run(&transient(), &caps),
            ci(TEXTURE_TRANSIENT_ATTACHMENT, U)
        );
    }

    #[test]
    fn capability_check_key_strings() {
        assert_eq!(TEXTURE_RENDER_ATTACHMENT.0, "cap:TEXTURE_RENDER_ATTACHMENT");
        assert_eq!(
            TEXTURE_TRANSIENT_ATTACHMENT.0,
            "cap:TEXTURE_TRANSIENT_ATTACHMENT"
        );
        assert_eq!(TEXTURE_MULTISAMPLE.0, "cap:TEXTURE_MULTISAMPLE");
    }
}
