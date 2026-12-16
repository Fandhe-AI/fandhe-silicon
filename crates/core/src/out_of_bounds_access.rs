//! 範囲外のアクセスの結果の保証を問い合わせる鍵と、求める強さを表す階の型（TASK-1586）。
//!
//! 鍵は静的な定数（`FeatureId`）で 5 件ある。能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵の一覧 `OUT_OF_BOUNDS_ACCESS_KEYS` は `feature_key::FEATURE_QUERY_KEYS` とは別で、重ならない。
//! 階の型はバッファ側と画像側の 2 つで、宣言の順が強さの順（弱める値は持たない）。
//! feature の条件なしで公開される。

use crate::capability::FeatureId;

/// バッファのアクセスが、束縛された範囲の内側に閉じ込められるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED");

/// バッファの範囲外の読み出しが 0 か破棄になるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO");

/// 画像の範囲外の読み出しが 0 になるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO");

/// 空の束縛の扱いが定まっているかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING");

/// パイプライン単位の要求を受け付けるかを問う鍵。
pub const OUT_OF_BOUNDS_ACCESS_PER_PIPELINE: FeatureId =
    FeatureId("cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE");

/// 範囲外のアクセスの鍵の一覧。長さ 5 で、上の定数の宣言の順。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::{
///     OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, OUT_OF_BOUNDS_ACCESS_KEYS,
/// };
///
/// assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS.len(), 5);
/// assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS[0], OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED);
/// assert_eq!(
///     OUT_OF_BOUNDS_ACCESS_KEYS[0].0,
///     "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED"
/// );
/// ```
pub const OUT_OF_BOUNDS_ACCESS_KEYS: &[FeatureId] = &[
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
    OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
    OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
    OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
];

/// バッファ側の階。宣言の順が強さの順で、`Baseline` より弱い値は無い。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::BufferOutOfBoundsTier;
///
/// assert!(BufferOutOfBoundsTier::Baseline < BufferOutOfBoundsTier::ZeroOrDiscard);
/// assert!(BufferOutOfBoundsTier::ZeroOrDiscard.is_at_least(BufferOutOfBoundsTier::Baseline));
/// assert!(!BufferOutOfBoundsTier::Baseline.is_at_least(BufferOutOfBoundsTier::ZeroOrDiscard));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BufferOutOfBoundsTier {
    /// 規定の階。
    Baseline,
    /// 範囲外の読み出しが 0 か破棄になる階。
    ZeroOrDiscard,
}

impl BufferOutOfBoundsTier {
    /// `self` が `floor` 以上の強さなら真。
    #[must_use]
    pub fn is_at_least(self, floor: Self) -> bool {
        self >= floor
    }
}

/// 画像側の階。宣言の順が強さの順で、`Baseline` より弱い値は無い。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::out_of_bounds_access::ImageOutOfBoundsTier;
///
/// assert!(ImageOutOfBoundsTier::Baseline < ImageOutOfBoundsTier::ZeroRead);
/// assert!(ImageOutOfBoundsTier::ZeroRead.is_at_least(ImageOutOfBoundsTier::Baseline));
/// assert!(!ImageOutOfBoundsTier::Baseline.is_at_least(ImageOutOfBoundsTier::ZeroRead));
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImageOutOfBoundsTier {
    /// 規定の階。
    Baseline,
    /// 範囲外の読み出しが 0 になる階。
    ZeroRead,
}

impl ImageOutOfBoundsTier {
    /// `self` が `floor` 以上の強さなら真。
    #[must_use]
    pub fn is_at_least(self, floor: Self) -> bool {
        self >= floor
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature_key::FEATURE_QUERY_KEYS;

    #[test]
    fn keys_are_five_distinct() {
        assert_eq!(OUT_OF_BOUNDS_ACCESS_KEYS.len(), 5);
        for (i, a) in OUT_OF_BOUNDS_ACCESS_KEYS.iter().enumerate() {
            for b in &OUT_OF_BOUNDS_ACCESS_KEYS[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn keys_have_common_prefix_and_upper_suffix() {
        for key in OUT_OF_BOUNDS_ACCESS_KEYS {
            let rest = key
                .0
                .strip_prefix("cap:OUT_OF_BOUNDS_ACCESS_")
                .expect("prefix");
            assert!(!rest.is_empty());
            assert!(
                rest.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            );
        }
    }

    #[test]
    fn key_strings_are_fixed() {
        let expected = [
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED",
            "cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO",
            "cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING",
            "cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE",
        ];
        for (key, want) in OUT_OF_BOUNDS_ACCESS_KEYS.iter().zip(expected) {
            assert_eq!(key.0, want);
        }
    }

    #[test]
    fn keys_do_not_overlap_feature_query_keys() {
        assert_eq!(FEATURE_QUERY_KEYS.len(), 79);
        for key in OUT_OF_BOUNDS_ACCESS_KEYS {
            assert!(!FEATURE_QUERY_KEYS.contains(key));
        }
    }

    #[test]
    fn buffer_tier_order_and_is_at_least() {
        use BufferOutOfBoundsTier::{Baseline, ZeroOrDiscard};
        assert!(Baseline < ZeroOrDiscard);
        assert!(Baseline.is_at_least(Baseline));
        assert!(!Baseline.is_at_least(ZeroOrDiscard));
        assert!(ZeroOrDiscard.is_at_least(Baseline));
        assert!(ZeroOrDiscard.is_at_least(ZeroOrDiscard));
    }

    #[test]
    fn image_tier_order_and_is_at_least() {
        use ImageOutOfBoundsTier::{Baseline, ZeroRead};
        assert!(Baseline < ZeroRead);
        assert!(Baseline.is_at_least(Baseline));
        assert!(!Baseline.is_at_least(ZeroRead));
        assert!(ZeroRead.is_at_least(Baseline));
        assert!(ZeroRead.is_at_least(ZeroRead));
    }
}
