//! サンプラーの能力の鍵（TASK-373）。公開のパスは `fandhe_silicon_core::sampler::…`。

use crate::capability::FeatureId;

/// 拡大と縮小で違うフィルタ（`mag_filter` と `min_filter`）のサンプラーを使えるかを問う鍵。
///
/// ```
/// use fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER;
/// assert_eq!(SAMPLER_SEPARATE_MIN_MAG_FILTER.0, "cap:SAMPLER_SEPARATE_MIN_MAG_FILTER");
/// ```
pub const SAMPLER_SEPARATE_MIN_MAG_FILTER: FeatureId =
    FeatureId("cap:SAMPLER_SEPARATE_MIN_MAG_FILTER");
