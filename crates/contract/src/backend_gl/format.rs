//! 契約のテクスチャの形式から、GL の形式を引く子モジュール（TASK-2650 のポインタ）。
//!
//! GL は呼ばない。表に在ることは、その形式を context が作れることを意味しない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "texture upload and filtering rules have no caller in product code"
    )
)]

use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel, TextureFormat};

use super::version::ContextVersion;

const GL_RED: u32 = 0x1903;
const GL_RG: u32 = 0x8227;
const GL_RGB: u32 = 0x1907;
const GL_RGBA: u32 = 0x1908;
const GL_BGRA: u32 = 0x80E1;
const GL_RED_INTEGER: u32 = 0x8D94;
const GL_RG_INTEGER: u32 = 0x8228;
const GL_RGBA_INTEGER: u32 = 0x8D99;
const GL_STENCIL_INDEX: u32 = 0x1901;
const GL_DEPTH_COMPONENT: u32 = 0x1902;
const GL_DEPTH_STENCIL: u32 = 0x84F9;

const GL_BYTE: u32 = 0x1400;
const GL_UNSIGNED_BYTE: u32 = 0x1401;
const GL_SHORT: u32 = 0x1402;
const GL_UNSIGNED_SHORT: u32 = 0x1403;
const GL_INT: u32 = 0x1404;
const GL_UNSIGNED_INT: u32 = 0x1405;
const GL_FLOAT: u32 = 0x1406;
const GL_HALF_FLOAT: u32 = 0x140B;
const GL_UNSIGNED_INT_2_10_10_10_REV: u32 = 0x8368;
const GL_UNSIGNED_INT_10F_11F_11F_REV: u32 = 0x8C3B;
const GL_UNSIGNED_INT_5_9_9_9_REV: u32 = 0x8C3E;
const GL_UNSIGNED_INT_24_8: u32 = 0x84FA;
const GL_FLOAT_32_UNSIGNED_INT_24_8_REV: u32 = 0x8DAD;

/// ブロックが 4x4 の ASTC の内部の形式。ほかのブロックは、小さい順に続きの番号を持つ。
const GL_COMPRESSED_RGBA_ASTC_4X4: u32 = 0x93B0;
/// `GL_COMPRESSED_RGBA_ASTC_4X4` の sRGB の側。並びは同じ。
const GL_COMPRESSED_SRGB8_ALPHA8_ASTC_4X4: u32 = 0x93D0;

/// 圧縮しない画素の並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pixels {
    /// 成分の並び（`GL_RGBA` など）。
    pub(super) external: u32,
    /// 成分の型（`GL_UNSIGNED_BYTE` など）。
    pub(super) data_type: u32,
}

/// GL の形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GlFormat {
    /// 大きさの決まった内部の形式。
    pub(super) internal: u32,
    /// 画素の並び。圧縮した形式には無い。
    pub(super) pixels: Option<Pixels>,
}

impl Pixels {
    /// `context` の版で、この並びの画素をテクスチャへ書けるか。
    ///
    /// GLES に `GL_BGRA` の並びは無い。`GL_STENCIL_INDEX` の並びは、GL 4.4 からだけ書けるとする。
    pub(super) fn is_uploadable(self, context: ContextVersion) -> bool {
        match (self.external, context) {
            (GL_BGRA, ContextVersion::Es(_)) | (GL_STENCIL_INDEX, ContextVersion::Es(_)) => false,
            (GL_STENCIL_INDEX, ContextVersion::Desktop(version, _)) => version >= (4, 4),
            _ => true,
        }
    }

    /// 画素 1 つのバイト数。並びと成分の型が下の表の組でなければ `None`。
    pub(super) fn texel_bytes(self) -> Option<u32> {
        // 成分の数。`GL_DEPTH_STENCIL` は、詰めた型でしか渡せないので、数を持たない。
        let components = match self.external {
            GL_RED | GL_RED_INTEGER | GL_DEPTH_COMPONENT | GL_STENCIL_INDEX => Some(1),
            GL_RG | GL_RG_INTEGER => Some(2),
            GL_RGB => Some(3),
            GL_RGBA | GL_BGRA | GL_RGBA_INTEGER => Some(4),
            GL_DEPTH_STENCIL => None,
            _ => return None,
        };
        match self.data_type {
            GL_BYTE | GL_UNSIGNED_BYTE => components,
            GL_SHORT | GL_UNSIGNED_SHORT | GL_HALF_FLOAT => components.map(|count| count * 2),
            GL_INT | GL_UNSIGNED_INT | GL_FLOAT => components.map(|count| count * 4),
            // 1 つの 32 ビットに全部の成分が入る。
            GL_UNSIGNED_INT_2_10_10_10_REV
            | GL_UNSIGNED_INT_10F_11F_11F_REV
            | GL_UNSIGNED_INT_5_9_9_9_REV
            | GL_UNSIGNED_INT_24_8 => Some(4),
            GL_FLOAT_32_UNSIGNED_INT_24_8_REV => Some(8),
            _ => None,
        }
    }
}

const fn plain(internal: u32, external: u32, data_type: u32) -> GlFormat {
    GlFormat {
        internal,
        pixels: Some(Pixels {
            external,
            data_type,
        }),
    }
}

const fn compressed(internal: u32) -> GlFormat {
    GlFormat {
        internal,
        pixels: None,
    }
}

/// `format` の GL の形式。表に無ければ `None`（`NV12`・`P010` と、この表の後に増えた形式）。
///
/// - `Bgra8*`: GL に BGRA の順の内部の形式は無いので、`Rgba8*` と同じ物になる。並びの違いは `external` だけに出る。
/// - `R64Uint`: 32 ビットの整数 2 つで表す。
/// - ASTC の `Hdr`: `Unorm` と同じ番号になる。HDR を読めるかは context で決まり、番号からは分からない。
pub(super) fn describe(format: TextureFormat) -> Option<GlFormat> {
    use TextureFormat as F;
    Some(match format {
        F::R8Unorm => plain(0x8229, GL_RED, GL_UNSIGNED_BYTE),
        F::R8Snorm => plain(0x8F94, GL_RED, GL_BYTE),
        F::R8Uint => plain(0x8232, GL_RED_INTEGER, GL_UNSIGNED_BYTE),
        F::R8Sint => plain(0x8231, GL_RED_INTEGER, GL_BYTE),
        F::R16Uint => plain(0x8234, GL_RED_INTEGER, GL_UNSIGNED_SHORT),
        F::R16Sint => plain(0x8233, GL_RED_INTEGER, GL_SHORT),
        F::R16Unorm => plain(0x822A, GL_RED, GL_UNSIGNED_SHORT),
        F::R16Snorm => plain(0x8F98, GL_RED, GL_SHORT),
        F::R16Float => plain(0x822D, GL_RED, GL_HALF_FLOAT),
        F::Rg8Unorm => plain(0x822B, GL_RG, GL_UNSIGNED_BYTE),
        F::Rg8Snorm => plain(0x8F95, GL_RG, GL_BYTE),
        F::Rg8Uint => plain(0x8238, GL_RG_INTEGER, GL_UNSIGNED_BYTE),
        F::Rg8Sint => plain(0x8237, GL_RG_INTEGER, GL_BYTE),
        F::R32Uint => plain(0x8236, GL_RED_INTEGER, GL_UNSIGNED_INT),
        F::R32Sint => plain(0x8235, GL_RED_INTEGER, GL_INT),
        F::R32Float => plain(0x822E, GL_RED, GL_FLOAT),
        F::Rg16Uint => plain(0x823A, GL_RG_INTEGER, GL_UNSIGNED_SHORT),
        F::Rg16Sint => plain(0x8239, GL_RG_INTEGER, GL_SHORT),
        F::Rg16Unorm => plain(0x822C, GL_RG, GL_UNSIGNED_SHORT),
        F::Rg16Snorm => plain(0x8F99, GL_RG, GL_SHORT),
        F::Rg16Float => plain(0x822F, GL_RG, GL_HALF_FLOAT),
        F::Rgba8Unorm => plain(0x8058, GL_RGBA, GL_UNSIGNED_BYTE),
        F::Rgba8UnormSrgb => plain(0x8C43, GL_RGBA, GL_UNSIGNED_BYTE),
        F::Rgba8Snorm => plain(0x8F97, GL_RGBA, GL_BYTE),
        F::Rgba8Uint => plain(0x8D7C, GL_RGBA_INTEGER, GL_UNSIGNED_BYTE),
        F::Rgba8Sint => plain(0x8D8E, GL_RGBA_INTEGER, GL_BYTE),
        F::Bgra8Unorm => plain(0x8058, GL_BGRA, GL_UNSIGNED_BYTE),
        F::Bgra8UnormSrgb => plain(0x8C43, GL_BGRA, GL_UNSIGNED_BYTE),
        F::Rgb9e5Ufloat => plain(0x8C3D, GL_RGB, GL_UNSIGNED_INT_5_9_9_9_REV),
        F::Rgb10a2Uint => plain(0x906F, GL_RGBA_INTEGER, GL_UNSIGNED_INT_2_10_10_10_REV),
        F::Rgb10a2Unorm => plain(0x8059, GL_RGBA, GL_UNSIGNED_INT_2_10_10_10_REV),
        F::Rg11b10Ufloat => plain(0x8C3A, GL_RGB, GL_UNSIGNED_INT_10F_11F_11F_REV),
        F::R64Uint | F::Rg32Uint => plain(0x823C, GL_RG_INTEGER, GL_UNSIGNED_INT),
        F::Rg32Sint => plain(0x823B, GL_RG_INTEGER, GL_INT),
        F::Rg32Float => plain(0x8230, GL_RG, GL_FLOAT),
        F::Rgba16Uint => plain(0x8D76, GL_RGBA_INTEGER, GL_UNSIGNED_SHORT),
        F::Rgba16Sint => plain(0x8D88, GL_RGBA_INTEGER, GL_SHORT),
        F::Rgba16Unorm => plain(0x805B, GL_RGBA, GL_UNSIGNED_SHORT),
        F::Rgba16Snorm => plain(0x8F9B, GL_RGBA, GL_SHORT),
        F::Rgba16Float => plain(0x881A, GL_RGBA, GL_HALF_FLOAT),
        F::Rgba32Uint => plain(0x8D70, GL_RGBA_INTEGER, GL_UNSIGNED_INT),
        F::Rgba32Sint => plain(0x8D82, GL_RGBA_INTEGER, GL_INT),
        F::Rgba32Float => plain(0x8814, GL_RGBA, GL_FLOAT),
        F::Stencil8 => plain(0x8D48, GL_STENCIL_INDEX, GL_UNSIGNED_BYTE),
        F::Depth16Unorm => plain(0x81A5, GL_DEPTH_COMPONENT, GL_UNSIGNED_SHORT),
        F::Depth24Plus => plain(0x81A6, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT),
        F::Depth24PlusStencil8 => plain(0x88F0, GL_DEPTH_STENCIL, GL_UNSIGNED_INT_24_8),
        F::Depth32Float => plain(0x8CAC, GL_DEPTH_COMPONENT, GL_FLOAT),
        F::Depth32FloatStencil8 => {
            plain(0x8CAD, GL_DEPTH_STENCIL, GL_FLOAT_32_UNSIGNED_INT_24_8_REV)
        }
        F::Bc1RgbaUnorm => compressed(0x83F1),
        F::Bc1RgbaUnormSrgb => compressed(0x8C4D),
        F::Bc2RgbaUnorm => compressed(0x83F2),
        F::Bc2RgbaUnormSrgb => compressed(0x8C4E),
        F::Bc3RgbaUnorm => compressed(0x83F3),
        F::Bc3RgbaUnormSrgb => compressed(0x8C4F),
        F::Bc4RUnorm => compressed(0x8DBB),
        F::Bc4RSnorm => compressed(0x8DBC),
        F::Bc5RgUnorm => compressed(0x8DBD),
        F::Bc5RgSnorm => compressed(0x8DBE),
        F::Bc6hRgbUfloat => compressed(0x8E8F),
        F::Bc6hRgbFloat => compressed(0x8E8E),
        F::Bc7RgbaUnorm => compressed(0x8E8C),
        F::Bc7RgbaUnormSrgb => compressed(0x8E8D),
        F::Etc2Rgb8Unorm => compressed(0x9274),
        F::Etc2Rgb8UnormSrgb => compressed(0x9275),
        F::Etc2Rgb8A1Unorm => compressed(0x9276),
        F::Etc2Rgb8A1UnormSrgb => compressed(0x9277),
        F::Etc2Rgba8Unorm => compressed(0x9278),
        F::Etc2Rgba8UnormSrgb => compressed(0x9279),
        F::EacR11Unorm => compressed(0x9270),
        F::EacR11Snorm => compressed(0x9271),
        F::EacRg11Unorm => compressed(0x9272),
        F::EacRg11Snorm => compressed(0x9273),
        F::Astc { block, channel } => compressed(astc(block, channel)?),
        _ => return None,
    })
}

/// `glBindImageTexture` に渡せる形式の内部の番号。`context` で渡せない形式は `None`。
///
/// GLES は 3.1 から、デスクトップは 4.2 から、それぞれの版の画像の形式の表に従う。前の版には渡せる形式が無い。
pub(super) fn image_format(format: TextureFormat, context: ContextVersion) -> Option<u32> {
    use TextureFormat as F;
    let in_es = matches!(
        format,
        F::Rgba32Float
            | F::Rgba16Float
            | F::R32Float
            | F::Rgba32Uint
            | F::Rgba16Uint
            | F::Rgba8Uint
            | F::R32Uint
            | F::Rgba32Sint
            | F::Rgba16Sint
            | F::Rgba8Sint
            | F::R32Sint
            | F::Rgba8Unorm
            | F::Rgba8Snorm
    );
    let in_desktop_only = matches!(
        format,
        F::Rg32Float
            | F::Rg16Float
            | F::Rg11b10Ufloat
            | F::R16Float
            | F::Rgb10a2Uint
            | F::Rg32Uint
            | F::Rg16Uint
            | F::Rg8Uint
            | F::R16Uint
            | F::R8Uint
            | F::Rg32Sint
            | F::Rg16Sint
            | F::Rg8Sint
            | F::R16Sint
            | F::R8Sint
            | F::Rgba16Unorm
            | F::Rgb10a2Unorm
            | F::Rg16Unorm
            | F::Rg8Unorm
            | F::R16Unorm
            | F::R8Unorm
            | F::Rgba16Snorm
            | F::Rg16Snorm
            | F::Rg8Snorm
            | F::R16Snorm
            | F::R8Snorm
    );
    let allowed = match context {
        ContextVersion::Es(version) => version >= (3, 1) && in_es,
        ContextVersion::Desktop(version, _) => version >= (4, 2) && (in_es || in_desktop_only),
    };
    allowed
        .then(|| describe(format))
        .flatten()
        .map(|gl| gl.internal)
}

/// ASTC の内部の形式。知らないブロックとチャネルは `None`。
fn astc(block: AstcBlock, channel: AstcChannel) -> Option<u32> {
    let first = match channel {
        AstcChannel::Unorm | AstcChannel::Hdr => GL_COMPRESSED_RGBA_ASTC_4X4,
        AstcChannel::UnormSrgb => GL_COMPRESSED_SRGB8_ALPHA8_ASTC_4X4,
        _ => return None,
    };
    let offset = AstcBlock::all().iter().position(|known| *known == block)?;
    Some(first + u32::try_from(offset).ok()?)
}

/// 線形に読めない形式か。整数・ステンシルだけ・32 ビットの float の色の形式が当たる。
///
/// GL の既定の filter は線形なので、このままではテクスチャが不完全になる。
pub(super) fn needs_nearest(format: TextureFormat) -> bool {
    describe(format)
        .and_then(|format| format.pixels)
        .is_some_and(|pixels| {
            let color_float =
                matches!(pixels.external, GL_RED | GL_RG | GL_RGBA) && pixels.data_type == GL_FLOAT;
            color_float
                || matches!(
                    pixels.external,
                    GL_RED_INTEGER | GL_RG_INTEGER | GL_RGBA_INTEGER | GL_STENCIL_INDEX
                )
        })
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::texture::TextureAspect;

    use super::*;

    fn name(format: TextureFormat) -> String {
        format!("{format:?}")
    }

    #[test]
    fn image_formats_depend_on_the_context() {
        use super::super::version::ContextProfile;
        let es = ContextVersion::Es((3, 1));
        let desktop = ContextVersion::Desktop((4, 3), ContextProfile::Core);
        let count = |context| {
            TextureFormat::all()
                .iter()
                .filter(|format| image_format(**format, context).is_some())
                .count()
        };
        assert_eq!([count(es), count(desktop)], [13, 39]);
        let without_images = [
            ContextVersion::Es((3, 0)),
            ContextVersion::Desktop((4, 1), ContextProfile::Core),
        ];
        assert_eq!(without_images.map(count), [0, 0]);
        for format in [
            TextureFormat::Rgba8UnormSrgb,
            TextureFormat::Bgra8Unorm,
            TextureFormat::R64Uint,
            TextureFormat::Depth32Float,
            TextureFormat::Bc1RgbaUnorm,
        ] {
            assert_eq!(image_format(format, desktop), None, "{format:?}");
        }
        assert_eq!(image_format(TextureFormat::R8Unorm, es), None);
        assert_eq!(image_format(TextureFormat::R8Unorm, desktop), Some(0x8229));
    }

    // GL-328
    #[test]
    fn only_the_multi_planar_formats_are_absent() {
        let absent: Vec<_> = TextureFormat::all()
            .iter()
            .filter(|format| describe(**format).is_none())
            .collect();
        assert_eq!(absent, [&TextureFormat::NV12, &TextureFormat::P010]);
    }

    #[test]
    fn only_compressed_formats_have_no_pixels() {
        for format in TextureFormat::all() {
            if let Some(described) = describe(*format) {
                assert_eq!(
                    described.pixels.is_none(),
                    format.is_compressed(),
                    "{format:?}"
                );
            }
        }
    }

    #[test]
    fn a_pixel_has_the_size_of_the_contract_format() {
        for format in TextureFormat::all() {
            let Some(pixels) = describe(*format).and_then(|described| described.pixels) else {
                continue;
            };
            // 決まった大きさを持たない形式（深度 24 ビット・深度とステンシル）は比べられない。
            if let Some(bytes) = format.block_copy_size(TextureAspect::All) {
                assert_eq!(
                    pixels.texel_bytes().expect("a listed data type"),
                    bytes,
                    "{format:?}"
                );
            }
        }
    }

    /// ASTC の同じブロックの `Unorm` と `Hdr` の組か。並びの順は問わない。
    fn is_astc_unorm_hdr_pair(first: TextureFormat, second: TextureFormat) -> bool {
        matches!(
            (first, second),
            (
                TextureFormat::Astc { block: a, channel: AstcChannel::Unorm },
                TextureFormat::Astc { block: b, channel: AstcChannel::Hdr },
            ) | (
                TextureFormat::Astc { block: a, channel: AstcChannel::Hdr },
                TextureFormat::Astc { block: b, channel: AstcChannel::Unorm },
            ) if a == b
        )
    }

    #[test]
    fn formats_share_an_internal_format_only_where_gl_has_no_other() {
        let all: Vec<_> = TextureFormat::all()
            .iter()
            .filter_map(|format| Some((*format, describe(*format)?.internal)))
            .collect();
        for (index, (first, internal)) in all.iter().enumerate() {
            for (second, _) in all[index + 1..].iter().filter(|other| other.1 == *internal) {
                let names = [name(*first), name(*second)];
                let shared = [
                    ("Rgba8Unorm", "Bgra8Unorm"),
                    ("Rgba8UnormSrgb", "Bgra8UnormSrgb"),
                    ("R64Uint", "Rg32Uint"),
                ]
                .iter()
                .any(|pair| names == [pair.0, pair.1] || names == [pair.1, pair.0]);
                assert!(
                    shared || is_astc_unorm_hdr_pair(*first, *second),
                    "{first:?} {second:?}"
                );
            }
        }
        for block in AstcBlock::all() {
            let internal = |channel| {
                describe(TextureFormat::Astc {
                    block: *block,
                    channel,
                })
                .map(|described| described.internal)
            };
            assert_eq!(
                internal(AstcChannel::Hdr),
                internal(AstcChannel::Unorm),
                "{block:?}"
            );
        }
    }

    #[test]
    fn some_formats_have_these_numbers() {
        let astc = |block, channel| TextureFormat::Astc { block, channel };
        for (format, expected) in [
            (
                TextureFormat::Rgba8Unorm,
                plain(0x8058, GL_RGBA, GL_UNSIGNED_BYTE),
            ),
            (
                TextureFormat::Bgra8UnormSrgb,
                plain(0x8C43, GL_BGRA, GL_UNSIGNED_BYTE),
            ),
            (
                TextureFormat::Depth24PlusStencil8,
                plain(0x88F0, GL_DEPTH_STENCIL, GL_UNSIGNED_INT_24_8),
            ),
            (
                astc(AstcBlock::B4x4, AstcChannel::Unorm),
                compressed(0x93B0),
            ),
            (astc(AstcBlock::B4x4, AstcChannel::Hdr), compressed(0x93B0)),
            (
                astc(AstcBlock::B8x8, AstcChannel::Unorm),
                compressed(0x93B7),
            ),
            (
                astc(AstcBlock::B12x12, AstcChannel::UnormSrgb),
                compressed(0x93DD),
            ),
        ] {
            assert_eq!(describe(format), Some(expected), "{format:?}");
        }
    }

    // GL-197
    #[test]
    fn integers_stencil_and_wide_floats_need_the_nearest_filter() {
        for format in TextureFormat::all() {
            let name = name(*format);
            let expected = name.ends_with("Uint")
                || name.ends_with("Sint")
                || name == "Stencil8"
                || ["R32Float", "Rg32Float", "Rgba32Float"].contains(&&*name);
            assert_eq!(needs_nearest(*format), expected, "{name}");
        }
    }

    #[test]
    fn a_pair_outside_the_table_has_no_pixel_size() {
        let size = |external, data_type| {
            let pixels = Pixels {
                external,
                data_type,
            };
            pixels.texel_bytes()
        };
        assert_eq!(size(GL_DEPTH_COMPONENT, GL_UNSIGNED_SHORT), Some(2));
        assert_eq!(size(GL_STENCIL_INDEX, GL_UNSIGNED_BYTE), Some(1));
        assert_eq!(size(GL_DEPTH_STENCIL, GL_UNSIGNED_INT_24_8), Some(4));
        // `GL_DEPTH_STENCIL` と詰めない型、表に無い並び（`GL_ALPHA`・0）、表に無い型。
        for (external, data_type) in [
            (GL_DEPTH_STENCIL, GL_UNSIGNED_BYTE),
            (0x1906, GL_UNSIGNED_BYTE),
            (0, GL_FLOAT),
            (GL_RED, 0),
        ] {
            assert_eq!(
                size(external, data_type),
                None,
                "{external:#06X} {data_type:#06X}"
            );
        }
    }
}
