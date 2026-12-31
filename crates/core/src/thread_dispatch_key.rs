//! スレッドの総数を渡す dispatch（倍数でない総数をどのカーネルで受けるかを含む）と、パイプラインの最大のスレッド数の問合せの、
//! 能力の問合せの鍵（TASK-2070）。
//!
//! 外部依存を持たず、feature の条件なしで公開する。操作は
//! [`CommandQueue::dispatch_threads_ex`](crate::execution::CommandQueue::dispatch_threads_ex) と
//! [`ComputeOps::pipeline_max_threads`](crate::execution::ComputeOps::pipeline_max_threads)。
//! 鍵があることは、その操作を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// スレッドの総数を渡す dispatch の操作があるかを問う鍵。
pub const DISPATCH_THREADS: FeatureId = FeatureId("cap:DISPATCH_THREADS");

/// パイプラインの最大のスレッド数を返せるかを問う鍵。
pub const PIPELINE_MAX_THREADS: FeatureId = FeatureId("cap:PIPELINE_MAX_THREADS");

/// 総数のどれかの軸が 1 グループの大きさの倍数でない dispatch を、パイプラインの入力の種類によらず受けるかを問う鍵。
pub const DISPATCH_THREADS_NON_MULTIPLE: FeatureId = FeatureId("cap:DISPATCH_THREADS_NON_MULTIPLE");

/// 総数のどれかの軸が 1 グループの大きさの倍数でない dispatch を、WGSL の入力から作ったパイプラインで受けるかを問う鍵。
///
/// ほかの入力から作ったパイプラインで受けるかは [`DISPATCH_THREADS_NON_MULTIPLE`] で問う。
pub const DISPATCH_THREADS_NON_MULTIPLE_WGSL: FeatureId =
    FeatureId("cap:DISPATCH_THREADS_NON_MULTIPLE_WGSL");

/// このモジュールの鍵の一覧。順は定義の順。
pub const THREAD_DISPATCH_KEYS: &[FeatureId] = &[
    DISPATCH_THREADS,
    PIPELINE_MAX_THREADS,
    DISPATCH_THREADS_NON_MULTIPLE,
    DISPATCH_THREADS_NON_MULTIPLE_WGSL,
];
