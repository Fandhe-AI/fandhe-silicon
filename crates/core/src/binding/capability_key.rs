//! 束縛の能力の鍵の定数と一覧（TASK-2004）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// バッファのデバイス上のアドレスを使えるかを問う鍵。
pub const BUFFER_ADDRESS: FeatureId = FeatureId("cap:BUFFER_ADDRESS");

/// 配列の配置を持つ束縛を使えるかを問う鍵。
pub const ARRAY_LAYOUT_BINDING: FeatureId = FeatureId("cap:ARRAY_LAYOUT_BINDING");

/// 要素を詰めて並べるバッファの配置を使えるかを問う鍵。
pub const BUFFER_LAYOUT_SCALAR: FeatureId = FeatureId("cap:BUFFER_LAYOUT_SCALAR");

/// 定数バッファの配置の規則を記憶バッファにも使えるかを問う鍵。
pub const BUFFER_LAYOUT_UNIFORM_STANDARD: FeatureId =
    FeatureId("cap:BUFFER_LAYOUT_UNIFORM_STANDARD");

/// 整列していないベクトルの読み書きを使えるかを問う鍵。
pub const UNALIGNED_VECTOR_ACCESS: FeatureId = FeatureId("cap:UNALIGNED_VECTOR_ACCESS");

/// 束縛の能力の鍵の一覧。長さは 5 で、定数の宣言の順に並ぶ。
///
/// 5 つの文字列は互いに違う。
///
/// ```
/// use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
///
/// assert_eq!(BINDING_CAPABILITY_KEYS.len(), 5);
/// assert_eq!(BINDING_CAPABILITY_KEYS[0].0, "cap:BUFFER_ADDRESS");
/// for (i, a) in BINDING_CAPABILITY_KEYS.iter().enumerate() {
///     for b in &BINDING_CAPABILITY_KEYS[i + 1..] {
///         assert_ne!(a.0, b.0);
///     }
/// }
/// ```
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::binding::BINDING_CAPABILITY_KEYS;
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// for key in BINDING_CAPABILITY_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const BINDING_CAPABILITY_KEYS: &[FeatureId] = &[
    BUFFER_ADDRESS,
    ARRAY_LAYOUT_BINDING,
    BUFFER_LAYOUT_SCALAR,
    BUFFER_LAYOUT_UNIFORM_STANDARD,
    UNALIGNED_VECTOR_ACCESS,
];

#[cfg(test)]
mod tests {
    use super::BINDING_CAPABILITY_KEYS;
    use crate::capability_extension_key::CAPABILITY_EXTENSION_KEYS;

    #[test]
    fn keys_have_prefix_and_do_not_overlap_extension_keys() {
        for key in BINDING_CAPABILITY_KEYS {
            assert!(key.0.starts_with("cap:"), "missing prefix: {}", key.0);
            for other in CAPABILITY_EXTENSION_KEYS {
                assert_ne!(key.0, other.0, "overlaps extension key: {}", key.0);
            }
        }
    }
}
