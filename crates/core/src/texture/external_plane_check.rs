//! 外部テクスチャの平面を照らす純粋関数（TASK-373）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばない。

use super::{ExternalTextureFormat, ResolvedTextureView, TextureUsage, TextureViewDimension};
use crate::capability::CapabilityLevel;
use crate::capability_requirement::satisfies;
use crate::error::ContractError;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};

/// 外部テクスチャの平面 1 つ分の、照らすための値。
///
/// 値は呼び手が作成時の記録から渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExternalTexturePlane {
    /// 解決済みの view の値。
    pub view: ResolvedTextureView,
    /// 元のテクスチャのサンプル数。
    pub sample_count: u32,
    /// view の形式の能力。
    pub features: TextureFormatFeatures,
}

impl ExternalTexturePlane {
    /// 3 つの値から組み立てる。検査はしない。
    #[must_use]
    pub const fn new(
        view: ResolvedTextureView,
        sample_count: u32,
        features: TextureFormatFeatures,
    ) -> Self {
        Self {
            view,
            sample_count,
            features,
        }
    }
}

/// 浮動小数として標本化する形式の成分の数。整数・深度・ステンシル・多平面は `None`。
///
/// 形式が増えたらコンパイルで止まるよう、`_` の腕を置かない。
fn float_component_count(format: TextureFormat) -> Option<u32> {
    use TextureFormat as F;
    match format {
        F::R8Unorm
        | F::R8Snorm
        | F::R16Unorm
        | F::R16Snorm
        | F::R16Float
        | F::R32Float
        | F::Bc4RUnorm
        | F::Bc4RSnorm
        | F::EacR11Unorm
        | F::EacR11Snorm => Some(1),
        F::Rg8Unorm
        | F::Rg8Snorm
        | F::Rg16Unorm
        | F::Rg16Snorm
        | F::Rg16Float
        | F::Rg32Float
        | F::Bc5RgUnorm
        | F::Bc5RgSnorm
        | F::EacRg11Unorm
        | F::EacRg11Snorm => Some(2),
        F::Rgb9e5Ufloat
        | F::Rg11b10Ufloat
        | F::Bc6hRgbUfloat
        | F::Bc6hRgbFloat
        | F::Etc2Rgb8Unorm
        | F::Etc2Rgb8UnormSrgb => Some(3),
        F::Rgba8Unorm
        | F::Rgba8UnormSrgb
        | F::Rgba8Snorm
        | F::Bgra8Unorm
        | F::Bgra8UnormSrgb
        | F::Rgb10a2Unorm
        | F::Rgba16Unorm
        | F::Rgba16Snorm
        | F::Rgba16Float
        | F::Rgba32Float
        | F::Bc1RgbaUnorm
        | F::Bc1RgbaUnormSrgb
        | F::Bc2RgbaUnorm
        | F::Bc2RgbaUnormSrgb
        | F::Bc3RgbaUnorm
        | F::Bc3RgbaUnormSrgb
        | F::Bc7RgbaUnorm
        | F::Bc7RgbaUnormSrgb
        | F::Etc2Rgb8A1Unorm
        | F::Etc2Rgb8A1UnormSrgb
        | F::Etc2Rgba8Unorm
        | F::Etc2Rgba8UnormSrgb
        | F::Astc { .. } => Some(4),
        F::R8Uint
        | F::R8Sint
        | F::R16Uint
        | F::R16Sint
        | F::Rg8Uint
        | F::Rg8Sint
        | F::R32Uint
        | F::R32Sint
        | F::Rg16Uint
        | F::Rg16Sint
        | F::Rgba8Uint
        | F::Rgba8Sint
        | F::Rgb10a2Uint
        | F::R64Uint
        | F::Rg32Uint
        | F::Rg32Sint
        | F::Rgba16Uint
        | F::Rgba16Sint
        | F::Rgba32Uint
        | F::Rgba32Sint
        | F::Stencil8
        | F::Depth16Unorm
        | F::Depth24Plus
        | F::Depth24PlusStencil8
        | F::Depth32Float
        | F::Depth32FloatStencil8
        | F::NV12
        | F::P010 => None,
    }
}

/// `format` の平面 `index` が要る成分の数。
const fn required_components(format: ExternalTextureFormat, index: usize) -> u32 {
    match format {
        ExternalTextureFormat::Rgba => 4,
        ExternalTextureFormat::Nv12 => {
            if index == 0 {
                1
            } else {
                2
            }
        }
        ExternalTextureFormat::Yu12 => 1,
    }
}

/// 平面の番号を入れた `InvalidArgument` を組む。
fn reject(index: usize, detail: &str) -> ContractError {
    ContractError::InvalidArgument(format!("external texture plane {index} {detail}"))
}

/// 外部テクスチャの平面を `format` に照らす。
///
/// # Errors
///
/// 平面の数を `format.plane_count()` と照らし、続けて平面を先頭から次の順に照らして、
/// 最初に当たった 1 件を `InvalidArgument` で返す。平面の番号は 0 から。
///
/// 1. サンプル数が 1。
/// 2. view の次元が `D2`。
/// 3. 浮動小数の形式で、`Filterable` が段階 `S2` を満たす。
/// 4. 成分の数が合う（`Rgba` は 4、`Nv12` は 1 と 2、`Yu12` はどれも 1）。
/// 5. view の用途に `TEXTURE_BINDING` がある。
pub fn validate_external_texture_planes(
    format: ExternalTextureFormat,
    planes: &[ExternalTexturePlane],
) -> Result<(), ContractError> {
    let expected = format.plane_count();
    if planes.len() != expected {
        return Err(ContractError::InvalidArgument(format!(
            "external texture format needs {expected} planes, got {}",
            planes.len()
        )));
    }
    for (index, plane) in planes.iter().enumerate() {
        if plane.sample_count != 1 {
            return Err(reject(index, "must be single-sampled"));
        }
        if plane.view.dimension() != TextureViewDimension::D2 {
            return Err(reject(index, "must be two-dimensional"));
        }
        let filterable = satisfies(
            plane
                .features
                .feature(TextureFormatFeature::Filterable)
                .level,
            CapabilityLevel::S2,
        );
        let components = float_component_count(plane.view.format()).filter(|_| filterable);
        let Some(components) = components else {
            return Err(reject(index, "must have a filterable float format"));
        };
        if components != required_components(format, index) {
            return Err(reject(index, "has the wrong number of components"));
        }
        if !plane.view.usage().contains(TextureUsage::TEXTURE_BINDING) {
            return Err(reject(index, "requires texture binding usage"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{TextureSampleType, check_texture_binding};
    use crate::capability::{Capabilities, CapabilityQuery, FeatureId, LimitsTable};
    use crate::texture::{
        TextureAspect, TextureDescriptor, TextureDimension, TextureExtent, TextureViewDescriptor,
        resolve_texture_view,
    };

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    struct Dev;

    impl Capabilities for Dev {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn features(filterable: bool) -> TextureFormatFeatures {
        let s2 = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        };
        let entries: &[(TextureFormatFeature, CapabilityQuery)] = if filterable {
            &[(TextureFormatFeature::Filterable, s2)]
        } else {
            &[]
        };
        TextureFormatFeatures::new(s2, entries).expect("features")
    }

    fn view(
        format: TextureFormat,
        usage: TextureUsage,
        layers: u32,
        aspect: TextureAspect,
    ) -> Option<ResolvedTextureView> {
        let desc = TextureDescriptor::new(
            TextureDimension::D2,
            TextureExtent {
                width: 16,
                height: 16,
                depth_or_array_layers: layers,
            },
            format,
            usage,
        );
        let mut view = TextureViewDescriptor::new();
        view.aspect = aspect;
        resolve_texture_view(&desc, &view, &Dev).ok()
    }

    fn plane(format: TextureFormat) -> ExternalTexturePlane {
        let v = view(format, TextureUsage::TEXTURE_BINDING, 1, TextureAspect::All).expect("view");
        ExternalTexturePlane::new(v, 1, features(true))
    }

    fn msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(s)) => s,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    const RGBA: TextureFormat = TextureFormat::Rgba8Unorm;
    const R: TextureFormat = TextureFormat::R8Unorm;
    const RG: TextureFormat = TextureFormat::Rg8Unorm;

    // TASK-373
    #[test]
    fn matching_planes_pass() {
        use ExternalTextureFormat as E;
        for (format, planes) in [
            (E::Rgba, vec![plane(RGBA)]),
            (E::Nv12, vec![plane(R), plane(RG)]),
            (E::Yu12, vec![plane(R), plane(R), plane(R)]),
        ] {
            assert_eq!(validate_external_texture_planes(format, &planes), Ok(()));
        }
    }

    // TASK-373: 外れ 1 つずつの全文。
    #[test]
    fn each_failure_returns_its_exact_message() {
        let check = |p: ExternalTexturePlane| {
            msg(validate_external_texture_planes(
                ExternalTextureFormat::Rgba,
                &[p],
            ))
        };
        assert_eq!(
            msg(validate_external_texture_planes(
                ExternalTextureFormat::Nv12,
                &[plane(R)]
            )),
            "external texture format needs 2 planes, got 1"
        );
        let mut p = plane(RGBA);
        p.sample_count = 4;
        assert_eq!(check(p), "external texture plane 0 must be single-sampled");
        let mut p = plane(RGBA);
        p.view = view(RGBA, TextureUsage::TEXTURE_BINDING, 2, TextureAspect::All).expect("array");
        assert_eq!(check(p), "external texture plane 0 must be two-dimensional");
        for f in [TextureFormat::Rgba8Uint, TextureFormat::Depth32Float] {
            assert_eq!(
                check(plane(f)),
                "external texture plane 0 must have a filterable float format",
                "{f:?}"
            );
        }
        let mut p = plane(RGBA);
        p.features = features(false);
        assert_eq!(
            check(p),
            "external texture plane 0 must have a filterable float format"
        );
        assert_eq!(
            check(plane(RG)),
            "external texture plane 0 has the wrong number of components"
        );
        let mut p = plane(RGBA);
        p.view = view(RGBA, TextureUsage::COPY_DST, 1, TextureAspect::All).expect("view");
        assert_eq!(
            check(p),
            "external texture plane 0 requires texture binding usage"
        );
        assert_eq!(
            msg(validate_external_texture_planes(
                ExternalTextureFormat::Nv12,
                &[plane(R), plane(R)]
            )),
            "external texture plane 1 has the wrong number of components"
        );
    }

    // TASK-373: 同じ平面に外れが重なるときの順と、先の平面が先。
    #[test]
    fn earlier_rule_and_earlier_plane_win() {
        let mut p = plane(RG);
        p.sample_count = 4;
        p.view = view(RG, TextureUsage::COPY_DST, 2, TextureAspect::All).expect("view");
        let check = |p: ExternalTexturePlane| {
            msg(validate_external_texture_planes(
                ExternalTextureFormat::Rgba,
                &[p],
            ))
        };
        assert_eq!(check(p), "external texture plane 0 must be single-sampled");
        p.sample_count = 1;
        assert_eq!(check(p), "external texture plane 0 must be two-dimensional");
        p.view = view(RG, TextureUsage::COPY_DST, 1, TextureAspect::All).expect("view");
        p.features = features(false);
        assert_eq!(
            check(p),
            "external texture plane 0 must have a filterable float format"
        );
        p.features = features(true);
        assert_eq!(
            check(p),
            "external texture plane 0 has the wrong number of components"
        );
        let mut second = plane(RG);
        second.sample_count = 4;
        assert_eq!(
            msg(validate_external_texture_planes(
                ExternalTextureFormat::Nv12,
                &[plane(RG), second]
            )),
            "external texture plane 0 has the wrong number of components"
        );
    }

    // TASK-373: 浮動小数かの判断が束縛の照らしとずれない。
    #[test]
    fn component_count_agrees_with_filterable_float_binding() {
        let mut resolved = 0;
        for &f in TextureFormat::all() {
            let aspect = TextureAspect::All;
            let Some(v) = view(f, TextureUsage::TEXTURE_BINDING, 1, aspect) else {
                assert_eq!(float_component_count(f), None, "{f:?}");
                continue;
            };
            resolved += 1;
            let accepted = check_texture_binding(
                TextureSampleType::Float { filterable: true },
                TextureViewDimension::D2,
                false,
                &v,
                1,
                &features(true),
            )
            .is_ok();
            assert_eq!(float_component_count(f).is_some(), accepted, "{f:?}");
        }
        assert!(resolved > 0);
    }
}
