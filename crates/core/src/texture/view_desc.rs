//! テクスチャの view を作るときに渡す値の型の置き場（TASK-1943）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 値だけを扱う型で、背後実装の API は呼ばない。
//! 記述子は検査前の値で、組み立ての口と欄への代入は検査しない。

use super::TextureUsage;
use crate::texture_format::TextureFormat;

/// view の次元。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureViewDimension {
    /// 1 次元。
    D1,
    /// 2 次元。
    D2,
    /// 2 次元の配列。
    D2Array,
    /// 立方体。
    Cube,
    /// 立方体の配列。
    CubeArray,
    /// 3 次元。
    D3,
}

/// view が指すテクスチャの面（aspect）。
///
/// ```
/// use fandhe_silicon_core::texture::TextureAspect;
///
/// assert_eq!(TextureAspect::default(), TextureAspect::All);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TextureAspect {
    /// 全部の面。
    #[default]
    All,
    /// ステンシルの面だけ。
    StencilOnly,
    /// 深度の面だけ。
    DepthOnly,
    /// 平面 0。
    Plane0,
    /// 平面 1。
    Plane1,
    /// 平面 2。
    Plane2,
}

/// view を作るときに渡す記述子。`Option` の欄の `None` は値を指定しないことを表す。
///
/// [`TextureViewDescriptor::new`] と [`Default::default`] は同じ値を返す。
/// 組み立ての口と欄への代入は値を持たせるだけで、検査せず、失敗せず、panic しない。
///
/// ```
/// use fandhe_silicon_core::texture::{TextureAspect, TextureViewDescriptor, TextureViewDimension};
///
/// assert_eq!(TextureViewDescriptor::new(), TextureViewDescriptor::default());
///
/// let mut desc = TextureViewDescriptor::new();
/// desc.dimension = Some(TextureViewDimension::D2Array);
/// desc.aspect = TextureAspect::DepthOnly;
/// desc.base_mip_level = 1;
/// desc.mip_level_count = Some(2);
/// desc.base_array_layer = 3;
/// desc.array_layer_count = Some(4);
/// assert_eq!(desc.dimension, Some(TextureViewDimension::D2Array));
/// assert_eq!(desc.array_layer_count, Some(4));
/// ```
///
/// 外の crate は構造体式で組めない（`#[non_exhaustive]`）。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::texture::{TextureAspect, TextureViewDescriptor};
///
/// let _ = TextureViewDescriptor {
///     format: None,
///     dimension: None,
///     usage: None,
///     aspect: TextureAspect::All,
///     base_mip_level: 0,
///     mip_level_count: None,
///     base_array_layer: 0,
///     array_layer_count: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct TextureViewDescriptor {
    /// view の形式。`None` は指定しない。
    pub format: Option<TextureFormat>,
    /// view の次元。`None` は指定しない。
    pub dimension: Option<TextureViewDimension>,
    /// view の用途。`None` は指定しない。
    pub usage: Option<TextureUsage>,
    /// 指す面。
    pub aspect: TextureAspect,
    /// 始まりの mip の段。
    pub base_mip_level: u32,
    /// mip の段の数。`None` は指定しない。
    pub mip_level_count: Option<u32>,
    /// 始まりの層の番号。
    pub base_array_layer: u32,
    /// 層の数。`None` は指定しない。
    pub array_layer_count: Option<u32>,
}

impl TextureViewDescriptor {
    /// 全部の欄が既定の値の記述子を返す。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            format: None,
            dimension: None,
            usage: None,
            aspect: TextureAspect::All,
            base_mip_level: 0,
            mip_level_count: None,
            base_array_layer: 0,
            array_layer_count: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_defaults(d: &TextureViewDescriptor) {
        assert_eq!(d.format, None);
        assert_eq!(d.dimension, None);
        assert_eq!(d.usage, None);
        assert_eq!(d.aspect, TextureAspect::All);
        assert_eq!(d.base_mip_level, 0);
        assert_eq!(d.mip_level_count, None);
        assert_eq!(d.base_array_layer, 0);
        assert_eq!(d.array_layer_count, None);
    }

    #[test]
    fn new_fields_are_defaults() {
        assert_defaults(&TextureViewDescriptor::new());
    }

    #[test]
    fn default_fields_are_defaults() {
        assert_defaults(&TextureViewDescriptor::default());
    }

    #[test]
    fn dimension_values_are_distinct() {
        use TextureViewDimension::*;
        let all = [D1, D2, D2Array, Cube, CubeArray, D3];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(a == b, i == j);
            }
        }
    }

    #[test]
    fn aspect_values_are_distinct() {
        use TextureAspect::*;
        let all = [All, StencilOnly, DepthOnly, Plane0, Plane1, Plane2];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(a == b, i == j);
            }
        }
    }

    #[test]
    fn aspect_default_is_all() {
        assert_eq!(TextureAspect::default(), TextureAspect::All);
    }
}
