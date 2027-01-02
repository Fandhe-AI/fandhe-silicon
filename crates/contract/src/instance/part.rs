//! `BundledInstance` が束ねる、背後実装ごとの部品の形を持つ（TASK-2967）。

use std::sync::Arc;

use fandhe_silicon_core::adapter::{AdapterInfo, PowerPreference};
use fandhe_silicon_core::capability::Capabilities;
use fandhe_silicon_core::device::{Device, DeviceRequest};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::diagnostic_message::LogKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{InstanceDescriptor, MemoryBudgetThresholds, ShaderLogOptions};
use fandhe_silicon_core::instance_flags::InstanceFlags;

#[cfg(feature = "graphics")]
use crate::surface::__BackendSurface;
#[cfg(feature = "graphics")]
use crate::surface_handles::{RawDisplay, RawWindow};

/// device を作るときに部品へ渡す、記述子の値。`flags` は `InstanceFlags::effective` を当てた値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PartContext {
    pub(crate) flags: InstanceFlags,
    pub(crate) memory_budget_thresholds: MemoryBudgetThresholds,
    /// `check` を通った値。`enabled` は、adapter の `SHADER_LOG` が `S2` のときだけ立つ。
    pub(crate) shader_log: ShaderLogOptions,
}

/// 背後実装 1 つ分の部品。
///
/// 実装する側の約束:
/// - 返す adapter と、その adapter が作る device は部品を共有所有で持つ。
/// - 作成と列挙の失敗の文字列と、列挙の警告の文字列（`PartList` の `warnings`）に機材の識別子を載せない。
/// - 機材の識別子は UUID・シリアル番号・`registryID` など 1 台を見分ける値で、版の文字列は当たらない。
pub(crate) trait BackendPart: Send + Sync {
    /// adapter を背後実装の順で返す。失敗は理由の文字列。
    fn adapters(self: Arc<Self>) -> Result<PartList, String>;

    /// 前に受け取ってから、背後実装がためたログ。受け取ると空になる。古い順で、種類は背後実装が決める。
    ///
    /// 呼ぶのは、ログを利用者へ渡す列挙だけ。文は背後実装の側が出したものを含みうる。
    #[cfg(feature = "sync-request")]
    fn take_logs(&self) -> Vec<(LogKind, String)> {
        Vec::new()
    }

    /// 表示先を作る口。表示先を作れない部品は `None` のままにする。
    #[cfg(feature = "graphics")]
    fn surfaces(&self) -> Option<&dyn SurfacePart> {
        None
    }
}

/// 部品の表示先を作る口。
///
/// 実装する側の約束:
/// - 返す下位の表示先が部品の中の物を使うなら、部品が生きている間だけ使う。表示先は部品を共有所有で持ち、
///   下位の表示先を部品より先に落とす。
/// - 失敗は、扱えない種類のハンドルを `Unsupported`、下位の失敗を `BackendFailure` などの値で返し、文に機材の識別子を載せない。
#[cfg(feature = "graphics")]
pub(crate) trait SurfacePart {
    /// 下位の表示先を 1 つ作る。
    ///
    /// `window` と `display` は、束ねる側が取り出して照らし終えた生の値。null でなく、種類が合う。
    fn create_surface(
        &self,
        window: RawWindow,
        display: Option<RawDisplay>,
    ) -> Result<Box<dyn __BackendSurface>, ContractError>;
}

/// 部品 1 つの 1 回の列挙の結果。
#[derive(Default)]
pub(crate) struct PartList {
    /// 背後実装の順の adapter。
    pub(crate) adapters: Vec<Arc<dyn AdapterPart>>,
    /// 失敗でない警告。adapter を出さなかった理由など。
    pub(crate) warnings: Vec<String>,
}

/// adapter 1 つ分の部品。
///
/// 実装する側の約束:
/// - 作る device は部品を共有所有で持つ。
/// - device は `context.flags` の絞りを自分の能力の問合せに当てる。WebGPU に無い操作と値の拒否は、束ねる側が包みで当てる。
/// - device の作成の失敗の文字列に機材の識別子を載せない。
pub(crate) trait AdapterPart: Capabilities + Send + Sync {
    /// adapter の情報を返す。
    fn info(&self) -> &AdapterInfo;

    /// 電力の好みに合うかを返す。
    ///
    /// `PowerPreference::None` では呼ばれない。CUDA の部品は `HighPerformance` に真を返す。
    fn fits(&self, preference: PowerPreference) -> bool;

    /// device を 1 つ作る。
    ///
    /// `req.backend` が `info().backend` と同じ要求だけを受ける。失敗した後は呼び直される。
    fn create_device(
        &self,
        req: DeviceRequest,
        context: PartContext,
    ) -> Result<Box<dyn Device>, ContractError>;
}

/// 部品を作る関数の形。引数の `flags` は `InstanceFlags::effective` を当てた値。失敗は理由の文字列で返し、束ねる側が `DeviceUnavailable` に包む。
pub(crate) type PartCtor = dyn Fn(&InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String>;
