//! Vulkan の背後実装（下-1）。`backend-vulkan` feature で有効になる。
//!
//! この背後実装の `unsafe` / FFI はこのモジュールに閉じ込め、外へは safe な API だけを出す。
//! ローダは実行時に動的に読み込む `ash` に依存する（wasm32 の依存グラフには入らない）。
//! wasm32 ではコンパイル対象から外す（`lib.rs` の `cfg`）。
//! 子モジュール `spirv_operands` は検証用の道具で、feature `test-support` の裏にだけ公開される
//! （TASK-98。説明は `docs/vulkan-operand-extraction.md`）。
//!
//! 公開の入口 `VulkanDeviceProvider` は Vulkan の `DeviceProvider` で、device を作る前に要求の
//! 組み合わせを照らし、通った要求には instance・物理 device・queue family・logical device・
//! command pool を作って非公開の device を返す（TASK-159 のポインタ。説明は `docs/vulkan-device-request.md`）。
//!
//! 能力の問合せ（`query`・`query_ex`）は、`request` の中で 1 回だけ捕捉した判定の材料と静的な表だけを読み、
//! 下位の API を呼ばない（TASK-174 のポインタ。説明は `docs/vulkan-capability-query.md`）。
//!
//! spec との対応: TASK-5（ポインタ表記）。

#[cfg(feature = "test-support")]
pub mod spirv_operands;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use ash::vk;
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable,
};
use fandhe_silicon_core::capability_table::{FeatureRow, query_from_table};
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider,
    DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{
    __backend_next_encoder_id, Binding, CommandEncoder, CommandQueue, ConstantBinding,
    ImportedSemaphoreHandle, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::feature_key::{
    FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};

/// この provider が受け持つ背後実装。
const BACKEND: BackendKind = BackendKind::Vulkan;

/// `DeviceDiagnostics::backend_name` に載せる名前。
const BACKEND_NAME: &str = "vulkan";

/// device の世代の採番。背後実装の中で 1 から単調増加に取る。
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// この背後実装の provider の `request` が呼ばれた回数（feature `fault-injection` のビルドだけで数える）。
#[cfg(feature = "fault-injection")]
static REQUEST_CALLS: AtomicU64 = AtomicU64::new(0);

/// provider の `request` の入口で最初に呼ぶ。feature `fault-injection` の無いビルドでは何もしない。
fn note_request_call() {
    #[cfg(feature = "fault-injection")]
    REQUEST_CALLS.fetch_add(1, Ordering::SeqCst);
}

/// この背後実装の provider（`VulkanDeviceProvider` と差し込みの provider）の `request` が、プロセスの開始から呼ばれた回数。
///
/// 要求の検査で拒んだ呼び出しも数える。数は戻せない。試験・診断用で、feature `fault-injection` の裏にある。
#[cfg(feature = "fault-injection")]
pub fn request_call_count() -> u64 {
    REQUEST_CALLS.load(Ordering::SeqCst)
}

/// カウンタの現在値を返して 1 進める。使い切ったら `None`。`open_device` から呼ばれる。
fn take_next(counter: &AtomicU64) -> Option<u64> {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match counter.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Some(current),
            Err(seen) => current = seen,
        }
    }
}

/// device を作る前に要求を照らす。背後実装 → プロファイル → 所有形態の順で、最初に当たったものを返す。
///
/// `VulkanDeviceProvider::request` から呼ばれ、native の資源には触れない。
fn check_request(req: &DeviceRequest) -> Result<(), ContractError> {
    if req.backend != BACKEND {
        return Err(ContractError::InvalidCombination(format!(
            "Vulkan provider cannot serve backend {:?}",
            req.backend
        )));
    }
    match req.profile {
        Profile::ComputeOnly => {}
        Profile::Graphics => {
            #[cfg(not(feature = "graphics"))]
            return Err(ContractError::InvalidCombination(
                "profile Graphics requires the `graphics` feature of the contract crate".into(),
            ));
        }
        Profile::CpuOnly => {
            return Err(ContractError::InvalidCombination(format!(
                "backend {BACKEND:?} does not serve profile {:?}",
                req.profile
            )));
        }
        _ => {
            return Err(ContractError::InvalidCombination(
                "unknown device profile".into(),
            ));
        }
    }
    match req.ownership {
        DeviceOwnership::ProductIndependent => Ok(()),
        DeviceOwnership::Shared => Err(ContractError::Unsupported {
            op: "request(DeviceOwnership::Shared)",
            backend: BACKEND,
        }),
        DeviceOwnership::Imported { .. } => Err(ContractError::Unsupported {
            op: "request(DeviceOwnership::Imported)",
            backend: BACKEND,
        }),
        _ => Err(ContractError::InvalidCombination(
            "unknown device ownership".into(),
        )),
    }
}

/// Vulkan の `DeviceProvider` の入口。
///
/// Vulkan でない背後実装・`CpuOnly`・feature `graphics` の無いビルドの `Graphics` は
/// `InvalidCombination`、`Shared`・`Imported` は `Unsupported` で拒む。検査を通った要求には
/// device を作って返し、作る途中の失敗は `DeviceUnavailable("<呼び出し>: <エラー>")` で返す。
#[derive(Debug, Clone, Copy, Default)]
pub struct VulkanDeviceProvider;

impl DeviceProvider for VulkanDeviceProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        note_request_call();
        check_request(&req)?;
        Ok(Box::new(open_device(&req)?))
    }
}

/// 差し込みの失敗の文字列に載せる印。
#[cfg(feature = "fault-injection")]
const INJECTED: &str = "injected";

/// 差し込みの失敗の `DeviceUnavailable` の文字列の末尾に印を足す。ほかの失敗はそのまま返す。
#[cfg(feature = "fault-injection")]
fn mark_injected(e: ContractError) -> ContractError {
    match e {
        ContractError::DeviceUnavailable(s) => {
            ContractError::DeviceUnavailable(format!("{s} ({INJECTED})"))
        }
        other => other,
    }
}

/// 選ぶ関数の結果から失敗側を取り出して印を付ける。成功なら印だけの `DeviceUnavailable` を返す。
#[cfg(feature = "fault-injection")]
fn injected_from<T>(r: Result<T, ContractError>) -> ContractError {
    match r {
        Err(e) => mark_injected(e),
        Ok(_) => ContractError::DeviceUnavailable(INJECTED.into()),
    }
}

// 初期化の失敗を差し込む provider を作る。各 `request` は検査の後に差し込みの失敗を返し、
// 実の `request` の経路（`VulkanDeviceProvider`）には触れない。
macro_rules! injected_provider {
    ($($(#[$doc:meta])* $name:ident => $failure:expr;)*) => {$(
        $(#[$doc])*
        #[cfg(feature = "fault-injection")]
        #[derive(Debug, Clone, Copy, Default)]
        pub struct $name;

        #[cfg(feature = "fault-injection")]
        impl DeviceProvider for $name {
            fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
                note_request_call();
                check_request(&req)?;
                Err($failure)
            }
        }
    )*};
}

injected_provider! {
    /// ローダが読めない失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanLoaderMissingProvider => ContractError::DeviceUnavailable(
        "Entry::load: Vulkan loader is not loadable (injected)".into(),
    );
    /// instance の作成の失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanCreateInstanceFailsProvider => mark_injected(vk_failure(
        "create_instance",
        vk::Result::ERROR_INITIALIZATION_FAILED,
    ));
    /// 物理 device の列挙の失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanEnumeratePhysicalDevicesFailsProvider => mark_injected(vk_failure(
        "enumerate_physical_devices",
        vk::Result::ERROR_INITIALIZATION_FAILED,
    ));
    /// 物理 device が 1 つも無い失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanNoPhysicalDeviceProvider => injected_from(first_physical_device::<u8>(&[]));
    /// 要求を満たす queue family が無い失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanNoQueueFamilyProvider => injected_from(select_queue_family(&[], Profile::ComputeOnly));
    /// logical device の作成の失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanCreateDeviceFailsProvider => mark_injected(vk_failure(
        "create_device",
        vk::Result::ERROR_INITIALIZATION_FAILED,
    ));
    /// command pool の作成の失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanCreateCommandPoolFailsProvider => mark_injected(vk_failure(
        "create_command_pool",
        vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
    ));
}

/// Vulkan の呼び出しの失敗を `DeviceUnavailable("<呼び出し>: <エラー>")` にする。
fn vk_failure(call: &str, result: vk::Result) -> ContractError {
    ContractError::DeviceUnavailable(format!("{call}: {result:?}"))
}

/// ローダを読み込む。`Entry::load()` を呼ぶ唯一の場所で、探す場所の指定も環境変数の読み取りもしない。
fn load_entry() -> Result<ash::Entry, ContractError> {
    // SAFETY: `Entry::load` は Vulkan のローダの共有ライブラリを読み込んで関数表を引く。呼び出しが前提とする
    // 引数は無い。返る `Entry` は読み込んだライブラリを保持するので、持ち主の型の最後の欄に置いて
    // instance・device より後まで生かす。
    unsafe { ash::Entry::load() }
        .map_err(|e| ContractError::DeviceUnavailable(format!("Entry::load: {e:?}")))
}

/// 診断の `adapter_name` を作る。`<名前> (vulkan api=<major>.<minor>.<patch> driver_version=0x<8 桁の 16 進>)`。
fn adapter_name_of(name: &str, api_version: u32, driver_version: u32) -> String {
    format!(
        "{name} (vulkan api={}.{}.{} driver_version=0x{driver_version:08x})",
        vk::api_version_major(api_version),
        vk::api_version_minor(api_version),
        vk::api_version_patch(api_version),
    )
}

/// 列挙した物理 device の先頭を返す。空なら `DeviceUnavailable`。
fn first_physical_device<T: Copy>(devices: &[T]) -> Result<T, ContractError> {
    devices.first().copied().ok_or_else(|| {
        ContractError::DeviceUnavailable("enumerate_physical_devices: no physical device".into())
    })
}

/// プロファイルを満たす最初の queue family の添字を返す。無ければ `DeviceUnavailable`。
///
/// `queue_count` が 0 の家族は飛ばす。`ComputeOnly` は `COMPUTE`、`Graphics` は `COMPUTE | GRAPHICS` を要る。
fn select_queue_family(
    families: &[vk::QueueFamilyProperties],
    profile: Profile,
) -> Result<u32, ContractError> {
    let required = match profile {
        Profile::ComputeOnly => Some(vk::QueueFlags::COMPUTE),
        Profile::Graphics => Some(vk::QueueFlags::COMPUTE | vk::QueueFlags::GRAPHICS),
        _ => None,
    };
    required
        .and_then(|required| {
            families
                .iter()
                .position(|f| f.queue_count > 0 && f.queue_flags.contains(required))
        })
        .and_then(|i| u32::try_from(i).ok())
        .ok_or_else(|| {
            ContractError::DeviceUnavailable(
                "get_physical_device_queue_family_properties: no queue family supports the requested profile"
                    .into(),
            )
        })
}

/// device の作成で有効にする機能。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EnabledFeatures {
    draw_indirect_first_instance: bool,
}

/// 物理 device が対応する機能のうち、作成で有効にするものを選ぶ。
fn enabled_features(supported: &vk::PhysicalDeviceFeatures) -> EnabledFeatures {
    EnabledFeatures {
        draw_indirect_first_instance: supported.draw_indirect_first_instance == vk::TRUE,
    }
}

/// `create_device` に渡す機能の組。有効にする機能の欄だけを立て、残りは既定の値のまま。
fn to_vk_features(enabled: EnabledFeatures) -> vk::PhysicalDeviceFeatures {
    vk::PhysicalDeviceFeatures {
        draw_indirect_first_instance: vk::Bool32::from(enabled.draw_indirect_first_instance),
        ..Default::default()
    }
}

/// 子から順に解放する。command pool → device → instance の順で、無いものは飛ばす。
///
/// `Native` の `Drop` から呼ばれる。試験では閉包で順を観測する。
fn release_in_order<P, D, I>(
    pool: Option<P>,
    device: Option<D>,
    instance: I,
    destroy_pool: impl FnOnce(P),
    destroy_device: impl FnOnce(D),
    destroy_instance: impl FnOnce(I),
) {
    if let Some(pool) = pool {
        destroy_pool(pool);
    }
    if let Some(device) = device {
        destroy_device(device);
    }
    destroy_instance(instance);
}

/// instance に指定する API の版の上限。
const MAX_INSTANCE_API_VERSION: u32 = vk::API_VERSION_1_3;

/// ローダの instance の版の問合せの結果から、instance に指定する版を決める。`None` は問合せの失敗の印。
///
/// `Ok(Some(v))` は `v` と `MAX_INSTANCE_API_VERSION` の小さいほう（variant が 0 以外の `v` は 1.0 として扱ってから丸める）、
/// `Ok(None)`（1.0 のローダ）は 1.0。失敗は `None` にして返し、呼び出し元は 1.0 で instance を作り、
/// 能力の捕捉を作らない（`capture_capabilities` が `None` を返し、表の 3 行は `S0`）。
fn instance_api_version<E>(enumerated: Result<Option<u32>, E>) -> Option<u32> {
    match enumerated {
        Ok(Some(v)) => Some(clamp_api_version(v)),
        Ok(None) => Some(vk::API_VERSION_1_0),
        Err(_) => None,
    }
}

/// 版を (variant, major, minor, patch) に分ける。大小の比較はこの組で行い、生の `u32` では行わない。
fn version_parts(v: u32) -> (u32, u32, u32, u32) {
    (
        vk::api_version_variant(v),
        vk::api_version_major(v),
        vk::api_version_minor(v),
        vk::api_version_patch(v),
    )
}

/// Vulkan の版として扱える（variant が 0）か。variant が 0 以外の版は、1.0 として扱う。
fn usable_api_version(v: u32) -> u32 {
    if vk::api_version_variant(v) == 0 {
        v
    } else {
        vk::API_VERSION_1_0
    }
}

/// 版を上限 1.3 で丸める。major・minor が上限以上なら上限（patch は 0）、それ未満なら patch も含めてそのまま。
fn clamp_api_version(v: u32) -> u32 {
    let v = usable_api_version(v);
    let (_, major, minor, _) = version_parts(v);
    let (_, max_major, max_minor, _) = version_parts(MAX_INSTANCE_API_VERSION);
    if (major, minor) >= (max_major, max_minor) {
        MAX_INSTANCE_API_VERSION
    } else {
        v
    }
}

/// 実効の版。instance に指定した版と物理 device の `apiVersion` の小さいほう。variant が 0 以外の版は 1.0 として扱ってから比べる
/// ので、その場合は 1.1 の門が閉じ、subgroup の性質を取得しない。
fn effective_api_version(instance_version: u32, physical_version: u32) -> u32 {
    let a = usable_api_version(instance_version);
    let b = usable_api_version(physical_version);
    if version_parts(a) <= version_parts(b) {
        a
    } else {
        b
    }
}

/// 版が 1.1 以上か（`vkGetPhysicalDeviceProperties2` を core の関数として呼べる門）。variant が 0 以外は偽。
fn api_version_at_least_1_1(v: u32) -> bool {
    let (variant, major, minor, _) = version_parts(v);
    variant == 0 && (major, minor) >= (1, 1)
}

/// subgroup の性質のうち、判定に使う 2 つ。`ash` の flag の型は `Debug` を持たないので、`Debug` を導出しない。
#[derive(Clone, Copy, PartialEq, Eq)]
struct SubgroupSnapshot {
    supported_operations: vk::SubgroupFeatureFlags,
    supported_stages: vk::ShaderStageFlags,
}

/// 能力の判定の材料。`open_device` が device を作るときに 1 回だけ捕捉し、`query` は読み直さない。
#[derive(Clone, Copy, PartialEq, Eq)]
struct CapabilitySnapshot {
    /// instance に指定した版と物理 device の `apiVersion` の小さいほう。
    api_version: u32,
    /// subgroup の性質。版が 1.1 未満で読まなかったときは `None`。
    subgroup: Option<SubgroupSnapshot>,
}

/// 能力の捕捉を作る純粋な部分。`instance_version` は `instance_api_version` の結果で、`None`（版の問合せの失敗）では
/// 捕捉を作らず `None` を返し、`read_subgroup` も呼ばない。実効の版が 1.1 以上のときだけ `read_subgroup` を 1 回呼ぶ。
/// `open_device` から呼ばれ、subgroup の性質を読む下位の呼び出しは `read_subgroup` が担う。
fn capture_capabilities(
    instance_version: Option<u32>,
    physical_version: u32,
    read_subgroup: impl FnOnce() -> SubgroupSnapshot,
) -> Option<CapabilitySnapshot> {
    let api_version = effective_api_version(instance_version?, physical_version);
    Some(CapabilitySnapshot {
        api_version,
        subgroup: api_version_at_least_1_1(api_version).then(read_subgroup),
    })
}

/// `SUBGROUP`・`SUBGROUP_BARRIER` の行が要る subgroup の操作。
const REQUIRED_SUBGROUP_OPERATIONS: vk::SubgroupFeatureFlags = vk::SubgroupFeatureFlags::from_raw(
    vk::SubgroupFeatureFlags::BASIC.as_raw()
        | vk::SubgroupFeatureFlags::VOTE.as_raw()
        | vk::SubgroupFeatureFlags::ARITHMETIC.as_raw()
        | vk::SubgroupFeatureFlags::BALLOT.as_raw()
        | vk::SubgroupFeatureFlags::SHUFFLE.as_raw()
        | vk::SubgroupFeatureFlags::SHUFFLE_RELATIVE.as_raw()
        | vk::SubgroupFeatureFlags::QUAD.as_raw(),
);

/// 能力の表の行の規則。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VulkanRule {
    /// 版が 1.1 以上で、`REQUIRED_SUBGROUP_OPERATIONS` をすべて含み、`supportedStages` が `COMPUTE` を含むとき `S1`
    /// （この背後実装の `dispatch_ex`・`submit` は `Unsupported` を返すので `S2` 以上にしない）。成り立たなければ `Unsupported`。
    Subgroup,
    /// 対応付けられるメモリ型・バッファとの適合を確かめておらず、`MemoryOps::allocate` は `Unsupported` を返すので、常に `S1`（根拠なし）。
    NotYetUsable,
}

/// Vulkan の能力の表。行の無い鍵は `UNLISTED_FEATURE_QUERY` になる。
static VULKAN_FEATURE_TABLE: [FeatureRow<VulkanRule>; 3] = [
    FeatureRow {
        feature: FEATURE_SUBGROUP,
        rule: VulkanRule::Subgroup,
        source: "Vulkan: VkPhysicalDeviceSubgroupProperties",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP_BARRIER,
        rule: VulkanRule::Subgroup,
        source: "Vulkan: VkPhysicalDeviceSubgroupProperties",
    },
    FeatureRow {
        feature: FEATURE_MAPPABLE_PRIMARY_BUFFERS,
        rule: VulkanRule::NotYetUsable,
        source: "Vulkan: vkMapMemory (HOST_VISIBLE | HOST_COHERENT memory type)",
    },
];

/// 根拠が実行時の問合せで、`S1`（`dispatch_ex`・`submit` は `Unsupported` を返す）か `Unsupported`（`NotSupported`）の値。
fn runtime_decided(supported: bool) -> CapabilityQuery {
    if supported {
        CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    } else {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }
}

/// 1 つの行の規則を捕捉した値に当てる。捕捉が成り立たなければ、規則によらず `S0`（理由・根拠なし）。
fn evaluate(rule: &VulkanRule, snapshot: Option<&CapabilitySnapshot>) -> CapabilityQuery {
    let Some(snapshot) = snapshot else {
        return CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        };
    };
    match *rule {
        VulkanRule::Subgroup => runtime_decided(
            api_version_at_least_1_1(snapshot.api_version)
                && snapshot.subgroup.is_some_and(|s| {
                    s.supported_operations
                        .contains(REQUIRED_SUBGROUP_OPERATIONS)
                        && s.supported_stages.contains(vk::ShaderStageFlags::COMPUTE)
                }),
        ),
        VulkanRule::NotYetUsable => CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: None,
        },
    }
}

/// 捕捉した値と表から 1 つの機能の値を決める純粋な関数。下位の API を呼ばない。
/// `VulkanDevice` の `query`・`query_ex` から呼ばれる。
fn vulkan_capability_of(
    snapshot: Option<&CapabilitySnapshot>,
    feature: FeatureId,
) -> CapabilityQuery {
    query_from_table(&VULKAN_FEATURE_TABLE, feature, |rule| {
        evaluate(rule, snapshot)
    })
}

/// native のハンドルの持ち主。`Drop` が子から順に解放する。
///
/// instance を作った時点で作り、device・command pool は作れた順に埋める。`request` の途中で失敗しても
/// この型が落ちるので、作り終えた分は同じ順で解放される。`_entry` は最後の欄で、最後に落ちる。
struct Native {
    command_pool: Option<vk::CommandPool>,
    device: Option<ash::Device>,
    instance: ash::Instance,
    _entry: ash::Entry,
}

impl Drop for Native {
    fn drop(&mut self) {
        let pool_owner = self.device.clone();
        release_in_order(
            self.command_pool.take(),
            self.device.take(),
            self.instance.clone(),
            |pool| {
                if let Some(device) = &pool_owner {
                    // SAFETY: `pool` はこの型が `device` から作った command pool で、`take` で外した
                    // 1 回だけ破棄する。`device` は次の段で破棄するので、この時点で生きている。
                    // 投入を受け付けないので、pool から確保した command buffer は無い。
                    unsafe { device.destroy_command_pool(pool, None) };
                }
            },
            |device| {
                // SAFETY: `device` はこの型が `instance` から作ったもので、`take` で外した 1 回だけ破棄する。
                // 子の command pool は直前に破棄済みで、`instance` は次の段で破棄するので生きている。
                unsafe { device.destroy_device(None) };
            },
            |instance| {
                // SAFETY: `instance` はこの型が `_entry` から作ったもので、ここで 1 回だけ破棄する。
                // 子の device・command pool は破棄済みで、`_entry` は最後の欄として後で落ちる。
                unsafe { instance.destroy_instance(None) };
            },
        );
    }
}

/// Vulkan の device。非公開で、`DeviceProvider::request` が `Box<dyn Device>` にして返す。
struct VulkanDevice {
    id: u64,
    generation: u64,
    ownership: DeviceOwnership,
    adapter_name: String,
    limits: LimitsTable,
    /// 能力の判定の材料。`open_device` が返す device は、版が 1.1 未満でも `Some`。`None` は instance の版の問合せが
    /// 失敗したときで、device は作られ、表の 3 行が `S0` になる。
    capabilities: Option<CapabilitySnapshot>,
    /// instance の作成で `ApplicationInfo::api_version` に渡した値。試験が、渡した版を独立の期待値と照らすために持つ。
    #[cfg(test)]
    app_api_version: u32,
    /// `open_device` が選んだ物理 device。device の要る試験が、再列挙せずに同じ物理 device から性質を取り直すために持つ。
    #[cfg(test)]
    physical: vk::PhysicalDevice,
    native: Native,
}

impl fmt::Debug for VulkanDevice {
    /// native のハンドルは出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VulkanDevice")
            .field("id", &self.id)
            .field("generation", &self.generation)
            .field("adapter_name", &self.adapter_name)
            .field("has_command_pool", &self.native.command_pool.is_some())
            .finish_non_exhaustive()
    }
}

/// 要求どおりの device を作る。`VulkanDeviceProvider::request` から検査の後に呼ばれる。
///
/// 呼び出しの順は、ローダ → instance の版の問合せ → instance → 物理 device の列挙 → 性質・subgroup の性質・
/// queue family・機能の読み取り → device → command pool。どこで失敗しても、作り終えた分は `Native` の
/// `Drop` が解放する。instance の版の問合せの失敗は `request` を失敗させず、1.0 で instance を作り、能力の捕捉を作らない。
fn open_device(req: &DeviceRequest) -> Result<VulkanDevice, ContractError> {
    let exhausted = || ContractError::DeviceUnavailable("device counter space is exhausted".into());
    let entry = load_entry()?;

    // SAFETY: `entry` は `load_entry` が読み込んだローダで、この関数の終わりまで（`Native::_entry` に
    // 移した後も device が落ちるまで）生きている。`vkEnumerateInstanceVersion` は instance を要らない
    // 大域の関数で、引数は ash が用意する出力の 1 つだけ（呼び出しの間だけ生きる局所の値）。1.0 のローダで
    // 関数が無いときは ash が呼ばずに `Ok(None)` を返すので、存在しない関数を呼ぶことは無い。呼び出しの失敗は
    // `None`（失敗の印）にして、1.0 で instance を作る。
    let enumerated = unsafe { entry.try_enumerate_instance_version() };
    let enumerated_version = instance_api_version(enumerated);
    let instance_version = enumerated_version.unwrap_or(vk::API_VERSION_1_0);
    let app_info = vk::ApplicationInfo::default().api_version(instance_version);
    let instance_info = vk::InstanceCreateInfo::default().application_info(&app_info);
    // SAFETY: `instance_info` と、それが指す `app_info` は呼び出しの間だけ生きる局所の値で、
    // 層・拡張の配列は空（null と 0 件）。`entry` は生きている。
    let instance = unsafe { entry.create_instance(&instance_info, None) }
        .map_err(|e| vk_failure("create_instance", e))?;
    let mut native = Native {
        command_pool: None,
        device: None,
        instance,
        _entry: entry,
    };

    // SAFETY: `native.instance` はこの関数が作った生きている instance。
    let physical_devices = unsafe { native.instance.enumerate_physical_devices() }
        .map_err(|e| vk_failure("enumerate_physical_devices", e))?;
    let physical = first_physical_device(&physical_devices)?;

    // SAFETY: `physical` は上の列挙で得た、この instance の物理 device。
    let properties = unsafe { native.instance.get_physical_device_properties(physical) };
    let name = properties.device_name_as_c_str().map_err(|_| {
        ContractError::DeviceUnavailable(
            "get_physical_device_properties: device name is not NUL-terminated".into(),
        )
    })?;
    let adapter_name = adapter_name_of(
        &name.to_string_lossy(),
        properties.api_version,
        properties.driver_version,
    );
    let limits = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: properties.limits.max_compute_work_group_count,
        max_texture_size: 0,
    };

    let capabilities = capture_capabilities(enumerated_version, properties.api_version, || {
        let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
        {
            let mut properties2 = vk::PhysicalDeviceProperties2::default().push_next(&mut subgroup);
            // SAFETY: `native.instance` は生きている instance、`physical` はその instance が列挙した物理 device
            // で、どちらも `native` が持つ間は有効。`capture_capabilities` は実効の版（instance に指定した版と
            // 物理 device の版の小さいほう）が 1.1 以上の門を通った後だけこの closure を呼ぶので、
            // `vkGetPhysicalDeviceProperties2` は core の関数として使える。`properties2` と、その `pNext` がつなぐ
            // `subgroup` は、この呼び出しの間だけ生きる局所の値で、鎖は `properties2` から `subgroup` の 1 本だけ。
            // つないだ構造体は `VkPhysicalDeviceProperties2` を拡張できる型だけ（ash の `push_next` が型で縛る）。
            // 呼び出しが書く先はこの 2 つだけ。
            unsafe {
                native
                    .instance
                    .get_physical_device_properties2(physical, &mut properties2)
            };
        }
        SubgroupSnapshot {
            supported_operations: subgroup.supported_operations,
            supported_stages: subgroup.supported_stages,
        }
    });

    // SAFETY: `physical` はこの instance の物理 device。
    let families = unsafe {
        native
            .instance
            .get_physical_device_queue_family_properties(physical)
    };
    let family = select_queue_family(&families, req.profile)?;

    // SAFETY: `physical` はこの instance の物理 device。
    let supported = unsafe { native.instance.get_physical_device_features(physical) };
    let features = to_vk_features(enabled_features(&supported));

    let priorities = [1.0_f32];
    let queue_infos = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(family)
        .queue_priorities(&priorities)];
    let device_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_features(&features);
    // SAFETY: `device_info` と、それが指す `queue_infos`・`priorities`・`features` は呼び出しの間だけ
    // 生きる局所の値。`family` は上の読み取りで得た添字で、その家族の queue 数は 1 以上。層・拡張は無い。
    let device = unsafe { native.instance.create_device(physical, &device_info, None) }
        .map_err(|e| vk_failure("create_device", e))?;
    let device = native.device.insert(device);

    let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(family);
    // SAFETY: `device` は上で作った生きている device で、`family` はその device の作成に使った家族。
    let pool = unsafe { device.create_command_pool(&pool_info, None) }
        .map_err(|e| vk_failure("create_command_pool", e))?;
    native.command_pool = Some(pool);

    let id = __backend_next_device_id().ok_or_else(exhausted)?;
    let generation = take_next(&NEXT_GENERATION).ok_or_else(exhausted)?;
    Ok(VulkanDevice {
        id,
        generation,
        ownership: DeviceOwnership::ProductIndependent,
        adapter_name,
        limits,
        capabilities,
        #[cfg(test)]
        app_api_version: app_info.api_version,
        #[cfg(test)]
        physical,
        native,
    })
}

impl Capabilities for VulkanDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        vulkan_capability_of(self.capabilities.as_ref(), feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &self.limits
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        vulkan_capability_of(self.capabilities.as_ref(), feature)
    }
}

impl Device for VulkanDevice {
    fn backend(&self) -> BackendKind {
        BACKEND
    }
    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }
    fn generation(&self) -> u64 {
        self.generation
    }
    fn memory(&self) -> &dyn MemoryOps {
        self
    }
    fn queue(&self) -> &dyn CommandQueue {
        self
    }
    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: self.adapter_name.clone(),
            backend_name: BACKEND_NAME,
        }
    }
}

/// 操作が `Unsupported` であることを表す値。
fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BACKEND,
    }
}

impl MemoryOps for VulkanDevice {
    fn copy_buffer_to_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        _src: &BufferHandle,
        _src_offset: u64,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("copy_buffer_to_buffer"))
    }

    fn clear_buffer(
        &self,
        _encoder: &mut CommandEncoder,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("clear_buffer"))
    }

    fn allocate(&self, _byte_len: u64, _usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        Err(unsupported("allocate"))
    }

    fn upload(
        &self,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _bytes: &[u8],
    ) -> Result<(), ContractError> {
        Err(unsupported("upload"))
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _src: &BufferHandle,
        _src_offset: u64,
        _byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        Err(unsupported("download_blocking"))
    }

    fn download_async(
        &self,
        _src: &BufferHandle,
        _src_offset: u64,
        _byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        callback(Err(unsupported("download_async")));
    }

    fn free(&self, _buffer: BufferHandle) {}
}

impl CommandQueue for VulkanDevice {
    /// 記録先の識別子を払い出す。投入を受け付けないので、開いている記録先の集合は持たない。
    fn create_encoder(&self) -> CommandEncoder {
        // 識別子が尽きたときの 0 は CUDA・Metal の背後実装と同じ扱い。この device はどの識別子も
        // 投入で受け付けない（`submit` は常に `Unsupported`）ので、0 を返しても誤って通る経路は無い。
        CommandEncoder::__backend_new(__backend_next_encoder_id().unwrap_or(0), None)
    }

    fn submit(
        &self,
        _commands: CommandEncoder,
        _wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit"))
    }

    fn submit_many(
        &self,
        _commands: Vec<CommandEncoder>,
        _after: &[SubmitToken],
        _wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit_many"))
    }

    /// この device は印を払い出さないので、どの印も `Lost`。
    fn poll(&self, _token: SubmitToken) -> CompletionState {
        CompletionState::Lost
    }

    fn on_complete(&self, _token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        callback(CompletionState::Lost);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _token: SubmitToken,
        _timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        Err(unsupported("wait_blocking"))
    }

    fn dispatch_ex(
        &self,
        _encoder: &mut CommandEncoder,
        _pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        Err(unsupported("dispatch_ex"))
    }

    /// `limits()` の `max_buffer_bytes` と同じ値を返す。
    fn max_buffer_bytes(&self) -> u64 {
        self.limits.max_buffer_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(flags: vk::QueueFlags, count: u32) -> vk::QueueFamilyProperties {
        vk::QueueFamilyProperties::default()
            .queue_flags(flags)
            .queue_count(count)
    }

    /// DEV-69 のポインタ。
    #[test]
    fn adapter_name_has_the_documented_shape() {
        assert_eq!(
            adapter_name_of("GPU", vk::make_api_version(0, 1, 3, 2), 0x1234_5678),
            "GPU (vulkan api=1.3.2 driver_version=0x12345678)"
        );
    }

    #[test]
    fn first_physical_device_rejects_an_empty_list() {
        let r = first_physical_device::<u8>(&[]);
        assert!(
            matches!(&r, Err(ContractError::DeviceUnavailable(m)) if m.starts_with("enumerate_physical_devices: "))
        );
    }

    #[test]
    fn first_physical_device_takes_the_first() {
        assert_eq!(first_physical_device(&[7_u8, 8, 9]).unwrap(), 7);
    }

    #[test]
    fn select_queue_family_compute_only_takes_a_compute_family() {
        let fams = [
            family(vk::QueueFlags::TRANSFER, 1),
            family(vk::QueueFlags::COMPUTE, 1),
        ];
        assert_eq!(select_queue_family(&fams, Profile::ComputeOnly).unwrap(), 1);
    }

    #[test]
    fn select_queue_family_graphics_skips_a_compute_only_family() {
        let fams = [
            family(vk::QueueFlags::COMPUTE, 1),
            family(vk::QueueFlags::COMPUTE | vk::QueueFlags::GRAPHICS, 1),
        ];
        assert_eq!(select_queue_family(&fams, Profile::Graphics).unwrap(), 1);
    }

    #[test]
    fn select_queue_family_skips_a_family_without_queues() {
        let fams = [
            family(vk::QueueFlags::COMPUTE, 0),
            family(vk::QueueFlags::COMPUTE, 2),
        ];
        assert_eq!(select_queue_family(&fams, Profile::ComputeOnly).unwrap(), 1);
    }

    #[test]
    fn select_queue_family_without_a_match_is_device_unavailable() {
        let fams = [family(vk::QueueFlags::TRANSFER, 1)];
        for profile in [Profile::ComputeOnly, Profile::Graphics, Profile::CpuOnly] {
            let r = select_queue_family(&fams, profile);
            assert!(matches!(&r, Err(ContractError::DeviceUnavailable(_))));
        }
        assert!(select_queue_family(&[], Profile::ComputeOnly).is_err());
    }

    #[test]
    fn enabled_features_follow_the_physical_support() {
        let on = vk::PhysicalDeviceFeatures {
            draw_indirect_first_instance: vk::TRUE,
            robust_buffer_access: vk::TRUE,
            ..Default::default()
        };
        let off = vk::PhysicalDeviceFeatures::default();
        assert!(enabled_features(&on).draw_indirect_first_instance);
        assert!(!enabled_features(&off).draw_indirect_first_instance);

        let written = to_vk_features(enabled_features(&on));
        assert_eq!(written.draw_indirect_first_instance, vk::TRUE);
        assert_eq!(written.robust_buffer_access, vk::FALSE);
        assert_eq!(written.geometry_shader, vk::FALSE);
        assert_eq!(written.shader_float64, vk::FALSE);
        let none = to_vk_features(enabled_features(&off));
        assert_eq!(none.draw_indirect_first_instance, vk::FALSE);
    }

    #[test]
    fn vk_failure_puts_the_call_first() {
        let e = vk_failure("create_device", vk::Result::ERROR_INITIALIZATION_FAILED);
        assert!(
            matches!(&e, ContractError::DeviceUnavailable(m) if m.starts_with("create_device: "))
        );
    }

    #[test]
    fn release_in_order_releases_children_first() {
        use std::cell::RefCell;
        let log = RefCell::new(Vec::new());
        let push = |name: &'static str| {
            let log = &log;
            move |_: &'static str| log.borrow_mut().push(name)
        };
        release_in_order(
            Some("p"),
            Some("d"),
            "i",
            push("pool"),
            push("device"),
            push("instance"),
        );
        assert_eq!(*log.borrow(), ["pool", "device", "instance"]);

        log.borrow_mut().clear();
        release_in_order(
            None::<&str>,
            Some("d"),
            "i",
            push("pool"),
            push("device"),
            push("instance"),
        );
        assert_eq!(*log.borrow(), ["device", "instance"]);

        log.borrow_mut().clear();
        release_in_order(
            None::<&str>,
            None::<&str>,
            "i",
            push("pool"),
            push("device"),
            push("instance"),
        );
        assert_eq!(*log.borrow(), ["instance"]);
    }

    #[test]
    fn absent_loader_is_device_unavailable() {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        match load_entry() {
            Ok(_) => println!("not-run: Vulkan loader is present"),
            Err(e) => {
                assert!(
                    matches!(&e, ContractError::DeviceUnavailable(m) if m.starts_with("Entry::load:"))
                );
                let r = VulkanDeviceProvider::request(req);
                assert!(matches!(r, Err(ContractError::DeviceUnavailable(_))));
            }
        }
    }

    /// 仕様上の 7 つの subgroup の操作（BASIC・VOTE・ARITHMETIC・BALLOT・SHUFFLE・SHUFFLE_RELATIVE・QUAD）。
    /// 実装の定数に頼らず、Vulkan の仕様の値（CLUSTERED の 0x40 を除く）を直に書く。
    fn spec_operations() -> vk::SubgroupFeatureFlags {
        vk::SubgroupFeatureFlags::from_raw(0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x80)
    }

    /// 実装の `runtime_decided` を使わずに書いた期待値（段階・理由・根拠）。
    const SUPPORTED_S1: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S1,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    const NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };

    fn subgroup(
        operations: vk::SubgroupFeatureFlags,
        stages: vk::ShaderStageFlags,
    ) -> SubgroupSnapshot {
        SubgroupSnapshot {
            supported_operations: operations,
            supported_stages: stages,
        }
    }

    fn snapshot(api_version: u32, subgroup: Option<SubgroupSnapshot>) -> CapabilitySnapshot {
        CapabilitySnapshot {
            api_version,
            subgroup,
        }
    }

    const ROWS: [FeatureId; 3] = [
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_MAPPABLE_PRIMARY_BUFFERS,
    ];

    /// device が保持する物理 device から独立に取得した subgroup の性質で、`open_device` が保持した捕捉値と、device の
    /// `query`・`query_ex` の subgroup の 2 行と突き合わせる。`open_device` が `pNext` の取得結果を保存し忘れる
    /// 回帰を、非対応の device でも検出する。独立の取得は `open_device` が選んで device が保持した物理 device のハンドルから行うので、
    /// 複数の GPU があっても選んだ device と同一で、試験用の instance を別に作らない（漏れる経路が無い）。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn subgroup_rows_of_an_opened_device_follow_an_independent_query() {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let device = open_device(&req).expect("open_device");
        let instance = &device.native.instance;
        // SAFETY: `_entry` は `device` が持つ生きているローダ。出力は ash が用意する 1 つだけ。
        let enumerated = unsafe { device.native._entry.try_enumerate_instance_version() };
        // ローダの版から、上限 1.3 の規則を直にリテラルで当てた期待値。製品側の関数は使わない。
        // variant（ビット 29 以上）が 0 以外の版は 1.0 として扱う規則を、試験の中でリテラルで書く。
        let foreign = |v: u32| (v >> 29) != 0;
        let loader_version = match enumerated.expect("instance version") {
            Some(v) if !foreign(v) => v,
            _ => 1 << 22,
        };
        let expected_app_version = if loader_version >= (1 << 22) | (3 << 12) {
            (1 << 22) | (3 << 12)
        } else {
            loader_version
        };
        // device が instance の作成で渡した値が、独立の期待値と一致する（1.0 を渡す回帰を検出する）。
        assert_eq!(device.app_api_version, expected_app_version);
        let instance_version = device.app_api_version;
        let physical = device.physical;
        // SAFETY: `physical` は `open_device` が選んだ、この instance の物理 device。
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        let physical_version = if foreign(properties.api_version) {
            1 << 22
        } else {
            properties.api_version
        };
        let api_version = instance_version.min(physical_version);
        let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
        if (
            vk::api_version_major(api_version),
            vk::api_version_minor(api_version),
        ) >= (1, 1)
        {
            let mut properties2 = vk::PhysicalDeviceProperties2::default().push_next(&mut subgroup);
            // SAFETY: `physical` はこの instance の物理 device で、instance と物理 device の版がともに
            // 1.1 以上なので core の関数として呼べる。`properties2` とつないだ `subgroup` は呼び出しの間だけ
            // 生きる局所の値で、つなぐ型は `VkPhysicalDeviceProperties2` を拡張できるものだけ。
            unsafe { instance.get_physical_device_properties2(physical, &mut properties2) };
        }
        let held = device.capabilities.expect("capture");
        assert_eq!(held.api_version, api_version);
        let held_subgroup = held
            .subgroup
            .map(|s| (s.supported_operations.as_raw(), s.supported_stages.as_raw()));
        let expected_subgroup = ((
            vk::api_version_major(api_version),
            vk::api_version_minor(api_version),
        ) >= (1, 1))
            .then_some((
                subgroup.supported_operations.as_raw(),
                subgroup.supported_stages.as_raw(),
            ));
        assert_eq!(held_subgroup, expected_subgroup);
        let expected = if (
            vk::api_version_major(api_version),
            vk::api_version_minor(api_version),
        ) >= (1, 1)
            && subgroup.supported_operations.contains(spec_operations())
            && subgroup
                .supported_stages
                .contains(vk::ShaderStageFlags::COMPUTE)
        {
            SUPPORTED_S1
        } else {
            NOT_SUPPORTED
        };
        for key in [FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER] {
            assert_eq!(device.query_ex(key), expected);
            assert_eq!(device.query(key), expected.level);
        }
    }

    /// instance に指定する版は 1.3 で頭打ちになり、1.0 のローダは 1.0、問合せの失敗は失敗の印（`None`）になる。
    #[test]
    fn instance_api_version_caps_and_marks_failures() {
        let v1_4 = vk::make_api_version(0, 1, 4, 329);
        let v1_2 = vk::make_api_version(0, 1, 2, 198);
        assert_eq!(
            instance_api_version::<()>(Ok(Some(v1_4))),
            Some(vk::API_VERSION_1_3)
        );
        assert_eq!(instance_api_version::<()>(Ok(Some(v1_2))), Some(v1_2));
        // variant が 0 以外のローダの版は 1.0 として扱う（variant 1 の 1.3.0 と 1.4.0）。
        assert_eq!(
            instance_api_version::<()>(Ok(Some((1 << 29) | (1 << 22) | (3 << 12)))),
            Some(1 << 22)
        );
        assert_eq!(
            instance_api_version::<()>(Ok(Some((1 << 29) | (1 << 22) | (4 << 12)))),
            Some(1 << 22)
        );
        assert_eq!(
            instance_api_version::<()>(Ok(None)),
            Some(vk::API_VERSION_1_0)
        );
        assert_eq!(
            instance_api_version(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
            None
        );
    }

    /// 版の問合せの失敗は捕捉の無しになり、subgroup の取得も呼ばれない。成功した版では、実効の版が 1.1 以上のときだけ取得する。
    #[test]
    fn capture_is_none_on_failure_and_reads_subgroup_only_from_1_1() {
        const V1_0: u32 = 1 << 22;
        const V1_1: u32 = (1 << 22) | (1 << 12);
        const V1_3: u32 = (1 << 22) | (3 << 12);
        let read = || subgroup(spec_operations(), vk::ShaderStageFlags::COMPUTE);
        let failed = instance_api_version(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
        assert!(capture_capabilities(failed, V1_3, || panic!("must not read")).is_none());
        let loader_1_0 = instance_api_version::<()>(Ok(None));
        let c =
            capture_capabilities(loader_1_0, V1_3, || panic!("must not read")).expect("capture");
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        let c =
            capture_capabilities(Some(V1_3), V1_0, || panic!("must not read")).expect("capture");
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        let c = capture_capabilities(Some(V1_3), V1_1, read).expect("capture");
        assert_eq!(c.api_version, V1_1);
        assert!(c.subgroup == Some(read()));
        let foreign = (1 << 29) | V1_3;
        let c =
            capture_capabilities(Some(V1_3), foreign, || panic!("must not read")).expect("capture");
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        // 失敗の印の捕捉の無しは、表の 3 行を `S0` にする。
        assert_eq!(
            vulkan_capability_of(
                capture_capabilities(failed, V1_3, read).as_ref(),
                FEATURE_SUBGROUP
            )
            .level,
            CapabilityLevel::S0
        );
    }

    /// 実効の版は両側の小さいほうで、variant が 0 以外の版は 1.0 として扱う。期待値はリテラルで書く。
    #[test]
    fn effective_version_is_the_smaller_side_and_ignores_foreign_variants() {
        const V1_0: u32 = 1 << 22;
        const V1_1: u32 = (1 << 22) | (1 << 12);
        const V1_3: u32 = (1 << 22) | (3 << 12);
        const V1_3_250: u32 = V1_3 | 250;
        const V1_1_5: u32 = V1_1 | 5;
        // variant 1（ビット 29）の 1.3.0。
        const FOREIGN_1_3: u32 = (1 << 29) | V1_3;
        assert_eq!(effective_api_version(V1_0, V1_3), V1_0);
        assert_eq!(effective_api_version(V1_3, V1_0), V1_0);
        assert_eq!(effective_api_version(V1_1, V1_3), V1_1);
        assert_eq!(effective_api_version(V1_3, V1_1), V1_1);
        assert_eq!(effective_api_version(V1_3, V1_3), V1_3);
        assert_eq!(effective_api_version(V1_1_5, V1_1), V1_1);
        assert_eq!(effective_api_version(V1_3_250, V1_3), V1_3);
        assert_eq!(effective_api_version(V1_3, V1_3_250), V1_3);
        assert_eq!(effective_api_version(FOREIGN_1_3, V1_3), V1_0);
        assert_eq!(effective_api_version(V1_3, FOREIGN_1_3), V1_0);
    }

    /// 1.1 以上の門は major・minor で決まり、patch は影響せず、variant が 0 以外は閉じる。
    #[test]
    fn subgroup_gate_opens_from_1_1_and_closes_for_foreign_variants() {
        const V1_0: u32 = 1 << 22;
        const V1_0_9: u32 = V1_0 | 9;
        const V1_1: u32 = (1 << 22) | (1 << 12);
        const V1_3_250: u32 = (1 << 22) | (3 << 12) | 250;
        const V2_0: u32 = 2 << 22;
        const FOREIGN_1_3: u32 = (1 << 29) | (1 << 22) | (3 << 12);
        assert!(!api_version_at_least_1_1(V1_0));
        assert!(!api_version_at_least_1_1(V1_0_9));
        assert!(api_version_at_least_1_1(V1_1));
        assert!(api_version_at_least_1_1(V1_3_250));
        assert!(api_version_at_least_1_1(V2_0));
        assert!(!api_version_at_least_1_1(FOREIGN_1_3));
        assert!(!api_version_at_least_1_1(0));
    }

    /// 上限 1.3 の丸めは minor で決まる。1.3.250 は 1.3.0 になり、1.2.198 と 1.3 未満の patch は残る。
    #[test]
    fn clamp_uses_major_minor_and_ignores_foreign_variants() {
        const V1_1: u32 = (1 << 22) | (1 << 12);
        const V1_2_198: u32 = (1 << 22) | (2 << 12) | 198;
        const V1_3: u32 = (1 << 22) | (3 << 12);
        const V1_3_250: u32 = V1_3 | 250;
        const V2_0: u32 = 2 << 22;
        const FOREIGN_1_4: u32 = (1 << 29) | (1 << 22) | (4 << 12);
        assert_eq!(clamp_api_version(V1_3), V1_3);
        assert_eq!(clamp_api_version(V1_1), V1_1);
        assert_eq!(clamp_api_version(V1_2_198), V1_2_198);
        assert_eq!(clamp_api_version(V1_3_250), V1_3);
        assert_eq!(clamp_api_version(V2_0), V1_3);
        assert_eq!(clamp_api_version(FOREIGN_1_4), 1 << 22);
    }

    /// subgroup の 2 行は、版が 1.1 以上で 7 つの操作をすべて含み、`COMPUTE` を含むときだけ `S1` になる（DEV-84）。
    #[test]
    fn subgroup_rows_follow_the_version_operations_and_stages() {
        let full = subgroup(spec_operations(), vk::ShaderStageFlags::COMPUTE);
        for f in [FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER] {
            assert_eq!(
                vulkan_capability_of(Some(&snapshot(vk::API_VERSION_1_1, Some(full))), f),
                SUPPORTED_S1
            );
            assert_eq!(
                vulkan_capability_of(Some(&snapshot(vk::API_VERSION_1_3, Some(full))), f),
                SUPPORTED_S1
            );
            assert_eq!(
                vulkan_capability_of(Some(&snapshot(vk::API_VERSION_1_0, Some(full))), f),
                NOT_SUPPORTED
            );
            assert_eq!(
                vulkan_capability_of(Some(&snapshot(vk::API_VERSION_1_3, None)), f),
                NOT_SUPPORTED
            );
            let without_compute = subgroup(
                spec_operations(),
                vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::VERTEX,
            );
            assert_eq!(
                vulkan_capability_of(
                    Some(&snapshot(vk::API_VERSION_1_3, Some(without_compute))),
                    f
                ),
                NOT_SUPPORTED
            );
            for missing in [
                vk::SubgroupFeatureFlags::BASIC,
                vk::SubgroupFeatureFlags::VOTE,
                vk::SubgroupFeatureFlags::ARITHMETIC,
                vk::SubgroupFeatureFlags::BALLOT,
                vk::SubgroupFeatureFlags::SHUFFLE,
                vk::SubgroupFeatureFlags::SHUFFLE_RELATIVE,
                vk::SubgroupFeatureFlags::QUAD,
            ] {
                let partial = subgroup(spec_operations() & !missing, vk::ShaderStageFlags::COMPUTE);
                assert_eq!(
                    vulkan_capability_of(Some(&snapshot(vk::API_VERSION_1_3, Some(partial))), f),
                    NOT_SUPPORTED,
                    "{:#x}",
                    missing.as_raw()
                );
            }
        }
    }

    /// バッファの対応付けの行は、捕捉が成り立てば版と subgroup の性質によらず `S1`（根拠なし）で、`S2` 以上にならない（DEV-84）。
    #[test]
    fn mappable_is_s1_whenever_the_capture_holds() {
        for s in [
            snapshot(vk::API_VERSION_1_0, None),
            snapshot(
                vk::API_VERSION_1_3,
                Some(subgroup(
                    vk::SubgroupFeatureFlags::BASIC,
                    vk::ShaderStageFlags::FRAGMENT,
                )),
            ),
        ] {
            let q = vulkan_capability_of(Some(&s), FEATURE_MAPPABLE_PRIMARY_BUFFERS);
            assert_eq!(q.level, CapabilityLevel::S1);
            assert_eq!(q.unsupported_reason, None);
            assert_eq!(q.evidence, None);
        }
    }

    /// 捕捉が無い（`None`）とき表の 3 行が `S0`（理由・根拠なし）になり、行の無い鍵は `UNLISTED_FEATURE_QUERY` のまま（DEV-84）。
    #[test]
    fn capture_failure_gives_s0_on_the_rows() {
        let failed: Option<CapabilitySnapshot> = None;
        for f in ROWS {
            let q = vulkan_capability_of(failed.as_ref(), f);
            assert_eq!(q.level, CapabilityLevel::S0, "{f:?}");
            assert_eq!(q.unsupported_reason, None, "{f:?}");
            assert_eq!(q.evidence, None, "{f:?}");
        }
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            if !ROWS.contains(&key) {
                assert_eq!(
                    vulkan_capability_of(None, key),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                    "{key:?}"
                );
            }
        }
    }

    fn snapshots() -> Vec<Option<CapabilitySnapshot>> {
        let mut all = vec![None];
        for v in [
            vk::API_VERSION_1_0,
            vk::API_VERSION_1_1,
            vk::API_VERSION_1_3,
        ] {
            for sg in [
                None,
                Some(subgroup(spec_operations(), vk::ShaderStageFlags::COMPUTE)),
                Some(subgroup(
                    vk::SubgroupFeatureFlags::BASIC,
                    vk::ShaderStageFlags::COMPUTE,
                )),
            ] {
                all.push(Some(snapshot(v, sg)));
            }
        }
        all
    }

    /// どの鍵・捕捉の値の組でも、`S0`・`S1`・`Unsupported` だけが返り、`S3` 以上は返らない（DEV-89）。
    #[test]
    fn no_key_returns_s3_or_above() {
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            for s in snapshots() {
                let q = vulkan_capability_of(s.as_ref(), key);
                assert!(
                    matches!(
                        q.level,
                        CapabilityLevel::S0 | CapabilityLevel::S1 | CapabilityLevel::Unsupported
                    ),
                    "{key:?} {q:?}"
                );
            }
        }
    }

    /// 表に行の無い鍵は、どの捕捉の値でも core の `UNLISTED_FEATURE_QUERY` と等しい値を返す。
    #[test]
    fn keys_without_a_row_are_unlisted() {
        let mut unlisted = 0;
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            if fandhe_silicon_core::capability_table::find_row(&VULKAN_FEATURE_TABLE, key).is_none()
            {
                unlisted += 1;
                for s in snapshots() {
                    assert_eq!(
                        vulkan_capability_of(s.as_ref(), key),
                        fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                        "{key:?}"
                    );
                }
            }
        }
        assert_eq!(
            unlisted,
            fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS.len() - ROWS.len()
        );
    }

    /// 鍵の一覧の外の ID は、どの捕捉の値でも core の `UNLISTED_FEATURE_QUERY` と等しい値を返す。
    #[test]
    fn ids_outside_the_key_list_are_unlisted() {
        for id in [
            FeatureId("feature:subgroup"),
            FeatureId("feature:SUBGROUP "),
            FeatureId("feature:SUBGRUOP"),
            FeatureId("feature:not-a-feature"),
            FeatureId(""),
        ] {
            assert!(
                !fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS.contains(&id),
                "{id:?}"
            );
            for s in snapshots() {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), id),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                    "{id:?}"
                );
            }
        }
    }

    /// 表は core の共通の規則の検査（鍵の一覧との突き合わせと、問合せの値）を通る（DEV-87）。
    #[cfg(feature = "test-support")]
    #[test]
    fn table_passes_the_common_checks() {
        use fandhe_silicon_core::capability_table_check::{check_table_keys, check_table_queries};
        use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;

        assert_eq!(
            check_table_keys(&VULKAN_FEATURE_TABLE, FEATURE_QUERY_KEYS),
            Ok(())
        );
        for s in snapshots() {
            assert_eq!(
                check_table_queries(&VULKAN_FEATURE_TABLE, FEATURE_QUERY_KEYS, |rule| {
                    evaluate(rule, s.as_ref())
                }),
                Ok(())
            );
        }
    }
}
