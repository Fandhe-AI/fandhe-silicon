//! 外部テクスチャの記述子を照らす純粋関数（TASK-1946）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::…`。
//! 背後実装の API は呼ばず、確保もしない（エラーの文字列を除く）。

use super::ExternalTextureDescriptor;
use super::ExternalTextureFormat;
use crate::error::ContractError;

/// 欄の値が全部有限でなければ、欄の名前を入れた `InvalidArgument` を返す。
fn check_finite(name: &str, values: &[f32]) -> Result<(), ContractError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(ContractError::InvalidArgument(format!(
            "external texture {name} must be finite"
        )))
    }
}

/// 外部テクスチャの記述子と、渡す平面の数を照らす。
///
/// 次の順に照らし、最初に当たった 1 件を `InvalidArgument` で返す。panic しない。
/// ラベルは読まない。
///
/// 1. `yuv_conversion_matrix` に非有限（`Rgba` では照らさない）
/// 2. `gamut_conversion_matrix` に非有限
/// 3. `src_transfer_function`・4. `dst_transfer_function` の母数に非有限
/// 5. `sample_transform`・6. `load_transform` に非有限
/// 7. 幅と高さの片方だけが 0
/// 8. 平面の数が `format.plane_count()` と違う
///
/// ```
/// use fandhe_silicon_core::texture::{
///     validate_external_texture_descriptor, ExternalTextureDescriptor, ExternalTextureFormat,
/// };
///
/// let desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Nv12);
/// assert!(validate_external_texture_descriptor(&desc, 2).is_ok());
/// assert!(validate_external_texture_descriptor(&desc, 1).is_err());
/// ```
pub fn validate_external_texture_descriptor(
    desc: &ExternalTextureDescriptor<'_>,
    plane_count: usize,
) -> Result<(), ContractError> {
    if desc.format != ExternalTextureFormat::Rgba {
        check_finite("yuv_conversion_matrix", &desc.yuv_conversion_matrix)?;
    }
    check_finite("gamut_conversion_matrix", &desc.gamut_conversion_matrix)?;
    for (name, tf) in [
        ("src_transfer_function", &desc.src_transfer_function),
        ("dst_transfer_function", &desc.dst_transfer_function),
    ] {
        check_finite(name, &[tf.a, tf.b, tf.g, tf.k])?;
    }
    check_finite("sample_transform", &desc.sample_transform)?;
    check_finite("load_transform", &desc.load_transform)?;
    if (desc.width == 0) != (desc.height == 0) {
        return Err(ContractError::InvalidArgument(
            "external texture width and height must be both zero or both non-zero".to_string(),
        ));
    }
    let expected = desc.format.plane_count();
    if plane_count != expected {
        return Err(ContractError::InvalidArgument(format!(
            "external texture format needs {expected} planes, got {plane_count}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: [ExternalTextureFormat; 3] = [
        ExternalTextureFormat::Rgba,
        ExternalTextureFormat::Nv12,
        ExternalTextureFormat::Yu12,
    ];

    fn msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(s)) => s,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn new_descriptor_passes_with_own_plane_count() {
        for f in FORMATS {
            let d = ExternalTextureDescriptor::new(f);
            assert_eq!(
                validate_external_texture_descriptor(&d, f.plane_count()),
                Ok(())
            );
        }
    }

    #[test]
    fn each_failure_returns_its_exact_message() {
        let base = || ExternalTextureDescriptor::new(ExternalTextureFormat::Nv12);
        let check =
            |d: &ExternalTextureDescriptor<'_>, n| msg(validate_external_texture_descriptor(d, n));

        let mut d = base();
        d.yuv_conversion_matrix[5] = f32::NAN;
        assert_eq!(
            check(&d, 2),
            "external texture yuv_conversion_matrix must be finite"
        );
        // Rgba では 4x4 を照らさない。
        let mut r = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        r.yuv_conversion_matrix[5] = f32::NAN;
        assert_eq!(validate_external_texture_descriptor(&r, 1), Ok(()));

        let mut d = base();
        d.gamut_conversion_matrix[0] = f32::INFINITY;
        assert_eq!(
            check(&d, 2),
            "external texture gamut_conversion_matrix must be finite"
        );

        let mut d = base();
        d.src_transfer_function.k = f32::NAN;
        assert_eq!(
            check(&d, 2),
            "external texture src_transfer_function must be finite"
        );

        let mut d = base();
        d.dst_transfer_function.a = f32::NEG_INFINITY;
        assert_eq!(
            check(&d, 2),
            "external texture dst_transfer_function must be finite"
        );

        let mut d = base();
        d.sample_transform[4] = f32::NAN;
        assert_eq!(
            check(&d, 2),
            "external texture sample_transform must be finite"
        );

        let mut d = base();
        d.load_transform[5] = f32::INFINITY;
        assert_eq!(
            check(&d, 2),
            "external texture load_transform must be finite"
        );

        let mut d = base();
        d.width = 1;
        assert_eq!(
            check(&d, 2),
            "external texture width and height must be both zero or both non-zero"
        );

        assert_eq!(
            check(&base(), 3),
            "external texture format needs 2 planes, got 3"
        );
        let r = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        assert_eq!(
            check(&r, 0),
            "external texture format needs 1 planes, got 0"
        );
    }
}
