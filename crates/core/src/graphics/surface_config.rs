//! 表示先の能力と設定の型と、状態を持たない関数の置き場（TASK-2321）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 拒否の文言の先頭は `surface configuration: `。

use crate::error::ContractError;
use crate::graphics::{CompositeAlphaMode, PresentMode, SurfaceColorSpace, SurfaceColorSpaces};
use crate::texture::TextureUsage;
use crate::texture_format::TextureFormat;

/// 表示先の 1 つの形式と、その形式の色空間の集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceFormatCapabilities {
    /// 形式。
    pub format: TextureFormat,
    /// 色空間の集合。
    pub color_spaces: SurfaceColorSpaces,
}

impl SurfaceFormatCapabilities {
    /// 欄の順の引数から値を作る。値は検査せずに持つ。
    #[doc(hidden)]
    pub fn __backend_new(format: TextureFormat, color_spaces: SurfaceColorSpaces) -> Self {
        Self {
            format,
            color_spaces,
        }
    }
}

/// 表示先の能力。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceCapabilities {
    /// 形式の一覧。
    pub formats: Vec<TextureFormat>,
    /// 形式ごとの色空間の集合の一覧。
    pub format_capabilities: Vec<SurfaceFormatCapabilities>,
    /// 表示モードの一覧。
    pub present_modes: Vec<PresentMode>,
    /// 合成の方式の一覧。
    pub alpha_modes: Vec<CompositeAlphaMode>,
    /// 用途の集合。
    pub usages: TextureUsage,
}

impl SurfaceCapabilities {
    /// 欄の順の引数から値を作る。値は検査せずに持つ。
    #[doc(hidden)]
    pub fn __backend_new(
        formats: Vec<TextureFormat>,
        format_capabilities: Vec<SurfaceFormatCapabilities>,
        present_modes: Vec<PresentMode>,
        alpha_modes: Vec<CompositeAlphaMode>,
        usages: TextureUsage,
    ) -> Self {
        Self {
            formats,
            format_capabilities,
            present_modes,
            alpha_modes,
            usages,
        }
    }
}

/// 表示先の設定。
///
/// 構造体式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::{
///     CompositeAlphaMode, PresentMode, SurfaceColorSpace, SurfaceConfiguration,
/// };
/// use fandhe_silicon_core::texture::TextureUsage;
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let _ = SurfaceConfiguration {
///     usage: TextureUsage::RENDER_ATTACHMENT,
///     format: TextureFormat::Bgra8Unorm,
///     color_space: SurfaceColorSpace::Auto,
///     width: 1,
///     height: 1,
///     present_mode: PresentMode::Fifo,
///     desired_maximum_frame_latency: 2,
///     alpha_mode: CompositeAlphaMode::Auto,
///     view_formats: Vec::new(),
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceConfiguration {
    /// 表示先のテクスチャの用途。
    pub usage: TextureUsage,
    /// 表示先のテクスチャの形式。
    pub format: TextureFormat,
    /// 色空間。
    pub color_space: SurfaceColorSpace,
    /// 幅。
    pub width: u32,
    /// 高さ。
    pub height: u32,
    /// 表示モード。
    pub present_mode: PresentMode,
    /// 望む遅延の回数の上限。
    pub desired_maximum_frame_latency: u32,
    /// 合成の方式。
    pub alpha_mode: CompositeAlphaMode,
    /// テクスチャの view に使う形式の一覧。
    pub view_formats: Vec<TextureFormat>,
}

impl SurfaceConfiguration {
    /// 形式と大きさから、ほかの欄が既定の値の設定を作る。
    #[doc(hidden)]
    pub fn __backend_new(format: TextureFormat, width: u32, height: u32) -> Self {
        Self {
            usage: TextureUsage::RENDER_ATTACHMENT,
            format,
            color_space: SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        }
    }
}

/// 能力の形式の一覧の先頭を形式にした、既定の設定を作る。
///
/// 用途は `RENDER_ATTACHMENT`、色空間と合成の方式は `Auto`、表示モードは `Fifo`、
/// 遅延の回数の上限は 2、view の形式は空。幅と高さは渡した値をそのまま入れる。
///
/// ```
/// # use fandhe_silicon_core::graphics::SurfaceCapabilities;
/// use fandhe_silicon_core::graphics::{PresentMode, default_surface_configuration};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// # let capabilities = SurfaceCapabilities::__backend_new(
/// #     vec![TextureFormat::Bgra8Unorm],
/// #     Vec::new(),
/// #     Vec::new(),
/// #     Vec::new(),
/// #     fandhe_silicon_core::texture::TextureUsage::RENDER_ATTACHMENT,
/// # );
/// let mut configuration = default_surface_configuration(&capabilities, 1280, 720)?;
/// assert_eq!(configuration.format, capabilities.formats[0]);
/// assert_eq!(configuration.desired_maximum_frame_latency, 2);
/// configuration.present_mode = PresentMode::Mailbox;
/// configuration.view_formats.push(TextureFormat::Bgra8UnormSrgb);
/// assert_eq!(configuration.present_mode, PresentMode::Mailbox);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// # Errors
///
/// 形式の一覧が空のとき `ContractError::InvalidArgument`。
pub fn default_surface_configuration(
    capabilities: &SurfaceCapabilities,
    width: u32,
    height: u32,
) -> Result<SurfaceConfiguration, ContractError> {
    let format = capabilities.formats.first().ok_or_else(|| {
        ContractError::InvalidArgument(
            "surface configuration: formats must not be empty (got 0 formats)".to_string(),
        )
    })?;
    Ok(SurfaceConfiguration::__backend_new(*format, width, height))
}

/// 用途 `usage` が、空でなく `supported` に含まれることを照らす。
///
/// # Errors
///
/// `usage` が空のとき、または `supported` に無い用途を含むとき
/// `ContractError::InvalidArgument`。
pub fn validate_surface_usage(
    usage: TextureUsage,
    supported: TextureUsage,
) -> Result<(), ContractError> {
    if usage.is_empty() {
        return Err(ContractError::InvalidArgument(format!(
            "surface configuration: usage must not be empty (got {usage:?})"
        )));
    }
    if !supported.contains(usage) {
        return Err(ContractError::InvalidArgument(format!(
            "surface configuration: usage {usage:?} is not contained in \
            the supported usages {supported:?}"
        )));
    }
    Ok(())
}

/// 形式 `format` が、色空間の指定 `color_space` に応じた能力の一覧にあることを照らす。
///
/// `Auto` は `formats`、ほかの値は `format_capabilities` の項目を見る。見るのは形式の有無で、
/// 項目の `color_spaces` は見ない。
///
/// ```
/// # use fandhe_silicon_core::graphics::SurfaceCapabilities;
/// use fandhe_silicon_core::graphics::{SurfaceColorSpace, validate_surface_format};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// # let capabilities = SurfaceCapabilities::__backend_new(
/// #     vec![TextureFormat::Bgra8Unorm],
/// #     Vec::new(),
/// #     Vec::new(),
/// #     Vec::new(),
/// #     fandhe_silicon_core::texture::TextureUsage::RENDER_ATTACHMENT,
/// # );
/// let format = TextureFormat::Bgra8Unorm;
/// assert!(validate_surface_format(format, SurfaceColorSpace::Auto, &capabilities).is_ok());
/// assert!(validate_surface_format(format, SurfaceColorSpace::Srgb, &capabilities).is_err());
/// ```
///
/// # Errors
///
/// 見る一覧に `format` が無いとき `ContractError::InvalidArgument`。
pub fn validate_surface_format(
    format: TextureFormat,
    color_space: SurfaceColorSpace,
    capabilities: &SurfaceCapabilities,
) -> Result<(), ContractError> {
    let listed = match color_space {
        SurfaceColorSpace::Auto => capabilities.formats.contains(&format),
        _ => capabilities
            .format_capabilities
            .iter()
            .any(|c| c.format == format),
    };
    if !listed {
        return Err(ContractError::InvalidArgument(format!(
            "surface configuration: format {format:?} is not in the supported formats \
            for color space {color_space:?}"
        )));
    }
    Ok(())
}

/// view の形式の各要素が、`format` と sRGB かどうかだけの違いであることを照らす。
///
/// `format` と等しい要素、空の一覧、同じ要素の重なりは通す。
///
/// ```
/// use fandhe_silicon_core::graphics::validate_surface_view_formats;
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let format = TextureFormat::Bgra8Unorm;
/// assert!(validate_surface_view_formats(format, &[TextureFormat::Bgra8UnormSrgb]).is_ok());
/// assert!(validate_surface_view_formats(format, &[TextureFormat::Rgba8Unorm]).is_err());
/// ```
///
/// # Errors
///
/// 当てはまらない要素があるとき `ContractError::InvalidArgument`。文言は最初の要素を載せる。
pub fn validate_surface_view_formats(
    format: TextureFormat,
    view_formats: &[TextureFormat],
) -> Result<(), ContractError> {
    let base = format.remove_srgb_suffix();
    match view_formats
        .iter()
        .find(|&&v| v != format && v.remove_srgb_suffix() != base)
    {
        Some(v) => Err(ContractError::InvalidArgument(format!(
            "surface configuration: view_formats entry {v:?} is not compatible with \
            format {format:?}"
        ))),
        None => Ok(()),
    }
}

/// 遅延の回数 `requested` を、範囲 `min` 以上 `max` 以下に丸めて返す。
///
/// `min` が `max` より大きいときは `None`。
///
/// ```
/// use fandhe_silicon_core::graphics::clamp_frame_latency;
///
/// assert_eq!(clamp_frame_latency(2, 1, 3), Some(2));
/// assert_eq!(clamp_frame_latency(0, 1, 3), Some(1));
/// assert_eq!(clamp_frame_latency(2, 3, 1), None);
/// ```
pub fn clamp_frame_latency(requested: u32, min: u32, max: u32) -> Option<u32> {
    // `u32::clamp` は `min > max` で panic するため、先に判定する。
    if min > max {
        return None;
    }
    Some(requested.clamp(min, max))
}

/// 遅延の回数に 1 を足した画像の数を返す。`u32` に収まらないときは `None`。
pub fn frame_latency_image_count(latency: u32) -> Option<u32> {
    latency.checked_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "surface configuration: ";

    fn message<T: std::fmt::Debug>(result: Result<T, ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.starts_with(PREFIX), "{m}");
                m
            }
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn capabilities(formats: Vec<TextureFormat>) -> SurfaceCapabilities {
        SurfaceCapabilities::__backend_new(
            formats,
            Vec::new(),
            vec![PresentMode::Mailbox],
            vec![CompositeAlphaMode::Opaque],
            TextureUsage::COPY_SRC,
        )
    }

    #[test]
    fn default_configuration_has_default_values() {
        let caps = capabilities(vec![TextureFormat::Rgba8Unorm, TextureFormat::Bgra8Unorm]);
        let c = default_surface_configuration(&caps, 640, 480).unwrap();
        assert_eq!(c.usage, TextureUsage::RENDER_ATTACHMENT);
        assert_eq!(c.format, TextureFormat::Rgba8Unorm);
        assert_eq!(c.color_space, SurfaceColorSpace::Auto);
        assert_eq!(c.width, 640);
        assert_eq!(c.height, 480);
        assert_eq!(c.present_mode, PresentMode::Fifo);
        assert_eq!(c.desired_maximum_frame_latency, 2);
        assert_eq!(c.alpha_mode, CompositeAlphaMode::Auto);
        assert!(c.view_formats.is_empty());
    }

    #[test]
    fn default_configuration_without_formats_is_rejected() {
        let m = message(default_surface_configuration(
            &capabilities(Vec::new()),
            1,
            1,
        ));
        assert!(m.contains("formats"), "{m}");
    }

    #[test]
    fn default_configuration_keeps_size_as_given() {
        let caps = capabilities(vec![TextureFormat::Bgra8Unorm]);
        for (w, h) in [(0, 0), (u32::MAX, u32::MAX), (0, u32::MAX)] {
            let c = default_surface_configuration(&caps, w, h).unwrap();
            assert_eq!((c.width, c.height), (w, h));
        }
    }

    #[test]
    fn capability_constructors_keep_field_order_and_values() {
        let f = SurfaceFormatCapabilities::__backend_new(
            TextureFormat::Bgra8Unorm,
            SurfaceColorSpaces::DISPLAY_P3,
        );
        assert_eq!(f.format, TextureFormat::Bgra8Unorm);
        assert_eq!(f.color_spaces, SurfaceColorSpaces::DISPLAY_P3);

        let c = SurfaceCapabilities::__backend_new(
            vec![TextureFormat::Rgba8Unorm],
            vec![f],
            vec![PresentMode::Immediate],
            vec![CompositeAlphaMode::Inherit],
            TextureUsage::COPY_DST,
        );
        assert_eq!(c.formats, [TextureFormat::Rgba8Unorm]);
        assert_eq!(c.format_capabilities, [f]);
        assert_eq!(c.present_modes, [PresentMode::Immediate]);
        assert_eq!(c.alpha_modes, [CompositeAlphaMode::Inherit]);
        assert_eq!(c.usages, TextureUsage::COPY_DST);

        let empty = SurfaceCapabilities::__backend_new(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            TextureUsage::empty(),
        );
        assert!(empty.formats.is_empty());
        assert!(empty.format_capabilities.is_empty());
        assert!(empty.present_modes.is_empty());
        assert!(empty.alpha_modes.is_empty());
        assert!(empty.usages.is_empty());
    }

    #[test]
    fn usage_must_be_non_empty_and_supported() {
        let a = TextureUsage::RENDER_ATTACHMENT;
        let b = TextureUsage::COPY_SRC;
        assert!(validate_surface_usage(a, a | b).is_ok());
        assert!(validate_surface_usage(a | b, a | b).is_ok());
        message(validate_surface_usage(TextureUsage::empty(), a | b));
        message(validate_surface_usage(a | b, a));
        message(validate_surface_usage(a, b));
        message(validate_surface_usage(a, TextureUsage::empty()));
        message(validate_surface_usage(
            TextureUsage::empty(),
            TextureUsage::empty(),
        ));
    }

    #[test]
    fn view_formats_accept_only_srgb_difference() {
        use TextureFormat as F;
        let ok: [(F, &[F]); 5] = [
            (F::Bgra8Unorm, &[]),
            (F::Bgra8Unorm, &[F::Bgra8Unorm]),
            (F::Bgra8Unorm, &[F::Bgra8UnormSrgb]),
            (F::Bgra8UnormSrgb, &[F::Bgra8Unorm]),
            (F::Bgra8Unorm, &[F::Bgra8UnormSrgb, F::Bgra8UnormSrgb]),
        ];
        for (format, views) in ok {
            assert!(validate_surface_view_formats(format, views).is_ok());
        }
        let m = message(validate_surface_view_formats(
            F::Bgra8Unorm,
            &[F::Rgba8Unorm],
        ));
        assert!(m.contains("Rgba8Unorm"), "{m}");
        let m = message(validate_surface_view_formats(
            F::Bgra8Unorm,
            &[F::Bgra8UnormSrgb, F::Rgba8UnormSrgb, F::Rgba32Float],
        ));
        assert!(m.contains("Rgba8UnormSrgb"), "{m}");
        assert!(!m.contains("Rgba32Float"), "{m}");
        let m = message(validate_surface_view_formats(
            F::Bgra8Unorm,
            &[F::Bgra8UnormSrgb, F::Rgba8Unorm, F::Bgra8Unorm],
        ));
        assert!(m.contains("entry Rgba8Unorm "), "{m}");
    }

    #[test]
    fn frame_latency_is_clamped_to_range() {
        assert_eq!(clamp_frame_latency(2, 1, 3), Some(2));
        assert_eq!(clamp_frame_latency(1, 2, 3), Some(2));
        assert_eq!(clamp_frame_latency(9, 2, 3), Some(3));
        assert_eq!(clamp_frame_latency(0, 1, 3), Some(1));
        assert_eq!(clamp_frame_latency(0, 0, 3), Some(0));
        assert_eq!(clamp_frame_latency(5, 2, 2), Some(2));
        assert_eq!(clamp_frame_latency(u32::MAX, 0, u32::MAX), Some(u32::MAX));
        assert_eq!(clamp_frame_latency(2, 3, 1), None);
        assert_eq!(clamp_frame_latency(0, u32::MAX, 0), None);
    }

    #[test]
    fn image_count_adds_one_or_is_none() {
        assert_eq!(frame_latency_image_count(0), Some(1));
        assert_eq!(frame_latency_image_count(2), Some(3));
        assert_eq!(frame_latency_image_count(u32::MAX), None);
    }

    #[test]
    fn format_rejection_names_format_and_color_space() {
        let m = message(validate_surface_format(
            TextureFormat::Bgra8Unorm,
            SurfaceColorSpace::DisplayP3,
            &capabilities(Vec::new()),
        ));
        assert!(m.contains("format Bgra8Unorm "), "{m}");
        assert!(m.contains("color space DisplayP3"), "{m}");
    }

    #[test]
    fn format_is_rejected_by_empty_capabilities() {
        use SurfaceColorSpace::*;
        let caps = capabilities(Vec::new());
        for color_space in [
            Auto,
            Srgb,
            ExtendedSrgbLinear,
            DisplayP3,
            Bt2100Pq,
            Bt2100Hlg,
            ExtendedSrgb,
            ExtendedDisplayP3,
        ] {
            message(validate_surface_format(
                TextureFormat::Bgra8Unorm,
                color_space,
                &caps,
            ));
        }
    }
}
