//! テクスチャの記述子から、GL の target と確保の方式を選ぶ子モジュール（TASK-2649 のポインタ）。
//!
//! GL は呼ばない。`Current` を受け取らないので、断った記述子は GL に届かない。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_MULTISAMPLE_ARRAY, FEATURE_TEXTURE_FORMAT_NV12, FEATURE_TEXTURE_FORMAT_P010,
};
use fandhe_silicon_core::texture::{TextureDescriptor, TextureDimension, TextureUsage};
use fandhe_silicon_core::texture_format::TextureFormat;

/// GL のテクスチャの target。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Target {
    /// `GL_TEXTURE_2D`。
    D2 = 0x0DE1,
    /// `GL_TEXTURE_3D`。
    D3 = 0x806F,
    /// `GL_TEXTURE_CUBE_MAP`。
    CubeMap = 0x8513,
    /// `GL_TEXTURE_2D_ARRAY`。
    D2Array = 0x8C1A,
    /// `GL_TEXTURE_CUBE_MAP_ARRAY`。
    CubeMapArray = 0x9009,
    /// `GL_TEXTURE_2D_MULTISAMPLE`。
    D2Multisample = 0x9100,
}

/// テクスチャの確保の方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    /// renderbuffer。`glRenderbufferStorage` で確保する。
    Renderbuffer,
    /// 標本数が 2 以上の renderbuffer。`glRenderbufferStorageMultisample` で確保する。
    MultisampledRenderbuffer {
        /// 標本数。
        samples: u32,
    },
    /// GL のテクスチャ。
    Texture(Target),
}

/// 記述子から確保の方式を選ぶ。
///
/// - 前提: `desc` は `validate_texture_descriptor` が `Ok` を返したもの。
/// - `cube_arrays`: context が `GL_TEXTURE_CUBE_MAP_ARRAY` を持つか。分からないときは `false` を渡す。
/// - エラー: `NV12`・`P010` の形式と、標本数も層数も 2 以上の記述子は、足りない機能を載せた `CapabilityInsufficient`。
pub(super) fn choose_storage(
    desc: &TextureDescriptor<'_>,
    cube_arrays: bool,
) -> Result<Storage, ContractError> {
    match desc.format {
        TextureFormat::NV12 => return Err(insufficient(FEATURE_TEXTURE_FORMAT_NV12)),
        TextureFormat::P010 => return Err(insufficient(FEATURE_TEXTURE_FORMAT_P010)),
        _ => {}
    }
    match desc.dimension {
        // GLES に 1 次元のテクスチャは無いので、高さ 1 の 2 次元にする。
        TextureDimension::D1 => Ok(Storage::Texture(Target::D2)),
        TextureDimension::D2 => choose_two_dimensional(desc, cube_arrays),
        TextureDimension::D3 => Ok(Storage::Texture(Target::D3)),
        _ => Err(ContractError::Unsupported {
            op: "create_texture",
            backend: BackendKind::Gl,
        }),
    }
}

/// 2 次元のテクスチャの確保の方式を選ぶ。
fn choose_two_dimensional(
    desc: &TextureDescriptor<'_>,
    cube_arrays: bool,
) -> Result<Storage, ContractError> {
    let samples = desc.sample_count;
    let layers = desc.size.depth_or_array_layers;
    if samples > 1 && layers > 1 {
        return Err(insufficient(FEATURE_MULTISAMPLE_ARRAY));
    }
    // renderbuffer は画像を 1 枚だけ持つ。層か mip が 2 以上なら GL のテクスチャにする。
    if is_attachment_only(desc.usage) && layers == 1 && desc.mip_level_count == 1 {
        return Ok(if samples > 1 {
            Storage::MultisampledRenderbuffer { samples }
        } else {
            Storage::Renderbuffer
        });
    }
    if samples > 1 {
        return Ok(Storage::Texture(Target::D2Multisample));
    }
    let cube = layers.is_multiple_of(6) && desc.size.width == desc.size.height;
    Ok(Storage::Texture(match layers {
        1 => Target::D2,
        6 if cube => Target::CubeMap,
        _ if cube && cube_arrays => Target::CubeMapArray,
        _ => Target::D2Array,
    }))
}

/// 用途が描画先（一時的なものを含む）だけか。
fn is_attachment_only(usage: TextureUsage) -> bool {
    let attachment = TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT;
    !usage.is_empty() && attachment.contains(usage)
}

/// GL が持たない機能を記述子が求めたときのエラー。値は `validate_texture_capabilities` が返すものと同じ。
fn insufficient(feature: FeatureId) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature,
        required: CapabilityLevel::S2,
        actual: CapabilityLevel::Unsupported,
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::{Capabilities, LimitsTable};
    use fandhe_silicon_core::texture::{
        TextureExtent, validate_texture_capabilities, validate_texture_descriptor,
    };

    use super::*;

    const ATTACHMENT: TextureUsage = TextureUsage::RENDER_ATTACHMENT;
    const SAMPLED: TextureUsage = TextureUsage::TEXTURE_BINDING;

    /// 共通の検査を通る記述子。大きさは幅・高さ・層数または奥行き。
    fn descriptor(
        dimension: TextureDimension,
        [width, height, depth_or_array_layers]: [u32; 3],
        usage: TextureUsage,
        (mip_level_count, sample_count): (u32, u32),
    ) -> TextureDescriptor<'static> {
        let size = TextureExtent {
            width,
            height,
            depth_or_array_layers,
        };
        let mut desc = TextureDescriptor::new(dimension, size, TextureFormat::Rgba8Unorm, usage);
        desc.mip_level_count = mip_level_count;
        desc.sample_count = sample_count;
        assert_eq!(validate_texture_descriptor(&desc, 64, 64, 64, 64), Ok(()));
        desc
    }

    /// `missing` だけを持たない device。
    struct Without(FeatureId);
    impl Capabilities for Without {
        fn query(&self, key: FeatureId) -> CapabilityLevel {
            if key == self.0 {
                CapabilityLevel::Unsupported
            } else {
                CapabilityLevel::S2
            }
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    /// 選ぶ関数が、`feature` を持たない device の能力の検査と同じエラーを返すことを照らす。
    #[track_caller]
    fn assert_refused(desc: &TextureDescriptor<'_>, feature: FeatureId) {
        let expected = ContractError::CapabilityInsufficient {
            feature,
            required: CapabilityLevel::S2,
            actual: CapabilityLevel::Unsupported,
        };
        assert_eq!(
            validate_texture_capabilities(desc, &Without(feature)),
            Err(expected.clone())
        );
        for cube_arrays in [false, true] {
            assert_eq!(choose_storage(desc, cube_arrays), Err(expected.clone()));
        }
    }

    // GL-191
    #[test]
    fn one_dimension_becomes_a_two_dimensional_target() {
        for width in [1, 6, 64] {
            let desc = descriptor(TextureDimension::D1, [width, 1, 1], SAMPLED, (1, 1));
            assert_eq!(
                choose_storage(&desc, true),
                Ok(Storage::Texture(Target::D2))
            );
        }
    }

    // GL-192
    #[test]
    fn two_dimensions_are_told_apart_by_layers_and_shape() {
        use Target::{CubeMap, CubeMapArray, D2, D2Array};
        for (size, with_cube_arrays, without) in [
            ([8, 8, 1], D2, D2),
            ([8, 8, 2], D2Array, D2Array),
            ([8, 8, 5], D2Array, D2Array),
            ([8, 8, 6], CubeMap, CubeMap),
            ([8, 8, 7], D2Array, D2Array),
            ([8, 8, 12], CubeMapArray, D2Array),
            ([8, 8, 18], CubeMapArray, D2Array),
            // 正方形でない。
            ([8, 4, 1], D2, D2),
            ([8, 4, 6], D2Array, D2Array),
            ([4, 8, 12], D2Array, D2Array),
        ] {
            let desc = descriptor(TextureDimension::D2, size, SAMPLED, (1, 1));
            for (cube_arrays, target) in [(true, with_cube_arrays), (false, without)] {
                assert_eq!(
                    choose_storage(&desc, cube_arrays),
                    Ok(Storage::Texture(target)),
                    "{size:?} {cube_arrays}"
                );
            }
        }
    }

    // GL-193
    #[test]
    fn three_dimensions_keep_their_target_for_any_depth() {
        for depth in [1, 6, 12] {
            let desc = descriptor(TextureDimension::D3, [8, 8, depth], ATTACHMENT, (1, 1));
            assert_eq!(
                choose_storage(&desc, true),
                Ok(Storage::Texture(Target::D3))
            );
        }
    }

    // GL-194
    #[test]
    fn only_a_single_image_used_as_an_attachment_is_a_renderbuffer() {
        const COPY_SRC: TextureUsage = TextureUsage::COPY_SRC;
        let transient = ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT;
        let multisampled = |samples| Storage::MultisampledRenderbuffer { samples };
        let texture = Storage::Texture;
        for (usage, layers, counts, expected) in [
            (ATTACHMENT, 1, (1, 1), Storage::Renderbuffer),
            (transient, 1, (1, 1), Storage::Renderbuffer),
            (ATTACHMENT, 1, (1, 2), multisampled(2)),
            (transient, 1, (1, 4), multisampled(4)),
            // ほかの用途がある。
            (SAMPLED, 1, (1, 1), texture(Target::D2)),
            (ATTACHMENT | COPY_SRC, 1, (1, 1), texture(Target::D2)),
            (
                ATTACHMENT | SAMPLED,
                1,
                (1, 4),
                texture(Target::D2Multisample),
            ),
            // 画像が 2 枚以上ある。
            (ATTACHMENT, 2, (1, 1), texture(Target::D2Array)),
            (ATTACHMENT, 6, (1, 1), texture(Target::CubeMap)),
            (ATTACHMENT, 1, (2, 1), texture(Target::D2)),
        ] {
            let desc = descriptor(TextureDimension::D2, [8, 8, layers], usage, counts);
            assert_eq!(
                choose_storage(&desc, true),
                Ok(expected),
                "{usage:?} {layers} {counts:?}"
            );
        }
    }

    // GL-328
    #[test]
    fn two_plane_formats_are_refused_for_every_storage() {
        for (format, feature) in [
            (TextureFormat::NV12, FEATURE_TEXTURE_FORMAT_NV12),
            (TextureFormat::P010, FEATURE_TEXTURE_FORMAT_P010),
        ] {
            for (usage, layers) in [(SAMPLED, 1), (SAMPLED, 6), (ATTACHMENT, 1)] {
                let mut desc = descriptor(TextureDimension::D2, [8, 8, layers], usage, (1, 1));
                desc.format = format;
                assert_refused(&desc, feature);
            }
        }
    }

    #[test]
    fn multisampled_layers_are_refused() {
        for usage in [ATTACHMENT, ATTACHMENT | SAMPLED] {
            for layers in [2, 6] {
                let desc = descriptor(TextureDimension::D2, [8, 8, layers], usage, (1, 4));
                assert_refused(&desc, FEATURE_MULTISAMPLE_ARRAY);
            }
        }
    }

    #[test]
    fn targets_have_the_gl_numbers() {
        for (target, number) in [
            (Target::D2, 0x0DE1),
            (Target::D3, 0x806F),
            (Target::CubeMap, 0x8513),
            (Target::D2Array, 0x8C1A),
            (Target::CubeMapArray, 0x9009),
            (Target::D2Multisample, 0x9100),
        ] {
            assert_eq!(target as u32, number);
        }
    }
}
