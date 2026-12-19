//! 外部テクスチャを作るときに渡す記述子の値の型の置き場（TASK-1946）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 値だけを扱う型で、背後実装の API は呼ばない。組み立ての口と欄への代入は検査しない。

/// 外部テクスチャの形式。形式ごとに平面の数が決まる。
///
/// `#[non_exhaustive]` なので外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::texture::ExternalTextureFormat;
///
/// fn name(f: ExternalTextureFormat) -> &'static str {
///     match f {
///         ExternalTextureFormat::Rgba => "rgba",
///         ExternalTextureFormat::Nv12 => "nv12",
///         ExternalTextureFormat::Yu12 => "yu12",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::texture::ExternalTextureFormat;
///
/// assert_eq!(ExternalTextureFormat::Rgba.plane_count(), 1);
/// assert_eq!(ExternalTextureFormat::Nv12.plane_count(), 2);
/// assert_eq!(ExternalTextureFormat::Yu12.plane_count(), 3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExternalTextureFormat {
    /// 平面 1 つ。
    Rgba,
    /// 平面 2 つ。
    Nv12,
    /// 平面 3 つ。
    Yu12,
}

impl ExternalTextureFormat {
    /// 形式が持つ平面の数（1・2・3）を返す。
    #[must_use]
    pub const fn plane_count(self) -> usize {
        match self {
            Self::Rgba => 1,
            Self::Nv12 => 2,
            Self::Yu12 => 3,
        }
    }
}

/// 転送関数の 4 つの母数。値の範囲は検査しない（非有限だけを検査が拒む）。
///
/// [`Default`] は 4 つとも 1.0 を返す。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalTextureTransferFunction {
    /// 母数 `a`。
    pub a: f32,
    /// 母数 `b`。
    pub b: f32,
    /// 母数 `g`。
    pub g: f32,
    /// 母数 `k`。
    pub k: f32,
}

impl Default for ExternalTextureTransferFunction {
    fn default() -> Self {
        Self {
            a: 1.0,
            b: 1.0,
            g: 1.0,
            k: 1.0,
        }
    }
}

/// 外部テクスチャを作るときに渡す記述子。
///
/// [`ExternalTextureDescriptor::new`] で作り、欄を書き換える。
/// 組み立ての口と欄への代入は検査しない。行列は列優先の `f32` の配列。
/// 値の検査は [`validate_external_texture_descriptor`](super::validate_external_texture_descriptor)。
///
/// ```
/// use fandhe_silicon_core::texture::{ExternalTextureDescriptor, ExternalTextureFormat};
///
/// let mut desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Nv12);
/// desc.width = 64;
/// desc.height = 32;
/// assert_eq!(desc.format, ExternalTextureFormat::Nv12);
/// assert_eq!(desc.label, None);
/// assert_eq!(desc.sample_transform, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
/// ```
///
/// 外の crate は構造体式で組めない（`#[non_exhaustive]`）。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::texture::{
///     ExternalTextureDescriptor, ExternalTextureFormat, ExternalTextureTransferFunction,
/// };
///
/// let _ = ExternalTextureDescriptor {
///     label: None,
///     width: 0,
///     height: 0,
///     format: ExternalTextureFormat::Rgba,
///     yuv_conversion_matrix: [0.0; 16],
///     gamut_conversion_matrix: [0.0; 9],
///     src_transfer_function: ExternalTextureTransferFunction::default(),
///     dst_transfer_function: ExternalTextureTransferFunction::default(),
///     sample_transform: [0.0; 6],
///     load_transform: [0.0; 6],
/// };
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ExternalTextureDescriptor<'a> {
    /// ラベル。検査は読まない。
    pub label: Option<&'a str>,
    /// 幅。幅と高さは両方 0 か両方 0 以外。
    pub width: u32,
    /// 高さ。
    pub height: u32,
    /// 形式。
    pub format: ExternalTextureFormat,
    /// 4x4 の行列（列優先）。`new` は多平面の形式でも恒等を入れる。値は呼び手が設定する。
    /// 検査は `Rgba` では照らさない。
    pub yuv_conversion_matrix: [f32; 16],
    /// 3x3 の行列（列優先）。
    pub gamut_conversion_matrix: [f32; 9],
    /// 元の転送関数。
    pub src_transfer_function: ExternalTextureTransferFunction,
    /// 先の転送関数。
    pub dst_transfer_function: ExternalTextureTransferFunction,
    /// 3x2 の行列（列優先。1 列目・2 列目・移動の列）。
    pub sample_transform: [f32; 6],
    /// 3x2 の行列（列優先。1 列目・2 列目・移動の列）。
    pub load_transform: [f32; 6],
}

impl ExternalTextureDescriptor<'_> {
    /// ラベルなし・幅と高さ 0・行列は全部恒等・転送関数は既定の記述子を返す。
    #[must_use]
    pub fn new(format: ExternalTextureFormat) -> Self {
        let mut yuv_conversion_matrix = [0.0; 16];
        for i in 0..4 {
            yuv_conversion_matrix[i * 4 + i] = 1.0;
        }
        let mut gamut_conversion_matrix = [0.0; 9];
        for i in 0..3 {
            gamut_conversion_matrix[i * 3 + i] = 1.0;
        }
        Self {
            label: None,
            width: 0,
            height: 0,
            format,
            yuv_conversion_matrix,
            gamut_conversion_matrix,
            src_transfer_function: ExternalTextureTransferFunction::default(),
            dst_transfer_function: ExternalTextureTransferFunction::default(),
            sample_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            load_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}
