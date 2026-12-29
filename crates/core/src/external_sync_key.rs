//! 外部と共有する同期の種類の能力の鍵の定数と一覧（TASK-2129 のポインタ）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// timeline のセマフォを opaque fd で export できるかを問う鍵。
pub const EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_EXPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_EXPORT");

/// timeline のセマフォを opaque fd で import できるかを問う鍵。
pub const EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_IMPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_IMPORT");

/// binary のセマフォを opaque fd で export できるかを問う鍵。
pub const EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_EXPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_EXPORT");

/// binary のセマフォを opaque fd で import できるかを問う鍵。
pub const EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_IMPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_IMPORT");

/// fence を opaque fd で export できるかを問う鍵。
pub const EXTERNAL_SYNC_FENCE_OPAQUE_FD_EXPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_FENCE_OPAQUE_FD_EXPORT");

/// fence を opaque fd で import できるかを問う鍵。
pub const EXTERNAL_SYNC_FENCE_OPAQUE_FD_IMPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_FENCE_OPAQUE_FD_IMPORT");

/// binary のセマフォを sync fd で export できるかを問う鍵。
pub const EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_EXPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_EXPORT");

/// binary のセマフォを sync fd で import できるかを問う鍵。
pub const EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_IMPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_IMPORT");

/// fence を sync fd で export できるかを問う鍵。
pub const EXTERNAL_SYNC_FENCE_SYNC_FD_EXPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_FENCE_SYNC_FD_EXPORT");

/// fence を sync fd で import できるかを問う鍵。
pub const EXTERNAL_SYNC_FENCE_SYNC_FD_IMPORT: FeatureId =
    FeatureId("cap:EXTERNAL_SYNC_FENCE_SYNC_FD_IMPORT");

/// 共有できる同期の種類の能力の鍵の一覧。長さは 10 で、定数の宣言の順に並ぶ。
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::external_sync_key::EXTERNAL_SYNC_KEYS;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// assert_eq!(EXTERNAL_SYNC_KEYS.len(), 10);
/// for key in EXTERNAL_SYNC_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const EXTERNAL_SYNC_KEYS: &[FeatureId] = &[
    EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_EXPORT,
    EXTERNAL_SYNC_TIMELINE_SEMAPHORE_OPAQUE_FD_IMPORT,
    EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_EXPORT,
    EXTERNAL_SYNC_BINARY_SEMAPHORE_OPAQUE_FD_IMPORT,
    EXTERNAL_SYNC_FENCE_OPAQUE_FD_EXPORT,
    EXTERNAL_SYNC_FENCE_OPAQUE_FD_IMPORT,
    EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_EXPORT,
    EXTERNAL_SYNC_BINARY_SEMAPHORE_SYNC_FD_IMPORT,
    EXTERNAL_SYNC_FENCE_SYNC_FD_EXPORT,
    EXTERNAL_SYNC_FENCE_SYNC_FD_IMPORT,
];
