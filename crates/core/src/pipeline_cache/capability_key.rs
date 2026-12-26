//! パイプラインの作成とキャッシュまわりの能力の鍵の定数と一覧（TASK-1705）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。
//! キャッシュの入れ物を作って中身を取り出せるかは `feature_key::FEATURE_PIPELINE_CACHE` で問う。

use crate::capability::FeatureId;

/// キャッシュに無ければ、作らずに失敗を返す指定でパイプラインを作れるかを問う鍵。
pub const PIPELINE_CACHE_HIT_REQUIRED: FeatureId = FeatureId("cap:PIPELINE_CACHE_HIT_REQUIRED");

/// パイプラインの作成にかかった時間と、キャッシュの物を使えたかを報告できるかを問う鍵。
pub const PIPELINE_CREATION_REPORT: FeatureId = FeatureId("cap:PIPELINE_CREATION_REPORT");

/// 成果物を渡さず、その短い識別子だけでパイプラインを作れるかを問う鍵。
pub const PIPELINE_FROM_IDENTIFIER: FeatureId = FeatureId("cap:PIPELINE_FROM_IDENTIFIER");

/// パイプライン 1 つ分のコンパイル済みのバイト列を取り出し、差し込めるかを問う鍵。
pub const PIPELINE_COMPILED_BYTES: FeatureId = FeatureId("cap:PIPELINE_COMPILED_BYTES");

/// パイプラインの作成とキャッシュまわりの能力の鍵の一覧。長さは 4 で、定数の宣言の順に並ぶ。
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::pipeline_cache::PIPELINE_CACHE_CAPABILITY_KEYS;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// assert_eq!(PIPELINE_CACHE_CAPABILITY_KEYS.len(), 4);
/// for key in PIPELINE_CACHE_CAPABILITY_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const PIPELINE_CACHE_CAPABILITY_KEYS: &[FeatureId] = &[
    PIPELINE_CACHE_HIT_REQUIRED,
    PIPELINE_CREATION_REPORT,
    PIPELINE_FROM_IDENTIFIER,
    PIPELINE_COMPILED_BYTES,
];
