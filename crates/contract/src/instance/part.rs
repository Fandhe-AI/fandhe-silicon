//! `BundledInstance` が束ねる、背後実装ごとの部品の形を持つ（TASK-2967）。

use std::sync::Arc;

use fandhe_silicon_core::instance::InstanceDescriptor;

/// 背後実装 1 つ分の部品。
///
/// 実装する側は、作成の失敗の文字列に機材の識別子を載せない。
pub(crate) trait BackendPart: Send + Sync {}

/// 部品を作る関数の形。失敗は理由の文字列で返し、束ねる側が `DeviceUnavailable` に包む。
pub(crate) type PartCtor = dyn Fn(&InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String>;
