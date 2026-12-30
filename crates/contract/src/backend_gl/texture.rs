//! テクスチャの記述子から、GL の target と確保の方式（TASK-2649 のポインタ）と、確保の呼び方（TASK-2650 のポインタ）を選ぶ子モジュール。
//!
//! GL は呼ばない。`Current` を受け取らないので、断った記述子は GL に届かない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "texture storage planning has no caller in product code"
    )
)]

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_MULTISAMPLE_ARRAY, FEATURE_TEXTURE_FORMAT_NV12, FEATURE_TEXTURE_FORMAT_P010,
};
use fandhe_silicon_core::texture::{
    TEXTURE_MULTISAMPLE, TextureDescriptor, TextureDimension, TextureUsage,
};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::format::{self, Pixels};
use super::version::ContextVersion;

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

impl Target {
    /// 大きさを 3 つの値で渡す target か。
    pub(super) fn is_layered(self) -> bool {
        matches!(self, Self::D3 | Self::D2Array | Self::CubeMapArray)
    }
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

/// GL が持たない機能を記述子が求めたときのエラー。要る段階は `S2`、実際の段階は `Unsupported`。
pub(super) fn insufficient(feature: FeatureId) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature,
        required: CapabilityLevel::S2,
        actual: CapabilityLevel::Unsupported,
    }
}

/// GLES 3.1 で cube の配列を足す拡張。
const CUBE_ARRAY_EXTENSION: &str = "GL_EXT_texture_cube_map_array";
/// `GL_TEXTURE_CUBE_MAP_POSITIVE_X`。残りの 5 面は続きの番号。
pub(super) const GL_TEXTURE_CUBE_MAP_POSITIVE_X: u32 = 0x8515;

/// 標本数が 2 以上のテクスチャを確保する関数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Multisample {
    /// `glTexStorage2DMultisample`。
    Storage,
    /// `glTexImage2DMultisample`。
    Image,
}

/// テクスチャの確保のために context が持つもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Support {
    /// `GL_TEXTURE_CUBE_MAP_ARRAY`。
    pub(super) cube_arrays: bool,
    /// `glTexStorage2D`・`glTexStorage3D`。
    pub(super) storage: bool,
    /// 標本数が 2 以上のテクスチャ。無ければ `None`。
    pub(super) multisample: Option<Multisample>,
}

impl Support {
    /// 版と拡張から答える。拡張を読めなかったとき（`None`）は、無いとする。
    pub(super) fn of(context: ContextVersion, extensions: Option<&[String]>) -> Self {
        match context {
            ContextVersion::Desktop(version, _) => Self {
                cube_arrays: version >= (4, 0),
                storage: version >= (4, 2),
                multisample: if version >= (4, 3) {
                    Some(Multisample::Storage)
                } else {
                    (version >= (3, 2)).then_some(Multisample::Image)
                },
            },
            ContextVersion::Es(version) => {
                let offered = || {
                    extensions
                        .is_some_and(|names| names.iter().any(|name| name == CUBE_ARRAY_EXTENSION))
                };
                Self {
                    cube_arrays: version >= (3, 2) || (version >= (3, 1) && offered()),
                    storage: version >= (3, 0),
                    multisample: (version >= (3, 1)).then_some(Multisample::Storage),
                }
            }
        }
    }
}

/// GL のテクスチャの画像の確保の呼び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fill {
    /// 全部の段を 1 回で確保する。
    Storage {
        /// mip の段数。
        levels: i32,
    },
    /// 段ごと（cube は面ごとにも）に確保する。呼ぶ順は `images`。
    Images {
        /// mip の段数。
        levels: i32,
        /// 渡す画素の並び。中身は渡さない。
        pixels: Pixels,
    },
    /// 標本数が 2 以上の画像を 1 枚確保する。
    Multisample {
        /// 使う関数。
        call: Multisample,
        /// 標本数。
        samples: i32,
    },
}

/// 確保 1 回の呼び方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    /// renderbuffer。
    Renderbuffer {
        /// 2 以上のときの標本数。
        samples: Option<i32>,
        /// 内部の形式。
        internal: u32,
        /// 幅と高さ。
        size: [i32; 2],
    },
    /// GL のテクスチャ。
    Texture {
        target: Target,
        /// 確保の前に、min と mag の filter を `GL_NEAREST` にするか。
        nearest: bool,
        /// 内部の形式。
        internal: u32,
        /// 幅・高さ・奥行きか層数。
        size: [i32; 3],
        fill: Fill,
    },
}

/// 記述子から確保の呼び方を選ぶ。
///
/// - 前提: `desc` は `validate_texture_descriptor` が `Ok` を返したもの。形式と標本数を GL が受けるかは照らさない。
/// - エラー: `choose_storage` のもの。標本数が 2 以上のテクスチャを context が持たなければ `TEXTURE_MULTISAMPLE`、
///   圧縮した形式を段ごとにしか確保できなければその形式の機能を載せた `CapabilityInsufficient`。`i32` に入らない大きさは `InvalidArgument`。
pub(super) fn plan(desc: &TextureDescriptor<'_>, support: Support) -> Result<Plan, ContractError> {
    let storage = choose_storage(desc, support.cube_arrays)?;
    let format = format::describe(desc.format).ok_or(UNSUPPORTED)?;
    let internal = format.internal;
    let extent = desc.size;
    let [width, height, depth] =
        [extent.width, extent.height, extent.depth_or_array_layers].map(gl_count);
    let size = [width?, height?, depth?];
    let renderbuffer = |samples| Plan::Renderbuffer {
        samples,
        internal,
        size: [size[0], size[1]],
    };
    let target = match storage {
        Storage::Renderbuffer => return Ok(renderbuffer(None)),
        Storage::MultisampledRenderbuffer { samples } => {
            return Ok(renderbuffer(Some(gl_count(samples)?)));
        }
        Storage::Texture(target) => target,
    };
    let levels = gl_count(desc.mip_level_count)?;
    let fill = if target == Target::D2Multisample {
        Fill::Multisample {
            call: support
                .multisample
                .ok_or_else(|| insufficient(TEXTURE_MULTISAMPLE))?,
            samples: gl_count(desc.sample_count)?,
        }
    } else if support.storage {
        Fill::Storage { levels }
    } else {
        // 圧縮した形式には、中身を渡さずに段を確保する画素の並びが無い。
        let pixels = format.pixels.ok_or_else(|| {
            desc.format
                .required_feature()
                .map_or(UNSUPPORTED, insufficient)
        })?;
        Fill::Images { levels, pixels }
    };
    Ok(Plan::Texture {
        target,
        // 標本数が 2 以上の target は、filter を受けない。
        nearest: target != Target::D2Multisample && format::needs_nearest(desc.format),
        internal,
        size,
        fill,
    })
}

/// 作れないテクスチャのエラー。
const UNSUPPORTED: ContractError = ContractError::Unsupported {
    op: "create_texture",
    backend: BackendKind::Gl,
};

/// 大きさと数を GL の型にする。入らなければ `InvalidArgument`。
fn gl_count(value: u32) -> Result<i32, ContractError> {
    i32::try_from(value).map_err(|_| {
        ContractError::InvalidArgument(format!(
            "texture size or count ({value}) exceeds the GL limit ({})",
            i32::MAX
        ))
    })
}

/// `Fill::Images` で確保する画像 1 枚。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Image {
    /// 渡す target。cube では面の番号。
    pub(super) target: u32,
    /// mip の段。
    pub(super) level: i32,
    /// 幅・高さ・奥行きか層数。
    pub(super) size: [i32; 3],
}

/// `Fill::Images` で確保する画像を、呼ぶ順に返す。段が進むたびに半分（最小 1）になり、層数は変わらない。
pub(super) fn images(target: Target, size: [i32; 3], levels: i32) -> impl Iterator<Item = Image> {
    let targets = if target == Target::CubeMap {
        GL_TEXTURE_CUBE_MAP_POSITIVE_X..GL_TEXTURE_CUBE_MAP_POSITIVE_X + 6
    } else {
        target as u32..target as u32 + 1
    };
    (0..levels).flat_map(move |level| {
        let halved = |length: i32| length.checked_shr(level.unsigned_abs()).unwrap_or(0).max(1);
        let [width, height, depth] = size;
        let size = [
            halved(width),
            halved(height),
            if target == Target::D3 {
                halved(depth)
            } else {
                depth
            },
        ];
        targets.clone().map(move |target| Image {
            target,
            level,
            size,
        })
    })
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::{Capabilities, LimitsTable};
    use fandhe_silicon_core::texture::{
        TextureExtent, validate_texture_capabilities, validate_texture_descriptor,
    };

    use super::super::version::ContextProfile::Core;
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

    /// 引数の機能だけを持たない device。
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
    /// どの方式も持つ context。
    const FULL: Support = Support {
        cube_arrays: true,
        storage: true,
        multisample: Some(Multisample::Storage),
    };

    #[test]
    fn the_version_decides_what_can_be_allocated() {
        use Multisample::{Image, Storage};
        let desktop = |major, minor| ContextVersion::Desktop((major, minor), Core);
        let es = |major, minor| ContextVersion::Es((major, minor));
        for (context, cube_arrays, storage, multisample) in [
            (desktop(3, 3), false, false, Some(Image)),
            (desktop(4, 0), true, false, Some(Image)),
            (desktop(4, 1), true, false, Some(Image)),
            (desktop(4, 2), true, true, Some(Image)),
            (desktop(4, 3), true, true, Some(Storage)),
            (desktop(4, 6), true, true, Some(Storage)),
            (es(3, 0), false, true, None),
            (es(3, 1), false, true, Some(Storage)),
            (es(3, 2), true, true, Some(Storage)),
        ] {
            let expected = Support {
                cube_arrays,
                storage,
                multisample,
            };
            for extensions in [None, Some(&["GL_EXT_other".to_owned()][..])] {
                assert_eq!(Support::of(context, extensions), expected, "{context:?}");
            }
        }
        let extension = [CUBE_ARRAY_EXTENSION.to_owned()];
        for (context, cube_arrays) in [(es(3, 0), false), (es(3, 1), true)] {
            let support = Support::of(context, Some(&extension));
            assert_eq!(support.cube_arrays, cube_arrays, "{context:?}");
        }
    }

    // GL-194
    #[test]
    fn a_renderbuffer_is_planned_with_its_samples() {
        for (sample_count, samples) in [(1, None), (4, Some(4))] {
            let mut desc = descriptor(
                TextureDimension::D2,
                [8, 4, 1],
                ATTACHMENT,
                (1, sample_count),
            );
            desc.format = TextureFormat::Depth32Float;
            let expected = Plan::Renderbuffer {
                samples,
                internal: 0x8CAC,
                size: [8, 4],
            };
            // renderbuffer は、どの context でも作れる。
            for multisample in [None, Some(Multisample::Image)] {
                let support = Support {
                    cube_arrays: false,
                    storage: false,
                    multisample,
                };
                assert_eq!(plan(&desc, support), Ok(expected));
            }
        }
    }

    // GL-195
    #[test]
    fn a_texture_is_planned_in_one_call_when_the_context_can() {
        let desc = descriptor(TextureDimension::D2, [8, 4, 2], SAMPLED, (3, 1));
        let planned = |fill| {
            Ok(Plan::Texture {
                target: Target::D2Array,
                nearest: false,
                internal: 0x8058,
                size: [8, 4, 2],
                fill,
            })
        };
        assert_eq!(plan(&desc, FULL), planned(Fill::Storage { levels: 3 }));
        let without = Support {
            storage: false,
            ..FULL
        };
        let pixels = format::describe(TextureFormat::Rgba8Unorm).unwrap().pixels;
        assert_eq!(
            plan(&desc, without),
            planned(Fill::Images {
                levels: 3,
                pixels: pixels.unwrap()
            })
        );
    }

    // GL-195
    #[test]
    fn a_compressed_format_is_refused_when_it_would_need_an_image_per_level() {
        let mut desc = descriptor(TextureDimension::D2, [8, 8, 1], SAMPLED, (1, 1));
        let without = Support {
            storage: false,
            ..FULL
        };
        for format in TextureFormat::all().iter().filter(|f| f.is_compressed()) {
            desc.format = *format;
            assert!(plan(&desc, FULL).is_ok(), "{format:?}");
            let feature = format.required_feature().unwrap();
            assert_eq!(
                plan(&desc, without),
                Err(insufficient(feature)),
                "{format:?}"
            );
        }
    }

    // GL-195
    #[test]
    fn images_are_halved_for_each_level() {
        let list = |target, size, levels| -> Vec<(u32, i32, [i32; 3])> {
            images(target, size, levels)
                .map(|image| (image.target, image.level, image.size))
                .collect()
        };
        assert_eq!(
            list(Target::D2, [5, 2, 1], 3),
            [
                (0x0DE1, 0, [5, 2, 1]),
                (0x0DE1, 1, [2, 1, 1]),
                (0x0DE1, 2, [1, 1, 1])
            ]
        );
        assert_eq!(
            list(Target::D3, [4, 4, 4], 2),
            [(0x806F, 0, [4, 4, 4]), (0x806F, 1, [2, 2, 2])]
        );
        assert_eq!(
            list(Target::D2Array, [4, 4, 5], 2),
            [(0x8C1A, 0, [4, 4, 5]), (0x8C1A, 1, [2, 2, 5])]
        );
        let faces = list(Target::CubeMap, [2, 2, 6], 2);
        assert_eq!(faces.len(), 12);
        for (index, face) in (0..).zip(&faces) {
            let level = index / 6;
            let length = 2 >> level;
            let target = GL_TEXTURE_CUBE_MAP_POSITIVE_X + index % 6;
            assert_eq!(
                *face,
                (target, level.cast_signed(), [length, length, 6]),
                "{index}"
            );
        }
        // 段数が記述子の上限を超えても panic しない。
        assert_eq!(images(Target::D2, [1, 1, 1], 40).count(), 40);
    }

    // GL-196
    #[test]
    fn a_multisampled_texture_needs_a_function_of_the_context() {
        let usage = ATTACHMENT | SAMPLED;
        let mut desc = descriptor(TextureDimension::D2, [8, 8, 1], usage, (1, 4));
        desc.format = TextureFormat::Rgba8Uint;
        for call in [Multisample::Storage, Multisample::Image] {
            let support = Support {
                multisample: Some(call),
                ..FULL
            };
            let expected = Plan::Texture {
                target: Target::D2Multisample,
                // 整数の形式でも filter は設定しない。
                nearest: false,
                internal: 0x8D7C,
                size: [8, 8, 1],
                fill: Fill::Multisample { call, samples: 4 },
            };
            assert_eq!(plan(&desc, support), Ok(expected));
        }
        let without = Support {
            multisample: None,
            ..FULL
        };
        let refused = plan(&desc, without);
        assert_eq!(refused, Err(insufficient(TEXTURE_MULTISAMPLE)));
        assert_eq!(
            refused,
            validate_texture_capabilities(&desc, &Without(TEXTURE_MULTISAMPLE)).map(|()| panic!())
        );
    }

    // GL-197
    #[test]
    fn a_format_that_is_not_linear_is_planned_with_the_nearest_filter() {
        let mut desc = descriptor(TextureDimension::D2, [8, 8, 1], SAMPLED, (1, 1));
        for format in [TextureFormat::R32Float, TextureFormat::Rgba8Unorm] {
            desc.format = format;
            let Ok(Plan::Texture { nearest, .. }) = plan(&desc, FULL) else {
                panic!("{format:?}");
            };
            assert_eq!(nearest, format == TextureFormat::R32Float);
        }
    }

    #[test]
    fn a_size_that_gl_cannot_hold_is_an_invalid_argument() {
        let limit = u32::try_from(i32::MAX).unwrap();
        for (index, usage) in [(0, SAMPLED), (1, ATTACHMENT), (2, SAMPLED)] {
            let mut desc = descriptor(TextureDimension::D2, [8, 8, 1], usage, (1, 1));
            for (length, accepted) in [(limit, true), (limit + 1, false)] {
                match index {
                    0 => desc.size.width = length,
                    1 => desc.size.height = length,
                    _ => desc.size.depth_or_array_layers = length,
                }
                let planned = plan(&desc, FULL);
                assert_eq!(planned.is_ok(), accepted, "{index} {length}");
                assert!(
                    accepted || matches!(planned, Err(ContractError::InvalidArgument(_))),
                    "{index} {length}"
                );
            }
        }
    }

    // GL-328
    #[test]
    fn no_two_plane_format_is_planned() {
        let mut desc = descriptor(TextureDimension::D2, [8, 8, 1], SAMPLED, (1, 1));
        for format in [TextureFormat::NV12, TextureFormat::P010] {
            desc.format = format;
            let feature = format.required_feature().unwrap();
            assert_eq!(plan(&desc, FULL), Err(insufficient(feature)));
        }
    }
}
