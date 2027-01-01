//! パイプラインの中身の差し替えの能力の鍵（TASK-1771 のポインタ）。feature `hot-reload` の下だけで公開する。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// 作成済みのパイプラインの中身を差し替えられるかを問う鍵。
///
/// 操作は `execution::ComputeOps::replace_pipeline`・`replace_pipeline_checked`。
/// 鍵の一覧（`debug_capability_key::DEBUG_CAPABILITY_KEYS` など）には入れない。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// let q = query_from_table(&TABLE, PIPELINE_REPLACE, |_| panic!("not called"));
/// assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// ```
pub const PIPELINE_REPLACE: FeatureId = FeatureId("cap:PIPELINE_REPLACE");
