//! `BundledInstance` が束ねる、背後実装ごとの部品の形を持つ（TASK-2967）。

use std::sync::Arc;

use fandhe_silicon_core::adapter::{AdapterInfo, PowerPreference};
use fandhe_silicon_core::capability::Capabilities;
use fandhe_silicon_core::instance::InstanceDescriptor;

/// 背後実装 1 つ分の部品。
///
/// 実装する側の約束:
/// - 返す adapter は部品を共有所有で持つ。
/// - 作成と列挙の失敗の文字列に機材の識別子を載せない。
pub(crate) trait BackendPart: Send + Sync {
    /// adapter を背後実装の順で返す。失敗は理由の文字列。
    fn adapters(self: Arc<Self>) -> Result<Vec<Arc<dyn AdapterPart>>, String>;
}

/// adapter 1 つ分の部品。
pub(crate) trait AdapterPart: Capabilities + Send + Sync {
    /// adapter の情報を返す。
    fn info(&self) -> &AdapterInfo;

    /// 電力の好みに合うかを返す。
    ///
    /// `PowerPreference::None` では呼ばれない。CUDA の部品は `HighPerformance` に真を返す。
    fn fits(&self, preference: PowerPreference) -> bool;
}

/// 部品を作る関数の形。失敗は理由の文字列で返し、束ねる側が `DeviceUnavailable` に包む。
pub(crate) type PartCtor = dyn Fn(&InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String>;
