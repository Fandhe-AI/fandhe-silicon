//! Vulkan の背後実装（下-1）。`backend-vulkan` feature で有効になる。Apple の target では
//! `backend-vulkan-portability` feature も要る。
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
//! バッファの確保・`upload`・`download_blocking`・`free` は、`HOST_VISIBLE | HOST_COHERENT` のメモリ型に
//! 確保して永続にマップした領域を読み書きし、解放したバッファは同期的にゼロ化してから再利用の一覧へ回す。
//! コピー・クリアで使った投入が 1 つでも終わっていないバッファは、`upload` を拒み、解放（ゼロ化と再利用の
//! 一覧への回し）をその投入が終わるまで保留する（TASK-618 のポインタ。説明は `docs/vulkan-copy-clear.md`）。
//! `download_blocking` は、バッファを使う投入の完了を待ってから読む（TASK-329 のポインタ。説明は
//! `docs/vulkan-upload-download.md`）。
//! `download_async` は、バッファを使う投入が終わるのを待たずに戻り、終わったと確かめた後の呼び出しの中で内容を渡す。
//! `download_async` と `download_blocking` が待つ間のバッファへの `upload`・投入は拒む。描画の投入と、描画先からの写しの記録を同じく拒むのは、この crate の
//! 単体試験のビルドに限る（ほかのビルドは `Unsupported`。TASK-331 のポインタ。説明は `docs/vulkan-download-async.md`）。
//! `pending_release_count` は解放を保留しているバッファと描画先の数を返し、呼ぶだけでは回収しない（TASK-332 のポインタ。説明は
//! `docs/vulkan-fault-gate.md`）。
//! 確保の上限 `max_buffer_bytes` は `request` の中で 1 回だけ捕捉する（TASK-327 のポインタ。説明は `docs/vulkan-buffer-pool.md`）。
//!
//! 記録先は device ごとの開いている表で持ち、記録先ごとにバッファのコピー・クリアの記録の列を持つ。`submit` は、投入済みの表を
//! 回収し、空でない `wait` と開いていない記録先を拒み、記録の列のバッファを表に照らし直してから、記録先ごとの command buffer に
//! バリアとコピー・塗りつぶしを記録して fence 付きで `vkQueueSubmit` し、完了を待たずに印を返す。device の破棄は queue の仕事を
//! 待ってから投入済みの fence と command buffer を解放する（TASK-598・TASK-618 のポインタ。説明は `docs/vulkan-command-submit.md`）。
//! 生成の門が開くビルド（この crate の単体試験のビルド）では、`dispatch_ex` の記録も同じ列に積み、同じ command buffer に
//! 記録して投入する（TASK-791 のポインタ。説明は `docs/vulkan-dispatch-record.md`）。
//!
//! 表示先の鍵 `FEATURE_SURFACE` は 能力の表と別の 1 行の表で答え、`limits()` の 3 項目（確保の上限・dispatch の
//! 次元の上限・テクスチャの大きさの上限）は `request` の中で読んだ物理 device の上限から組み立てる
//! （TASK-180 のポインタ。説明は `docs/vulkan-capability-list.md`）。
//!
//! feature `fault-injection` のビルドで模擬のロストを起こした後は、`allocate`・`upload`・`download_blocking`・
//! `copy_buffer_to_buffer`・`clear_buffer`・`submit`・`submit_many`・`dispatch_ex` が呼んだ時点の世代を載せた `DeviceLost` を
//! 返し、`download_async` は callback にその `DeviceLost` を渡し、`poll` はロストの前の印にも今の世代の印にも `Lost` を返す
//! （TASK-187 のポインタ。説明は `docs/vulkan-device-lost.md`）。feature `graphics` のビルドでは、描画先の作成の 2 つ
//! （`create_offscreen_target`・`create_offscreen_target_with_depth`）も同じ `DeviceLost` を返す。破棄
//! （`destroy_offscreen_target`）は `free` と同じく拒まず、ロストの前に作った描画先を表から外して解放する。
//!
//! 投入の部品（`vkQueueSubmit` ほか）・`vkGetFenceStatus`・`vkWaitForFences` が `VK_ERROR_DEVICE_LOST` を返したら、錠の中ではロストの印だけを
//! 立て、錠の外で device をロストへ移す（世代の取り直しと、通知先があれば理由 `Unknown` の通知 1 回）。以後の操作は模擬の
//! ロストの後と同じ値を返す。ロストの状態は feature `fault-injection` の外にあり、通知先の登録と模擬のロストは feature の下
//! （TASK-193 のポインタ。説明は `docs/vulkan-device-loss-detection.md`）。
//!
//! feature `graphics` のビルドで `Profile::Graphics` で作った device は、`graphics()` が描画の口を返す。描画先の作成と破棄
//! （子モジュール `graphics`。TASK-393 のポインタ。説明は `docs/vulkan-offscreen-target.md`）と、描画パイプラインの作成
//! （子モジュール `render_pipeline`。TASK-871 のポインタ。説明は `docs/vulkan-render-pipeline.md`）を行う。描画パイプラインの作成は
//! `create_pipeline` と同じ門で閉じ、この crate の単体試験のビルドのほかでは `Unsupported` を返す。
//! `Profile::Graphics` の device の要件は `docs/vulkan-graphics-device.md`（TASK-870 のポインタ）。
//!
//! テクスチャの形式の鍵（`texformat:<形式>`）は子モジュール `format_query` の別の表で答える。値は `request` の中で 1 回だけ捕捉した
//! optimal tiling の形式特性から決める（TASK-1322 のポインタ。説明は `docs/vulkan-texture-format-query.md`）。
//!
//! 実効の版が 1.3 以上の device は `textures()` でテクスチャの作成と破棄の口を返し（1.3 未満は `None`）、作成の鍵 `API_DEVICE_CREATE_TEXTURE` に値を返す
//! （子モジュール `texture`。TASK-400 のポインタ。説明は `docs/vulkan-texture-create.md`）。
//!
//! サンプラーの作成は子モジュール `sampler` が行い、表の項目は device の `Drop` で破棄する
//! （TASK-404 のポインタ。説明は `docs/vulkan-sampler-create.md`）。
//!
//! `bindings()` は束縛の組と 2 つの配置を作る口を返す（TASK-152 のポインタ）。
//!
//! `compute()` は常に compute の口を返す。`create_pipeline` は入力を照らし、この crate の単体試験のビルドでは固定の
//! 語の列と入口名の入力から compute パイプラインを作り、ほかは `Unsupported` を返してパイプライン生成の下位の API を呼ばない。
//! 先頭のロストの確認は別で、未回収の投入の fence を問い合わせ、device をロストへ移すことがある。作った物は device の
//! `Drop` で破棄する（子モジュール `compute`。TASK-790 のポインタ。説明は `docs/vulkan-create-pipeline.md`）。
//! compute の口の `pipeline_cache_key` は、パイプラインを作らずに `SpirV` の入力でキーを返し、ほかの入力は `None`。
//! キーが返ることは、その入力が作成で受け付けられることを意味しない（TASK-519 のポインタ。説明は
//! `docs/vulkan-pipeline-cache-key.md`）。
//!
//! spec との対応: TASK-5（ポインタ表記）。

mod compute;
mod compute_extension;
mod dispatch;
mod format_query;
#[cfg(feature = "graphics")]
mod graphics;
mod physical_features;
#[cfg(feature = "hot-reload")]
mod pipeline_replace;
mod query;
mod readback;
#[cfg(feature = "graphics")]
mod render_encoder;
#[cfg(feature = "graphics")]
mod render_pipeline;
#[cfg(feature = "graphics")]
mod render_submit;
#[cfg(test)]
mod resource_report_device_tests;
mod sampler;
#[cfg(feature = "vulkan-shader-arith")]
mod shader_arith;
#[cfg(feature = "test-support")]
pub mod spirv_operands;
#[cfg(feature = "graphics")]
mod target_copy;
#[cfg(test)]
mod test_kernels;
mod texture;

/// 試験のカーネルの語の列を、crate の直下の device の要る試験（`vulkan_spirv_artifacts_device_tests`）へ見せる。
#[cfg(all(test, feature = "native-blocking-wait", feature = "test-support"))]
pub(crate) use test_kernels::{
    BATCH_SCORES_WORDS, BATCH_TOPK_WORDS, EW_ADD_WORDS, GEMM_WORDS, RELU_WORDS, TOPK_WORDS,
};

use compute_extension::VULKAN_COMPUTE_EXTENSION_TABLE;

use crate::placement_support::{ManagedMemory, unified_memory_query};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_char;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
#[cfg(feature = "fault-injection")]
use std::time::Duration;

use ash::vk;
use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable, WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT, WEBGPU_PORT_UNSUPPORTED,
};
use fandhe_silicon_core::capability_table::{FeatureRow, find_row, query_from_table};
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider,
    DeviceRequest, Profile,
};
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::device_lost::DeviceLostNotify;
use fandhe_silicon_core::device_lost::LostCallback;
use fandhe_silicon_core::error::DeviceLostReason;
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, UnsupportedReason,
};
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, __backend_next_encoder_id, Binding, CommandEncoder, CommandQueue,
    ComputeOps, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, SubmitToken,
    ThreadgroupMemory,
};
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
    FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER, FEATURE_SURFACE,
};
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, HeapKinds, HeapReport, MapMode, MappedRange, MappedRangeMut,
    MemoryEvents, MemoryOps, MemoryReport, MemoryValue, ResidencyPriority, ResidencySetHandle,
    UsageRole, validate_allocation_size, validate_buffer_range, validate_usage_for_role,
};
use fandhe_silicon_core::out_of_bounds_access::{
    OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED, OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
};
use fandhe_silicon_core::pipeline_input_kind::PipelineInputKinds;
use fandhe_silicon_core::query_set::ResolveLedger;
use fandhe_silicon_core::surface_extension_key::{
    SURFACE_EXTENSION_KEYS, SurfaceExtensionState, surface_extension_query,
};
use fandhe_silicon_core::validation::{ValidationCallback, ValidationIntake, ValidationReporter};
use fandhe_silicon_core::value_key::ValueKey;

use crate::resource_ledger::{BlockLedger, ResourceCounts};
use crate::shared_device::{SharedTable, share_or_create};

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

/// 世代の源が尽きて取り直せなかったことを表す値。`LostState::lose` が返し、`lost_transition` が `BackendFailure` に写す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GenerationExhausted;

/// ロストの状態。device に触らず、記録した理由とロストの通知先だけを持つ。
///
/// 模擬のロスト（`FaultHooks`・`DeviceLostNotify` の実装。TASK-2933 のポインタ。説明は `docs/vulkan-simulated-device-lost.md`）と、
/// 実際のロストの検出（`enter_marked_loss`。TASK-193 のポインタ）から呼ばれる。
#[derive(Default)]
struct LostState {
    inner: Mutex<LostInner>,
}

/// `LostState` の錠の中身。
#[derive(Default)]
struct LostInner {
    reason: Option<DeviceLostReason>,
    callback: Option<LostCallback>,
}

impl LostState {
    /// 通知先を登録する。登録してあれば置き換える。ロストの後でも保持するだけで呼ばない。
    #[cfg(any(test, feature = "fault-injection"))]
    fn set_callback(&self, callback: LostCallback) {
        let old = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            inner.callback.replace(callback)
        };
        drop(old);
    }

    /// 1 回目だけ、世代を `source` から取り直して `generation` へ書き、理由を記録して、登録してある通知先を錠の外で 1 回呼ぶ。
    ///
    /// 戻り値は 1 回目なら `Ok(true)`、2 回目以降は何も変えず `Ok(false)`、源が尽きていれば何も変えず `Err`。
    fn lose(
        &self,
        reason: DeviceLostReason,
        generation: &AtomicU64,
        source: &AtomicU64,
    ) -> Result<bool, GenerationExhausted> {
        let notice = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if inner.reason.is_some() {
                return Ok(false);
            }
            let next = take_next(source).ok_or(GenerationExhausted)?;
            generation.store(next, Ordering::Release);
            inner.reason = Some(reason.clone());
            inner.callback.take()
        };
        if let Some(callback) = notice {
            callback(reason);
        }
        Ok(true)
    }

    /// ロストを記録したか。`VulkanDevice::is_lost` から読む。
    fn is_lost(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reason
            .is_some()
    }

    /// 記録した理由。試験だけが読む。
    #[cfg(test)]
    fn reason(&self) -> Option<DeviceLostReason> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reason
            .clone()
    }
}

/// ロスト済みなら、渡した世代を載せた `DeviceLost` を返す。device に触らない。
///
/// `VulkanDevice::check_not_lost` が device の状態と呼んだ時点の世代を渡して呼ぶ。
fn lost_result(lost: bool, generation: u64) -> Result<(), ContractError> {
    if lost {
        return Err(ContractError::DeviceLost { generation });
    }
    Ok(())
}

/// 下位の呼び出しの結果コードがデバイスロストか。`VK_ERROR_DEVICE_LOST` だけが真。device に触らない。
fn is_device_loss(code: vk::Result) -> bool {
    code == vk::Result::ERROR_DEVICE_LOST
}

/// `LostState::lose` の結果を操作の値にする。世代の源が尽きたときは `op` の名前の `BackendFailure`。
fn lost_transition(
    result: Result<bool, GenerationExhausted>,
    op: &'static str,
) -> Result<(), ContractError> {
    match result {
        Ok(_) => Ok(()),
        Err(GenerationExhausted) => Err(ContractError::BackendFailure {
            op,
            backend: BACKEND,
            detail: "device generation space is exhausted".into(),
        }),
    }
}

/// ロストの印が立っていれば、`state` を理由 `Unknown` でロストへ移す。device に触らない。
///
/// 移すのは 1 回目だけで、2 回目以降と印の無いときは何もしない（`LostState::lose`）。世代の源が尽きたときは状態を変えず
/// `BackendFailure`。`VulkanDevice::enter_observed_loss` が、錠を持たない位置で呼ぶ。
fn enter_marked_loss(
    seen: &AtomicBool,
    state: &LostState,
    generation: &AtomicU64,
    source: &AtomicU64,
) -> Result<(), ContractError> {
    if !seen.load(Ordering::Acquire) {
        return Ok(());
    }
    lost_transition(
        state.lose(DeviceLostReason::Unknown, generation, source),
        "device_loss_detection",
    )
}

/// ロスト済みか、ロストの印が立っていれば真。状態を変えず、通知先も呼ばない。`VulkanDevice::loss_observed` から呼ばれる。
fn loss_known(seen: &AtomicBool, state: &LostState) -> bool {
    seen.load(Ordering::Acquire) || state.is_lost()
}

/// `lock` が空いていれば（poison されていても）中身を `observe` に渡して真を返す。ほかの呼び出しに取られていれば、
/// `observe` を呼ばずに偽を返す。`VulkanDevice::observe_pending` が投入済みの表の錠に使う。
fn observe_if_free<T>(lock: &Mutex<T>, observe: impl FnOnce(&T)) -> bool {
    let guard = match lock.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return false,
    };
    observe(&guard);
    true
}

/// 試験のビルドで、`vkGetFenceStatus` の結果に差し込みの値を当てる。差し込みがあり、本物の結果が signaled のときだけ差し替える。
#[cfg(test)]
fn substitute_fence_status(
    real: Result<bool, vk::Result>,
    injected: Option<vk::Result>,
) -> Result<bool, vk::Result> {
    match (real, injected) {
        (Ok(true), Some(code)) => Err(code),
        (real, _) => real,
    }
}

/// 試験のビルドで、`vkWaitForFences` の結果に差し込みの値を当てる。差し込みがあれば本物の結果によらず差し替える。
#[cfg(test)]
fn substitute_wait(
    real: Result<(), vk::Result>,
    injected: Option<vk::Result>,
) -> Result<(), vk::Result> {
    injected.map_or(real, Err)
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
    // ビルドに含まれない背後実装の要求を拒む（TASK-139 のポインタ）。
    crate::build_backends::check_backend_in_build(req)?;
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
        DeviceOwnership::ProductIndependent | DeviceOwnership::Shared => Ok(()),
        DeviceOwnership::Imported { .. } => Err(ContractError::Unsupported {
            op: "request(DeviceOwnership::Imported)",
            backend: BACKEND,
        }),
        _ => Err(ContractError::InvalidCombination(
            "unknown device ownership".into(),
        )),
    }
}

/// `check_request` を通った要求の `ownership` から、作る device が返す所有形態を決める。`open_device` から呼ばれる。
fn created_ownership(requested: &DeviceOwnership) -> DeviceOwnership {
    match requested {
        DeviceOwnership::Shared => DeviceOwnership::Shared,
        _ => DeviceOwnership::ProductIndependent,
    }
}

thread_local! {
    /// `request` を呼んだスレッドごとの、`Shared` の device の表。差し込みの provider は使わない。
    static SHARED_DEVICES: SharedTable<VulkanDevice> = const { SharedTable::new() };
}

/// Vulkan の `DeviceProvider` の入口。
///
/// Vulkan でない背後実装・`CpuOnly`・feature `graphics` の無いビルドの `Graphics` は
/// `InvalidCombination`、`Imported` は `Unsupported` で拒む。検査を通った要求には
/// device を作って返し、作る途中の失敗は `DeviceUnavailable("<呼び出し>: <エラー>")` で返す。
/// `Graphics` の要件（queue family・実効の版 1.3 以上・`dynamicRendering`）を欠く GPU も `DeviceUnavailable`。
///
/// # `Shared`
///
/// 同じスレッドが同じ `profile` で得た `Shared` の device が残っていれば、GPU を選び直さずに、それを分け合う値を返す。
/// 片方のバッファはもう片方でも使え、投入も `errors()` も同じものになる。1 つを落とすか `destroy` しても残りは使え、
/// 積んだ投入もそのまま続く。最後の 1 つが、投入の終わりを待ってから device を片づける。全部を手放した後と、device が
/// ロストした後の要求は、新しい device を作る。ロストは要求の中でも投入の状態から照らすが、通知先は呼ばない。
/// 別のスレッドの `Shared` と `ProductIndependent` とは分け合わない。
///
/// 返す device は、操作が返した `Err` の複製を `errors()` の範囲へ入れる型で包まれている。
#[derive(Debug, Clone, Copy, Default)]
pub struct VulkanDeviceProvider;

impl DeviceProvider for VulkanDeviceProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        note_request_call();
        check_request(&req)?;
        let device = share_or_create(&SHARED_DEVICES, &req, VulkanDevice::loss_observed, || {
            open_device(&req)
        })?;
        Ok(fandhe_silicon_core::scoped_device::__backend_scoped(device))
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
    /// `dynamicRendering` が無い失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    VulkanNoDynamicRenderingProvider => injected_from(required_dynamic_rendering(
        Profile::Graphics,
        vk::API_VERSION_1_3,
        || false,
    ));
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

/// `dynamicRendering` を有効にして device を作るかを返す。
///
/// `Profile::Graphics` 以外は `Ok(false)`。`read_feature` を呼ぶのは、`Profile::Graphics` で実効の版が
/// 1.3 以上のときだけで、呼び出しは 1 回。
/// `Profile::Graphics` で版が 1.3 未満か、`read_feature` が偽を返すと `DeviceUnavailable`。
fn required_dynamic_rendering(
    profile: Profile,
    effective_version: u32,
    read_feature: impl FnOnce() -> bool,
) -> Result<bool, ContractError> {
    match profile {
        Profile::Graphics => {
            if !api_version_at_least_1_3(effective_version) {
                return Err(ContractError::DeviceUnavailable(
                    "get_physical_device_properties: Profile::Graphics requires Vulkan 1.3".into(),
                ));
            }
            if !read_feature() {
                return Err(ContractError::DeviceUnavailable(
                    "get_physical_device_features2: dynamicRendering is not supported".into(),
                ));
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// device の作成で有効にする機能。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EnabledFeatures {
    robust_buffer_access: bool,
    draw_indirect_first_instance: bool,
    texture_compression_bc: bool,
    texture_compression_etc2: bool,
    texture_compression_astc_ldr: bool,
}

/// 物理 device が対応する機能のうち、作成で有効にするものを選ぶ。
fn enabled_features(supported: &vk::PhysicalDeviceFeatures) -> EnabledFeatures {
    EnabledFeatures {
        robust_buffer_access: supported.robust_buffer_access == vk::TRUE,
        draw_indirect_first_instance: supported.draw_indirect_first_instance == vk::TRUE,
        texture_compression_bc: supported.texture_compression_bc == vk::TRUE,
        texture_compression_etc2: supported.texture_compression_etc2 == vk::TRUE,
        texture_compression_astc_ldr: supported.texture_compression_astc_ldr == vk::TRUE,
    }
}

/// `create_device` に渡す機能の組。有効にする機能の欄だけを立て、残りは既定の値のまま。
fn to_vk_features(enabled: EnabledFeatures) -> vk::PhysicalDeviceFeatures {
    vk::PhysicalDeviceFeatures {
        robust_buffer_access: vk::Bool32::from(enabled.robust_buffer_access),
        draw_indirect_first_instance: vk::Bool32::from(enabled.draw_indirect_first_instance),
        texture_compression_bc: vk::Bool32::from(enabled.texture_compression_bc),
        texture_compression_etc2: vk::Bool32::from(enabled.texture_compression_etc2),
        texture_compression_astc_ldr: vk::Bool32::from(enabled.texture_compression_astc_ldr),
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

/// ローダの instance の版の問合せの結果から、instance に指定する版を決める。
///
/// `Ok(Some(v))` は `v` と `MAX_INSTANCE_API_VERSION` の小さいほう（variant が 0 以外の `v` は 1.0 として扱ってから丸める）、
/// `Ok(None)`（1.0 のローダ）は 1.0。問合せの失敗は握りつぶさず、そのまま返す（呼び出し元が `vk_failure` で写して
/// `request` を失敗させる）。
fn instance_api_version<E>(enumerated: Result<Option<u32>, E>) -> Result<u32, E> {
    match enumerated {
        Ok(Some(v)) => Ok(clamp_api_version(v)),
        Ok(None) => Ok(vk::API_VERSION_1_0),
        Err(e) => Err(e),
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
    /// 形式特性。版が 1.1 未満で読まなかったときは `None`。
    formats: Option<format_query::FormatSnapshot>,
    /// 物理 device の圧縮形式の機能。`request` で `vkGetPhysicalDeviceFeatures` の結果から入れる。
    compression: Option<format_query::CompressionFeatures>,
    /// 範囲外のアクセスの守りのうち、作成で有効にしたもの。`request` で入れる。
    out_of_bounds: Option<OutOfBoundsGuards>,
}

/// 範囲外のアクセスの守りのうち、device の作成で有効にしたもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OutOfBoundsGuards {
    /// `robustBufferAccess`。
    buffer: bool,
    /// `robustImageAccess`。版が 1.1 未満で読まなかったときは `None`。
    image: Option<bool>,
}

/// 範囲外のアクセスの 2 つの鍵の値。ほかの鍵は `None`。有効にした守りは `S2`、device が持たない守りは
/// `Unsupported`・`NotSupported`、読んでいない守りは `S0`。
fn out_of_bounds_query_of(
    guards: Option<OutOfBoundsGuards>,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    let enabled = if feature == OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED {
        guards.map(|g| g.buffer)
    } else if feature == OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO {
        guards.and_then(|g| g.image)
    } else {
        return None;
    };
    Some(match enabled {
        Some(true) => CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
        Some(false) => runtime_decided(false),
        None => CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        },
    })
}

/// 能力の捕捉を作る純粋な部分。`instance_version` は `instance_api_version` の結果。
/// 実効の版が 1.1 以上のときだけ `read_subgroup` を 1 回呼び、1.1 未満（variant が 0 以外を含む）では呼ばない。
/// `open_device` から呼ばれ、subgroup の性質を読む下位の呼び出しは `read_subgroup` が担う。
fn capture_capabilities(
    instance_version: u32,
    physical_version: u32,
    read_subgroup: impl FnOnce() -> SubgroupSnapshot,
) -> CapabilitySnapshot {
    let api_version = effective_api_version(instance_version, physical_version);
    CapabilitySnapshot {
        api_version,
        subgroup: api_version_at_least_1_1(api_version).then(read_subgroup),
        formats: None,
        compression: None,
        out_of_bounds: None,
    }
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
    /// 版が 1.1 以上で、`REQUIRED_SUBGROUP_OPERATIONS` をすべて含み、`supportedStages` が `COMPUTE` を含むとき `S1`。
    /// 成り立たなければ `Unsupported`。
    Subgroup,
    /// 版と subgroup の性質によらず、常に `S1`（根拠なし）。
    NotYetUsable,
    /// 版と subgroup の性質によらず、常に `Unsupported`・`NotSupported`（根拠は `evidence`）。
    NotSupported {
        evidence: Option<CapabilityEvidence>,
    },
    /// 版と subgroup の性質によらず、常に `S2`（理由なし・根拠 `RuntimeApi`）。
    CoreEnumerant,
    /// 版と subgroup の性質によらず、常に `Unsupported`・`NoApi`（根拠なし）。
    NoApi,
}

/// Vulkan の能力の表。この表にも、子モジュール `compute_extension` の表にも、`VULKAN_SURFACE_TABLE` にも
/// 行の無い鍵は、`vulkan_capability_of` が `UNLISTED_FEATURE_QUERY` を返す。
static VULKAN_FEATURE_TABLE: [FeatureRow<VulkanRule>; 5] = [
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
    FeatureRow {
        feature: FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
        rule: VulkanRule::CoreEnumerant,
        source: "Vulkan: VkSamplerAddressMode CLAMP_TO_BORDER (core)",
    },
    FeatureRow {
        feature: FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
        rule: VulkanRule::CoreEnumerant,
        source: "Vulkan: VkSamplerAddressMode CLAMP_TO_BORDER (core)",
    },
];

/// 表示先の鍵だけの表。`vulkan_capability_of` が、ほかの 2 つの表に行の無い鍵のときに引く。
static VULKAN_SURFACE_TABLE: [FeatureRow<VulkanRule>; 1] = [FeatureRow {
    feature: FEATURE_SURFACE,
    rule: VulkanRule::NotSupported { evidence: None },
    source: "Vulkan: VK_KHR_surface, VK_KHR_swapchain",
}];

/// 根拠が実行時の問合せで、`S1` か `Unsupported`（`NotSupported`）の値。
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
        VulkanRule::NotSupported { evidence } => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence,
        },
        VulkanRule::CoreEnumerant => CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
        VulkanRule::NoApi => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        },
    }
}

/// 捕捉した値と表から 1 つの機能の値を決める純粋な関数。下位の API を呼ばない。
/// `VulkanDevice` の `query`・`query_ex` から呼ばれる。
/// WebGPU の 2 つの口の鍵（`WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT`）は鍵の一覧の外にあり、
/// 表を引かずに捕捉の値によらず `WEBGPU_PORT_UNSUPPORTED` を返す。
/// 束縛の組・束縛の組の配置・パイプラインの配置の custom の 3 つの鍵も同じく、固定の `NATIVE_PORT_NO_API` を返す（TASK-440）。
/// パイプラインの検証の指定の鍵は、固定の `Unsupported`（`NotSupported`）を返す。
/// パイプラインの中身の差し替えの鍵（feature `hot-reload`）は、捕捉の値によらず、生成の門から `replace_query` で答える。
/// WGSL の言語機能の口の鍵は、表を引かず捕捉の値によらず `CUSTOM_PORT_AVAILABLE` を返す（TASK-153）。
/// 表示の拡張の 20 の鍵は、表を引かず、表示先の鍵の答えを渡した `surface_extension_query` の値を返す（TASK-2356）。
fn vulkan_capability_of(
    snapshot: Option<&CapabilitySnapshot>,
    feature: FeatureId,
) -> CapabilityQuery {
    if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
        return WEBGPU_PORT_UNSUPPORTED;
    }
    // 名前の集合が空でも口は使えるので、捕捉の値を読まずに答える。
    if feature == fandhe_silicon_core::capability::API_INSTANCE_WGSL_LANGUAGE_FEATURES {
        return fandhe_silicon_core::capability::CUSTOM_PORT_AVAILABLE;
    }
    if let Some(q) = crate::binding_ops::create_query(snapshot.is_some(), feature) {
        return q;
    }
    if feature == fandhe_silicon_core::capability::API_BIND_GROUP_AS_CUSTOM
        || feature == fandhe_silicon_core::capability::API_BIND_GROUP_LAYOUT_AS_CUSTOM
        || feature == fandhe_silicon_core::capability::API_PIPELINE_LAYOUT_AS_CUSTOM
    {
        return fandhe_silicon_core::capability::NATIVE_PORT_NO_API;
    }
    // 表に行を置くと、捕捉が無いときの段階が変わるので、引く前に答える。
    if feature == fandhe_silicon_core::debug_capability_key::PIPELINE_SHADER_VALIDATION {
        return CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        };
    }
    #[cfg(feature = "hot-reload")]
    if feature == fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE {
        return pipeline_replace::replace_query(compute::PIPELINE_CREATION_ENABLED);
    }
    if feature == fandhe_silicon_core::capability::API_DEVICE_CREATE_TEXTURE
        || feature == fandhe_silicon_core::capability::API_DEVICE_CREATE_SAMPLER
        || feature == fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER
    {
        return texture::create_texture_query(
            snapshot.is_some_and(|s| api_version_at_least_1_3(s.api_version)),
        );
    }
    if let Some(q) = texture::texture_kind_query(
        snapshot.map(|s| api_version_at_least_1_3(s.api_version)),
        feature,
    ) {
        return q;
    }
    if let Some(q) = format_query::format_query_of(
        snapshot.and_then(|s| s.formats.as_ref()),
        snapshot.and_then(|s| s.compression),
        feature,
    ) {
        return q;
    }
    if let Some(q) = out_of_bounds_query_of(snapshot.and_then(|s| s.out_of_bounds), feature) {
        return q;
    }
    if SURFACE_EXTENSION_KEYS.contains(&feature) {
        // この device は表示の拡張を有効にしないので `NotEnabled` を渡す。
        return surface_extension_query(
            BACKEND,
            vulkan_capability_of(snapshot, FEATURE_SURFACE),
            SurfaceExtensionState::NotEnabled,
            feature,
        );
    }
    let table: &[FeatureRow<VulkanRule>] = if find_row(&VULKAN_FEATURE_TABLE, feature).is_some() {
        &VULKAN_FEATURE_TABLE
    } else if find_row(&VULKAN_COMPUTE_EXTENSION_TABLE, feature).is_some() {
        &VULKAN_COMPUTE_EXTENSION_TABLE
    } else {
        &VULKAN_SURFACE_TABLE
    };
    query_from_table(table, feature, |rule| evaluate(rule, snapshot))
}

/// `request` の中で読んだ値から `limits()` の 3 項目を組み立てる純粋な関数。下位の API を呼ばない。
/// `open_device` から呼ばれ、確保の上限は引数のまま、dispatch の次元の上限とテクスチャの大きさの上限は
/// 物理 device の `maxComputeWorkGroupCount`・`maxImageDimension2D` を読む。
fn limits_table(max_buffer_bytes: u64, limits: &vk::PhysicalDeviceLimits) -> LimitsTable {
    LimitsTable {
        max_buffer_bytes,
        max_dispatch_dims: limits.max_compute_work_group_count,
        max_texture_size: limits.max_image_dimension2_d,
    }
}

/// 1 組のスレッドの上限の 4 つ。device を作るときに 1 回だけ読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WorkgroupLimits {
    /// 総数。
    invocations: u32,
    /// x・y・z の大きさ。
    size: [u32; 3],
}

/// 4 つの値の鍵に当たれば、読んだ値と根拠を返す。ほかの鍵は `None`。
fn workgroup_limit_of(limits: &WorkgroupLimits, key: ValueKey) -> Option<LimitValueQuery> {
    use fandhe_silicon_core::value_key::{
        LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
    };
    let value = if key == LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP {
        limits.invocations
    } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X {
        limits.size[0]
    } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y {
        limits.size[1]
    } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z {
        limits.size[2]
    } else {
        return None;
    };
    Some(
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Integer(u64::from(value)),
        )
        .unwrap_or(LimitValueQuery::capture_failed()),
    )
}

/// 物理 device の上限から 1 組のスレッドの上限の 4 つを写す。1 つでも 0 なら `DeviceUnavailable`。下位の API を呼ばない。
fn workgroup_limits(limits: &vk::PhysicalDeviceLimits) -> Result<WorkgroupLimits, ContractError> {
    let read = WorkgroupLimits {
        invocations: limits.max_compute_work_group_invocations,
        size: limits.max_compute_work_group_size,
    };
    let [x, y, z] = read.size;
    for (name, value) in [
        ("maxComputeWorkGroupInvocations", read.invocations),
        ("maxComputeWorkGroupSize[0]", x),
        ("maxComputeWorkGroupSize[1]", y),
        ("maxComputeWorkGroupSize[2]", z),
    ] {
        if value == 0 {
            return Err(ContractError::DeviceUnavailable(format!(
                "get_physical_device_properties: {name} is 0"
            )));
        }
    }
    Ok(read)
}

/// 版が 1.3 以上か（`maxBufferSize` を core の性質として読める門）。variant が 0 以外は偽。
fn api_version_at_least_1_3(v: u32) -> bool {
    let (variant, major, minor, _) = version_parts(v);
    variant == 0 && (major, minor) >= (1, 3)
}

/// `vkGetPhysicalDeviceProperties2` で読む 3 つの値（1.1 core の `maxMemoryAllocationSize`・`maxPerSetDescriptors` と、
/// 1.3 core の `maxBufferSize`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AllocationProperties {
    max_memory_allocation_size: u64,
    max_buffer_size: u64,
    max_per_set_descriptors: u32,
}

/// 確保と束縛の番号の上限の捕捉。`open_device` が device を作るときに 1 回だけ作り、`allocate` と
/// `create_pipeline` は読み直さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BufferLimits {
    /// `limits()` と `CommandQueue::max_buffer_bytes` が返す値。
    max_buffer_bytes: u64,
    /// 1 回の `vkAllocateMemory` の上限。読まなかったときは 0。
    max_memory_allocation_size: u64,
    /// 束縛の番号の上限（`maxPerSetDescriptors`）。読まなかったときは 0。
    max_per_set_descriptors: u32,
}

/// マップした領域を `&mut [u8]` で借りる（`from_raw_parts_mut`）ときの長さの上限。`isize::MAX`。
/// 確保の上限 `max_buffer_bytes` はこの値以下に抑える。
const MAX_MAPPED_BYTES: u64 = isize::MAX as u64;

/// 同時に生きる `VkDeviceMemory` の数（使用中と再利用の一覧）に対する、確保の前の判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AllocationCountPlan {
    /// そのまま確保できる。
    Proceed,
    /// 再利用の一覧を全部解放すれば確保できる。
    ReleasePool,
    /// 一覧を解放しても `maxMemoryAllocationCount` に届く。確保を拒む。
    Exhausted,
}

/// `maxMemoryAllocationCount` に照らし、新しく `vkAllocateMemory` を呼んでよいかを決める純粋関数。
///
/// `in_use` は使用中の数（`Buffers::in_use_allocations`。解放を保留中のバッファと描画先を含む）、`pooled` は再利用の一覧の数で、どちらも 1 件に 1 つの `VkDeviceMemory` を持つ。
/// `admit_native_allocation` が、新規に確保する前に呼ぶ。
fn plan_allocation_count(in_use: usize, pooled: usize, max_count: u32) -> AllocationCountPlan {
    let max = usize::try_from(max_count).unwrap_or(usize::MAX);
    if in_use.saturating_add(pooled) < max {
        AllocationCountPlan::Proceed
    } else if pooled > 0 && in_use < max {
        AllocationCountPlan::ReleasePool
    } else {
        AllocationCountPlan::Exhausted
    }
}

/// 確保の上限を決める純粋な部分。`api_version` は実効の版、`max_storage_buffer_range` は 1.0 の限界値。
///
/// 実効の版が 1.3 以上のときだけ `read` を 1 回呼び、`max_buffer_bytes` を
/// `maxStorageBufferRange`・`maxBufferSize`・`maxMemoryAllocationSize` の最小にする。1.3 未満（variant が 0 以外を含む）では
/// `read` を呼ばず、どの値も 0 にする（`allocate` は上限の検査で、`create_pipeline` は空でない `slots` の番号の検査で拒む）。
/// `open_device` から呼ばれる。
fn capture_buffer_limits(
    api_version: u32,
    max_storage_buffer_range: u32,
    read: impl FnOnce() -> AllocationProperties,
) -> BufferLimits {
    if !api_version_at_least_1_3(api_version) {
        return BufferLimits {
            max_buffer_bytes: 0,
            max_memory_allocation_size: 0,
            max_per_set_descriptors: 0,
        };
    }
    let p = read();
    BufferLimits {
        max_buffer_bytes: u64::from(max_storage_buffer_range)
            .min(p.max_buffer_size)
            .min(p.max_memory_allocation_size)
            .min(MAX_MAPPED_BYTES),
        max_memory_allocation_size: p.max_memory_allocation_size,
        max_per_set_descriptors: p.max_per_set_descriptors,
    }
}

/// バッファの確保に使うメモリ型が持つべき性質。
const HOST_MEMORY_PROPERTIES: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw()
        | vk::MemoryPropertyFlags::HOST_COHERENT.as_raw(),
);

/// 確保に使うメモリ型が持ってはいけない性質。`PROTECTED` と `DEVICE_COHERENT_AMD` の型は、この背後実装が有効にしない機能
/// （`protectedMemory`・`deviceCoherentMemory`）が要る（VUID-VkMemoryAllocateInfo-memoryTypeIndex-01872・
/// VUID-vkAllocateMemory-deviceCoherentMemory-02790）。`DEVICE_UNCACHED_AMD` と、一時的な描画先だけが使える `LAZILY_ALLOCATED` の型も除く。
const EXCLUDED_MEMORY_PROPERTIES: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::PROTECTED.as_raw()
        | vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw()
        | vk::MemoryPropertyFlags::DEVICE_COHERENT_AMD.as_raw()
        | vk::MemoryPropertyFlags::DEVICE_UNCACHED_AMD.as_raw(),
);

/// メモリ型を選ぶ材料。どれも `open_device` が捕捉した値で、`VulkanDevice::memory_table` が作る。
#[derive(Clone, Copy)]
struct MemoryTable<'a> {
    types: &'a [vk::MemoryType],
    /// ヒープの大きさ。添字は `VkMemoryType::heapIndex`。
    heap_sizes: &'a [u64],
    /// 1 回の `vkAllocateMemory` の上限。
    max_allocation_size: u64,
}

/// 使えるメモリ型が無い理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemoryTypeMiss {
    /// 要る大きさが 1 回の確保の上限を超えるか、性質の合う型のどのヒープにも入らない。
    TooLarge,
    /// 性質の合う型が無い。
    NoType,
}

impl MemoryTable<'_> {
    /// `type_bits` が許すメモリ型のうち、確保に使える最初のものの添字を返す純粋関数。バッファと描画先の確保が使う。
    ///
    /// 使える型は、`required` を全部持ち、`EXCLUDED_MEMORY_PROPERTIES` を 1 つも持たず、ヒープの大きさが `size` 以上のもの
    /// （VUID-vkAllocateMemory-pAllocateInfo-01713）。性質が合っても大きさが入らない型は飛ばして、次の型を見る。
    fn select(
        self,
        required: vk::MemoryPropertyFlags,
        size: u64,
        type_bits: u32,
    ) -> Result<u32, MemoryTypeMiss> {
        if size > self.max_allocation_size {
            return Err(MemoryTypeMiss::TooLarge);
        }
        let mut miss = MemoryTypeMiss::NoType;
        for (index, memory_type) in (0_u32..32).zip(self.types) {
            if type_bits & (1 << index) == 0
                || !memory_type.property_flags.contains(required)
                || memory_type
                    .property_flags
                    .intersects(EXCLUDED_MEMORY_PROPERTIES)
            {
                continue;
            }
            let heap_size = usize::try_from(memory_type.heap_index)
                .ok()
                .and_then(|heap| self.heap_sizes.get(heap));
            if heap_size.is_some_and(|heap_size| size <= *heap_size) {
                return Ok(index);
            }
            miss = MemoryTypeMiss::TooLarge;
        }
        Err(miss)
    }
}

/// バッファの要る大きさとメモリ型のビットから、確保に使うメモリ型の添字を決める純粋関数。
///
/// 大きさが入らないとき（`MemoryTypeMiss::TooLarge`）は `AllocationFailed`、性質の合う型が無いときは `BackendFailure`。どちらも
/// `vkAllocateMemory` を呼ばずに拒む。`create_raw_buffer` から呼ばれる。
fn memory_type_for(
    memory: MemoryTable<'_>,
    required_size: u64,
    memory_type_bits: u32,
    requested_bytes: u64,
) -> Result<u32, ContractError> {
    memory
        .select(HOST_MEMORY_PROPERTIES, required_size, memory_type_bits)
        .map_err(|miss| match miss {
            MemoryTypeMiss::TooLarge => ContractError::AllocationFailed { requested_bytes },
            MemoryTypeMiss::NoType => ContractError::BackendFailure {
                op: "allocate",
                backend: BACKEND,
                detail: "no HOST_VISIBLE | HOST_COHERENT memory type for the buffer".into(),
            },
        })
}

/// 申告の用途から `vkCreateBuffer` に渡す旗を作る。1.0 core の旗だけを使う。
///
/// `TRANSFER_SRC`・`TRANSFER_DST` は常に付ける。`STORAGE`・`UNIFORM`・`VERTEX`・`INDEX`・`INDIRECT` はそれぞれの
/// バッファの旗に写し、ほかの用途（`UPLOAD`・`DOWNLOAD`・`MAP_*`・`QUERY_RESOLVE`・`EXPORTABLE`・`BLAS_INPUT`・`TLAS_INPUT`・`EXPORTABLE_DMA_BUF`）は旗を足さない。
fn buffer_usage_flags(usage: BufferUsage) -> vk::BufferUsageFlags {
    const MAPPING: [(BufferUsage, vk::BufferUsageFlags); 5] = [
        (BufferUsage::STORAGE, vk::BufferUsageFlags::STORAGE_BUFFER),
        (BufferUsage::UNIFORM, vk::BufferUsageFlags::UNIFORM_BUFFER),
        (BufferUsage::VERTEX, vk::BufferUsageFlags::VERTEX_BUFFER),
        (BufferUsage::INDEX, vk::BufferUsageFlags::INDEX_BUFFER),
        (BufferUsage::INDIRECT, vk::BufferUsageFlags::INDIRECT_BUFFER),
    ];
    MAPPING.iter().fold(
        vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
        |flags, (declared, flag)| {
            if usage.contains(*declared) {
                flags | *flag
            } else {
                flags
            }
        },
    )
}

/// `allocate` の下位の呼び出しの失敗を写す。メモリ不足は `AllocationFailed`、ほかは `BackendFailure`。
fn allocation_failure(call: &str, requested_bytes: u64, result: vk::Result) -> ContractError {
    match result {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            ContractError::AllocationFailed { requested_bytes }
        }
        other => ContractError::BackendFailure {
            op: "allocate",
            backend: BACKEND,
            detail: format!("{call}: {other:?}"),
        },
    }
}

/// 記録した用途が操作の役割を満たすかを範囲より先に照らし、通れば `[start, end)` を返す純粋関数。
///
/// 用途の拒否は `op` を前置した `InvalidArgument`。範囲は `validate_buffer_range` と `usize` への変換で照らす。
fn access_range(
    op: &'static str,
    role: UsageRole,
    recorded: BufferUsage,
    entry_len: u64,
    offset: u64,
    len: u64,
) -> Result<(usize, usize), ContractError> {
    match validate_usage_for_role(recorded, role) {
        Ok(()) => {}
        Err(ContractError::InvalidArgument(msg)) => {
            return Err(ContractError::InvalidArgument(format!("{op}: {msg}")));
        }
        Err(other) => return Err(other),
    }
    validate_buffer_range(offset, len, entry_len)?;
    let start = usize::try_from(offset)
        .map_err(|_| ContractError::InvalidArgument("offset exceeds usize".into()))?;
    let len = usize::try_from(len)
        .map_err(|_| ContractError::InvalidArgument("length exceeds usize".into()))?;
    let end = start
        .checked_add(len)
        .ok_or_else(|| ContractError::InvalidArgument("range exceeds usize".into()))?;
    Ok((start, end))
}

/// 再利用の一覧に置ける件数の上限。
const POOL_MAX_ENTRIES: usize = 16;

/// 再利用の一覧に置けるバイト数の合計の上限。
const POOL_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// 再利用の一覧の鍵。(確保の長さ, 申告の用途のビット)。用途から旗とメモリ型が決まるので、同じ鍵のバッファは
/// 同じ旗と同じ性質のメモリで作られている。
type PoolKey = (u64, u32);

/// 再利用の一覧。`free` がゼロ化を終えたバッファを入れ、`allocate` が `take` で取り出す。
///
/// `B` はバッファ。本物では `RawBuffer`、試験では素の値。再利用の回数と、取り出したバッファが直前に入れたものと
/// 同じ番号だった回数を数える（試験が再利用の証拠として読む）。
struct ReusePool<B> {
    ready: BTreeMap<PoolKey, Vec<(u64, B)>>,
    entries: usize,
    bytes: u64,
    last_put_slot: Option<u64>,
    reuse_count: u64,
    slot_match_count: u64,
}

impl<B> Default for ReusePool<B> {
    fn default() -> Self {
        Self {
            ready: BTreeMap::new(),
            entries: 0,
            bytes: 0,
            last_put_slot: None,
            reuse_count: 0,
            slot_match_count: 0,
        }
    }
}

impl<B> ReusePool<B> {
    /// 入れる。件数か合計が上限を超えるなら入れずに引数のバッファを返す（呼び出し側が解放する）。
    fn put(&mut self, key: PoolKey, slot: u64, buffer: B) -> Option<B> {
        let totals = self
            .entries
            .checked_add(1)
            .zip(self.bytes.checked_add(key.0))
            .filter(|&(entries, bytes)| entries <= POOL_MAX_ENTRIES && bytes <= POOL_MAX_BYTES);
        let Some((entries, bytes)) = totals else {
            return Some(buffer);
        };
        self.entries = entries;
        self.bytes = bytes;
        self.last_put_slot = Some(slot);
        self.ready.entry(key).or_default().push((slot, buffer));
        None
    }

    /// 鍵の一致するバッファを後に入れたものから 1 件取り出す。
    fn take(&mut self, key: PoolKey) -> Option<(u64, B)> {
        let list = self.ready.get_mut(&key)?;
        let (slot, buffer) = list.pop()?;
        if list.is_empty() {
            self.ready.remove(&key);
        }
        self.entries = self.entries.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(key.0);
        self.reuse_count = self.reuse_count.saturating_add(1);
        if self.last_put_slot == Some(slot) {
            self.slot_match_count = self.slot_match_count.saturating_add(1);
        }
        Some((slot, buffer))
    }

    /// 一覧にあるバッファの数。
    fn len(&self) -> usize {
        self.entries
    }

    /// 全部を番号つきで取り出す。device の破棄の前、または確保の数の上限に届いたときに呼ぶ。
    fn drain(&mut self) -> Vec<(u64, B)> {
        self.entries = 0;
        self.bytes = 0;
        std::mem::take(&mut self.ready)
            .into_values()
            .flatten()
            .collect()
    }
}

/// ヒープごとの種類の旗。ヒープの旗と、そのヒープを指すメモリ型の性質の和。
fn heap_kinds(properties: &vk::PhysicalDeviceMemoryProperties) -> Vec<HeapKinds> {
    const HOST: [(vk::MemoryPropertyFlags, HeapKinds); 3] = [
        (
            vk::MemoryPropertyFlags::HOST_VISIBLE,
            HeapKinds::HOST_VISIBLE,
        ),
        (
            vk::MemoryPropertyFlags::HOST_COHERENT,
            HeapKinds::HOST_COHERENT,
        ),
        (vk::MemoryPropertyFlags::HOST_CACHED, HeapKinds::HOST_CACHED),
    ];
    let heaps = properties.memory_heaps_as_slice().iter();
    heaps
        .zip(0_u32..)
        .map(|(heap, index)| {
            let mut kinds = HeapKinds::empty();
            if heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
                kinds = kinds | HeapKinds::DEVICE_LOCAL;
            }
            let types = properties.memory_types_as_slice().iter();
            for memory_type in types.filter(|t| t.heap_index == index) {
                for (flag, kind) in HOST {
                    if memory_type.property_flags.contains(flag) {
                        kinds = kinds | kind;
                    }
                }
            }
            kinds
        })
        .collect()
}

/// 表から、識別子が `id` で払い出しの世代が `generation` の項目だけを外して返す。
///
/// 世代が違う・表に無い識別子は何も外さず `None`。
fn remove_issued<T>(
    map: &mut BTreeMap<u64, T>,
    id: u64,
    generation: u64,
    issued_generation: impl Fn(&T) -> u64,
) -> Option<T> {
    match map.get(&id) {
        Some(entry) if issued_generation(entry) == generation => map.remove(&id),
        _ => None,
    }
}

/// 1 つのバッファの native の資源。`buffer` に `memory` を結び付け、`memory` の先頭から `len` バイトを `mapped` に
/// 永続にマップしている。解放は `destroy_raw_buffer` だけが行う。
struct RawBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    /// マップした領域の先頭。`memory` を解放するまで有効。
    mapped: NonNull<u8>,
    /// マップした領域のうち、この背後実装が読み書きするバイト数（確保の長さ）。
    len: usize,
    /// `memory` の確保で `vkAllocateMemory` に渡した大きさ。
    memory_bytes: u64,
}

impl RawBuffer {
    /// マップした領域 `[0, len)` を書き込み用に借りる。
    ///
    /// 呼ぶのは、コピー・クリアで使った投入が全部終わったか、使っていないバッファだけ（`upload` は使用中なら拒み、
    /// `download_blocking` と `download_async` の配達は待つ投入の完了を確かめた後だけ呼び、`free` は保留し、`allocate` は
    /// 作ったばかりか再利用の一覧のバッファに呼ぶ）。
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `mapped` は `allocate` が `map_memory`（offset 0・`WHOLE_SIZE`）で得た、`memory` の先頭を指す
        // null でないポインタで、`memory` の大きさは `get_buffer_memory_requirements` の size 以上、その size は
        // 確保の長さ `len` 以上（Vulkan はバッファの大きさ以上の size を返す）。`memory` は `destroy_raw_buffer` が
        // この値を消費して解放するまで生きていて、マップも解かない。メモリ型は `HOST_COHERENT` なので flush・
        // invalidate は要らない。借用は `&mut self` に縛られるので、同じ領域への別の参照は同時に存在しない
        // （値はバッファの表の錠の中にだけ置く）。GPU からの読み書きと重ならない: 呼ぶのは、コピー・クリアで使った投入が
        // 全部、投入済みの表にも待避の表にも残らないか（失敗として外れた投入を含む。待ちか投入の失敗の印の番号は、その投入
        // 自身の fence の完了を確かめるまで待避の表に残る）、どの投入も使っていないバッファだけ。`download_blocking` と `download_async` の
        // 配達は、バッファを使った投入の全部の完了を確かめた後に、写し元として読むためだけに呼ぶ（待つ間の書き込みと投入は拒むので、
        // 確かめた後に使う投入は増えない。長さ 0 の読み出しは呼ばない）。
        unsafe { std::slice::from_raw_parts_mut(self.mapped.as_ptr(), self.len) }
    }
}

/// バッファの native の資源を解放する。マップは `free_memory` が解く。
///
/// `allocate` の途中の失敗（`memory` が `None`）、再利用の一覧に入らなかったバッファ、device の破棄の前に呼ばれる。
fn destroy_raw_buffer(device: &ash::Device, buffer: vk::Buffer, memory: Option<vk::DeviceMemory>) {
    // SAFETY: `buffer` と `memory` はこの device から作ったもので、呼び出し側が持ち主の値を消費して 1 回だけ渡す。
    // 呼び出し側は、コピー・クリアで使った投入が全部、投入済みの表にも待避の表にも残らないバッファ（`free` の保留と回収。
    // 描画先からの写しの中間のバッファの回収も同じ。待ちか投入の失敗の印の番号は、その投入自身の fence の完了を確かめて待避の
    // 表から外した後）、どの投入も使っていないバッファ（キューに入らなかった投入の写しの中間のバッファを含む）、または
    // `device_wait_idle` で queue の仕事を待ち終えた後のバッファだけを渡すので、GPU の処理はこの資源を使っていない。バッファを先に破棄してから、結び付けたメモリを解放する。
    unsafe {
        device.destroy_buffer(buffer, None);
        if let Some(memory) = memory {
            device.free_memory(memory, None);
        }
    }
}

/// 表から外したバッファの手放しの行き先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReleaseTo {
    /// 全バイトを 0 にして再利用の一覧へ回す。
    Pool,
    /// ゼロ化も再利用の一覧もなしで、native の資源として手放す。
    Native,
}

/// `ReleaseTo` に対する手放しの手順。device に触らずに行き先の振り分けを確かめるための値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReleaseAction {
    /// `retire`（ゼロ化して再利用の一覧へ）。
    Retire,
    /// `destroy_raw_buffer` で native の資源として手放す。
    DestroyNative,
}

/// 項目の行き先から手放しの手順を決める。
fn release_action(release_to: ReleaseTo) -> ReleaseAction {
    match release_to {
        ReleaseTo::Pool => ReleaseAction::Retire,
        ReleaseTo::Native => ReleaseAction::DestroyNative,
    }
}

/// 表から外したバッファや描画先を、呼び出しの中で手放すか、使った投入が終わった後まで遅らせるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReleaseStep {
    Now,
    After,
}

/// バッファと描画先の手放しで使う。使った投入が無いか全部終わっていれば `Now`、1 つでも終わっていなければ `After`。
///
/// `unfinished` は、投入が無い場合は呼ばない。
fn plan_release(uses: &InFlightUses, unfinished: impl Fn(u64) -> bool) -> ReleaseStep {
    if uses.in_use(unfinished) {
        ReleaseStep::After
    } else {
        ReleaseStep::Now
    }
}

/// バッファ・描画先・問合せの組・描画の記述子セットの 1 つを使った投入の通し番号の組。使ったことが無ければ空。
///
/// 番号を 1 つだけ覚えると、前の番号の終わりを後の番号の終わりで代えることになる。終わったと分かっていない番号を
/// 全部覚え、どれか 1 つでも残る間は使用中とする。終わった番号は次に使う投入を足すときに外す。バッファの組は待ちか投入の
/// 失敗の印の番号を外さない（`Submissions::is_remembered`）ので、足した後に持つ数は、投入済みの表に残る番号と
/// 失敗の印の番号の数を超えない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct InFlightUses {
    sequences: Vec<u64>,
}

impl From<u64> for InFlightUses {
    fn from(sequence: u64) -> Self {
        Self {
            sequences: vec![sequence],
        }
    }
}

impl InFlightUses {
    /// 使う投入の番号を足す。先に、終わっている番号を外す。同じ番号は 1 つだけ持つ。
    fn add(&mut self, sequence: u64, unfinished: impl Fn(u64) -> bool) {
        self.forget_finished(unfinished);
        if !self.sequences.contains(&sequence) {
            self.sequences.push(sequence);
        }
    }

    /// 終わった番号を外す。
    fn forget_finished(&mut self, unfinished: impl Fn(u64) -> bool) {
        self.sequences.retain(|&used| unfinished(used));
    }

    /// 使った投入が 1 つでも終わっていなければ真。
    fn in_use(&self, unfinished: impl Fn(u64) -> bool) -> bool {
        self.sequences.iter().any(|&used| unfinished(used))
    }

    /// 覚えている番号のうち最も新しいもの。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn newest(&self) -> Option<u64> {
        self.sequences.iter().copied().max()
    }
}

/// バッファを最後に使った投入が、失敗として回収されていれば真。呼ぶ前に `reclaim` しておく。
///
/// 失敗の記録は `Submissions::failed`（失敗した投入ごとに番号 1 つ。device の破棄で捨てる）で、新しい記録は持たない。
/// 待ちか投入の失敗の印の付いた番号は `failed` に移らないので、ここには当たらない（`Submissions::has_wait_failure` で別に照らす）。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn last_use_failed<G>(submissions: &Submissions<G>, uses: &InFlightUses) -> bool {
    uses.newest()
        .is_some_and(|sequence| submissions.failed.contains(&sequence))
}

/// バッファを使った投入のどれかに、待ちか投入の失敗の印が付いていれば真。資源を手放した後も真。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn any_use_wait_failed<G>(submissions: &Submissions<G>, uses: &InFlightUses) -> bool {
    uses.sequences
        .iter()
        .any(|&used| submissions.has_wait_failure(used))
}

/// `download_blocking` が、待たずに内容を返さないと決める理由。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadRefusal {
    /// `DeviceLost`。
    Lost,
    /// `download_async` と同じ、完了を確かめられない投入の失敗。
    Unconfirmed,
}

/// 順は、最後の使いの失敗（`Lost`）、待ちか投入の失敗の印（ロストの印があれば `Lost`、無ければ `Unconfirmed`）。
///
/// `loss_seen` は失敗の印があるときだけ読む。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn blocking_read_refusal<G>(
    submissions: &Submissions<G>,
    uses: &InFlightUses,
    loss_seen: impl FnOnce() -> bool,
) -> Option<ReadRefusal> {
    if last_use_failed(submissions, uses) {
        Some(ReadRefusal::Lost)
    } else if !any_use_wait_failed(submissions, uses) {
        None
    } else if loss_seen() {
        Some(ReadRefusal::Lost)
    } else {
        Some(ReadRefusal::Unconfirmed)
    }
}

/// 番号を払い出した後に、触ったバッファへ通し番号を足す。表に無い識別子は飛ばす。
fn mark_buffers<G>(
    map: &mut BTreeMap<u64, BufferEntry>,
    ids: impl IntoIterator<Item = u64>,
    sequence: u64,
    submissions: &Submissions<G>,
) {
    for id in ids {
        if let Some(entry) = map.get_mut(&id) {
            entry
                .uses
                .add(sequence, |used| submissions.is_remembered(used));
        }
    }
}

/// 別 device のハンドル・表に無い識別子・世代の違うハンドルは何もせず `None`。
/// それ以外は表から外して解決先の台帳も更新し、外した項目を返す。
fn take_issued_buffer(
    buffers: &mut Buffers,
    device_id: u64,
    buffer: &BufferHandle,
) -> Option<BufferEntry> {
    if buffer.__backend_device_id() != device_id {
        return None;
    }
    let entry = remove_issued(
        &mut buffers.map,
        buffer.__backend_id(),
        buffer.__backend_generation(),
        |entry| entry.generation,
    )?;
    buffers.resolves.release(buffer.__backend_id());
    Some(entry)
}

/// バッファの表の 1 件。
struct BufferEntry {
    raw: RawBuffer,
    /// device の中で新しく確保するごとに払い出す番号。再利用で取り出したバッファは元の番号を持つ。
    slot: u64,
    byte_len: u64,
    usage: BufferUsage,
    /// 払い出したときの device の世代。
    generation: u64,
    /// コピー・クリアで使った投入の通し番号の組。
    uses: InFlightUses,
    /// 表から外した後の手放しの行き先。表にある間は `Pool`。
    release_to: ReleaseTo,
}

/// device が持つバッファの表と再利用の一覧と解放の保留。ハンドルの id から `BufferEntry` を引く。
#[derive(Default)]
struct Buffers {
    /// 配達を待つ `download_async` の読み戻し。書き込みと投入の拒否が同じ錠の中で読む。
    reads: Vec<readback::PendingRead>,
    /// `download_blocking` が待っているバッファの識別子。1 回の待ちにつき 1 件で、同じ識別子が重なりうる。
    /// `reads` と同じく書き込みと投入の拒否が読む。配達と取り消しの対象ではない。
    blocking_reads: Vec<u64>,
    next_id: u64,
    next_slot: u64,
    map: BTreeMap<u64, BufferEntry>,
    pool: ReusePool<RawBuffer>,
    /// 表から外したが、使った投入が終わっていないバッファ。
    pending: PendingReleases<BufferEntry>,
    /// 描画先からの写しが使う中間のバッファ。使う投入が終わるまで持つ。ハンドルは無く、`pending_release_count` と確保の台帳には数えない。
    #[cfg(feature = "graphics")]
    staging: PendingReleases<RawBuffer>,
    /// 描画先の表。確保の数をバッファと合わせて照らすため、同じ錠の中に置く。
    #[cfg(feature = "graphics")]
    targets: graphics::TargetTable,
    /// テクスチャの表。確保の数をバッファと合わせて照らすため、同じ錠の中に置く。
    textures: texture::TextureTable,
    /// 問合せの組の表。
    queries: query::QuerySetTable,
    /// 解決先のバッファの、解決の投入の完了を確かめたかの台帳。
    resolves: ResolveLedger,
    /// バッファのために確保して、まだ返していない `VkDeviceMemory` の台帳。鍵は `BufferEntry::slot`。
    blocks: BlockLedger,
}

impl Buffers {
    /// 使用中の `VkDeviceMemory` の数。表のバッファ・解放を保留したバッファ・描画先（解放を保留したものを含む）・中間のバッファが 1 つずつ持つ。
    /// 再利用の一覧は含まない。
    fn in_use_allocations(&self) -> usize {
        let buffers = self.map.len().saturating_add(self.pending.len());
        #[cfg(feature = "graphics")]
        let buffers = buffers
            .saturating_add(self.targets.allocations())
            .saturating_add(self.staging.len());
        buffers.saturating_add(self.textures.len())
    }

    /// 解放を保留しているバッファと描画先の数。
    fn pending_releases(&self) -> usize {
        let pending = self.pending.len();
        #[cfg(feature = "graphics")]
        let pending = pending.saturating_add(self.targets.pending_len());
        pending
    }
}

/// 表から外したが、使った投入が終わっていない項目（バッファ・描画先・問合せの組）の列。バッファの表の錠の中に置く。
///
/// 項目は使った投入の通し番号の組と一緒に積んだ順に持つ。手放し（ゼロ化・再利用の一覧への回し・native の資源の破棄）はこの部品は行わず、
/// 終わった項目を外して返す。
struct PendingReleases<B> {
    items: Vec<(InFlightUses, B)>,
}

impl<B> Default for PendingReleases<B> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<B> PendingReleases<B> {
    /// 使った投入の通し番号（1 つか組）つきで末尾へ積む。
    fn push(&mut self, uses: impl Into<InFlightUses>, item: B) {
        self.items.push((uses.into(), item));
    }

    /// どの通し番号も `unfinished` が偽の項目を積んだ順に外して返す。残りは相対の順を保って残す。
    fn take_finished(&mut self, unfinished: impl Fn(u64) -> bool) -> Vec<B> {
        let mut finished = Vec::new();
        let mut kept = Vec::new();
        for (uses, item) in self.items.drain(..) {
            if uses.in_use(&unfinished) {
                kept.push((uses, item));
            } else {
                finished.push(item);
            }
        }
        self.items = kept;
        finished
    }

    /// 積んである項目の数。
    fn len(&self) -> usize {
        self.items.len()
    }

    /// 積んである項目が無いか。
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 全部を取り出す。device の破棄で呼ぶ。
    fn drain(&mut self) -> Vec<B> {
        self.items.drain(..).map(|(_, item)| item).collect()
    }
}

/// コピー・クリアの offset と長さが守る倍数。
const BUFFER_TRANSFER_ALIGN: u64 = 4;

/// 記録したバッファ 1 本。識別子と払い出しの世代で指し、native のハンドルを持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordedBuffer {
    buffer_id: u64,
    generation: u64,
}

/// 記録先に積んだ 1 件。コピー・クリアは `copy_buffer_to_buffer`・`clear_buffer` が照らしの後に積む。
///
/// 長さ 0 は積まないので、`size` は 1 以上。
#[derive(Debug, Clone, PartialEq, Eq)]
enum TransferRecord {
    Copy {
        src: RecordedBuffer,
        src_offset: u64,
        dst: RecordedBuffer,
        dst_offset: u64,
        size: u64,
    },
    Clear {
        buffer: RecordedBuffer,
        offset: u64,
        size: u64,
    },
    /// タイムスタンプの書き込み。`write_timestamp` が照らしの後に積む。
    Timestamp(query::TimestampRecord),
    /// 問合せの結果の解決。`resolve_query_set` が照らしの後に積む。
    Resolve(query::ResolveRecord),
    /// compute の dispatch 1 件。`dispatch_ex` が照らしの後に積む。
    Dispatch(dispatch::DispatchRecord),
    /// 描画先からバッファへの写し。`copy_target_to_buffer` が照らしの後に積む。
    #[cfg(feature = "graphics")]
    TargetCopy(target_copy::TargetCopyRecord),
}

impl TransferRecord {
    /// この記録が触るバッファを並びの順（dispatch は slot の昇順）に返す。
    fn buffers(&self) -> Vec<RecordedBuffer> {
        match self {
            TransferRecord::Copy { src, dst, .. } => vec![*src, *dst],
            TransferRecord::Clear { buffer, .. } => vec![*buffer],
            TransferRecord::Timestamp(_) => Vec::new(),
            TransferRecord::Resolve(record) => vec![record.dst],
            TransferRecord::Dispatch(record) => record
                .buffers
                .iter()
                .map(|&(_, buffer, _)| buffer)
                .collect(),
            #[cfg(feature = "graphics")]
            TransferRecord::TargetCopy(record) => vec![record.dst],
        }
    }

    /// この記録が触る問合せの組。
    fn query_set(&self) -> Option<query::RecordedQuerySet> {
        match self {
            TransferRecord::Timestamp(record) => Some(record.query_set),
            TransferRecord::Resolve(record) => Some(record.query_set),
            _ => None,
        }
    }
}

/// コピー・クリアの記録の時点で、表から引いたバッファ 1 本の事実。
#[derive(Debug, Clone, Copy)]
struct TransferEntry {
    buffer_id: u64,
    /// ハンドルの世代。
    generation: u64,
    /// 表の項目を払い出したときの世代が、ハンドルの世代と同じか。
    issued_matches: bool,
    /// ハンドルの `size()` が表のバッファの長さと同じか。
    size_matches: bool,
    /// 確保のときに記録した用途。
    usage: BufferUsage,
    /// 表のバッファの長さ。
    allocation_len: u64,
}

/// コピー・クリアの記録の時点で、ハンドル 1 本について引いた事実。
#[derive(Debug, Clone, Copy)]
struct TransferOperand {
    /// ハンドルの払い出し元がこの device か。
    same_device: bool,
    /// ハンドルの世代が今の世代と同じか。
    generation_current: bool,
    /// 表に項目があれば、その事実。
    entry: Option<TransferEntry>,
}

/// ハンドル 1 本の device・世代・表・大きさを、この順に照らして表の事実を返す。device に触らない。
fn check_transfer_operand(operand: TransferOperand) -> Result<TransferEntry, ContractError> {
    if !operand.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    if !operand.generation_current {
        return Err(ContractError::InvalidArgument(
            "buffer handle generation does not match the device".into(),
        ));
    }
    let Some(entry) = operand.entry.filter(|entry| entry.issued_matches) else {
        return Err(ContractError::InvalidArgument(
            "unknown buffer handle".into(),
        ));
    };
    if !entry.size_matches {
        return Err(ContractError::InvalidArgument(
            "buffer handle size does not match the buffer length".into(),
        ));
    }
    Ok(entry)
}

/// 記録した用途が役割を満たすかを照らす。拒否は `op` を前置した `InvalidArgument`。
fn check_transfer_usage(
    op: &str,
    usage: BufferUsage,
    role: UsageRole,
) -> Result<(), ContractError> {
    match validate_usage_for_role(usage, role) {
        Ok(()) => Ok(()),
        Err(ContractError::InvalidArgument(msg)) => {
            Err(ContractError::InvalidArgument(format!("{op}: {msg}")))
        }
        Err(other) => Err(other),
    }
}

/// コピーの元・先とクリアの対象の offset と長さの整列を照らす。
fn check_transfer_alignment(op: &str, offsets: &[u64], size: u64) -> Result<(), ContractError> {
    if offsets
        .iter()
        .chain(std::iter::once(&size))
        .any(|value| value % BUFFER_TRANSFER_ALIGN != 0)
    {
        return Err(ContractError::InvalidArgument(format!(
            "{op}: offset and size must be multiples of {BUFFER_TRANSFER_ALIGN}"
        )));
    }
    Ok(())
}

/// `copy_buffer_to_buffer` の記録の時点の照らし。device に触らない。
///
/// 照らす順は、device（元と先の両方）・元の世代と表と大きさ・先の世代と表と大きさ・用途（元 → 先）・範囲（元 → 先）・整列・
/// 同じバッファの拒否・長さ 0。device の行だけが両方に先に当たり、元の世代・表・大きさの全部が先より前。通って長さが 0 なら `Ok(None)`
/// （記録の列に足さない）。
fn check_copy_record(
    src: TransferOperand,
    src_offset: u64,
    dst: TransferOperand,
    dst_offset: u64,
    size: u64,
) -> Result<Option<TransferRecord>, ContractError> {
    if !src.same_device || !dst.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    let src_entry = check_transfer_operand(src)?;
    let dst_entry = check_transfer_operand(dst)?;
    check_transfer_usage(
        "copy_buffer_to_buffer",
        src_entry.usage,
        UsageRole::CopyBufferSource,
    )?;
    check_transfer_usage(
        "copy_buffer_to_buffer",
        dst_entry.usage,
        UsageRole::CopyBufferDestination,
    )?;
    validate_buffer_range(src_offset, size, src_entry.allocation_len)?;
    validate_buffer_range(dst_offset, size, dst_entry.allocation_len)?;
    check_transfer_alignment("copy_buffer_to_buffer", &[src_offset, dst_offset], size)?;
    if src_entry.buffer_id == dst_entry.buffer_id {
        return Err(ContractError::InvalidArgument(
            "copy_buffer_to_buffer: source and destination must be different buffers".into(),
        ));
    }
    if size == 0 {
        return Ok(None);
    }
    Ok(Some(TransferRecord::Copy {
        src: RecordedBuffer {
            buffer_id: src_entry.buffer_id,
            generation: src_entry.generation,
        },
        src_offset,
        dst: RecordedBuffer {
            buffer_id: dst_entry.buffer_id,
            generation: dst_entry.generation,
        },
        dst_offset,
        size,
    }))
}

/// `clear_buffer` の記録の時点の照らし。device に触らない。
///
/// 照らす順は、device・世代と表と大きさ・用途（`UPLOAD`）・範囲・整列・長さ 0。通って長さが 0 なら `Ok(None)`。
fn check_clear_record(
    buffer: TransferOperand,
    offset: u64,
    size: u64,
) -> Result<Option<TransferRecord>, ContractError> {
    let entry = check_transfer_operand(buffer)?;
    if !entry.usage.contains(BufferUsage::UPLOAD) {
        return Err(ContractError::InvalidArgument(
            "clear_buffer: buffer usage lacks UPLOAD".into(),
        ));
    }
    validate_buffer_range(offset, size, entry.allocation_len)?;
    check_transfer_alignment("clear_buffer", &[offset], size)?;
    if size == 0 {
        return Ok(None);
    }
    Ok(Some(TransferRecord::Clear {
        buffer: RecordedBuffer {
            buffer_id: entry.buffer_id,
            generation: entry.generation,
        },
        offset,
        size,
    }))
}

/// 投入の時に command buffer へ積む 1 件。バッファは識別子で指し、範囲は表の長さで照らし直した値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransferJob<'a> {
    Copy {
        src: u64,
        src_offset: u64,
        dst: u64,
        dst_offset: u64,
        size: u64,
    },
    Clear {
        buffer: u64,
        offset: u64,
        size: u64,
    },
    Timestamp {
        query_set: u64,
        index: u32,
    },
    /// 問合せの結果の解決。`dst_offset` から `count` 件分を書く。
    Resolve {
        query_set: u64,
        first: u32,
        count: u32,
        dst: u64,
        dst_offset: u64,
    },
    /// compute の dispatch。`target` が無い件は命令の列にできない。
    Dispatch {
        record: &'a dispatch::DispatchRecord,
        target: Option<dispatch::DispatchTarget>,
    },
    /// 描画先からバッファへの写し。`source` が無い件は命令の列にできない。
    #[cfg(feature = "graphics")]
    TargetCopy {
        record: target_copy::TargetCopyRecord,
        source: Option<target_copy::TargetCopySource>,
    },
}

impl TransferJob<'_> {
    /// この件が触るバッファの識別子を並びの順に返す。
    fn buffer_ids(&self) -> Vec<u64> {
        match self {
            TransferJob::Copy { src, dst, .. } => vec![*src, *dst],
            TransferJob::Clear { buffer, .. } => vec![*buffer],
            TransferJob::Timestamp { .. } => Vec::new(),
            TransferJob::Resolve { dst, .. } => vec![*dst],
            TransferJob::Dispatch { record, .. } => record
                .buffers
                .iter()
                .map(|(_, buffer, _)| buffer.buffer_id)
                .collect(),
            #[cfg(feature = "graphics")]
            TransferJob::TargetCopy { record, .. } => vec![record.dst.buffer_id],
        }
    }
}

/// `[offset, offset + size)` がバッファの長さ `len` に収まるかを、あふれなく照らす。
fn check_recorded_range(offset: u64, size: u64, len: u64) -> Result<(), ContractError> {
    offset
        .checked_add(size)
        .filter(|end| *end <= len)
        .map(|_| ())
        .ok_or_else(|| {
            ContractError::InvalidArgument("recorded transfer range exceeds the buffer".into())
        })
}

/// 投入の時に、記録先ごとの記録の列を command buffer へ積む件の列へ組み立てる。device に触らない。
///
/// `lookup` は識別子から（払い出しの世代, 長さ）を引く。先に全記録先の全記録の全バッファを並びの順に見て、表に無い・
/// 表の世代が記録の世代と違う・記録の世代が今の世代と違うものがあれば、範囲を見ずに、最初に当たった記録の
/// `InvalidArgument`（dispatch の束縛は slot を含む文）。通れば各記録の範囲と dispatch の `offset` を表の長さで照らし直す。
/// 記録先の分け方と並びはそのまま保つ。dispatch の件の `target` と、描画先からの写しの件の `source` は `None`。
fn plan_transfers(
    groups: &[Vec<TransferRecord>],
    lookup: impl Fn(u64) -> Option<(u64, u64)>,
    current_generation: u64,
) -> Result<Vec<Vec<TransferJob<'_>>>, ContractError> {
    let alive = |buffer: &RecordedBuffer| {
        buffer.generation == current_generation
            && lookup(buffer.buffer_id).map(|(generation, _)| generation) == Some(buffer.generation)
    };
    for record in groups.iter().flatten() {
        if let TransferRecord::Dispatch(dispatch) = record {
            if let Some((slot, _, _)) = dispatch
                .buffers
                .iter()
                .find(|(_, buffer, _)| !alive(buffer))
            {
                return Err(ContractError::InvalidArgument(format!(
                    "a bound buffer was freed before submit (binding slot {slot})"
                )));
            }
        } else if !record.buffers().iter().all(alive) {
            return Err(ContractError::InvalidArgument(
                "a copied or cleared buffer was freed before submit".into(),
            ));
        }
    }
    let length_of = |id: u64| {
        lookup(id)
            .map(|(_, len)| len)
            .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))
    };
    groups
        .iter()
        .map(|records| {
            records
                .iter()
                .map(|record| match *record {
                    TransferRecord::Dispatch(ref record) => {
                        for &(_, buffer, offset) in &record.buffers {
                            check_recorded_range(offset, 1, length_of(buffer.buffer_id)?)?;
                        }
                        Ok(TransferJob::Dispatch {
                            record,
                            target: None,
                        })
                    }
                    TransferRecord::Copy {
                        src,
                        src_offset,
                        dst,
                        dst_offset,
                        size,
                    } => {
                        check_recorded_range(src_offset, size, length_of(src.buffer_id)?)?;
                        check_recorded_range(dst_offset, size, length_of(dst.buffer_id)?)?;
                        Ok(TransferJob::Copy {
                            src: src.buffer_id,
                            src_offset,
                            dst: dst.buffer_id,
                            dst_offset,
                            size,
                        })
                    }
                    TransferRecord::Clear {
                        buffer,
                        offset,
                        size,
                    } => {
                        check_recorded_range(offset, size, length_of(buffer.buffer_id)?)?;
                        Ok(TransferJob::Clear {
                            buffer: buffer.buffer_id,
                            offset,
                            size,
                        })
                    }
                    TransferRecord::Timestamp(record) => Ok(TransferJob::Timestamp {
                        query_set: record.query_set.query_set_id,
                        index: record.index,
                    }),
                    TransferRecord::Resolve(record) => {
                        let bytes = u64::from(record.query_count)
                            .checked_mul(fandhe_silicon_core::execution::QUERY_SIZE)
                            .ok_or_else(|| {
                                ContractError::InvalidArgument(
                                    "recorded transfer range exceeds the buffer".into(),
                                )
                            })?;
                        check_recorded_range(
                            record.dst_offset,
                            bytes,
                            length_of(record.dst.buffer_id)?,
                        )?;
                        Ok(TransferJob::Resolve {
                            query_set: record.query_set.query_set_id,
                            first: record.first_query,
                            count: record.query_count,
                            dst: record.dst.buffer_id,
                            dst_offset: record.dst_offset,
                        })
                    }
                    #[cfg(feature = "graphics")]
                    TransferRecord::TargetCopy(record) => {
                        let len = length_of(record.dst.buffer_id)?;
                        check_recorded_range(record.dst_offset, record.byte_len, len)?;
                        Ok(TransferJob::TargetCopy {
                            record,
                            source: None,
                        })
                    }
                })
                .collect()
        })
        .collect()
}

/// command buffer に記録する命令 1 つ。`B` は native のバッファで、試験では素の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransferCommand<B> {
    /// 前の転送と dispatch の書き込みを、後の転送と dispatch の読み書きに見せる全体のメモリバリア。
    TransferBarrier,
    /// 転送と dispatch の書き込みを host の読み書きに見せる全体のメモリバリア。
    HostBarrier,
    /// `vkCmdCopyBuffer` の 1 領域。
    Copy {
        src: B,
        src_offset: u64,
        dst: B,
        dst_offset: u64,
        size: u64,
    },
    /// `vkCmdFillBuffer` で 0 を書く範囲。
    Fill { buffer: B, offset: u64, size: u64 },
    /// 全段の同期の全体のメモリバリア。問合せの記録を含む投入の先頭と、各タイムスタンプの書き込みの前に置く。
    QueryBarrier,
    /// `vkCmdResetQueryPool` の範囲。
    ResetQueries {
        pool: vk::QueryPool,
        first: u32,
        count: u32,
    },
    /// `vkCmdWriteTimestamp`（段は `BOTTOM_OF_PIPE`）。
    WriteTimestamp { pool: vk::QueryPool, index: u32 },
    /// 解決の直前に置く全体のメモリバリア。
    ResolveBarrier,
    /// `vkCmdCopyQueryPoolResults`（64 ビット・待たない）。
    CopyQueryResults {
        pool: vk::QueryPool,
        first: u32,
        count: u32,
        dst: B,
        dst_offset: u64,
    },
    /// compute の dispatch 1 件。
    Dispatch {
        target: dispatch::DispatchTarget,
        constants: dispatch::DispatchConstants,
        dims: [u32; 3],
    },
    /// `vkCmdCopyImageToBuffer` の 1 領域。描画先の全体を、`dst_offset` から行の間を空けずに並べる。
    #[cfg(feature = "graphics")]
    CopyTarget {
        target: render_submit::TargetView,
        dst: B,
        dst_offset: u64,
    },
}

/// 記録先 1 つの件の列を、command buffer に記録する命令の列へ直す。device に触らない。
///
/// 各件の前に転送どうしのバリア（タイムスタンプの件は全段のバリア、解決の件は写しの段へのバリア）を 1 つ置き、列の最後に host へのバリアを 1 つ置く。件が無ければ何も置かない。
/// タイムスタンプの件は、書く添字だけのリセットと書き込みの 2 命令、解決の件は区切りのバリアと写しの 2 命令、dispatch の
/// 件は転送どうしのバリアと dispatch の 2 命令になる。`target` の無い dispatch の件は `BackendFailure`。
/// 描画先からの写しの件は、`target_copy::target_copy_commands` の列になる。
/// `buffer_of` は識別子から native のバッファを、`pool_of` は組の native の pool を引き、引けなければ `InvalidArgument`。
fn command_plan<B: Copy>(
    jobs: &[TransferJob],
    buffer_of: impl Fn(u64) -> Option<B>,
    pool_of: impl Fn(u64) -> Option<vk::QueryPool>,
) -> Result<Vec<TransferCommand<B>>, ContractError> {
    let resolve = |id: u64| {
        buffer_of(id).ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))
    };
    let mut commands = Vec::new();
    for job in jobs {
        if let TransferJob::Dispatch { record, target } = *job {
            let target = target.ok_or_else(|| ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: "dispatch target is not resolved".into(),
            })?;
            commands.push(TransferCommand::TransferBarrier);
            commands.push(TransferCommand::Dispatch {
                target,
                constants: record.constants,
                dims: record.dims,
            });
            continue;
        }
        if let TransferJob::Timestamp { query_set, index } = *job {
            // 同じ添字への先の書き込み（`BOTTOM_OF_PIPE`）をリセットの前に終わらせるため、転送どうしでなく全段のバリアを置く。
            commands.push(TransferCommand::QueryBarrier);
            let pool = pool_of(query_set).ok_or_else(|| {
                ContractError::InvalidArgument("query set handle is not live".into())
            })?;
            commands.push(TransferCommand::ResetQueries {
                pool,
                first: index,
                count: 1,
            });
            commands.push(TransferCommand::WriteTimestamp { pool, index });
            continue;
        }
        if let TransferJob::Resolve {
            query_set,
            first,
            count,
            dst,
            dst_offset,
        } = *job
        {
            let pool = pool_of(query_set).ok_or_else(|| {
                ContractError::InvalidArgument("query set handle is not live".into())
            })?;
            commands.push(TransferCommand::ResolveBarrier);
            commands.push(TransferCommand::CopyQueryResults {
                pool,
                first,
                count,
                dst: resolve(dst)?,
                dst_offset,
            });
            continue;
        }
        #[cfg(feature = "graphics")]
        if let TransferJob::TargetCopy { record, source } = *job {
            commands.extend(target_copy::target_copy_commands(&record, source, resolve)?);
            continue;
        }
        commands.push(TransferCommand::TransferBarrier);
        commands.push(match *job {
            TransferJob::Copy {
                src,
                src_offset,
                dst,
                dst_offset,
                size,
            } => TransferCommand::Copy {
                src: resolve(src)?,
                src_offset,
                dst: resolve(dst)?,
                dst_offset,
                size,
            },
            TransferJob::Clear {
                buffer,
                offset,
                size,
            } => TransferCommand::Fill {
                buffer: resolve(buffer)?,
                offset,
                size,
            },
            TransferJob::Timestamp { .. }
            | TransferJob::Resolve { .. }
            | TransferJob::Dispatch { .. } => continue,
            #[cfg(feature = "graphics")]
            TransferJob::TargetCopy { .. } => continue,
        });
    }
    if !commands.is_empty() {
        commands.push(TransferCommand::HostBarrier);
    }
    Ok(commands)
}

/// バリアの段と access の組（元の段, 先の段, 元の access, 先の access）。`host` が真なら host の読み書きへのバリア。
fn barrier_masks(
    host: bool,
) -> (
    vk::PipelineStageFlags,
    vk::PipelineStageFlags,
    vk::AccessFlags,
    vk::AccessFlags,
) {
    let stages = vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::COMPUTE_SHADER;
    let writes = vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::SHADER_WRITE;
    if host {
        (
            stages,
            vk::PipelineStageFlags::HOST,
            writes,
            vk::AccessFlags::HOST_READ | vk::AccessFlags::HOST_WRITE,
        )
    } else {
        (
            stages,
            stages,
            writes,
            vk::AccessFlags::TRANSFER_READ
                | vk::AccessFlags::TRANSFER_WRITE
                | vk::AccessFlags::SHADER_READ
                | vk::AccessFlags::SHADER_WRITE,
        )
    }
}

/// 命令 1 つ（バリア・コピー・塗りつぶし・問合せの命令・dispatch・描画先からの写し）を、`begin` した recording 状態の command buffer に記録する。
///
/// 呼ぶのは、バッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけ。呼び出しの前提（command pool と
/// command buffer の外部同期、命令が指すバッファの生存）は、呼ぶ側が握る錠が守る。dispatch の命令があるときは、
/// 呼ぶ側はパイプラインの表の錠も握る。
fn record_transfer_command(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    command: TransferCommand<vk::Buffer>,
) {
    match command {
        TransferCommand::Dispatch {
            target,
            constants,
            dims,
        } => {
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態で、
            // render pass の外。使う queue family は `COMPUTE` を持つ（`select_queue_family`）。`target.pipeline` は
            // この device のパイプラインの表の compute パイプラインで、呼ぶ側が握る表の錠の中で、記録が持つ鍵から引いた。
            // 表がその中身を破棄するのは、この投入の完了を確かめた後だけ（feature `hot-reload` のビルドでは、
            // `vkQueueSubmit` より前に投入の分へ付け替え、差し替えの後もこの投入の完了まで持つ。ほかのビルドでは device の
            // `Drop` まで持つ）。
            unsafe {
                device.cmd_bind_pipeline(
                    command_buffer,
                    vk::PipelineBindPoint::COMPUTE,
                    target.pipeline,
                )
            };
            let sets = [target.set];
            // SAFETY: `command_buffer` の状態と外部同期は上の束縛と同じ。`target.layout` と `target.set` は束縛した
            // パイプラインと同じ鍵の 1 件の中身の値（差し替えの前後の値は混ざらない）で、set 0 に 1 つだけ渡し、動的な
            // offset は無い。セットは投入の前に書き終え、
            // この投入が終わるまで書き換えない（`DescriptorSets::take` は終わっていない投入のセットを渡さない）。
            // 配列は呼び出しの間だけ生きる局所の値。
            unsafe {
                device.cmd_bind_descriptor_sets(
                    command_buffer,
                    vk::PipelineBindPoint::COMPUTE,
                    target.layout,
                    0,
                    &sets,
                    &[],
                )
            };
            if constants.len > 0 {
                // 長さは配列以下なので全体へは落ちない。落ちても layout の範囲の中。
                let bytes = constants
                    .bytes
                    .get(..constants.len)
                    .unwrap_or(&constants.bytes);
                // SAFETY: `command_buffer` の状態と外部同期は上の束縛と同じ。`target.layout` は compute の段の
                // offset 0 から 128 バイトの範囲を持ち、`bytes` は長さが 4 の倍数で 1 以上 128 以下
                // （記録の時点の定数の照らし）。
                unsafe {
                    device.cmd_push_constants(
                        command_buffer,
                        target.layout,
                        vk::ShaderStageFlags::COMPUTE,
                        0,
                        bytes,
                    )
                };
            }
            let [x, y, z] = dims;
            // SAFETY: `command_buffer` の状態と外部同期は上の束縛と同じで、パイプライン・セットは束縛した。グループの数は
            // 軸ごとに 1 以上で `maxComputeWorkGroupCount` 以下（記録の時点の照らし）。カーネルが使う番号の記述子と定数は
            // 全部書いてある（記録の時点の `check_kernel_facts`）。指すバッファは、この投入が終わるまで解放も使い回しも
            // しない（投入の後に使った投入として登録する）。カーネルは束縛の外に触れない。自分で長さを照らす行か、
            // `required_bytes` の行か、`access` の行で、後の 2 つは記録の時点に `offset` より後ろの長さを要る長さか
            // 範囲の終わり以上と照らし、記述子の `range` は同じ `buffer_id` の同じ長さから作る（`access` の行は範囲の
            // 終わりまでで、行の範囲の関数はカーネルの読み書きを全部含む）。書き込みの競合は、
            // 呼び出しどうしでは `write_axes` の照らしが防ぐ。番号どうしでは、`access` の有る行は書く範囲がほかの範囲と
            // 重ならないことの照らし（語の列は storage buffer の変数に `Aliased` を持つ）、`access` が無く `write_axes` が
            // `Unchecked` でない行は番号のバッファが互いに別であることの照らしが防ぐ。`access` が無い `Unchecked` の行は番号が 1 つ以下で
            // （`rows_without_a_write_axis_check_bind_at_most_one_buffer` が固定する）、番号どうしの組が無い。
            unsafe { device.cmd_dispatch(command_buffer, x, y, z) };
        }
        TransferCommand::TransferBarrier | TransferCommand::HostBarrier => {
            let (src_stage, dst_stage, src_access, dst_access) =
                barrier_masks(matches!(command, TransferCommand::HostBarrier));
            let barriers = [vk::MemoryBarrier::default()
                .src_access_mask(src_access)
                .dst_access_mask(dst_access)];
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。全体のメモリバリアを 1 つだけ渡し、配列は呼び出しの間だけ生きる局所の値。段と access の組は
            // `barrier_masks` の 2 通りで、access はそれぞれの段で起きる種類だけ（TRANSFER の段に TRANSFER の読み書き、
            // COMPUTE_SHADER の段に SHADER の読み書き、HOST の段に HOST の読み書き）。COMPUTE_SHADER の段は、
            // `COMPUTE` を持つ queue family で使える。
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    src_stage,
                    dst_stage,
                    vk::DependencyFlags::empty(),
                    &barriers,
                    &[],
                    &[],
                );
            }
        }
        TransferCommand::Copy {
            src,
            src_offset,
            dst,
            dst_offset,
            size,
        } => {
            let regions = [vk::BufferCopy::default()
                .src_offset(src_offset)
                .dst_offset(dst_offset)
                .size(size)];
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer。`src` と `dst` はこの device のバッファの表の生きている別々のバッファで（記録の時点で同じ
            // バッファを拒み、投入の時点で表に照らし直した）、描画先からの写しの `src` だけは、この投入のために写しのバイト数
            // ちょうどで作り、投入が終わるまで破棄しない、表に無い中間のバッファ（`target_copy::StagingBuffers`）。
            // どちらも `TRANSFER_SRC | TRANSFER_DST` で作りメモリを結び付けた。
            // バッファごとに別の `VkDeviceMemory` を確保して offset 0 で結び付けるので、元と先の領域は重ならない。領域は 1 つで、長さは 1 以上、範囲は
            // 投入の時点に表の長さで照らし直した。投入が終わるまで、`free` は解放もゼロ化も保留し、`upload` は拒み、
            // `download_blocking` と `download_async` は完了を確かめるまで読まないので、GPU の読み書きの間に host が同じ領域に
            // 触らず、資源も破棄されない。配列は呼び出しの間だけ生きる局所の値。
            unsafe { device.cmd_copy_buffer(command_buffer, src, dst, &regions) };
        }
        #[cfg(feature = "graphics")]
        TransferCommand::CopyTarget {
            target,
            dst,
            dst_offset,
        } => {
            let regions = [target_copy::copy_region(target, dst_offset)];
            // SAFETY: `command_buffer` の状態と外部同期は上の `cmd_copy_buffer` と同じで、render pass の外。queue family は
            // `COMPUTE` と `GRAPHICS` を持つ（描画先を作れるのは `Profile::Graphics` の device だけ）。`target.image` は、投入の
            // 時点に照らし直した描画先の表の生きている色の image で、1 mip・1 層・1 サンプル、`TRANSFER_SRC` の用途で作った。
            // layout は `TRANSFER_SRC_OPTIMAL`: 描画先を書く投入は最後のバリアでこの layout へ移し、書いた投入が無いか失敗した
            // 描画先は、この投入の先頭の `record_zero_fills` が同じ layout で終える（`TargetContents::needs_fill`）。`dst` は、
            // `TRANSFER_DST` で作りメモリを結び付けた、表の生きているバッファか中間のバッファ。領域は 1 つで image の全体、
            // `dst_offset` は 1 画素のバイト数の倍数（`TargetCopyRecord::staged` が分ける。中間のバッファでは 0）、書く範囲は
            // `dst` の長さに収まる（投入の時点の照らし。中間のバッファは写しのバイト数ちょうど）。先の書き込みとは直前の転送どうしの
            // バリアで同期する。image と `dst` は、この投入が終わるまで解放しない。配列は呼び出しの間だけ生きる局所の値。
            unsafe {
                device.cmd_copy_image_to_buffer(
                    command_buffer,
                    target.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    dst,
                    &regions,
                )
            };
        }
        TransferCommand::Fill {
            buffer,
            offset,
            size,
        } => {
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer。`buffer` は
            // この device のバッファの表の生きているバッファで、`TRANSFER_DST` で作りメモリを結び付けた。offset と長さは
            // 4 の倍数で（記録の時点の整列の照らし）、長さは 1 以上、範囲は投入の時点に表の長さで照らし直した。投入が
            // 終わるまでの host の読み書きと資源の破棄は、`cmd_copy_buffer` と同じく保留と拒否で起きない。
            unsafe { device.cmd_fill_buffer(command_buffer, buffer, offset, size, 0) };
        }
        TransferCommand::QueryBarrier => {
            let (src_stage, dst_stage, src_access, dst_access) = query::head_barrier_masks();
            let barriers = [vk::MemoryBarrier::default()
                .src_access_mask(src_access)
                .dst_access_mask(dst_access)];
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。全体のメモリバリアを 1 つだけ渡し、配列は呼び出しの間だけ生きる局所の値。
            // 段は `ALL_COMMANDS`、access は `MEMORY_*` で、どの段でも使える組。
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    src_stage,
                    dst_stage,
                    vk::DependencyFlags::empty(),
                    &barriers,
                    &[],
                    &[],
                );
            }
        }
        TransferCommand::ResetQueries { pool, first, count } => {
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。`pool` はこの device の問合せの組の表の生きている組で、投入の時点に
            // 表に照らし直し、同じ錠の中で使った投入を足すので、その投入の回収まで破棄されない。
            // `first + count` は組の個数以下（添字は記録の時点に個数で照らし、全範囲は個数そのもの）。
            unsafe { device.cmd_reset_query_pool(command_buffer, pool, first, count) };
        }
        TransferCommand::WriteTimestamp { pool, index } => {
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。`pool` は `TIMESTAMP` の種類の生きている組で（`ResetQueries` と同じ根拠）、
            // `index` は個数より小さい。この命令の直前にその添字をリセットするので問合せは unavailable で、段は
            // `BOTTOM_OF_PIPE`。使う queue family の有効なビット数が 0 の device では、記録の時点で拒む。
            unsafe {
                device.cmd_write_timestamp(
                    command_buffer,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    pool,
                    index,
                )
            };
        }
        TransferCommand::ResolveBarrier => {
            let (src_stage, dst_stage, src_access, dst_access) = query::resolve_barrier_masks();
            let barriers = [vk::MemoryBarrier::default()
                .src_access_mask(src_access)
                .dst_access_mask(dst_access)];
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。全体のメモリバリアを 1 つだけ渡し、配列は呼び出しの間だけ生きる局所の値。
            // 段と access の組は `resolve_barrier_masks` で、先の段 `TRANSFER` で起きる種類の access だけ。
            unsafe {
                device.cmd_pipeline_barrier(
                    command_buffer,
                    src_stage,
                    dst_stage,
                    vk::DependencyFlags::empty(),
                    &barriers,
                    &[],
                    &[],
                );
            }
        }
        TransferCommand::CopyQueryResults {
            pool,
            first,
            count,
            dst,
            dst_offset,
        } => {
            // SAFETY: 呼ぶのはバッファの表と投入済みの表の両方の錠を握った `submit_recorded` の中だけで、command pool と
            // `command_buffer` の外部同期はその錠が担う。`command_buffer` はその錠の中で `begin` した recording 状態の
            // command buffer で、render pass の外。`pool` は生きている `TIMESTAMP` の組で、投入の時点に表に照らし直し、
            // 同じ錠の中で使った投入を足すので回収まで破棄されない。`first + count` は個数以下（記録の時点に
            // `validate_query_resolve` で照らし、個数は変わらない）で、範囲の問合せは初めて使う組の全範囲のリセットで
            // uninitialized でない。`dst` は表の生きているバッファで `TRANSFER_DST` で作り、`dst_offset` は 256 の倍数、
            // 範囲は投入の時点に表の長さで照らし直した。間隔は 8、旗は `TYPE_64` だけで待たない。投入が終わるまでと確かめるまで、
            // ホストの読み書きはこの領域に届かず（書き込みは拒み、読み出しは拒むか完了を待つ）、`free` は手放しを遅らせる。
            unsafe {
                device.cmd_copy_query_pool_results(
                    command_buffer,
                    pool,
                    first,
                    count,
                    dst,
                    dst_offset,
                    query::copy_query_results_stride(),
                    query::copy_query_results_flags(),
                )
            };
        }
    }
}

/// 終わっていない投入が使うバッファを拒む文言。
const IN_USE: &str = "buffer is in use by an unfinished submission";

/// `upload` の宛先を、記録した用途・使用中・範囲の順に照らす。device に触らない。
///
/// 使用中の判定 `in_use` は、用途を通ったときにだけ 1 度呼ぶ。使用中は `InvalidArgument` で、範囲は `access_range` で照らす。
fn host_access_range(
    op: &'static str,
    role: UsageRole,
    recorded: BufferUsage,
    in_use: impl FnOnce() -> bool,
    entry_len: u64,
    offset: u64,
    len: u64,
) -> Result<(usize, usize), ContractError> {
    check_transfer_usage(op, recorded, role)?;
    if in_use() {
        return Err(ContractError::InvalidArgument(IN_USE.into()));
    }
    access_range(op, role, recorded, entry_len, offset, len)
}

/// 門の積んでから開けるまでの上限。投入が門を待つと、この時間が経った時点で見張りのスレッドが開ける。
#[cfg(feature = "fault-injection")]
const GATE_EXPIRY: Duration = Duration::from_millis(500);

/// 門を張れる device か。variant が 0、実効の版が 1.2 以上、timeline semaphore の機能がある、のすべてで `true`。
#[cfg(feature = "fault-injection")]
fn gate_available(effective_version: u32, timeline_semaphore: bool) -> bool {
    let (variant, major, minor, _) = version_parts(effective_version);
    variant == 0 && (major, minor) >= (1, 2) && timeline_semaphore
}

/// 門の値の状態。device に触らず、timeline semaphore へ渡す値の進み方だけを持つ。
///
/// 値は 1 から始まり、積んだ投入ごとに 1 ずつ進む。門を持つ `GateInner` の錠の中でだけ変える。
#[cfg(feature = "fault-injection")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct GateValues {
    /// 次に成功する投入が門を待つか。
    armed: bool,
    /// 投入に割り当てた最大の値。
    issued: u64,
    /// semaphore を signal した最大の値。下げない。
    opened: u64,
}

#[cfg(feature = "fault-injection")]
impl GateValues {
    /// 門を仕込む。仕込んでいても何もしない。
    fn arm(&mut self) {
        self.armed = true;
    }

    /// 次の投入が待つ値。仕込みがなければ `Ok(None)`、値が尽きたら `Err(())`。仕込みは外さない。
    fn next_wait(&self) -> Result<Option<u64>, ()> {
        if !self.armed {
            return Ok(None);
        }
        self.issued.checked_add(1).map(Some).ok_or(())
    }

    /// 値で投入が積めたとして、仕込みを外す。
    fn issue(&mut self, value: u64) {
        self.armed = false;
        self.issued = value;
    }

    /// 値で投入が積めなかったとして、仕込みを残したまま値だけ使い切る。
    fn skip(&mut self, value: u64) {
        self.issued = value;
    }

    /// 仕込みを外し、開けていない値があれば、積んだ最大の値を返す。
    fn open_all(&mut self) -> Option<u64> {
        self.armed = false;
        (self.issued > self.opened).then_some(self.issued)
    }

    /// 値の門が閉じたままなら、その値を返す。
    fn expire(&self, value: u64) -> Option<u64> {
        (value > self.opened).then_some(value)
    }

    /// 値まで signal したことを記録する。下げない。
    fn opened(&mut self, value: u64) {
        self.opened = self.opened.max(value);
    }
}

/// 門の錠の中身。値の状態と、門の timeline semaphore とそれを作った device。
///
/// semaphore と device は最初の `arm_gate` で入り、`VulkanDevice` の `Drop` が錠の中で外す。
/// 見張りのスレッドも `VulkanDevice` も、錠を握っている間だけ触る。
#[cfg(feature = "fault-injection")]
#[derive(Default)]
struct GateInner {
    values: GateValues,
    semaphore: Option<vk::Semaphore>,
    device: Option<ash::Device>,
    /// 見張りのスレッドが再試行しても開けられなかったときの最後の失敗。残っている間は門の操作が `BackendFailure` を返す。
    expiry_failure: Option<vk::Result>,
}

/// 門を自動で開ける見張りの試行の上限。
#[cfg(feature = "fault-injection")]
const GATE_EXPIRY_ATTEMPTS: u32 = 3;

/// 見張りの再試行の間隔。
#[cfg(feature = "fault-injection")]
const GATE_EXPIRY_RETRY_INTERVAL: Duration = Duration::from_millis(20);

/// `attempt` を成功するまで `attempts` 回まで呼び、最後の結果を返す。間に `pause` を挟む。
#[cfg(feature = "fault-injection")]
fn retry_gate_signal(
    attempts: u32,
    mut attempt: impl FnMut() -> Result<(), vk::Result>,
    mut pause: impl FnMut(),
) -> Result<(), vk::Result> {
    let mut result = Ok(());
    for n in 0..attempts {
        if n > 0 {
            pause();
        }
        result = attempt();
        if result.is_ok() {
            break;
        }
    }
    result
}

/// 値まで門の semaphore を CPU から signal し、できたら開けた値を記録する。
///
/// semaphore と device がそろっていなければ何もせず `Ok`。`vkSignalSemaphore` を呼ぶのはここだけで、
/// 呼び出し側は門の錠を握っている。
#[cfg(feature = "fault-injection")]
fn signal_gate(inner: &mut GateInner, value: u64) -> Result<(), vk::Result> {
    let (Some(semaphore), Some(device)) = (inner.semaphore, inner.device.as_ref()) else {
        return Ok(());
    };
    let info = vk::SemaphoreSignalInfo::default()
        .semaphore(semaphore)
        .value(value);
    // SAFETY: `semaphore` は同じ device から timeline の型で作ったもので、`Drop` が門の錠の中で外すまで破棄しない。
    // `device` も同じ錠の中で外すまで生きている。呼び出し側は `values.expire`・`values.open_all` が返した値、つまり
    // signal した最大の値より大きい値だけを渡し、この semaphore に GPU の signal の操作は積まないので、
    // 今の値より大きい条件を満たす。呼び出しは門の錠を握っている間だけで、`info` は呼び出しの間だけ生きる局所の値。
    unsafe { device.signal_semaphore(&info) }?;
    inner.values.opened(value);
    Ok(())
}

/// 見張りが残した失敗があれば `op` の名前の `BackendFailure` にする。
#[cfg(feature = "fault-injection")]
fn gate_expiry_failure(inner: &GateInner, op: &'static str) -> Result<(), ContractError> {
    match inner.expiry_failure {
        Some(e) => Err(ContractError::BackendFailure {
            op,
            backend: BACKEND,
            detail: format!("gate expiry signal_semaphore: {e:?}"),
        }),
        None => Ok(()),
    }
}

/// 積んでから `GATE_EXPIRY` 経つと値の門を開けるスレッドを起こす。
///
/// スレッドは眠った後、門の錠だけを取る。開ける失敗は有限回再試行し、それでも失敗なら門の錠の中に残して
/// 以降の門の操作（`arm_gate`・`open_gate`・投入）が `BackendFailure` で知らせる。起こせなければ `call` の名前の `BackendFailure`。
#[cfg(feature = "fault-injection")]
fn spawn_gate_expiry(
    gate: &Arc<Mutex<GateInner>>,
    value: u64,
    call: &'static str,
) -> Result<(), ContractError> {
    let gate = Arc::clone(gate);
    std::thread::Builder::new()
        .name("vulkan-gate-expiry".into())
        .spawn(move || {
            std::thread::sleep(GATE_EXPIRY);
            let mut inner = gate.lock().unwrap_or_else(PoisonError::into_inner);
            if inner.values.expire(value).is_some() {
                let result = retry_gate_signal(
                    GATE_EXPIRY_ATTEMPTS,
                    || signal_gate(&mut inner, value),
                    || std::thread::sleep(GATE_EXPIRY_RETRY_INTERVAL),
                );
                if let Err(e) = result {
                    inner.expiry_failure = Some(e);
                }
            }
        })
        .map(|_| ())
        .map_err(|e| ContractError::BackendFailure {
            op: call,
            backend: BACKEND,
            detail: format!("gate expiry thread could not start: {e}"),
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
    /// ローダ。`leak` のとき `Drop` が `forget` で手放し、漏らした instance・device が指すライブラリを残す。
    _entry: Option<ash::Entry>,
    /// true なら `Drop` は何も破棄せず、command pool・device・instance を漏らす。
    ///
    /// queue の仕事の完了を確かめられなかったとき、`VulkanDevice` の `Drop` が立てる。
    leak: bool,
}

impl Drop for Native {
    fn drop(&mut self) {
        if self.leak {
            // 完了を確認できていない投入が残る可能性があり、pool の破棄は command buffer を解放し、
            // device の破棄は queue の仕事の完了を前提にするので、親も含めて破棄しない（漏らす）。
            // 漏らした instance・device が指すローダもアンロードしないよう、`_entry` を落とさず手放す。
            std::mem::forget(self._entry.take());
            return;
        }
        let pool_owner = self.device.clone();
        release_in_order(
            self.command_pool.take(),
            self.device.take(),
            self.instance.clone(),
            |pool| {
                if let Some(device) = &pool_owner {
                    // SAFETY: `pool` はこの型が `device` から作った command pool で、`take` で外した
                    // 1 回だけ破棄する。`device` は次の段で破棄するので、この時点で生きている。
                    // pool から確保した command buffer は、`VulkanDevice` の `Drop` が queue の仕事を待ってから
                    // 全部解放した後なので、残っていない。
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

/// 投入済みの表の 1 件の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupState {
    Pending,
    Completed,
    Failed,
}

/// `get_fence_status` の結果を表の 1 件の状態に分類する。device に触らない純関数。
/// `Ok(true)` は完了、`Ok(false)` は未完了、`ERROR_DEVICE_LOST` だけが失敗で、ほかの失敗は未完了として残す。
fn group_state_of(status: Result<bool, vk::Result>) -> GroupState {
    match status {
        Ok(true) => GroupState::Completed,
        Ok(false) => GroupState::Pending,
        Err(vk::Result::ERROR_DEVICE_LOST) => GroupState::Failed,
        Err(_) => GroupState::Pending,
    }
}

/// 1 回の投入の資源。fence と、その投入に積んだ command buffer。
///
/// `vk` のハンドルは `Copy` で `Drop` を持たないので、解放は必ず `release_submitted` を通す。
struct Submitted {
    fence: vk::Fence,
    command_buffers: Vec<vk::CommandBuffer>,
    /// `vkQueueSubmit` が、キューに入らなかったと言えない失敗を返したときの値。呼び出し側は、記録が触った資源へ
    /// 番号を付けた後に `Submissions::confirm_queued` で外し、番号を待避させてこの値を返す。
    refused: Option<ContractError>,
}

/// `vkQueueSubmit` の失敗のうち、投入が何にも影響していないと言えるものか。device に触らない純関数。
///
/// Vulkan の仕様が、記録が参照する資源と同期の物に影響が無いことを保証するのは、メモリ不足の 2 つだけ。command buffer の状態と
/// fence は名指ししていないので、この 2 つでは投入が積まれないという前提に立つ。`VK_ERROR_DEVICE_LOST` は、command buffer が
/// pending か・資源が使用中かの判定では `VK_SUCCESS` と同じに扱う。ほかの失敗には保証が無い。
fn submit_had_no_effect(code: vk::Result) -> bool {
    matches!(
        code,
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY
    )
}

/// `vkQueueSubmit` の結果から、投入の資源 `group` をその場で手放すか、持ち続けるかを決める。device に触らない。
///
/// 影響が無いと言える失敗（`submit_had_no_effect`）だけは、`release` で手放して `Err`。ほかの失敗は GPU の仕事が資源を
/// 使っている可能性があるので、手放さずに `refuse` で失敗の値を付けて、積めた投入と同じ `Ok` で返す。
fn after_queue_submit<G>(
    queued: Result<(), vk::Result>,
    mut group: G,
    fail: impl FnOnce(vk::Result) -> ContractError,
    release: impl FnOnce(G),
    refuse: impl FnOnce(&mut G, ContractError),
) -> Result<G, ContractError> {
    let Err(code) = queued else {
        return Ok(group);
    };
    let error = fail(code);
    if submit_had_no_effect(code) {
        release(group);
        return Err(error);
    }
    refuse(&mut group, error);
    Ok(group)
}

/// 投入済みの表。通し番号は device ごとに 1 から払い出す。
///
/// `G` は 1 回の投入の資源を表す値で、本物では `Submitted`、試験では偽の値。回収されるまで保持する。
struct Submissions<G> {
    /// 次に払い出す通し番号。
    next_sequence: u64,
    /// 通し番号から投入の資源への表。
    pending: BTreeMap<u64, G>,
    /// この番号以下は回収済み。初期値は 0。
    watermark: u64,
    /// 失敗として回収した通し番号。
    failed: BTreeSet<u64>,
    /// 完了を確かめられない通し番号と、その呼び出しが返した値。`wait_blocking` の待ちが失敗した番号と、`vkQueueSubmit` が
    /// 積まれていないと言えない失敗を返した番号（`confirm_queued`）。
    wait_failures: BTreeMap<u64, ContractError>,
    /// 印の付いた番号の資源。`pending` から移し、回収がその投入自身の fence の完了を確かめたものから手放す。
    /// 残ったもの（未完了・状態の取得の失敗・device のロスト）は `Drop` が `pending` に戻してから解放する。
    held: BTreeMap<u64, G>,
}

impl<G> Submissions<G> {
    /// 何も投入していない表。
    fn new() -> Self {
        Self {
            next_sequence: 1,
            pending: BTreeMap::new(),
            watermark: 0,
            failed: BTreeSet::new(),
            wait_failures: BTreeMap::new(),
            held: BTreeMap::new(),
        }
    }

    /// `make` が成功したときだけ通し番号を払い出して表に入れる。
    ///
    /// 番号が尽きていれば `make` を呼ばずに `BackendFailure`。`make` の失敗は番号を消費しない。
    fn issue(
        &mut self,
        make: impl FnOnce() -> Result<G, ContractError>,
    ) -> Result<u64, ContractError> {
        let sequence = self.next_sequence;
        let next = sequence
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: "submission sequence space is exhausted".into(),
            })?;
        let group = make()?;
        self.pending.insert(sequence, group);
        self.next_sequence = next;
        Ok(sequence)
    }

    /// 通し番号の昇順に見て、先頭が未完了なら止め、完了・失敗なら表から外して `release` に渡す。
    ///
    /// 外した番号まで `watermark` を進め、失敗は番号を `failed` に移す。印の付いた番号は `held` にあって表に無いので、
    /// `watermark` はその番号を越えて進む。
    ///
    /// `held` は番号の順に関係なく 1 件ずつ照らし、完了のものだけを外して `release` に渡す。未完了と失敗は残す。
    /// 照らし終えた後に `keep_held` を 1 回読み、真（device のロストを知っている）なら `held` は 1 件も外さない。
    /// この回収の照らしが観測したロストも拾う。印（`wait_failures`）・`watermark`・`failed` は変えない。
    fn reclaim(
        &mut self,
        classify: impl Fn(&G) -> GroupState,
        mut release: impl FnMut(G),
        keep_held: impl FnOnce() -> bool,
    ) {
        while let Some(entry) = self.pending.first_entry() {
            let sequence = *entry.key();
            let state = classify(entry.get());
            if state == GroupState::Pending {
                break;
            }
            if state == GroupState::Failed {
                self.failed.insert(sequence);
            }
            self.watermark = sequence;
            release(entry.remove());
        }
        let completed: Vec<u64> = self
            .held
            .iter()
            .filter(|(_, group)| classify(group) == GroupState::Completed)
            .map(|(&sequence, _)| sequence)
            .collect();
        if keep_held() {
            return;
        }
        for sequence in completed {
            if let Some(group) = self.held.remove(&sequence) {
                release(group);
            }
        }
    }

    /// 通し番号の完了の状態を答える。呼ぶ前に `reclaim` しておく。
    ///
    /// 待ちか投入の失敗の印の番号は、`watermark` 以下でも `Lost`（`watermark` より先に照らす）。表にある番号は
    /// `classify` の値、`watermark` 以下で失敗でないものは `Complete`。失敗として回収した番号・0・払い出していない番号・
    /// どれにも当たらない番号は `Lost`。
    fn state_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> CompletionState {
        if self.wait_failures.contains_key(&sequence) {
            return CompletionState::Lost;
        }
        if let Some(group) = self.pending.get(&sequence) {
            return match classify(group) {
                GroupState::Pending => CompletionState::Pending,
                GroupState::Completed => CompletionState::Complete,
                GroupState::Failed => CompletionState::Lost,
            };
        }
        if sequence == 0 || sequence >= self.next_sequence || self.failed.contains(&sequence) {
            return CompletionState::Lost;
        }
        if sequence <= self.watermark {
            CompletionState::Complete
        } else {
            CompletionState::Lost
        }
    }

    /// 通し番号の投入の状態を、パイプラインの中身を破棄してよいかの判定に答える。
    ///
    /// 表と待避のどちらかにあれば `Pending`、失敗として回収した番号は `Lost`、払い出していない番号（0 を含む）は `Unknown`。
    /// 残りは `Complete`。番号が表と待避から外れるのは、その投入自身の fence の完了を `reclaim` が確かめたときか、`failed` に
    /// 移すときだけなので、残りの全部は完了を確かめてある。`watermark` は待避した番号を越えて進み、`state_of` は手放した後も
    /// 印の値を返すので、どちらも使わない。表を手放す `Drop` の途中では呼ばない。
    #[cfg(feature = "hot-reload")]
    fn artifact_state(&self, sequence: u64) -> CompletionStateEx {
        if self.is_unfinished(sequence) {
            CompletionStateEx::Pending
        } else if self.failed.contains(&sequence) {
            CompletionStateEx::Lost
        } else if sequence == 0 || sequence >= self.next_sequence {
            CompletionStateEx::Unknown
        } else {
            CompletionStateEx::Complete
        }
    }

    /// 通し番号の投入が使用中か（終わりを確かめていないか）。呼ぶ前に `reclaim` しておく。
    ///
    /// 表に残る番号（回収が先頭で止まった後ろの完了したものを含む）と、待避した資源の残る番号は真。回収済み・失敗として
    /// 回収した番号と、待避した後に完了を確かめて手放した番号は偽。
    fn is_unfinished(&self, sequence: u64) -> bool {
        self.pending.contains_key(&sequence) || self.held.contains_key(&sequence)
    }

    /// 待ちか投入の失敗の印の番号か。資源を手放した後も真のまま。
    fn has_wait_failure(&self, sequence: u64) -> bool {
        self.wait_failures.contains_key(&sequence)
    }

    /// バッファが使った投入の番号を覚えておくか。使用中の番号と、待ちか投入の失敗の印の番号（後の読み出しが値を決めるのに使う）。
    fn is_remembered(&self, sequence: u64) -> bool {
        self.is_unfinished(sequence) || self.has_wait_failure(sequence)
    }

    /// device 全体の照らし（`poll_device`・`wait_device`）が見る通し番号を昇順で返す。表に残る番号と、待ちか投入の
    /// 失敗の印の番号。後のものは資源を手放した後も残り、`state_of` は `Lost`、`wait_step` は印の値を返す。
    fn unfinished_sequences(&self) -> Vec<u64> {
        let all: BTreeSet<u64> = self
            .pending
            .keys()
            .chain(self.wait_failures.keys())
            .copied()
            .collect();
        all.into_iter().collect()
    }

    /// 印の付いた番号の資源を表に戻す。`Drop` が、表の資源と同じ待ちと解放に載せるために最初に呼ぶ。
    fn restore_held(&mut self) {
        let held = std::mem::take(&mut self.held);
        self.pending.extend(held);
    }

    /// 完了を確かめられない番号に印を付ける。印を付けた番号には、最初に付けた値を持ち続ける。
    ///
    /// その番号の資源は表から `held` に移し、その投入自身の fence の完了を `reclaim` が確かめるまで手放さない。
    /// 後ろの番号の回収は続く。
    fn mark_wait_failure(&mut self, sequence: u64, error: ContractError) {
        if let Some(group) = self.pending.remove(&sequence) {
            self.held.insert(sequence, group);
        }
        self.wait_failures.entry(sequence).or_insert(error);
    }

    /// 投入が積めていれば番号を返す。`refusal` が失敗の値を返せば、番号に印を付けて資源を待避させ、その値を返す。
    ///
    /// 呼ぶのは、その投入の記録が触った資源の全部に番号を付けた後。番号は使い切るので、GPU の仕事が使っているかもしれない
    /// 資源は、その投入自身の fence の完了を確かめるまで使用中と答える。
    fn confirm_queued(
        &mut self,
        sequence: u64,
        refusal: impl FnOnce(&mut G) -> Option<ContractError>,
    ) -> Result<u64, ContractError> {
        match self.pending.get_mut(&sequence).and_then(refusal) {
            None => Ok(sequence),
            Some(error) => {
                self.mark_wait_failure(sequence, error.clone());
                Err(error)
            }
        }
    }
}

/// `wait_blocking` の待つ前の段。
impl<G> Submissions<G> {
    /// `wait_blocking` が待つ前に、通し番号から次の一歩を決める。呼ぶ前に `reclaim` しておく。表を変えない。
    ///
    /// 払い出していない番号（0 を含む）は `Unissued`、待ちか投入の失敗の印の番号はその値（`watermark` 以下でも、`Done` より先に
    /// 照らす）、失敗の集合にある番号は `generation` の `DeviceLost`、表にあれば `Wait`、回収済みの他は `Done`。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn wait_step(&self, sequence: u64, generation: u64) -> WaitStep {
        if sequence == 0 || sequence >= self.next_sequence {
            return WaitStep::Unissued {
                last: self.next_sequence.saturating_sub(1),
            };
        }
        if let Some(error) = self.wait_failures.get(&sequence) {
            return WaitStep::Failed(error.clone());
        }
        if self.failed.contains(&sequence) {
            return WaitStep::Failed(ContractError::DeviceLost { generation });
        }
        if self.pending.contains_key(&sequence) {
            WaitStep::Wait
        } else {
            WaitStep::Done
        }
    }
}

/// `wait_blocking` が待つ前に投入済みの表から決める次の一歩。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum WaitStep {
    /// 投入の記録の無い番号。`last` は最後に払い出した番号（無ければ 0）。
    Unissued { last: u64 },
    /// 失敗した投入。値はそのまま返す。
    Failed(ContractError),
    /// 投入して回収済み。
    Done,
    /// 投入済みの表にあり、待つ。
    Wait,
}

/// `wait_blocking` の待ちの失敗。番号に印を付けるかを型で分ける。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum WaitFailure {
    /// 印を付けずに返す値（`Timeout`・`DeviceLost`・門の見張りが残した失敗）。
    Unmarked(ContractError),
    /// `vkWaitForFences` のほかの失敗。番号に印を付けてから返す。
    Marked(ContractError),
}

/// 投入の記録の無い番号に `wait_blocking` が返す値。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn unissued_wait_error(requested: u64, last: u64) -> ContractError {
    ContractError::InvalidArgument(format!(
        "wait_blocking: sequence {requested} was not returned by submit on this device (last returned: {last})"
    ))
}

/// `wait_blocking` の待つ前の照らし。順は、ロスト済み（`generation` の `DeviceLost`）、別 device の印（`DeviceMismatch`）、
/// 世代違いの印（印の世代の `DeviceLost`）。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn check_wait_token(
    lost: bool,
    token: &SubmitToken,
    device_id: u64,
    generation: u64,
) -> Result<(), ContractError> {
    if lost {
        return Err(ContractError::DeviceLost { generation });
    }
    check_token_owner(token, device_id, generation)
}

/// 待ち自身の `DeviceLost` の世代を、ロストへ移した後の世代に取り直す。device に触らない純関数。
///
/// `waited` は待つ前の世代、`current` は駆動がロストの印を確定した後の世代。待ちが見つけたロストは錠の中で決まるので、
/// `waited` を載せている。ほかの世代の `DeviceLost`（印の世代違い・待つ前にロストへ移した device）と、`Ok`・`Timeout`・
/// ほかの失敗は、後から見つけたロストで置き換えない。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn with_moved_generation(
    result: Result<(), ContractError>,
    waited: u64,
    current: u64,
) -> Result<(), ContractError> {
    match result {
        Err(ContractError::DeviceLost { generation }) if generation == waited => {
            Err(ContractError::DeviceLost {
                generation: current,
            })
        }
        other => other,
    }
}

/// `wait_blocking` の期限を `vkWaitForFences` の待ちの時間（ナノ秒）にする。`None` と、`u64` に収まらない期限は `u64::MAX`。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn wait_timeout_nanos(timeout: Option<std::time::Duration>) -> u64 {
    timeout.map_or(u64::MAX, |limit| {
        u64::try_from(limit.as_nanos()).unwrap_or(u64::MAX)
    })
}

/// `vkWaitForFences` の結果を `wait_blocking` の値にする。device に触らない純関数。
///
/// `TIMEOUT` は印なしの `Timeout`、`ERROR_DEVICE_LOST` は印なしの `generation` の `DeviceLost`、ほかの失敗は印を付ける
/// `wait_for_fences` の名前の `BackendFailure`。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn wait_fence_result(result: Result<(), vk::Result>, generation: u64) -> Result<(), WaitFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(vk::Result::TIMEOUT) => Err(WaitFailure::Unmarked(ContractError::Timeout)),
        Err(vk::Result::ERROR_DEVICE_LOST) => {
            Err(WaitFailure::Unmarked(ContractError::DeviceLost {
                generation,
            }))
        }
        Err(e) => Err(WaitFailure::Marked(ContractError::BackendFailure {
            op: "wait_for_fences",
            backend: BACKEND,
            detail: format!("{e:?}"),
        })),
    }
}

/// feature `fault-injection` のビルドの `wait_blocking` が、1 回の `vkWaitForFences` に渡す待ちの上限。
///
/// 小分けの前ごとの照らしは門の錠を取るので、門の見張りが signal の再試行の間に錠を握って眠っていると、その分だけ
/// 待たされ、`Timeout` が締め切りより遅れて返ることがある（遅れは見張りの再試行の間の有限の時間）。
#[cfg(any(
    test,
    all(feature = "native-blocking-wait", feature = "fault-injection")
))]
const WAIT_SLICE: std::time::Duration = std::time::Duration::from_millis(50);

/// 締め切りまでの残り（`None` は締め切りなし）から、次の 1 回の待ちの時間（ナノ秒）を決める。`slice` を超えない。
#[cfg(any(
    test,
    all(feature = "native-blocking-wait", feature = "fault-injection")
))]
fn wait_slice_nanos(remaining: Option<std::time::Duration>, slice: std::time::Duration) -> u64 {
    wait_timeout_nanos(Some(remaining.map_or(slice, |left| left.min(slice))))
}

/// 待ちを `slice` 以下の小分けで繰り返す。feature `fault-injection` のビルドの `wait_blocking` が使う。
///
/// 締め切りは最初の `now` に `timeout` を足した時点（`None` と足せない期限は締め切りなし）。小分けの前ごとに
/// `gate_failure` を呼び、`Err` ならその値を印なしで待たずに返す。`wait_once` の `TIMEOUT` は、その小分けが締め切りまで
/// 待ったときだけ印なしの `Timeout` にし、ほかは次の小分けへ進む。ほかの結果は `wait_fence_result` で写す。
#[cfg(any(
    test,
    all(feature = "native-blocking-wait", feature = "fault-injection")
))]
fn wait_in_slices(
    timeout: Option<std::time::Duration>,
    slice: std::time::Duration,
    generation: u64,
    mut gate_failure: impl FnMut() -> Result<(), ContractError>,
    mut wait_once: impl FnMut(u64) -> Result<(), vk::Result>,
    mut now: impl FnMut() -> std::time::Instant,
) -> Result<(), WaitFailure> {
    let deadline = timeout.and_then(|limit| now().checked_add(limit));
    loop {
        gate_failure().map_err(WaitFailure::Unmarked)?;
        let remaining = deadline.map(|end| end.saturating_duration_since(now()));
        match wait_once(wait_slice_nanos(remaining, slice)) {
            Err(vk::Result::TIMEOUT) if remaining.is_some_and(|left| left <= slice) => {
                return Err(WaitFailure::Unmarked(ContractError::Timeout));
            }
            Err(vk::Result::TIMEOUT) => {}
            other => return wait_fence_result(other, generation),
        }
    }
}

/// queue と投入済みの表。1 つの錠の中に置き、錠を握っている間だけ queue と command pool に触る。
struct QueueState {
    queue: vk::Queue,
    submissions: Submissions<Submitted>,
    /// `on_complete` で登録して、呼んでいない関数の表。
    registrations: Registrations,
}

/// 登録した完了の通知先。
type CompletionCallback = Box<dyn FnOnce(CompletionState) + Send>;

/// panic の中身。
type PanicPayload = Box<dyn std::any::Any + Send>;

/// 表から外した通知先と、その登録の世代と、渡す状態。
type Ready = (CompletionCallback, u64, CompletionState);

/// `on_complete` の 1 件の登録。
struct Registration {
    /// 登録した印の世代。
    generation: u64,
    /// 登録した印の通し番号。
    sequence: u64,
    callback: CompletionCallback,
}

/// 登録の表。投入済みの表と同じ錠の中に置き、`G` に依らない関数だけが触る。
#[derive(Default)]
struct Registrations(Vec<Registration>);

/// 登録の本体。終端なら表に積まず、通知先と渡す状態を返す。終わっていなければ表に積んで `None`。回収はしない。
///
/// 持ち主・世代が合わない印と、ロストした device は `Lost`。それ以外は `Submissions::state_of` の値で、
/// `Pending` だけを表に積む。
#[allow(clippy::too_many_arguments)]
fn register_or_settle<G>(
    subs: &Submissions<G>,
    regs: &mut Registrations,
    owner_ok: bool,
    lost: bool,
    generation: u64,
    sequence: u64,
    callback: CompletionCallback,
    classify: impl Fn(&G) -> GroupState,
) -> Option<(CompletionCallback, CompletionState)> {
    if !owner_ok || lost {
        return Some((callback, CompletionState::Lost));
    }
    match subs.state_of(sequence, classify) {
        CompletionState::Pending => {
            regs.0.push(Registration {
                generation,
                sequence,
                callback,
            });
            None
        }
        state => Some((callback, state)),
    }
}

/// 終端になった登録を表から外して返す。世代が今より古いものは `Lost`、同じものは `state_of` の値。`Pending` は表に残す。
fn take_ready<G>(
    subs: &Submissions<G>,
    regs: &mut Registrations,
    current_generation: u64,
    classify: impl Fn(&G) -> GroupState,
) -> Vec<Ready> {
    let mut ready = Vec::new();
    let mut kept = Vec::new();
    for entry in std::mem::take(&mut regs.0) {
        let state = if entry.generation < current_generation {
            CompletionState::Lost
        } else {
            subs.state_of(entry.sequence, &classify)
        };
        if state == CompletionState::Pending {
            kept.push(entry);
        } else {
            ready.push((entry.callback, entry.generation, state));
        }
    }
    regs.0 = kept;
    ready
}

/// 世代が今より古い登録を全部外して、`Lost` を付けて返す。
fn take_stale(regs: &mut Registrations, current_generation: u64) -> Vec<Ready> {
    let mut ready = Vec::new();
    let mut kept = Vec::new();
    for entry in std::mem::take(&mut regs.0) {
        if entry.generation < current_generation {
            ready.push((entry.callback, entry.generation, CompletionState::Lost));
        } else {
            kept.push(entry);
        }
    }
    regs.0 = kept;
    ready
}

/// 破棄の時に残る登録を全部外して返す。`settled` が偽なら全部 `Lost`。そうでなければ `take_ready` と同じ判定で、
/// `Pending` が残るものも `Lost`。
fn take_remaining<G>(
    subs: &Submissions<G>,
    regs: &mut Registrations,
    settled: bool,
    current_generation: u64,
    classify: impl Fn(&G) -> GroupState,
) -> Vec<Ready> {
    let mut ready = if settled {
        take_ready(subs, regs, current_generation, classify)
    } else {
        Vec::new()
    };
    ready.extend(
        std::mem::take(&mut regs.0)
            .into_iter()
            .map(|entry| (entry.callback, entry.generation, CompletionState::Lost)),
    );
    ready
}

/// ロストを観測していたら、外した通知先の状態を全部 `Lost` にする。通知先は呼ばない。
fn demote_if_lost(ready: Vec<Ready>, lost_observed: bool) -> Vec<Ready> {
    if !lost_observed {
        return ready;
    }
    ready
        .into_iter()
        .map(|(callback, generation, _)| (callback, generation, CompletionState::Lost))
        .collect()
}

/// 最初の panic の中身だけを残し、後のものは捨てる。
fn keep_first_panic(slot: &mut Option<PanicPayload>, payload: PanicPayload) {
    if slot.is_none() {
        *slot = Some(payload);
    } else {
        discard_panic(payload);
    }
}

/// 使わない panic の中身を捨てる。中身の破棄が panic しても、そこから巻き戻らない。
fn discard_panic(payload: PanicPayload) {
    if let Err(inner) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
        std::mem::forget(inner);
    }
}

/// 外した通知先を全部 1 回ずつ呼ぶ。1 つが panic しても残りを呼び切り、最初の panic の中身を返す。
///
/// 呼ぶ直前に `read_generation` で世代を読み直し、登録の世代より進んでいれば `Lost` を渡す。錠を放してから呼ぶこと。
fn run_callbacks(ready: Vec<Ready>, read_generation: impl Fn() -> u64) -> Option<PanicPayload> {
    let mut first_panic = None;
    for (callback, generation, state) in ready {
        let state = if generation < read_generation() {
            CompletionState::Lost
        } else {
            state
        };
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(state))) {
            if first_panic.is_none() {
                first_panic = Some(payload);
            } else {
                discard_panic(payload);
            }
        }
    }
    first_panic
}

/// 錠の中で `take` が外した通知先を、錠を放してから `run_callbacks` で呼ぶ。錠は poison されていても中身を使う。
fn drive_locked<T>(
    table: &Mutex<T>,
    take: impl FnOnce(&mut T) -> Vec<Ready>,
    read_generation: impl Fn() -> u64,
) -> Option<PanicPayload> {
    let ready = {
        let mut guard = table.lock().unwrap_or_else(PoisonError::into_inner);
        take(&mut guard)
    };
    run_callbacks(ready, read_generation)
}

/// 関数が戻る時に `F` を呼ぶ印。`F` が返した panic の中身は、ほかの panic で巻き戻している最中なら捨て、そうでなければ
/// 再送出する。錠の guard より先に作り、後に捨てられるようにする（宣言の逆順）。
struct OnReturn<F: FnMut() -> Option<PanicPayload>>(F);

impl<F: FnMut() -> Option<PanicPayload>> Drop for OnReturn<F> {
    fn drop(&mut self) {
        if let Some(payload) = (self.0)() {
            if std::thread::panicking() {
                discard_panic(payload);
            } else {
                resume_unwind(payload);
            }
        }
    }
}

/// 開いている記録先の識別子と、その記録先に積んだ記録の列。`CommandEncoder` の破棄の hook を兼ねる。
///
/// `create_encoder` が入れ、`submit` の `claim` と、投入されずに破棄されたときの `close` が外す。
#[derive(Default)]
struct OpenEncoders {
    ids: Mutex<BTreeMap<u64, Vec<TransferRecord>>>,
    /// もう投入されない記録先の控え。パイプラインの中身の回収が取り出す。
    #[cfg(feature = "hot-reload")]
    closed: crate::pipeline_artifacts::ClosedEncoders,
}

impl OpenEncoders {
    /// 表の錠を取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Vec<TransferRecord>>> {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 識別子を空の列で表に入れる。0 は入れない。
    fn open(&self, id: u64) {
        if id != 0 {
            self.lock().entry(id).or_default();
        }
    }

    /// 識別子が開いているか。
    fn is_open(&self, id: u64) -> bool {
        self.lock().contains_key(&id)
    }

    /// 開いている記録先の列の末尾に記録を足す。開いていなければ `InvalidArgument` で何も足さない。
    fn record(&self, id: u64, record: TransferRecord) -> Result<(), ContractError> {
        match self.lock().get_mut(&id) {
            Some(records) => {
                records.push(record);
                Ok(())
            }
            None => Err(ContractError::InvalidArgument(
                "encoder is not open on this device".into(),
            )),
        }
    }

    /// 開いている全部の記録先にある、鍵 `key` の中身の dispatch の件数。
    fn dispatch_count(&self, key: compute::RunKey) -> usize {
        self.lock()
            .values()
            .flatten()
            .filter(|record| matches!(record, TransferRecord::Dispatch(d) if d.pipeline == key))
            .count()
    }

    /// 渡された識別子が全部開いていれば表から外し、各記録先の列を渡された順に返す。
    ///
    /// 1 つでも無い（0 を含む）・重複していれば `InvalidArgument` で、表は変えない。
    fn claim(&self, ids: &[u64]) -> Result<Vec<Vec<TransferRecord>>, ContractError> {
        let mut open = self.lock();
        let mut seen = BTreeSet::new();
        for id in ids {
            if !open.contains_key(id) || !seen.insert(*id) {
                return Err(ContractError::InvalidArgument(
                    "encoder is not open on this device".into(),
                ));
            }
        }
        Ok(ids
            .iter()
            .map(|id| open.remove(id).unwrap_or_default())
            .collect())
    }
}

impl __BackendSharedEncoderCloser for OpenEncoders {
    /// 投入されずに破棄された記録先を集合から外す。無ければ何もしない。どのスレッドからも呼ばれる。
    ///
    /// feature `hot-reload` のビルドでは、外した識別子を控える。投入の口が先に取り出した識別子は、その口が控える。
    fn close(&self, id: u64) {
        let removed = self.lock().remove(&id);
        #[cfg(feature = "hot-reload")]
        if removed.is_some() {
            self.closed.note(&[id]);
        }
        #[cfg(not(feature = "hot-reload"))]
        drop(removed);
    }
}

/// パイプラインの記述子セットの上限の照らし。`count` は記録した dispatch と使用中のセットの合計を数える。
///
/// 上限に届いたときだけ `reclaim` を 1 回呼んで数え直し、届いたままなら `CapacityExceeded`。
fn check_set_limit<S>(
    state: &mut S,
    count: impl Fn(&S) -> usize,
    reclaim: impl FnOnce(&mut S),
) -> Result<(), ContractError> {
    let capacity = compute::DESC_SET_POOL_CAPACITY;
    let full = |used: usize| u32::try_from(used).map_or(true, |used| used >= capacity);
    if !full(count(state)) {
        return Ok(());
    }
    reclaim(state);
    if !full(count(state)) {
        return Ok(());
    }
    Err(set_limit_exceeded())
}

/// パイプラインの記述子セットの上限を超えたときの値。
fn set_limit_exceeded() -> ContractError {
    ContractError::CapacityExceeded {
        op: "dispatch_ex",
        backend: BACKEND,
        capacity: compute::DESC_SET_POOL_CAPACITY,
    }
}

/// 投入の時に dispatch の投入先を取れなかったときの値。
fn take_target_failure(error: compute::TakeTargetError, generation: u64) -> ContractError {
    match error {
        compute::TakeTargetError::UnknownPipeline => {
            ContractError::InvalidArgument("dispatch_ex: unknown pipeline".into())
        }
        compute::TakeTargetError::NoFreeSet => set_limit_exceeded(),
        compute::TakeTargetError::Allocation(result) => {
            submit_failure("allocate_descriptor_sets", result, generation)
        }
    }
}

/// 投入の部品の失敗の値。`VK_ERROR_DEVICE_LOST` は `DeviceLost { generation }`（device はロストへ移り、世代を取り直す）、
/// ほかは失敗した呼び出しの名前つきの `BackendFailure`。`request` の経路の `vk_failure` とは別。
fn submit_failure(call: &'static str, result: vk::Result, generation: u64) -> ContractError {
    if result == vk::Result::ERROR_DEVICE_LOST {
        ContractError::DeviceLost { generation }
    } else {
        ContractError::BackendFailure {
            op: call,
            backend: BACKEND,
            detail: format!("{result:?}"),
        }
    }
}

/// 空でない `wait` を、何も投入せずに `Unsupported` で拒む。
fn reject_wait(op: &'static str, wait: &[ImportedSemaphoreHandle]) -> Result<(), ContractError> {
    if wait.is_empty() {
        Ok(())
    } else {
        Err(unsupported(op))
    }
}

/// 印の持ち主を照らす。別 device の印は `DeviceMismatch`、世代違いの印は印の世代の `DeviceLost`。
fn check_token_owner(
    token: &SubmitToken,
    device_id: u64,
    generation: u64,
) -> Result<(), ContractError> {
    if token.__backend_device_id() != device_id {
        return Err(ContractError::DeviceMismatch);
    }
    if token.generation != generation {
        return Err(ContractError::DeviceLost {
            generation: token.generation,
        });
    }
    Ok(())
}

/// `submit_many` の記録先と device に触る前の検査。
///
/// 順は、`after` の各印の持ち主（`check_token_owner`）、空の列（`InvalidArgument`）、空でない `wait`（`Unsupported`）。
fn precheck_submit_many(
    command_count: usize,
    after: &[SubmitToken],
    wait: &[ImportedSemaphoreHandle],
    device_id: u64,
    generation: u64,
) -> Result<(), ContractError> {
    for token in after {
        check_token_owner(token, device_id, generation)?;
    }
    if command_count == 0 {
        return Err(ContractError::InvalidArgument(
            "submit_many requires at least one encoder".into(),
        ));
    }
    reject_wait("submit_many(wait)", wait)
}

/// 投入の資源を解放する。fence を破棄し、command buffer を pool へ返す。
///
/// 投入の部品の途中の失敗・回収・device の破棄の 3 か所が、この関数だけを通す。
fn release_submitted(device: &ash::Device, pool: vk::CommandPool, submitted: Submitted) {
    // SAFETY: `fence` と `command_buffers` はこの device と `pool` から作ったもので、呼び出し側が持ち主の値を
    // 消費して 1 回だけ渡す。呼び出し側は、`vkQueueSubmit` を呼ぶ前か、`vkQueueSubmit` が影響なしと言える失敗
    // （`submit_had_no_effect`）を返してキューに入らなかったこと、fence が signaled（または状態の取得が
    // `ERROR_DEVICE_LOST`）こと、または `device_wait_idle` で queue の仕事を待ち終えたことのどれかを確かめてから渡すので、
    // GPU の処理は使っていない。`ERROR_DEVICE_LOST` は、資源が使用中かの判定では成功と同じに扱う。状態の取得と待ちの
    // `ERROR_DEVICE_LOST` は終わった側、`vkQueueSubmit` の `ERROR_DEVICE_LOST` は積まれた側で、後者はここへ直に渡さない。
    // command buffer が読み書きするバッファはここでは解放しない（`free` の保留が持ち、回収の点で扱う）。`pool` を使う錠（投入済みの表の錠）か
    // `&mut self` を握って呼ぶので、command pool への外部同期は保たれる。null の fence は破棄せず、空の
    // command buffer の列は `free_command_buffers` に渡さない（個数は 1 以上が要る）。
    unsafe {
        if submitted.fence != vk::Fence::null() {
            device.destroy_fence(submitted.fence, None);
        }
        if !submitted.command_buffers.is_empty() {
            device.free_command_buffers(pool, &submitted.command_buffers);
        }
    }
}

/// Vulkan の device。非公開で、`DeviceProvider::request` が `Box<dyn Device>` にして返す。
struct VulkanDevice {
    id: u64,
    generation: AtomicU64,
    ownership: DeviceOwnership,
    adapter_name: String,
    /// 作成で読んだ物理 device の `driverVersion`。`pipeline_cache_key` が読む。
    driver_version: u32,
    limits: LimitsTable,
    /// 能力の判定の材料。`open_device` が返す device は、版が 1.1 未満でも常に `Some`（版の問合せの失敗は
    /// `request` が失敗を返す）。`None` は表の関数へ直に渡したときだけ現れ、表の行と表示先の鍵が `S0` になる。
    capabilities: Option<CapabilitySnapshot>,
    /// 1 組のスレッドの上限の 4 つ。
    workgroup_limits: WorkgroupLimits,
    /// instance の作成で `ApplicationInfo::api_version` に渡した値。試験が、渡した版を独立の期待値と照らすために持つ。
    #[cfg(test)]
    app_api_version: u32,
    /// `open_device` が選んだ物理 device。device の要る試験が、再列挙せずに同じ物理 device から性質を取り直すために持つ。
    #[cfg(test)]
    physical: vk::PhysicalDevice,
    /// `create_device` に `dynamicRendering` の構造体をつないだか。device の要る試験が読む。
    #[cfg(test)]
    dynamic_rendering: bool,
    /// 作成で有効にした組。device の要る試験が読む。
    #[cfg(all(test, feature = "vulkan-shader-arith"))]
    shader_arith: shader_arith::ShaderArithSelection,
    /// 試験のビルドだけにある確保の回数の計数（`test_native_allocation_calls` が読む）。製品のビルドには存在しない。
    #[cfg(test)]
    native_allocation_calls: AtomicU64,
    /// 試験のビルドだけにある、行き先が `Native` の項目を native の資源として手放した回数の計数。
    #[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
    native_destroy_calls: AtomicU64,
    /// バッファの確保と解放の累積。変えるのは、バッファの表の錠を持つ間だけ。
    counts: ResourceCounts,
    /// 1 回の `vkAllocateMemory` の上限。`open_device` が `limits` と一緒に捕捉する。
    max_memory_allocation_size: u64,
    /// 同時に生きる `VkDeviceMemory` の数の上限（`maxMemoryAllocationCount`）。`open_device` が捕捉する。
    max_memory_allocation_count: u32,
    /// 物理 device のメモリ型。`open_device` が 1 回だけ読み、`allocate` がメモリ型を選ぶ。
    memory_types: Vec<vk::MemoryType>,
    /// メモリのヒープの大きさ。添字は `VkMemoryType::heapIndex`。`memory_types` と一緒に読む。
    heap_sizes: Vec<u64>,
    /// ヒープの種類の旗。並びは `heap_sizes` と同じ。
    heap_kinds: Vec<HeapKinds>,
    /// 描画先の作成が読む捕捉。
    #[cfg(feature = "graphics")]
    graphics: graphics::TargetContext,
    /// テクスチャの作成が読む捕捉。
    texture: texture::TextureContext,
    /// 問合せの組が読む捕捉。
    query: query::QueryContext,
    /// 同時に生きるサンプラーの数の上限（`maxSamplerAllocationCount`）。`open_device` が捕捉する。
    max_sampler_allocation_count: u32,
    /// compute の 1 段に束縛できる storage buffer の数の上限。`open_device` が捕捉する。
    max_compute_storage_buffers: u32,
    /// 束縛の番号の上限（`maxPerSetDescriptors`）。`open_device` が捕捉し、読まなかったときは 0。
    max_per_set_descriptors: u32,
    /// storage buffer の `offset` が守る倍数（`minStorageBufferOffsetAlignment`）。`open_device` が捕捉する。
    min_storage_buffer_offset_alignment: u64,
    /// サンプラーの表。専用の錠で、バッファの表の錠と同時に持たない。
    samplers: Mutex<sampler::SamplerTable>,
    /// compute と描画のパイプラインの表。専用の錠。錠の順はバッファの表、投入済みの表、この表、開いている記録先。
    /// この錠を持ったまま、前の 2 つを取らない。
    pipelines: Mutex<compute::PipelineTable>,
    /// バッファの表と再利用の一覧（feature `graphics` のビルドでは描画先の表も）。`Drop` が `native` より先に全部を解放する。
    buffers: Mutex<Buffers>,
    /// queue と投入済みの表。queue と command pool に触るのはこの錠を握っている間だけ。
    submit: Mutex<QueueState>,
    /// 開いている記録先の集合。記録先の破棄の hook として記録先からも参照される。
    open: Arc<OpenEncoders>,
    /// 開いている描画の記録先の表。描画の記録先の破棄の hook として記録先からも参照される。
    /// 専用の錠で、ほかの表の錠と同時に持たない。
    #[cfg(feature = "graphics")]
    renders: Arc<render_encoder::OpenRenderEncoders>,
    /// ロストの状態。模擬のロストと実際のロストの検出が共に使う。
    lost: LostState,
    /// 検証の報告の受け口。登録を保持するだけで、この背後実装は報告を出さない。
    validation: ValidationReporter,
    /// 範囲の開始・口の登録・取り出しの部品。
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    /// ロストの印。下位の呼び出しが `VK_ERROR_DEVICE_LOST` を返したときに錠の中で立て、錠の外の `enter_observed_loss` が
    /// ロストへ移す。下ろさない。
    loss_seen: AtomicBool,
    /// 試験のビルドだけにある、下位の呼び出しの名前から差し込む結果コードへの表。
    #[cfg(test)]
    injected_results: Mutex<BTreeMap<&'static str, vk::Result>>,
    /// 試験のビルドだけにある、`get_fence_status` の差し込みを当てずに通す残りの回数。
    #[cfg(test)]
    fence_status_passes: std::sync::atomic::AtomicU32,
    /// 試験用の門（feature `fault-injection` のビルドだけ）。錠の順は投入の表、次にこの錠。
    #[cfg(feature = "fault-injection")]
    gate: Arc<Mutex<GateInner>>,
    /// 門を張れる device か。`open_device` が定める。
    #[cfg(feature = "fault-injection")]
    gate_available: bool,
    native: Native,
}

impl Drop for VulkanDevice {
    /// 投入済みの fence と command buffer を queue の仕事を待ってから解放し、続けて表に残るバッファ（`free` されなかったもの）・
    /// 描画先（feature `graphics` のビルド）・問合せの組・サンプラー・compute と描画のパイプラインの物・再利用の一覧のバッファを、
    /// `Native` が device を破棄する前に解放する。
    fn drop(&mut self) {
        // 待つ前に門を全部開け、門の semaphore と device を錠から外す。開けられなければ待たずに手放す。
        #[cfg(feature = "fault-injection")]
        let (gate_semaphore, gate_failed) = {
            let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
            let failed = match gate.values.open_all() {
                Some(value) => signal_gate(&mut gate, value).is_err(),
                None => false,
            };
            gate.device = None;
            (gate.semaphore.take(), failed)
        };
        let state = self
            .submit
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        // 印の付いた番号（待ちの失敗と、積まれていないと言えない投入の失敗）の資源も、表の資源と同じ待ちと解放
        // （待てなければ漏らす）に載せる。
        state.submissions.restore_held();
        #[cfg(feature = "fault-injection")]
        if gate_failed {
            std::mem::forget(std::mem::take(&mut state.submissions.pending));
            self.native.leak = true;
        }
        // 待ちが `ERROR_DEVICE_LOST` を返したか。残る通知先の補正に使う。
        let mut lost_in_wait = false;
        // 表から外れた投入でも、完了を確かめていなければ、パイプラインの中身を破棄する前に待つ。門を開けられなかったときは、
        // 待つと止まるので待たない（`leak`）。
        let unconfirmed = self
            .pipelines
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .has_unconfirmed();
        if !self.native.leak
            && (!state.submissions.pending.is_empty() || unconfirmed)
            && let Some(device) = &self.native.device
        {
            let mut settled = false;
            // 一時的なメモリ不足の失敗は数回だけ待ち直し、それでも成り立たなければ漏らす側に倒す。
            for _ in 0..3 {
                // SAFETY: `device` は生きている device で、`&mut self` により他の操作はこの device に入らない。
                // queue の仕事の全部を待つので、成功のとき、この後に解放する fence・command buffer を GPU の処理が使うことは無い。
                // `ERROR_DEVICE_LOST` は、資源が使用中かの判定では成功と同じなので、待ち終えたものと扱う（投入が参照する
                // バッファも同じ扱いでこの後に解放する）。
                // それ以外の失敗は数回待ち直し、なお失敗なら
                // 仕事が残る可能性があるので解放せずに手放す（漏らす）。
                let waited = unsafe { device.device_wait_idle() };
                lost_in_wait |= matches!(waited, Err(vk::Result::ERROR_DEVICE_LOST));
                if matches!(waited, Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST)) {
                    settled = true;
                    break;
                }
            }
            if !settled {
                std::mem::forget(std::mem::take(&mut state.submissions.pending));
                self.native.leak = true;
            }
        }
        // 残る登録を、待った後の判定（待ちを確かめられなければ `Lost`）で 1 回ずつ呼ぶ。panic は捨てる。
        let settled = !self.native.leak;
        let remaining = {
            let mut guard = self.lock_submit();
            let guard = &mut *guard;
            take_remaining(
                &guard.submissions,
                &mut guard.registrations,
                settled,
                self.current_generation(),
                |submitted| self.classify(submitted),
            )
        };
        // 待ちの `ERROR_DEVICE_LOST` と、判定が立てた印（`loss_seen`）のどちらのロストも、通知の前に反映する（通知先は呼ばない）。
        let remaining = demote_if_lost(
            remaining,
            lost_in_wait || self.loss_seen.load(Ordering::Acquire),
        );
        if let Some(payload) = run_callbacks(remaining, || self.current_generation()) {
            discard_panic(payload);
        }
        // 残る読み戻しは、バッファを解放する前に 1 回ずつ呼ぶ。
        let reads = self.finish_readbacks(
            settled,
            lost_in_wait || self.loss_seen.load(Ordering::Acquire),
        );
        if let Some(payload) = readback::run_deliveries(reads, || self.current_generation()) {
            discard_panic(payload);
        }
        let state = self
            .submit
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let pending = std::mem::take(&mut state.submissions.pending);
        if let (Some(device), Some(pool)) = (&self.native.device, self.native.command_pool) {
            for submitted in pending.into_values() {
                release_submitted(device, pool, submitted);
            }
        }
        let leak = self.native.leak;
        let buffers = self
            .buffers
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let mut referenced: Vec<RawBuffer> = std::mem::take(&mut buffers.map)
            .into_values()
            .map(|entry| entry.raw)
            .collect();
        referenced.extend(buffers.pending.drain().into_iter().map(|entry| entry.raw));
        #[cfg(feature = "graphics")]
        referenced.extend(buffers.staging.drain());
        let pooled = buffers.pool.drain();
        if let Some(device) = &self.native.device {
            // 投入の資源を漏らすときは、投入が参照しうる表と保留の列のバッファと中間のバッファも破棄しない（漏らす）。
            // 再利用の一覧のバッファは、使った投入が全部終わってから入れたものなので破棄する。
            if !leak {
                for raw in referenced {
                    destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
                }
                // 描画先も、投入の資源を漏らすときは破棄しない。
                #[cfg(feature = "graphics")]
                graphics::destroy_all(
                    &self.native.instance,
                    &self.graphics,
                    device,
                    &mut buffers.targets,
                );
                texture::destroy_all(
                    &self.native.instance,
                    &self.texture,
                    device,
                    &mut buffers.textures,
                );
                query::destroy_all(device, &mut buffers.queries);
            }
            sampler::release_on_drop(
                device,
                self.samplers
                    .get_mut()
                    .unwrap_or_else(PoisonError::into_inner),
                leak,
            );
            compute::release_on_drop(
                device,
                self.pipelines
                    .get_mut()
                    .unwrap_or_else(PoisonError::into_inner),
                leak,
            );
            for (_, raw) in pooled {
                destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
            }
        }
        #[cfg(feature = "fault-injection")]
        if !self.native.leak
            && let (Some(device), Some(semaphore)) = (&self.native.device, gate_semaphore)
        {
            // SAFETY: `semaphore` は門の錠から外した 1 つで、ほかから signal されない。待ちに使う投入は、queue の仕事を
            // 待ち終えてから解放したか、投入の表が空。漏らす側（`leak`）では破棄せず、1 回だけ破棄する。
            // `device` は同じ semaphore を作った device で、`Native` が破棄する前なので生きている。
            unsafe { device.destroy_semaphore(semaphore, None) };
        }
    }
}

impl fmt::Debug for VulkanDevice {
    /// native のハンドルは出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VulkanDevice")
            .field("id", &self.id)
            .field("generation", &self.current_generation())
            .field("adapter_name", &self.adapter_name)
            .field("has_command_pool", &self.native.command_pool.is_some())
            .finish_non_exhaustive()
    }
}

/// device の作成で有効にする拡張名の列。有効にしない拡張は入れない。
fn device_extension_names(
    atomic_float: bool,
    astc_hdr: bool,
    image_int64_atomic: bool,
    image_robustness: bool,
) -> Vec<*const c_char> {
    let mut names = Vec::new();
    if atomic_float {
        names.push(vk::EXT_SHADER_ATOMIC_FLOAT_NAME.as_ptr());
    }
    if astc_hdr {
        names.push(vk::EXT_TEXTURE_COMPRESSION_ASTC_HDR_NAME.as_ptr());
    }
    if image_int64_atomic {
        names.push(vk::EXT_SHADER_IMAGE_ATOMIC_INT64_NAME.as_ptr());
    }
    if image_robustness {
        names.push(vk::EXT_IMAGE_ROBUSTNESS_NAME.as_ptr());
    }
    names
}

/// 要求どおりの device を作る。`VulkanDeviceProvider::request` から検査の後に呼ばれる。
///
/// 呼び出しの順は、ローダ → instance の版の問合せ → instance → 物理 device の列挙 → 性質・subgroup の性質の読み取り →
/// queue family の選択 → 描画の device の要件の照らし → 機能の読み取り → device → command pool。どこで失敗しても、作り終えた分は `Native` の
/// `Drop` が解放する。instance の版の問合せの失敗（関数の無い 1.0 のローダを除く）は `vk_failure` で写して返す。
fn open_device(req: &DeviceRequest) -> Result<VulkanDevice, ContractError> {
    let exhausted = || ContractError::DeviceUnavailable("device counter space is exhausted".into());
    let entry = load_entry()?;

    // SAFETY: `entry` は `load_entry` が読み込んだローダで、この関数の終わりまで（`Native::_entry` に
    // 移した後も device が落ちるまで）生きている。`vkEnumerateInstanceVersion` は instance を要らない
    // 大域の関数で、引数は ash が用意する出力の 1 つだけ（呼び出しの間だけ生きる局所の値）。1.0 のローダで
    // 関数が無いときは ash が呼ばずに `Ok(None)`（1.0）を返すので、存在しない関数を呼ぶことは無い。呼び出しの失敗は
    // `request` の失敗として返す。
    let enumerated = unsafe { entry.try_enumerate_instance_version() };
    let instance_version = instance_api_version(enumerated)
        .map_err(|e| vk_failure("enumerate_instance_version", e))?;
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
        _entry: Some(entry),
        leak: false,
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

    let capabilities = Some(capture_capabilities(
        instance_version,
        properties.api_version,
        || {
            let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
            {
                let mut properties2 =
                    vk::PhysicalDeviceProperties2::default().push_next(&mut subgroup);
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
        },
    ));
    let capabilities = capabilities.map(|captured| CapabilitySnapshot {
        formats: format_query::capture_format_features(
            instance_version,
            properties.api_version,
            format_query::captured_formats(),
            |format| {
                let mut props = vk::FormatProperties2::default();
                // SAFETY: `native.instance` は生きている instance、`physical` はその instance が列挙した物理 device
                // で、どちらも `native` が持つ間は有効。`capture_format_features` は実効の版が 1.1 以上の門を通った後だけ
                // この closure を呼ぶので、`vkGetPhysicalDeviceFormatProperties2` は core の関数として使える。`props` は
                // この呼び出しの間だけ生きる局所の値で、`pNext` の鎖は空。呼び出しが書く先は `props` だけ。
                // 渡す形式は表の静的な `vk::Format`。
                unsafe {
                    native
                        .instance
                        .get_physical_device_format_properties2(physical, format, &mut props)
                };
                props.format_properties.optimal_tiling_features
            },
        ),
        ..captured
    });

    let buffer_limits = capture_buffer_limits(
        effective_api_version(instance_version, properties.api_version),
        properties.limits.max_storage_buffer_range,
        || {
            let mut maintenance3 = vk::PhysicalDeviceMaintenance3Properties::default();
            let mut maintenance4 = vk::PhysicalDeviceMaintenance4Properties::default();
            {
                let mut properties2 = vk::PhysicalDeviceProperties2::default()
                    .push_next(&mut maintenance3)
                    .push_next(&mut maintenance4);
                // SAFETY: `native.instance` は生きている instance、`physical` はその instance が列挙した物理 device
                // で、どちらも `native` が持つ間は有効。`capture_buffer_limits` は実効の版が 1.3 以上の門を通った後だけ
                // この closure を呼ぶので、`vkGetPhysicalDeviceProperties2` と、つないだ 2 つの構造体
                // （`VkPhysicalDeviceMaintenance3Properties` は 1.1 core、`VkPhysicalDeviceMaintenance4Properties` は 1.3 core）は
                // 拡張を有効にせずに使える。`properties2` と、その `pNext` がつなぐ 2 つは、この呼び出しの間だけ生きる
                // 局所の値で、鎖はこの 3 つだけ。つないだ構造体は `VkPhysicalDeviceProperties2` を拡張できる型だけ（ash の
                // `push_next` が型で縛る）。呼び出しが書く先はこの 3 つだけ。
                unsafe {
                    native
                        .instance
                        .get_physical_device_properties2(physical, &mut properties2)
                };
            }
            AllocationProperties {
                max_memory_allocation_size: maintenance3.max_memory_allocation_size,
                max_buffer_size: maintenance4.max_buffer_size,
                max_per_set_descriptors: maintenance3.max_per_set_descriptors,
            }
        },
    );
    let limits = limits_table(buffer_limits.max_buffer_bytes, &properties.limits);
    let workgroup_limits = workgroup_limits(&properties.limits)?;

    // SAFETY: `physical` はこの instance の物理 device。戻り値は値で受け、ポインタを持ち越さない。
    let memory_properties = unsafe {
        native
            .instance
            .get_physical_device_memory_properties(physical)
    };
    let memory_types = memory_properties.memory_types_as_slice().to_vec();
    let heap_kinds = heap_kinds(&memory_properties);
    let heap_sizes = memory_properties
        .memory_heaps_as_slice()
        .iter()
        .map(|heap| heap.size)
        .collect();

    // SAFETY: `physical` はこの instance の物理 device。
    let families = unsafe {
        native
            .instance
            .get_physical_device_queue_family_properties(physical)
    };
    let family = select_queue_family(&families, req.profile)?;
    let effective_version = effective_api_version(instance_version, properties.api_version);
    let dynamic_rendering = required_dynamic_rendering(req.profile, effective_version, || {
        physical_features::read_features2(
            &native.instance,
            physical,
            effective_version,
            physical_features::Features2Plan::dynamic_rendering_only(),
        )
        .dynamic_rendering
    })?;
    let query = query::capture(&families, family, &properties.limits);

    // SAFETY: `physical` はこの instance の物理 device。
    let supported = unsafe { native.instance.get_physical_device_features(physical) };
    let features = to_vk_features(enabled_features(&supported));
    // ASTC の HDR の機能。版が 1.3 未満では拡張の一覧に拡張があるときだけ構造体を読む。
    let hdr = format_query::capture_astc_hdr(
        instance_version,
        properties.api_version,
        || {
            physical_features::device_extensions(&native.instance, physical).map(|props| {
                physical_features::has_extension(&props, vk::EXT_TEXTURE_COMPRESSION_ASTC_HDR_NAME)
            })
        },
        || {
            physical_features::read_features2(
                &native.instance,
                physical,
                effective_api_version(instance_version, properties.api_version),
                physical_features::Features2Plan::astc_hdr_only(),
            )
            .texture_compression_astc_hdr
        },
    )?;
    // 64 ビット整数の image atomic の機能。拡張の一覧に拡張があるときだけ構造体を読む。
    let int64 = format_query::capture_image_int64_atomic(
        instance_version,
        properties.api_version,
        || {
            physical_features::device_extensions(&native.instance, physical).map(|props| {
                physical_features::has_extension(&props, vk::EXT_SHADER_IMAGE_ATOMIC_INT64_NAME)
            })
        },
        || {
            physical_features::read_features2(
                &native.instance,
                physical,
                effective_api_version(instance_version, properties.api_version),
                physical_features::Features2Plan::image_int64_atomic_only(),
            )
            .shader_image_int64_atomics
        },
    )?;
    // 画像の範囲外のアクセスの守り。版が 1.3 未満では拡張の一覧に拡張があるときだけ構造体を読む。
    let image_guard = physical_features::capture_image_robustness(
        instance_version,
        properties.api_version,
        || {
            physical_features::device_extensions(&native.instance, physical).map(|props| {
                physical_features::has_extension(&props, vk::EXT_IMAGE_ROBUSTNESS_NAME)
            })
        },
        || {
            physical_features::read_features2(
                &native.instance,
                physical,
                effective_api_version(instance_version, properties.api_version),
                physical_features::Features2Plan::image_robustness_only(),
            )
            .robust_image_access
        },
    )?;
    // ycbcr 変換の機能。1.1 core なので拡張の一覧は取らない。
    let ycbcr = format_query::capture_sampler_ycbcr_conversion(
        instance_version,
        properties.api_version,
        || {
            physical_features::read_features2(
                &native.instance,
                physical,
                effective_api_version(instance_version, properties.api_version),
                physical_features::Features2Plan::sampler_ycbcr_conversion_only(),
            )
            .sampler_ycbcr_conversion
        },
    );
    let capabilities = capabilities.map(|captured| CapabilitySnapshot {
        compression: Some(format_query::compression_features_of(
            &supported,
            hdr.supported,
            int64,
            ycbcr,
        )),
        out_of_bounds: Some(OutOfBoundsGuards {
            buffer: features.robust_buffer_access == vk::TRUE,
            image: image_guard.supported,
        }),
        ..captured
    });

    let priorities = [1.0_f32];
    let queue_infos = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(family)
        .queue_priorities(&priorities)];
    // 門を張れる device だけ、timeline semaphore の機能を有効にする（feature `fault-injection` のビルドだけ）。
    #[cfg(feature = "fault-injection")]
    let gate_usable = {
        let version = effective_api_version(instance_version, properties.api_version);
        gate_available(version, true)
            && gate_available(
                version,
                physical_features::read_features2(
                    &native.instance,
                    physical,
                    version,
                    physical_features::Features2Plan::timeline_semaphore_only(),
                )
                .timeline_semaphore,
            )
    };
    #[cfg(feature = "fault-injection")]
    let mut timeline_features =
        vk::PhysicalDeviceTimelineSemaphoreFeatures::default().timeline_semaphore(true);
    #[cfg(feature = "vulkan-shader-arith")]
    let shader_arith = shader_arith::select_for(
        &native.instance,
        physical,
        instance_version,
        properties.api_version,
    )?;
    #[cfg(feature = "vulkan-shader-arith")]
    let mut shader_arith_chain = shader_arith::CreateChain::new(shader_arith.enabled);
    let device_info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queue_infos)
        .enabled_features(&features);
    #[cfg(feature = "fault-injection")]
    let device_info = if gate_usable {
        device_info.push_next(&mut timeline_features)
    } else {
        device_info
    };
    #[cfg(feature = "vulkan-shader-arith")]
    let device_info = shader_arith_chain.attach(device_info);
    // HDR の機能を有効にする構造体（対応するときだけ）。拡張名は、float の atomic の加算と HDR の拡張（版が 1.3 未満のとき）を
    // 1 本の局所の列にまとめて、ほかの構造体をつないだ後に 1 回だけ設定する。
    let mut hdr_features = vk::PhysicalDeviceTextureCompressionASTCHDRFeatures::default()
        .texture_compression_astc_hdr(true);
    #[cfg(feature = "vulkan-shader-arith")]
    let atomic_float_extension = shader_arith.enabled.shader_buffer_float32_atomic_add;
    #[cfg(not(feature = "vulkan-shader-arith"))]
    let atomic_float_extension = false;
    // 64 ビット整数の image atomic の機能を有効にする構造体（拡張を持ち機能が真のときだけつなぐ）。
    let mut int64_features = vk::PhysicalDeviceShaderImageAtomicInt64FeaturesEXT::default()
        .shader_image_int64_atomics(true);
    // ycbcr 変換の機能を有効にする構造体（1.1 core。機能が真と読めたときだけつなぐ。拡張は要らない）。
    let mut ycbcr_features =
        vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default().sampler_ycbcr_conversion(true);
    // 画像の範囲外のアクセスの守りを有効にする構造体（対応するときだけつなぐ）。
    let mut image_robustness_features =
        vk::PhysicalDeviceImageRobustnessFeatures::default().robust_image_access(true);
    let extension_names = device_extension_names(
        atomic_float_extension,
        hdr.needs_extension,
        int64 == Some(true),
        image_guard.needs_extension,
    );
    let device_info = if int64 == Some(true) {
        device_info.push_next(&mut int64_features)
    } else {
        device_info
    };
    let device_info = if ycbcr == Some(true) {
        device_info.push_next(&mut ycbcr_features)
    } else {
        device_info
    };
    let device_info = if hdr.supported == Some(true) {
        device_info.push_next(&mut hdr_features)
    } else {
        device_info
    };
    // `dynamicRendering` を有効にする構造体（1.3 core。要件の照らしを通った描画の device だけ。拡張は要らない）。
    let mut dynamic_rendering_features =
        vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
    let device_info = if dynamic_rendering {
        device_info.push_next(&mut dynamic_rendering_features)
    } else {
        device_info
    };
    let device_info = if image_guard.supported == Some(true) {
        device_info.push_next(&mut image_robustness_features)
    } else {
        device_info
    };
    let device_info = if extension_names.is_empty() {
        device_info
    } else {
        device_info.enabled_extension_names(&extension_names)
    };
    // SAFETY: `device_info` と、それが指す `queue_infos`・`priorities`・`features` は呼び出しの間だけ
    // 生きる局所の値。`features` の立てる欄（`robustBufferAccess`・`drawIndirectFirstInstance`・`textureCompressionBC`・`textureCompressionETC2`・
    // `textureCompressionASTC_LDR`）は、
    // 同じ物理 device の `vkGetPhysicalDeviceFeatures` の結果で真の欄に限る（物理 device が対応する機能の部分集合）。
    // `family` は上の読み取りで得た添字で、その家族の queue 数は 1 以上。層は無い。
    // `pNext` に入る `VkPhysicalDeviceTextureCompressionASTCHDRFeatures` は、同じ物理 device の
    // `vkGetPhysicalDeviceFeatures2` で真と読めたときだけつなぐ局所の値で、型の重複は無い。
    // `pNext` に入る `VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT` も同じで、同じ物理 device で拡張が一覧にあり
    // `shaderImageInt64Atomics` が真と読めたときだけつなぐ局所の値で、型の重複は無い。
    // `pNext` に入る `VkPhysicalDeviceSamplerYcbcrConversionFeatures`（1.1 core）も同じで、同じ物理 device の
    // `vkGetPhysicalDeviceFeatures2` で真と読めたときだけつなぐ局所の値。実効の版が 1.1 以上のときだけ読むので拡張は要らず、
    // 鎖に `VkPhysicalDeviceVulkan11Features` は無く、型の重複は無い。
    // `pNext` に入る `VkPhysicalDeviceImageRobustnessFeatures` も同じで、同じ物理 device の `vkGetPhysicalDeviceFeatures2` で
    // 真と読めたときだけつなぐ局所の値。鎖に `VkPhysicalDeviceVulkan13Features` は無く、型の重複は無い。
    // `pNext` に入る `VkPhysicalDeviceDynamicRenderingFeatures`（1.3 core）は、`Profile::Graphics` で、実効の版が 1.3 以上、
    // 同じ物理 device の `vkGetPhysicalDeviceFeatures2` で真と読めたときだけつなぐ局所の値で、拡張は要らない。
    // 鎖に `VkPhysicalDeviceVulkan13Features` は無く、型の重複は無い。
    // 拡張は、float の atomic の加算を有効にするとき（feature `vulkan-shader-arith` のビルド）と、版が 1.3 未満で
    // HDR の機能・画像の範囲外のアクセスの守りを有効にするとき、64 ビット整数の image atomic を有効にするときだけで、いずれも拡張の一覧で確かめた静的な名前。名前の列は局所の 1 本で、`device_info` が指す間だけ生きる。
    // feature `fault-injection` のビルドで門を張れる device（実効の版が 1.2 以上で機能がある）では、`pNext` に
    // `VkPhysicalDeviceTimelineSemaphoreFeatures`（1.2 core）が入り、これも呼び出しの間だけ生きる局所の値。
    // feature `vulkan-shader-arith` のビルドでは、有効にする個別の構造体だけが `pNext` に入り、どれも呼び出しの間だけ生きる局所の値。
    let device = unsafe { native.instance.create_device(physical, &device_info, None) }
        .map_err(|e| vk_failure("create_device", e))?;
    let device = native.device.insert(device);

    let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(family);
    // SAFETY: `device` は上で作った生きている device で、`family` はその device の作成に使った家族。
    let pool = unsafe { device.create_command_pool(&pool_info, None) }
        .map_err(|e| vk_failure("create_command_pool", e))?;
    native.command_pool = Some(pool);

    // SAFETY: `device` は上で作った生きている device で、`family` はその device の作成に使った家族。queue は
    // 作成時に 1 本（添字 0）だけ要求していて、取り出しは 1 回だけ。取り出した queue は device が持つので解放は要らない。
    let queue = unsafe { device.get_device_queue(family, 0) };

    let id = __backend_next_device_id().ok_or_else(exhausted)?;
    let generation = take_next(&NEXT_GENERATION).ok_or_else(exhausted)?;
    // `query` が見る捕捉と同じ記録の写し。作成は選び直さない。
    let depth_stencil = capabilities
        .and_then(|captured| captured.formats)
        .map(|formats| formats.depth_stencil());
    Ok(VulkanDevice {
        workgroup_limits,
        id,
        generation: AtomicU64::new(generation),
        ownership: created_ownership(&req.ownership),
        adapter_name,
        driver_version: properties.driver_version,
        limits,
        capabilities,
        #[cfg(test)]
        app_api_version: app_info.api_version,
        #[cfg(test)]
        physical,
        #[cfg(test)]
        dynamic_rendering,
        #[cfg(all(test, feature = "vulkan-shader-arith"))]
        shader_arith,
        #[cfg(test)]
        native_allocation_calls: AtomicU64::new(0),
        #[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
        native_destroy_calls: AtomicU64::new(0),
        counts: ResourceCounts::default(),
        max_memory_allocation_size: buffer_limits.max_memory_allocation_size,
        max_memory_allocation_count: properties.limits.max_memory_allocation_count,
        max_sampler_allocation_count: properties.limits.max_sampler_allocation_count,
        max_compute_storage_buffers: compute::storage_buffer_limit(&properties.limits),
        max_per_set_descriptors: buffer_limits.max_per_set_descriptors,
        min_storage_buffer_offset_alignment: properties.limits.min_storage_buffer_offset_alignment,
        samplers: Mutex::new(sampler::SamplerTable::default()),
        pipelines: Mutex::new(compute::PipelineTable::default()),
        memory_types,
        heap_sizes,
        heap_kinds,
        query,
        texture: texture::TextureContext {
            physical,
            depth_stencil,
            version_supported: api_version_at_least_1_3(effective_api_version(
                instance_version,
                properties.api_version,
            )),
        },
        #[cfg(feature = "graphics")]
        graphics: graphics::TargetContext {
            enabled: matches!(req.profile, Profile::Graphics),
            version_supported: api_version_at_least_1_3(effective_api_version(
                instance_version,
                properties.api_version,
            )),
            physical,
            max_framebuffer: (
                properties.limits.max_framebuffer_width,
                properties.limits.max_framebuffer_height,
            ),
            #[cfg(test)]
            probe: Default::default(),
        },
        buffers: Mutex::new(Buffers::default()),
        submit: Mutex::new(QueueState {
            queue,
            submissions: Submissions::new(),
            registrations: Registrations::default(),
        }),
        open: Arc::new(OpenEncoders::default()),
        #[cfg(feature = "graphics")]
        renders: Arc::default(),
        lost: LostState::default(),
        validation: ValidationReporter::new(),
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        loss_seen: AtomicBool::new(false),
        #[cfg(test)]
        injected_results: Mutex::new(BTreeMap::new()),
        #[cfg(test)]
        fence_status_passes: std::sync::atomic::AtomicU32::new(0),
        #[cfg(feature = "fault-injection")]
        gate: Arc::new(Mutex::new(GateInner::default())),
        #[cfg(feature = "fault-injection")]
        gate_available: gate_usable,
        native,
    })
}

/// 検証の報告の受け口の登録を受け付けて保持し、登録していれば置き換える。
/// この背後実装は報告を出さないので、登録した関数は呼ばれない。
impl ValidationIntake for VulkanDevice {
    fn set_validation_callback(&self, callback: ValidationCallback) {
        self.validation.set_callback(callback);
    }
}

impl Capabilities for VulkanDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &self.limits
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        workgroup_limit_of(&self.workgroup_limits, key).unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        if let Some(q) = workgroup_limit_of(&self.workgroup_limits, ValueKey(feature.0)) {
            return q.query();
        }
        if let Some(q) = crate::placement_support::placement_query(false, feature) {
            return q;
        }
        if let Some(q) = crate::placement_support::heap_query(false, feature) {
            return q;
        }
        // 統合メモリかを読む手段はつないでいないので、`UNIFIED_MEMORY` は `S0`。
        if let Some(q) = unified_memory_query(None, ManagedMemory::NoApi, feature) {
            return q;
        }
        vulkan_capability_of(self.capabilities.as_ref(), feature)
    }
}

/// 束縛の組と配置を作る本体へ渡す事実。
impl crate::binding_ops::BindingHost for VulkanDevice {
    fn backend_kind(&self) -> BackendKind {
        BACKEND
    }

    fn device_id(&self) -> u64 {
        self.id
    }

    fn ensure_not_lost(&self) -> Result<(), ContractError> {
        self.check_not_lost()
    }

    fn has_graphics(&self) -> bool {
        #[cfg(feature = "graphics")]
        {
            self.graphics.enabled
        }
        #[cfg(not(feature = "graphics"))]
        {
            false
        }
    }

    fn live_buffer(
        &self,
        handle: &BufferHandle,
    ) -> Result<crate::binding_ops::LiveBuffer, ContractError> {
        let buffers = self.lock();
        let entry = check_transfer_operand(self.transfer_operand(&buffers, handle))?;
        Ok(crate::binding_ops::LiveBuffer {
            byte_len: entry.allocation_len,
            usage: entry.usage,
        })
    }
}

impl fandhe_silicon_core::binding::BindingOps for VulkanDevice {
    fn create_bind_group_layout(
        &self,
        desc: &fandhe_silicon_core::binding::BindGroupLayoutDescriptor<'_>,
    ) -> Result<fandhe_silicon_core::binding::BindGroupLayout, ContractError> {
        crate::binding_ops::create_bind_group_layout(self, desc)
    }

    fn create_pipeline_layout(
        &self,
        desc: &fandhe_silicon_core::binding::PipelineLayoutDescriptor<'_>,
    ) -> Result<fandhe_silicon_core::binding::PipelineLayout, ContractError> {
        crate::binding_ops::create_pipeline_layout(self, desc)
    }

    fn create_bind_group<'a>(
        &self,
        desc: &fandhe_silicon_core::binding::BindGroupDescriptor<'a>,
    ) -> Result<fandhe_silicon_core::binding::BindGroup<'a>, ContractError> {
        crate::binding_ops::create_bind_group(self, desc)
    }
}

impl Device for VulkanDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        &self.errors
    }

    /// バッファの計数器の写し。遅延解放の件数は保留したバッファだけで、読むだけで回収しない。
    /// `pending_release_count` と違い、解放を遅らせた描画先は数えない。
    fn internal_counters(&self) -> InternalCounters {
        let buffers = self.lock();
        let pending = u64::try_from(buffers.pending.len()).unwrap_or(u64::MAX);
        self.counts.snapshot(Some(pending))
    }

    /// 表にあるバッファと、返していないブロックの報告。1 回の錠の中で両方を読む。
    fn allocator_report(&self) -> AllocatorReport {
        let buffers = self.lock();
        let live = buffers.map.values().map(|e| (e.slot, e.byte_len));
        buffers.blocks.report(live)
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        Some(self)
    }
    /// 入れ物を扱う操作がどれも `Unsupported` を返す口（TASK-506）。
    fn pipeline_caches(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::pipeline_cache::PipelineCacheOps> {
        Some(&crate::no_pipeline_cache::NoPipelineCache(BACKEND))
    }
    /// 束縛の組と配置を作る操作（この型自身）を返す。プロファイルによらない。
    fn bindings(&self) -> Option<&dyn fandhe_silicon_core::binding::BindingOps> {
        Some(self)
    }
    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        // 専用確保（1.1 core）と `maxMemoryAllocationSize`（1.3 で捕捉）に頼るので、実効の版が 1.3 未満では口を出さない。
        self.texture.version_supported.then_some(self)
    }
    fn compute(&self) -> Option<&dyn ComputeOps> {
        Some(self)
    }
    /// 配達を待つ `download_async` は、投入の完了を待たずに `DeviceLost` で 1 回ずつ呼んでから、`Drop` と同じに解放する。
    /// callback の最初の panic は、解放の後に再送出する。
    fn destroy(self: Box<Self>) {
        let reads = self.lose_readbacks();
        let first_panic = readback::run_deliveries(reads, || self.current_generation());
        drop(self);
        if let Some(payload) = first_panic {
            resume_unwind(payload);
        }
    }
    /// 生成の門の値から決まる、`create_pipeline` が受け付ける種類。
    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        compute::accepted_inputs(compute::PIPELINE_CREATION_ENABLED)
    }
    fn backend(&self) -> BackendKind {
        BACKEND
    }
    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }
    fn generation(&self) -> u64 {
        self.current_generation()
    }

    /// 記録済みのロストの状態だけを読む。印を先に読み、世代を後に読む（移す側は世代を先に書く）。
    /// 失敗の印（`loss_seen`）だけが立ち、まだロストへ移していない間は `None`。
    fn lost_generation(&self) -> Option<u64> {
        self.lost.is_lost().then(|| self.current_generation())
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
    /// ロスト済みなら `Lost`。でなければ、呼んだ時点で終わりを確かめていない投入の印を写し、番号の小さい順に
    /// `poll_ex` と同じ値の確かめを当てて `fold_device_poll` で集める。1 つも無ければ `Complete`。待たない。
    ///
    /// 投入済みの表の錠は写す間だけ持ち、写した後の投入は数えない。登録済みの完了の通知先は `poll_ex` と同じ点で呼ぶ。
    /// 解決先を確かめた状態にはしない（その投入の印の `poll`・`poll_ex`・`wait_blocking` で確かめる）。
    /// 待ちの失敗の印の付いた投入と、積まれていないと言えない失敗で返った投入は、印の残る間 `Lost` と数える。
    fn poll_device(&self) -> CompletionStateEx {
        if self.check_not_lost().is_err() {
            return CompletionStateEx::Lost;
        }
        let tokens = self.unfinished_tokens();
        if tokens.is_empty() {
            return match self.settle_without_tokens() {
                Ok(()) => CompletionStateEx::Complete,
                Err(_) => CompletionStateEx::Lost,
            };
        }
        fandhe_silicon_core::execution::fold_device_poll(
            tokens.into_iter().map(|token| self.poll_state_ex(token)),
        )
    }
    /// ロスト済みなら `DeviceLost`。でなければ、`poll_device` と同じ印の写しを番号の小さい順に `wait_blocking` と同じ待ちで待つ。
    ///
    /// 期限は呼び出し全体で 1 つ。`DeviceLost` と `Timeout` はその場で返し、ほかの失敗は最初の 1 つを残りを待った後に返す。
    /// 投入済みの表の錠は、1 つの印の待ちの間は `wait_blocking` と同じく握り、印と印の間では放す。
    /// `Ok` を返しても、解決先を確かめた状態にはしない（その投入の印の `poll`・`poll_ex`・`wait_blocking` で確かめる）。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let tokens = self.unfinished_tokens();
        if tokens.is_empty() {
            return self.settle_without_tokens();
        }
        fandhe_silicon_core::execution::wait_each(&tokens, timeout, |token, remaining| {
            self.wait_and_drive(*token, remaining, false)
        })
    }
    /// feature `graphics` のビルドで、`Profile::Graphics` で作った device だけが、描画の口として自分自身を返す。
    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        if self.graphics.enabled {
            Some(self)
        } else {
            None
        }
    }
    /// feature `fault-injection` のビルドで、故障の差し込みの口として自分自身を返す。
    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
        Some(self)
    }
}

/// 模擬のロストの口。
#[cfg(feature = "fault-injection")]
impl FaultHooks for VulkanDevice {
    /// 1 回目は理由を記録して世代を取り直し、登録してある通知先を錠の外で 1 回呼ぶ。
    /// 2 回目以降は何もせず `Ok`。世代の源が尽きたときは状態を変えず `BackendFailure`。
    fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
        let _sweep = self.sweep_on_loss();
        lost_transition(
            self.lost.lose(reason, &self.generation, &NEXT_GENERATION),
            "simulate_device_lost",
        )
    }

    /// 門を張れない device は `Unsupported`。張れるなら、最初の呼び出しで timeline semaphore を作り、門を仕込む。
    /// 作れなければ状態を変えずに `BackendFailure`。何度呼んでもよい。
    fn arm_gate(&self) -> Result<(), ContractError> {
        if !self.gate_available {
            return Err(unsupported("arm_gate"));
        }
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        gate_expiry_failure(&gate, "arm_gate")?;
        if gate.semaphore.is_none() {
            let Some(device) = &self.native.device else {
                return Err(ContractError::BackendFailure {
                    op: "arm_gate",
                    backend: BACKEND,
                    detail: "device is not available".into(),
                });
            };
            let mut type_info = vk::SemaphoreTypeCreateInfo::default()
                .semaphore_type(vk::SemaphoreType::TIMELINE)
                .initial_value(0);
            let info = vk::SemaphoreCreateInfo::default().push_next(&mut type_info);
            // SAFETY: `device` は生きている device で、timeline semaphore の機能を作成のときに有効にした device
            // （`gate_available` が真の device）だけがここへ来る。`info` と `pNext` の `VkSemaphoreTypeCreateInfo` は
            // 呼び出しの間だけ生きる局所の値。
            let created = unsafe { device.create_semaphore(&info, None) };
            let semaphore = created.map_err(|e| ContractError::BackendFailure {
                op: "arm_gate",
                backend: BACKEND,
                detail: format!("create_semaphore: {e:?}"),
            })?;
            gate.semaphore = Some(semaphore);
            gate.device = Some(device.clone());
        }
        gate.values.arm();
        Ok(())
    }

    /// 仕込みを外し、積んだ最大の値まで signal して開ける。何度呼んでもよく、門を張れない device でも `Ok`。
    /// signal の失敗は `BackendFailure`。
    fn open_gate(&self) -> Result<(), ContractError> {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        let opened = match gate.values.open_all() {
            Some(value) => {
                signal_gate(&mut gate, value).map_err(|e| ContractError::BackendFailure {
                    op: "open_gate",
                    backend: BACKEND,
                    detail: format!("signal_semaphore: {e:?}"),
                })
            }
            None => Ok(()),
        };
        opened?;
        gate_expiry_failure(&gate, "open_gate")
    }
}

/// ロストの通知先の登録。登録してあれば置き換え、ロストの後の登録は保持するだけで呼ばない。
#[cfg(feature = "fault-injection")]
impl DeviceLostNotify for VulkanDevice {
    fn set_lost_callback(&self, callback: LostCallback) {
        self.lost.set_callback(callback);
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
    /// バッファの範囲を別のバッファへコピーする命令を、記録の時点に照らしてから記録先に積む。
    ///
    /// 開いていない記録先・世代・表・大きさ・用途・範囲・整列・同じバッファは `InvalidArgument`（別の device は
    /// `DeviceMismatch`）で、記録先を変えない。長さ 0 は何も記録せず `Ok(())`。command buffer に積むのは投入の時（TASK-618）。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.ensure_encoder_open(encoder)?;
        let (src_operand, dst_operand) = {
            let buffers = self.lock();
            (
                self.transfer_operand(&buffers, src),
                self.transfer_operand(&buffers, dst),
            )
        };
        self.record_transfer(
            encoder,
            check_copy_record(src_operand, src_offset, dst_operand, dst_offset, size),
        )
    }

    /// バッファの範囲を 0 で埋める命令を、記録の時点に照らしてから記録先に積む。
    ///
    /// 照らしと拒否の扱いは `copy_buffer_to_buffer` と同じで、用途は `UPLOAD` を要る。command buffer に積むのは投入の時（TASK-618）。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.ensure_encoder_open(encoder)?;
        let operand = {
            let buffers = self.lock();
            self.transfer_operand(&buffers, buffer)
        };
        self.record_transfer(encoder, check_clear_record(operand, offset, size))
    }

    /// 最初に、解放を保留したバッファのうち使った投入が全部終わったものを再利用の一覧へ回す。
    /// 照らす順は、長さ 0（`InvalidArgument`）、上限 `max_buffer_bytes` の超過（`InvalidArgument`）。通れば識別子を払い出してから、
    /// 同じ長さ・同じ用途のバッファが再利用の一覧にあればそれを（ゼロ化済み）、無ければ新しく確保してゼロ化したものを表に入れる。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        // 返す値を決める前に駆動する。戻り際には駆動せず、戻り値と通知先へ渡す状態を食い違わせない。
        self.drive_now();
        self.check_not_lost()?;
        self.release_finished();
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "allocation length must not be zero".into(),
            ));
        }
        validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;
        let exhausted = ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let mut buffers = self.lock();
        let generation = self.current_generation();
        // 識別子は確保の前に払い出す。尽きたときに device のメモリを確保せず、一覧のバッファも減らさない。
        let id = buffers.next_id.checked_add(1).ok_or(exhausted.clone())?;
        buffers.next_id = id;
        let (slot, raw) = match buffers.pool.take((byte_len, usage.bits())) {
            Some(reused) => reused,
            None => {
                let slot = buffers.next_slot.checked_add(1).ok_or(exhausted.clone())?;
                if !self.admit_native_allocation(&mut buffers, 0) {
                    return Err(exhausted);
                }
                #[cfg(test)]
                self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);
                let raw = self.create_raw_buffer(byte_len, usage)?;
                buffers.next_slot = slot;
                buffers
                    .blocks
                    .record_new(&self.counts, slot, raw.memory_bytes, byte_len);
                (slot, raw)
            }
        };
        self.counts.record_allocated();
        buffers.map.insert(
            id,
            BufferEntry {
                raw,
                slot,
                byte_len,
                usage,
                generation,
                uses: InFlightUses::default(),
                release_to: ReleaseTo::Pool,
            },
        );
        Ok(BufferHandle::__backend_new(
            generation, id, self.id, byte_len, usage,
        ))
    }

    /// 一時資源の確保は対応していないので、引数を見ずに `Unsupported` を返す（TASK-326 のポインタ）。
    fn allocate_transient(
        &self,
        _byte_len: u64,
        _usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "allocate_transient",
            backend: BACKEND,
        })
    }

    /// 照らす順は、ハンドル（別 device は `DeviceMismatch`、世代違い・表に無い識別子は `InvalidArgument`）、問合せの結果の
    /// 解決先で、解決の投入の完了を確かめていないこと（`ResolveLedger::check_host_access`）、`download_async` の配達を
    /// 待っていること、記録した用途の `UPLOAD`、コピー・クリアで使った投入が終わっていないこと、範囲（ハンドルの後はいずれも `InvalidArgument`）。通れば永続にマップした
    /// 領域へ写す。拒むときは内容を変えない。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let len = u64::try_from(bytes.len())
            .map_err(|_| ContractError::InvalidArgument("length exceeds u64".into()))?;
        let mut guard = self.lock();
        let buffers = &mut *guard;
        let entry = self.entry_mut(&mut buffers.map, dst)?;
        buffers.resolves.check_host_access(dst.__backend_id())?;
        readback::check_not_waiting(
            &buffers.reads,
            &buffers.blocking_reads,
            [dst.__backend_id()],
        )?;
        let (start, end) = host_access_range(
            "upload",
            UsageRole::UploadDestination,
            entry.usage,
            || {
                entry
                    .uses
                    .in_use(|sequence| self.submission_unfinished(sequence))
            },
            entry.byte_len,
            dst_offset,
            len,
        )?;
        entry.raw.bytes_mut()[start..end].copy_from_slice(bytes);
        Ok(())
    }

    /// 照らす順は、ロスト、ハンドル、確かめていない解決先、記録した用途の `DOWNLOAD`、範囲。長さ 0 はここまで通れば投入を
    /// 待たずに空を返す。読み戻しの待ちは理由に拒まない。
    /// そのバッファを使った投入が終わっていなければ、全部が終わるまで待ってから読み、`byte_len` バイトを写して返す。
    /// 待つ間はこの背後実装の錠を持たない。呼び出しが戻るまで、そのバッファを使う投入と `upload` は `InvalidArgument`。
    /// この呼び出しの待ちに期限は無い。投入の終わりの host へのバリアにより、GPU の書き込みが見える。
    /// ロスト済みと、待つ間に device を失った場合は、呼んだ時点の世代を載せた `DeviceLost`。
    /// バッファを最後に使った投入が呼ぶ前に失敗して終わっていた場合もこれに当たる（Vulkan で投入が失敗として終わるのは
    /// device のロストだけで、入口の照らしが fence の状態を取得する）。入口の照らしの後、この呼び出しの中の回収で
    /// その失敗が分かったときも、内容を返さずに `DeviceLost` を返す。長さ 0 の読み出しは回収の結果を見ない。
    ///
    /// `wait_blocking` の待ちが失敗した投入と、下位の投入がメモリ不足のほかの失敗を返した投入が使ったバッファは、その投入の完了を確かめるまでは待たずに `InvalidArgument`、
    /// 確かめた後は内容を返さずに `download_async` と同じ `BackendFailure`（後の投入が成功していても同じ。長さ 0 は除く）。
    /// この呼び出しの待ちが `VK_ERROR_DEVICE_LOST` のほかの失敗を返した場合も、その投入に同じ印を付けて `BackendFailure` を返す。
    /// 問合せの結果の解決先は、解決の投入の完了を確かめていないことの照らしが先なので、前後とも `InvalidArgument`。
    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.read_after_wait(src, src_offset, byte_len, Self::wait_for_uses)
    }

    /// 読み出しを `callback` に 1 回だけ渡す。待たずに戻り、失敗も `callback` に渡す。feature `native-blocking-wait` の
    /// 有無で変わらない。
    ///
    /// 呼んだ時点の拒否（ロスト・別の device・表に無い・世代違い・確かめていない解決先・用途 `DOWNLOAD`・範囲・結果の領域の
    /// 確保の失敗）と、長さ 0 と、バッファを使う投入の終わりを全部確かめられる読み戻しは、この呼び出しの中で呼ぶ。ほかは
    /// 登録して戻り、後の `submit`・`submit_many`・`poll`・`poll_ex`・`poll_device`・`allocate`・`on_complete`・
    /// `wait_blocking`・`wait_device`（`wait_*` は feature `native-blocking-wait` の下）の中で、その呼び出しのスレッドが
    /// 呼ぶ。待つ投入の完了を確かめられなければ、内容を渡さず `BackendFailure`、ロストなら `DeviceLost` を渡す。
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        self.read_back(src, src_offset, byte_len, callback);
    }

    /// 別 device のハンドル、表に無い識別子、世代の違うハンドルは何もしない。自 device のバッファは表から外す。
    /// そのバッファの `download_async` の待ちは取り消し、この呼び出しの中で `InvalidArgument` で 1 回ずつ呼ぶ（内容は渡さない）。
    /// 項目の行き先（`release_to`）は `Pool`。`destroy_buffer` は `Native` にして同じ保留の列へ積み、
    /// 回収の点（`retire` ではなく `release_entry`）が行き先で振り分ける。
    /// コピー・クリアで使った投入が 1 つでも終わっていなければ、ゼロ化も再利用の一覧への回しもせずに保留し、
    /// `submit`・`submit_many`・`poll`・`wait_blocking`（feature `native-blocking-wait` の下）・`allocate`・描画先の作成（feature `graphics` の下）
    /// の中で、その投入が終わった後に回す。終わっていれば、確保の長さの全バイトを 0 にしてから再利用の一覧へ回す。一覧の上限を超えるなら
    /// native の資源を解放する。
    fn free(&self, buffer: BufferHandle) {
        let cancelled = {
            let mut buffers = self.lock();
            let Some(entry) = take_issued_buffer(&mut buffers, self.id, &buffer) else {
                return;
            };
            self.counts.record_freed();
            let cancelled = readback::take_cancelled(&mut buffers.reads, buffer.__backend_id());
            match plan_release(&entry.uses, |sequence| self.submission_unfinished(sequence)) {
                ReleaseStep::After => buffers.pending.push(entry.uses.clone(), entry),
                ReleaseStep::Now => self.retire(&mut buffers, entry),
            }
            cancelled
        };
        if let Some(payload) = readback::run_cancelled(cancelled) {
            resume_unwind(payload);
        }
    }

    /// 明示の破棄。内部の `destroy_buffer` へ渡す。
    fn destroy(&self, buffer: BufferHandle) {
        self.destroy_buffer(buffer)
    }

    /// 解放を保留しているバッファと描画先の数を返す。
    ///
    /// 数えるのは `free` が保留したバッファで、回収の点で保留から外れるまで数える。呼ぶだけでは回収しない（TASK-332）。
    /// `destroy_buffer` が手放しを遅らせたバッファも、同じ列に積むので合わせて数える（TASK-337）。
    /// `destroy_offscreen_target` が解放を遅らせた描画先も足す（TASK-874）。
    fn pending_release_count(&self) -> Option<u64> {
        Some(u64::try_from(self.lock().pending_releases()).unwrap_or(u64::MAX))
    }

    /// 常駐の操作は、ロスト済みなら呼んだ時点の世代を載せた `DeviceLost`、それ以外は引数を読まずに
    /// `Unsupported { op, backend }` を返す（TASK-1826）。解放は何もしない。
    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        self.check_not_lost()?;
        Err(unsupported("create_residency_set"))
    }

    fn residency_set_add(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(unsupported("residency_set_add"))
    }

    fn residency_set_remove(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(unsupported("residency_set_remove"))
    }

    fn residency_set_commit(&self, _: &ResidencySetHandle) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(unsupported("residency_set_commit"))
    }

    fn release_residency_set(&self, _: ResidencySetHandle) {}

    fn set_residency_priority(
        &self,
        _: &BufferHandle,
        _: ResidencyPriority,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(unsupported("set_residency_priority"))
    }

    fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(unsupported("set_residency_limit"))
    }

    /// heap は device のメモリの性質の並びのまま。予算と使用量を読む手段はつないでいないので `QueryFailed`。
    /// 再利用の空きは再利用の一覧にあるバッファの和。
    fn memory_report(&self) -> MemoryReport {
        let lost = self.check_not_lost().is_err();
        let heaps = self.heap_sizes.iter().zip(&self.heap_kinds);
        let heaps = heaps.map(|(size, kinds)| {
            let size = if lost {
                MemoryValue::QueryFailed
            } else {
                MemoryValue::Bytes(*size)
            };
            HeapReport::new(
                *kinds,
                size,
                MemoryValue::QueryFailed,
                MemoryValue::QueryFailed,
            )
        });
        let buffers = self.lock();
        let held = buffers.blocks.held_memory(buffers.pool.bytes);
        MemoryReport::new(heaps.collect(), held, self.limits.max_buffer_bytes)
    }

    fn reset_peak_memory(&self) {
        self.lock().blocks.reset_peak();
    }

    /// 上限を扱わない。
    fn set_memory_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        self.check_not_lost()?;
        Err(ContractError::Unsupported {
            op: "set_memory_limit",
            backend: BACKEND,
        })
    }

    /// 手放しを扱わない。
    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        self.check_not_lost()?;
        Err(ContractError::Unsupported {
            op: "release_cached_memory",
            backend: BACKEND,
        })
    }

    /// 出来事を受けない。
    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        Err(ContractError::Unsupported {
            op: "take_memory_events",
            backend: BACKEND,
        })
    }

    refuse_placed_allocation!(BACKEND);

    refuse_managed_memory_ops!(BACKEND);

    refuse_heap_ops!(BACKEND);

    refuse_staging_write!(BACKEND);

    /// 対応付けを持たないので、呼び出しの中で callback を 1 回呼んで拒む。値は `map_unsupported` が決める。
    fn map_async(
        &self,
        _buffer: &BufferHandle,
        _mode: MapMode,
        _offset: u64,
        _len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        callback(self.map_unsupported("map_async"));
    }

    fn unmap(&self, _buffer: &mut BufferHandle) -> Result<(), ContractError> {
        self.map_unsupported("unmap")
    }

    fn mapped_range<'a>(
        &'a self,
        _buffer: &'a BufferHandle,
        _offset: u64,
        _len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.map_unsupported("mapped_range")
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _buffer: &'a mut BufferHandle,
        _offset: u64,
        _len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.map_unsupported("mapped_range_mut")
    }
}

impl VulkanDevice {
    /// バッファを明示に破棄する内部の入口。`free` と違い、ゼロ化も再利用の一覧への回しもせず native の資源として手放す。
    ///
    /// 別 device・表に無い識別子・世代違いのハンドルは何もしない。使った投入が 1 つでも終わっていなければ待たず拒まず、
    /// `free` と同じ保留の列に積み、既存の回収の点で手放す（TASK-337）。
    fn destroy_buffer(&self, buffer: BufferHandle) {
        let cancelled = {
            let mut buffers = self.lock();
            let Some(mut entry) = take_issued_buffer(&mut buffers, self.id, &buffer) else {
                return;
            };
            self.counts.record_freed();
            let cancelled = readback::take_cancelled(&mut buffers.reads, buffer.__backend_id());
            entry.release_to = ReleaseTo::Native;
            match plan_release(&entry.uses, |sequence| self.submission_unfinished(sequence)) {
                ReleaseStep::After => buffers.pending.push(entry.uses.clone(), entry),
                ReleaseStep::Now => self.release_entry(&mut buffers, entry),
            }
            cancelled
        };
        if let Some(payload) = readback::run_cancelled(cancelled) {
            resume_unwind(payload);
        }
    }

    /// 表から外したバッファを、項目の行き先に従って手放す。バッファの表の錠の中で、使った投入が全部終わったか
    /// 使っていないバッファにだけ呼ぶ。
    fn release_entry(&self, buffers: &mut Buffers, entry: BufferEntry) {
        match release_action(entry.release_to) {
            ReleaseAction::Retire => self.retire(buffers, entry),
            ReleaseAction::DestroyNative => {
                // 永続マップは `free_memory` が暗黙に解く（Vulkan は、マップ中のメモリを解放すると暗黙にアンマップする）ので、
                // ここで `unmap_memory` は呼ばない。`destroy_raw_buffer` の呼び出し条件は `bytes_mut` の借用が残らないこと。
                if let Some(device) = &self.native.device {
                    #[cfg(all(
                        test,
                        feature = "fault-injection",
                        feature = "native-blocking-wait"
                    ))]
                    self.native_destroy_calls.fetch_add(1, Ordering::SeqCst);
                    destroy_raw_buffer(device, entry.raw.buffer, Some(entry.raw.memory));
                    buffers.blocks.record_returned(&self.counts, entry.slot);
                }
            }
        }
    }

    /// 終端になった登録を投入済みの表から外し、錠を放してから呼ぶ。回収はしない。最初の panic の中身を返す。
    ///
    /// 外した後、錠を放してからロストの印を確定する（`settle_observed_loss`）。駆動の中の `classify` が観測したロストは、
    /// 通知の前に世代へ反映され、外した通知先にも残る登録にも `Lost` が届く。
    fn drive_callbacks_catching(&self) -> Option<PanicPayload> {
        let ready = {
            let mut state = self.submit.lock().unwrap_or_else(PoisonError::into_inner);
            let state = &mut *state;
            take_ready(
                &state.submissions,
                &mut state.registrations,
                self.current_generation(),
                |submitted| self.classify(submitted),
            )
        };
        let mut first_panic = self.settle_catching();
        if let Some(payload) = run_callbacks(ready, || self.current_generation()) {
            keep_first_panic(&mut first_panic, payload);
        }
        if let Some(payload) = self.drive_readbacks() {
            keep_first_panic(&mut first_panic, payload);
        }
        first_panic
    }

    /// `settle_observed_loss` を呼び、世代の古い登録への通知が panic しても巻き戻らず、最初の panic の中身を返す。
    /// 錠を持たずに呼ぶ。
    fn settle_catching(&self) -> Option<PanicPayload> {
        catch_unwind(AssertUnwindSafe(|| {
            let _ = self.settle_observed_loss();
        }))
        .err()
    }

    /// 駆動を今すぐ 1 回行う。通知先の panic は再送出する。返す値を決める前に呼び、駆動が観測したロストを、
    /// 呼び出し側へ返す結果と通知先へ渡す状態の両方に先に反映する。
    fn drive_now(&self) {
        if let Some(payload) = self.drive_callbacks_catching() {
            resume_unwind(payload);
        }
    }

    /// 操作が戻る時に `drive_callbacks_catching` を呼ぶ印。操作の先頭で作る。
    fn drive_on_return(&self) -> OnReturn<impl FnMut() -> Option<PanicPayload> + '_> {
        OnReturn(|| self.drive_callbacks_catching())
    }

    /// 世代の古い登録を全部外し、錠を放してから `Lost` で呼ぶ。世代の古い読み戻しにも `DeviceLost` を渡す。
    fn sweep_stale_callbacks(&self) -> Option<PanicPayload> {
        let mut first_panic = drive_locked(
            &self.submit,
            |state| take_stale(&mut state.registrations, self.current_generation()),
            || self.current_generation(),
        );
        if let Some(payload) = self.drive_readbacks() {
            keep_first_panic(&mut first_panic, payload);
        }
        first_panic
    }

    /// 作った時にロストしておらず、戻る時にロストしていれば、世代の古い登録に `Lost` を渡す印。
    /// ロストへ移す呼び出しの先頭で作る。
    fn sweep_on_loss(&self) -> OnReturn<impl FnMut() -> Option<PanicPayload> + '_> {
        let was_lost = self.lost.is_lost();
        OnReturn(move || {
            if !was_lost && self.lost.is_lost() {
                self.sweep_stale_callbacks()
            } else {
                None
            }
        })
    }

    /// device の世代を読む唯一の口。各操作は読んだ値で照らして払い出す。
    /// `check_not_lost` も読むが、その値はロスト済みのときに返す `DeviceLost` にだけ使う。
    fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// ロストの照らし。投入済みの表の未回収の投入の fence の状態を取得して印を立て（`observe_pending`）、印があればロストへ移し、
    /// ロスト済みなら呼んだ時点の世代を載せた `DeviceLost` を返す。錠を持たずに呼ぶ。
    fn check_not_lost(&self) -> Result<(), ContractError> {
        self.observe_pending();
        self.settle_observed_loss()
    }

    /// 投入の状態を取得し直し、ロスト済みか、ロストの印があれば真。ロストへ移さず、通知先も呼ばない（次の操作が行う）。
    /// `request` が、`Shared` の device を使い回す前に呼ぶ。
    fn loss_observed(&self) -> bool {
        self.observe_pending();
        loss_known(&self.loss_seen, &self.lost)
    }

    /// 対応付けの 4 つの操作の返し。ロスト済みなら `DeviceLost`、違えば `Unsupported`（`op` は操作の名前）。引数は照らさない。
    fn map_unsupported<T>(&self, op: &'static str) -> Result<T, ContractError> {
        self.check_not_lost()?;
        Err(ContractError::Unsupported {
            op,
            backend: BackendKind::Vulkan,
        })
    }

    /// 印があればロストへ移し（`enter_observed_loss` の `Err` はそのまま返す）、ロスト済みなら呼んだ時点の世代を載せた
    /// `DeviceLost` を返す。錠を持たずに呼ぶ。
    fn settle_observed_loss(&self) -> Result<(), ContractError> {
        let _sweep = self.sweep_on_loss();
        self.enter_observed_loss()?;
        lost_result(self.lost.is_lost(), self.current_generation())
    }

    /// 印があれば、device を理由 `Unknown` でロストへ移す（`enter_marked_loss`）。錠を持たずに呼ぶ（通知先は利用者のコード）。
    fn enter_observed_loss(&self) -> Result<(), ContractError> {
        enter_marked_loss(
            &self.loss_seen,
            &self.lost,
            &self.generation,
            &NEXT_GENERATION,
        )
    }

    /// 結果コードが `VK_ERROR_DEVICE_LOST` なら、ロストの印を立てる。印を立てるだけで、錠の中から呼んでよい。
    fn note_loss(&self, code: vk::Result) {
        if is_device_loss(code) {
            self.loss_seen.store(true, Ordering::Release);
        }
    }

    /// 投入済みの表の錠が空いていれば、未回収の投入の fence の状態を全部取得し、印を立てる（`classify`）。表は変えない
    /// （回収しない）。錠がほかの呼び出しに取られていれば何もしない（錠を持つ待ち・`poll` は、自分の結果を印にする）。
    fn observe_pending(&self) {
        observe_if_free(&self.submit, |state| {
            for submitted in state.submissions.pending.values() {
                self.classify(submitted);
            }
        });
    }

    /// 試験のビルドで、下位の呼び出し `call` に差し込んだ結果コードを返す。差し込みは消費しない。
    /// `get_fence_status` は、`fence_status_passes` の回数だけ差し込みを当てずに通す。
    #[cfg(test)]
    fn injected_result(&self, call: &'static str) -> Option<vk::Result> {
        // この device はスレッドをまたげないので、読んでから書き戻す。
        let passes = self.fence_status_passes.load(Ordering::SeqCst);
        if call == "get_fence_status" && passes > 0 {
            self.fence_status_passes.store(passes - 1, Ordering::SeqCst);
            return None;
        }
        self.injected_results
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(call)
            .copied()
    }

    /// バッファの表の錠を取る。錠を持ったまま panic した後も、表をそのまま使う。
    fn lock(&self) -> MutexGuard<'_, Buffers> {
        self.buffers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// ハンドルの持ち主を照らし、表の項目を返す。別 device は `DeviceMismatch`、世代違いと表に無い識別子は `InvalidArgument`。
    fn entry_mut<'a>(
        &self,
        map: &'a mut BTreeMap<u64, BufferEntry>,
        handle: &BufferHandle,
    ) -> Result<&'a mut BufferEntry, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if handle.__backend_generation() != self.current_generation() {
            return Err(ContractError::InvalidArgument(
                "buffer handle generation does not match the device".into(),
            ));
        }
        map.get_mut(&handle.__backend_id())
            .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))
    }

    /// 記録先がこの device の開いている表に無ければ `InvalidArgument`。
    fn ensure_encoder_open(&self, encoder: &CommandEncoder) -> Result<(), ContractError> {
        if self.open.is_open(encoder.__backend_id()) {
            Ok(())
        } else {
            Err(ContractError::InvalidArgument(
                "encoder is not open on this device".into(),
            ))
        }
    }

    /// ハンドル 1 本について、記録の時点の照らしに渡す事実を表から引く。下位の API を呼ばない。
    fn transfer_operand(&self, buffers: &Buffers, handle: &BufferHandle) -> TransferOperand {
        let generation = handle.__backend_generation();
        let entry = buffers
            .map
            .get(&handle.__backend_id())
            .map(|entry| TransferEntry {
                buffer_id: handle.__backend_id(),
                generation,
                issued_matches: entry.generation == generation,
                size_matches: handle.size() == entry.byte_len,
                usage: entry.usage,
                allocation_len: entry.byte_len,
            });
        TransferOperand {
            same_device: handle.__backend_device_id() == self.id,
            generation_current: generation == self.current_generation(),
            entry,
        }
    }

    /// 照らしを通った記録を、開いている記録先の列の末尾に足して記録の件数を 1 つ増やす。`Ok(None)` は何もしない。
    fn record_transfer(
        &self,
        encoder: &mut CommandEncoder,
        checked: Result<Option<TransferRecord>, ContractError>,
    ) -> Result<(), ContractError> {
        if let Some(record) = checked? {
            self.open.record(encoder.__backend_id(), record)?;
            encoder.__backend_record();
        }
        Ok(())
    }

    /// 通し番号の投入が終わっていないか。投入済みの表を回収してから答える。
    ///
    /// バッファの表の錠を握って呼ぶ（錠の順はバッファの表、次に投入済みの表）。
    fn submission_unfinished(&self, sequence: u64) -> bool {
        let mut state = self.lock_submit();
        self.reclaim_submitted(&mut state);
        state.submissions.is_unfinished(sequence)
    }

    /// 表から外したバッファの全バイトを 0 にして再利用の一覧へ回す。一覧の上限を超えるなら native の資源を解放する。
    ///
    /// バッファの表の錠の中で、使った投入が全部終わったか、使っていないバッファにだけ呼ぶ。
    fn retire(&self, buffers: &mut Buffers, mut entry: BufferEntry) {
        entry.raw.bytes_mut().fill(0);
        let key = (entry.byte_len, entry.usage.bits());
        if let Some(raw) = buffers.pool.put(key, entry.slot, entry.raw)
            && let Some(device) = &self.native.device
        {
            destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
            buffers.blocks.record_returned(&self.counts, entry.slot);
        }
    }

    /// 解放を保留したもののうち、使った投入が全部終わったものを手放す。バッファは再利用の一覧へ回し、描画先と中間のバッファは解放する。
    /// 両方の錠を握って呼ぶ。feature `hot-reload` のビルドでは、毎回パイプラインの表の錠も取り、置き換え済みの中身も破棄する。
    fn retire_finished(&self, buffers: &mut Buffers, state: &QueueState) {
        #[cfg(feature = "hot-reload")]
        self.release_artifacts(&mut self.lock_pipelines(), &state.submissions);
        if buffers.queries.has_pending()
            && let Some(device) = self.native.device.as_ref()
        {
            query::release_finished_pools(device, &mut buffers.queries, |sequence| {
                state.submissions.is_unfinished(sequence)
            });
        }
        #[cfg(feature = "graphics")]
        self.release_finished_targets(&mut buffers.targets, |sequence| {
            state.submissions.is_unfinished(sequence)
        });
        #[cfg(feature = "graphics")]
        if let Some(device) = self.native.device.as_ref() {
            let finished = buffers
                .staging
                .take_finished(|sequence| state.submissions.is_unfinished(sequence));
            for raw in finished {
                destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
            }
        }
        if buffers.pending.is_empty() {
            return;
        }
        let finished = buffers
            .pending
            .take_finished(|sequence| state.submissions.is_unfinished(sequence));
        for entry in finished {
            self.release_entry(buffers, entry);
        }
    }

    /// 回収の点の入口。保留が無ければ投入済みの表の錠を取らずに戻る。錠はバッファの表、次に投入済みの表の順に取る。
    fn release_finished(&self) {
        let mut buffers = self.lock();
        let idle = buffers.pending_releases() == 0 && !buffers.queries.has_pending();
        #[cfg(feature = "graphics")]
        let idle = idle && buffers.staging.is_empty();
        #[cfg(feature = "hot-reload")]
        let idle = idle && self.lock_pipelines().pending() == 0;
        if idle {
            return;
        }
        let mut state = self.lock_submit();
        self.reclaim_submitted(&mut state);
        self.retire_finished(&mut buffers, &state);
    }

    /// もう 1 回 `vkAllocateMemory` を呼んでよいかを、生きている確保の数から答える。バッファの表の錠の中で呼ぶ。
    ///
    /// `unlisted` は、この呼び出しで確保したが、まだ表に入れていない数。再利用の一覧を解放すれば足りるときは、
    /// 一覧を全部解放してから真を返す。`allocate` と描画先の作成が使う。
    fn admit_native_allocation(&self, buffers: &mut Buffers, unlisted: usize) -> bool {
        match plan_allocation_count(
            buffers.in_use_allocations().saturating_add(unlisted),
            buffers.pool.len(),
            self.max_memory_allocation_count,
        ) {
            AllocationCountPlan::Proceed => true,
            AllocationCountPlan::ReleasePool => {
                if let Some(device) = &self.native.device {
                    for (slot, raw) in buffers.pool.drain() {
                        destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
                        buffers.blocks.record_returned(&self.counts, slot);
                    }
                }
                true
            }
            AllocationCountPlan::Exhausted => false,
        }
    }

    /// `open_device` が捕捉した、メモリ型を選ぶ材料を返す。
    fn memory_table(&self) -> MemoryTable<'_> {
        MemoryTable {
            types: &self.memory_types,
            heap_sizes: &self.heap_sizes,
            max_allocation_size: self.max_memory_allocation_size,
        }
    }

    /// 新しいバッファを作り、`HOST_VISIBLE | HOST_COHERENT` のメモリを結び付けて永続にマップし、全バイトを 0 にする。
    ///
    /// 途中で失敗したら、作り終えた分を解放してから返す。メモリ不足は `AllocationFailed`、要る大きさが 1 回の確保の上限か、
    /// 性質の合うメモリ型のどのヒープの大きさも超えるときも `AllocationFailed`（`vkAllocateMemory` を呼ばない）、性質の合うメモリ型が
    /// 無いときとほかの失敗は `BackendFailure`。
    fn create_raw_buffer(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<RawBuffer, ContractError> {
        let device = self.native.device.as_ref().ok_or_else(|| {
            ContractError::DeviceUnavailable("allocate: device is not open".into())
        })?;
        let len = usize::try_from(byte_len)
            .map_err(|_| ContractError::InvalidArgument("length exceeds usize".into()))?;
        let info = vk::BufferCreateInfo::default()
            .size(byte_len)
            .usage(buffer_usage_flags(usage))
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: `device` は `native` が持つ生きている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無く、
        // 大きさは 1 以上で `max_buffer_bytes`（`maxBufferSize` 以下）以下、旗は 1.0 core のものだけ、共有は `EXCLUSIVE`。
        let buffer = unsafe { device.create_buffer(&info, None) }
            .map_err(|e| allocation_failure("create_buffer", byte_len, e))?;
        let discard_buffer = |e: ContractError| {
            destroy_raw_buffer(device, buffer, None);
            e
        };
        // SAFETY: `buffer` は直前にこの device から作った、破棄していないバッファ。
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        let memory_type_index = memory_type_for(
            self.memory_table(),
            requirements.size,
            requirements.memory_type_bits,
            byte_len,
        )
        .map_err(discard_buffer)?;
        // 1 バッファに 1 回の確保なので、専用確保の要件の有無によらず常に対象のバッファを指定した専用確保にする
        // （専用確保が必須のバッファでも要件を満たす。専用確保は 1.1 core で、このバックエンドの実効の版は 1.3 以上）。
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
        let allocate_info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type_index)
            .push_next(&mut dedicated);
        // SAFETY: `device` は生きている device。`allocate_info` と `dedicated` は呼び出しの間だけ生きる局所の値で、`pNext` は
        // `VkMemoryDedicatedAllocateInfo` の 1 つだけ。その `buffer` はこの device から作った、メモリを結び付けていない
        // バッファ。メモリ型の添字は `MemoryTable::select` がこの物理 device のメモリ型の中から選んだもので、大きさは 1 回の確保の
        // 上限とその型のヒープの大きさの両方以下、型は有効にしていない機能（`protectedMemory`・`deviceCoherentMemory`）の要らないもの。
        let memory = unsafe { device.allocate_memory(&allocate_info, None) }
            .map_err(|e| discard_buffer(allocation_failure("allocate_memory", byte_len, e)))?;
        let discard_both = |e: ContractError| {
            destroy_raw_buffer(device, buffer, Some(memory));
            e
        };
        // SAFETY: `buffer` はメモリを結び付けていないバッファ、`memory` は `buffer` の要る大きさで、要るメモリ型の
        // ビットに含まれる型から確保したメモリ。offset 0 は整列の要求を満たす。
        unsafe { device.bind_buffer_memory(buffer, memory, 0) }
            .map_err(|e| discard_both(allocation_failure("bind_buffer_memory", byte_len, e)))?;
        // SAFETY: `memory` は `HOST_VISIBLE` のメモリ型から確保した、マップしていないメモリで、offset 0 から
        // `WHOLE_SIZE` をマップする。旗は無い。
        let pointer =
            unsafe { device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()) }
                .map_err(|e| discard_both(allocation_failure("map_memory", byte_len, e)))?;
        let mapped = NonNull::new(pointer.cast::<u8>()).ok_or_else(|| {
            discard_both(ContractError::BackendFailure {
                op: "allocate",
                backend: BACKEND,
                detail: "map_memory: returned a null pointer".into(),
            })
        })?;
        let mut raw = RawBuffer {
            buffer,
            memory,
            mapped,
            len,
            memory_bytes: allocate_info.allocation_size,
        };
        raw.bytes_mut().fill(0);
        Ok(raw)
    }
}

/// 投入の部品（錠の取得・fence の分類・回収・空の投入）。
impl VulkanDevice {
    /// 投入済みの表の錠を取る。poison されていても中身を使う。
    fn lock_submit(&self) -> MutexGuard<'_, QueueState> {
        self.submit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// fence の状態を分類する。`SUCCESS` は完了、`NOT_READY` は未完了、`ERROR_DEVICE_LOST` だけが失敗。
    /// それ以外の失敗（メモリ不足など）は仕事が GPU に残っている可能性があるので、未完了として表に残す。
    /// `ERROR_DEVICE_LOST` は、資源が使用中かの判定では fence が signaled だったのと同じなので、解放してよい失敗として扱う
    /// （失敗として外した投入が参照するバッファも、同じ扱いで保留から回収する）。
    fn classify(&self, submitted: &Submitted) -> GroupState {
        let Some(device) = &self.native.device else {
            return GroupState::Failed;
        };
        // SAFETY: `fence` はこの device から作った、まだ破棄していない fence（表が持つ間は破棄しない）。
        // 状態の取得は fence を変えず、queue には触らない。
        let status = unsafe { device.get_fence_status(submitted.fence) };
        #[cfg(test)]
        let status = substitute_fence_status(status, self.injected_result("get_fence_status"));
        if let Err(code) = status {
            self.note_loss(code);
        }
        group_state_of(status)
    }

    /// 完了・失敗した先頭の投入を表から外して解放する。呼ぶのは投入済みの表の錠を握っている間。
    fn reclaim_submitted(&self, state: &mut QueueState) {
        let (Some(device), Some(pool)) = (&self.native.device, self.native.command_pool) else {
            return;
        };
        state.submissions.reclaim(
            |submitted| self.classify(submitted),
            |submitted| release_submitted(device, pool, submitted),
            || self.loss_seen.load(Ordering::Acquire) || self.lost.is_lost(),
        );
    }

    /// command buffer を `count` 個作り、`record` に添字と一緒に渡して命令を記録し、1 回の `vkQueueSubmit` に fence 付きで積む。
    ///
    /// `record` が何も記録しない command buffer は空のまま終える。`vkQueueSubmit` より前の段の失敗と、`vkQueueSubmit` の
    /// 影響なしと言える失敗（`submit_had_no_effect`）では、作り終えた fence と command buffer をその場で解放してから失敗を
    /// 返す。`vkQueueSubmit` のほかの失敗は、失敗の値を `Submitted::refused` に付けた `Ok` で返すので、呼び出し側は、記録が
    /// 触った資源へ番号を付けた後に必ず `Submissions::confirm_queued` を通す。呼ぶのはバッファの表と投入済みの表の錠を握っている間
    /// （queue と command pool の外部同期、命令が指すバッファの生存）。
    ///
    /// `hand_over` は、`vkQueueSubmit` より前の準備が全部済んだ後に 1 回だけ呼ぶ。`Err` なら積まずにその値を返す。呼んだ後に
    /// この関数が `Err` を返しても、付け替えは戻さない。
    fn submit_recorded(
        &self,
        queue: vk::Queue,
        count: usize,
        record: impl Fn(&ash::Device, usize, vk::CommandBuffer),
        hand_over: impl FnOnce() -> Result<(), ContractError>,
        generation: u64,
        call: &'static str,
    ) -> Result<Submitted, ContractError> {
        let (Some(device), Some(pool)) = (&self.native.device, self.native.command_pool) else {
            return Err(ContractError::BackendFailure {
                op: call,
                backend: BACKEND,
                detail: "device is not available".into(),
            });
        };
        let fail = |api: &'static str, result: vk::Result| {
            self.note_loss(result);
            submit_failure(api, result, generation)
        };
        let count = u32::try_from(count).map_err(|_| ContractError::BackendFailure {
            op: call,
            backend: BACKEND,
            detail: "too many command buffers".into(),
        })?;
        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(count);
        // SAFETY: `pool` はこの device から作った command pool で、錠を握っているので外部同期は保たれる。
        // `alloc_info` は呼び出しの間だけ生きる局所の値で、個数は呼び出し側が渡した 1 以上の値。
        let command_buffers = unsafe { device.allocate_command_buffers(&alloc_info) }
            .map_err(|e| fail("allocate_command_buffers", e))?;
        let mut submitted = Submitted {
            fence: vk::Fence::null(),
            command_buffers,
            refused: None,
        };
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        for index in 0..submitted.command_buffers.len() {
            let command_buffer = submitted.command_buffers[index];
            // SAFETY: `command_buffer` は上で `pool` から確保した初期状態の primary command buffer で、
            // まだ投入していない。錠を握っているので pool への外部同期は保たれる。`begin_info` は呼び出しの間だけ生きる。
            let begun = unsafe { device.begin_command_buffer(command_buffer, &begin_info) };
            if let Err(e) = begun {
                release_submitted(device, pool, submitted);
                return Err(fail("begin_command_buffer", e));
            }
            record(device, index, command_buffer);
            // SAFETY: `command_buffer` は直前に `begin` した recording 状態の command buffer で、間に記録したのは `record` の命令だけ。
            // `issue_recorded` は、render pass の外のバリア・コピー・塗りつぶし・問合せのリセットと時刻の書き込みと結果の写し、
            // パイプラインとセットの束縛・push constant・dispatch・描画先からの写しと、その前に置く、描画先を 0 で消去するだけの始めて終える
            // 動的な描画（`render_submit::record_zero_fills`）だけを渡す（命令の無い記録先は空のまま）。`issue_render` は、始めた動的な
            // 描画を終える命令の列を渡す（`render_submit::render_commands`）。
            let ended = unsafe { device.end_command_buffer(command_buffer) };
            if let Err(e) = ended {
                release_submitted(device, pool, submitted);
                return Err(fail("end_command_buffer", e));
            }
        }
        let fence_info = vk::FenceCreateInfo::default();
        // SAFETY: `fence_info` は呼び出しの間だけ生きる局所の値（signaled のフラグは立てない）。`device` は生きている。
        match unsafe { device.create_fence(&fence_info, None) } {
            Ok(fence) => submitted.fence = fence,
            Err(e) => {
                release_submitted(device, pool, submitted);
                return Err(fail("create_fence", e));
            }
        }
        if let Err(e) = hand_over() {
            release_submitted(device, pool, submitted);
            return Err(e);
        }
        // 試験のビルドで `queue_submit` に差し込みがあれば、投入せずにその結果コードの失敗として返す。下位の API を呼んで
        // いないので、どの結果コードでもその場で解放してよい。
        #[cfg(test)]
        if let Some(code) = self.injected_result("queue_submit") {
            release_submitted(device, pool, submitted);
            return Err(fail("queue_submit", code));
        }
        // 仕込みがあれば、見張りを起こしてから門の semaphore を待つ投入にする（feature `fault-injection` のビルドだけ）。
        // 錠の順は投入の表、次に門。門の錠は投入の後まで握る。
        #[cfg(feature = "fault-injection")]
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(feature = "fault-injection")]
        if let Err(e) = gate_expiry_failure(&gate, call) {
            release_submitted(device, pool, submitted);
            return Err(e);
        }
        #[cfg(feature = "fault-injection")]
        let gate_wait = match gate.values.next_wait() {
            Ok(None) => None,
            Ok(Some(value)) => match gate.semaphore {
                Some(semaphore) => Some((value, semaphore)),
                None => {
                    release_submitted(device, pool, submitted);
                    return Err(ContractError::BackendFailure {
                        op: call,
                        backend: BACKEND,
                        detail: "gate is not available".into(),
                    });
                }
            },
            Err(()) => {
                release_submitted(device, pool, submitted);
                return Err(ContractError::BackendFailure {
                    op: call,
                    backend: BACKEND,
                    detail: "gate is not available".into(),
                });
            }
        };
        #[cfg(feature = "fault-injection")]
        if let Some((value, _)) = gate_wait
            && let Err(e) = spawn_gate_expiry(&self.gate, value, call)
        {
            release_submitted(device, pool, submitted);
            return Err(e);
        }
        #[cfg(feature = "fault-injection")]
        let wait_values = [gate_wait.map_or(0, |(value, _)| value)];
        #[cfg(feature = "fault-injection")]
        let wait_semaphores = [gate_wait.map_or(vk::Semaphore::null(), |(_, semaphore)| semaphore)];
        #[cfg(feature = "fault-injection")]
        let wait_stages = [vk::PipelineStageFlags::ALL_COMMANDS];
        #[cfg(feature = "fault-injection")]
        let mut timeline_submit =
            vk::TimelineSemaphoreSubmitInfo::default().wait_semaphore_values(&wait_values);
        let submit_info = vk::SubmitInfo::default().command_buffers(&submitted.command_buffers);
        #[cfg(feature = "fault-injection")]
        let submit_info = if gate_wait.is_some() {
            submit_info
                .wait_semaphores(&wait_semaphores)
                .wait_dst_stage_mask(&wait_stages)
                .push_next(&mut timeline_submit)
        } else {
            submit_info
        };
        // SAFETY: `queue` はこの device の queue で、錠を握っているので外部同期は保たれる。`submit_info` は
        // 呼び出しの間だけ生きる局所の値で、command buffer は終わらせた列、signal は無い。
        // feature `fault-injection` のビルドで門を仕込んだときだけ、待ちのセマフォが 1 つ（門の timeline semaphore を
        // 値 1 以上で、`pNext` の `VkTimelineSemaphoreSubmitInfo` が値を持ち、段の mask は 1 つ）入り、
        // それらの配列も呼び出しの間だけ生きる局所の値。
        // `fence` は未 signaled で、ほかの投入が使っていない。メモリ不足の 2 つの失敗で Vulkan の仕様が影響なしと保証するのは、
        // command buffer が参照する資源・同期の物と、`submit_info` の semaphore まで。command buffer の状態と `fence` は名指し
        // していないので、この 2 つの失敗では投入が積まれず、command buffer は pending にならず `fence` も使われない、という
        // 前提に立って、その場で解放する。ほかの失敗では（`ERROR_DEVICE_LOST` は積まれたのと同じ扱い）、command buffer・
        // `fence`・記録が触る資源を GPU の処理が使っている可能性があるので、`after_queue_submit` が解放せずに持たせる。
        let queued = unsafe { device.queue_submit(queue, &[submit_info], submitted.fence) };
        // 試験のビルドで `queue_submit_result` に差し込みがあれば、実際に積んだ投入の結果だけを置き換える。影響なしと言える
        // 結果コードは、積んだ資源をその場で解放させるので当てない。
        #[cfg(test)]
        let queued = match self.injected_result("queue_submit_result") {
            Some(code) if !submit_had_no_effect(code) => queued.and(Err(code)),
            _ => queued,
        };
        #[cfg(feature = "fault-injection")]
        if let Some((value, _)) = gate_wait {
            if queued.is_ok() {
                gate.values.issue(value);
            } else {
                // 積まれていないと言えない失敗でも、値は使い切るので、見張り・`open_gate`・`Drop` がこの値まで開ける。
                gate.values.skip(value);
            }
        }
        after_queue_submit(
            queued,
            submitted,
            |code| fail("queue_submit", code),
            |submitted| release_submitted(device, pool, submitted),
            |submitted, error| submitted.refused = Some(error),
        )
    }

    /// 記録先ごとの記録の列をバッファの表に照らし直し、command buffer に積んで投入し、通し番号を返す。
    ///
    /// 照らし直しで外れれば何も積まずに `InvalidArgument`。dispatch の記録があれば、件ごとに記述子セットを取って書き、
    /// 取れなければ何も積まずに失敗を返す。描画先からの写しがあれば、破棄した描画先を拒み、中間のバッファを作り、中身の無い
    /// 描画先を最初の command buffer の先頭で 0 で埋める。これらの失敗は番号を消費しない。投入が通れば、記録が触ったバッファと
    /// 取ったセットと描画先を使う投入としてこの番号を覚える。`vkQueueSubmit` が積まれていないと言えない失敗を返したときも、
    /// 同じ資源にこの番号を覚えさせてから番号を待避させ、失敗を返す（番号は使い切る）。バッファの表と投入済みの表の錠を握って呼ぶ（確かめと登録は同じ錠の中）。
    /// パイプラインの表の錠は、セットを取る前から番号を付けるまで握る。`ids` は `groups` の記録先の識別子で、dispatch があれば、
    /// 記録先が使う中身をこの投入の分へ付け替える。
    fn issue_recorded(
        &self,
        buffers: &mut Buffers,
        state: &mut QueueState,
        ids: &[u64],
        groups: &[Vec<TransferRecord>],
        generation: u64,
        call: &'static str,
    ) -> Result<u64, ContractError> {
        // 製品のビルドでは、dispatch のパイプラインの出どころを、走らせてよい一覧に照らす。
        // dispatch の無い投入は、この関数の中ではパイプラインの表の錠を取らない（feature `hot-reload` のビルドでは、
        // この前の `retire_finished` が、どの投入でも取る）。
        if !compute::PIPELINE_CREATION_ENABLED {
            let mut used = groups
                .iter()
                .flatten()
                .filter_map(|record| match record {
                    TransferRecord::Dispatch(dispatch) => Some(dispatch.pipeline),
                    _ => None,
                })
                .peekable();
            if used.peek().is_some() {
                let pipelines = self
                    .pipelines
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                compute::check_pipeline_origins(
                    used,
                    |key| pipelines.origin_of(key),
                    compute::PRODUCT_RUNNABLE_ORIGINS,
                )?;
            }
        }
        let mut jobs = plan_transfers(
            groups,
            |id| {
                buffers
                    .map
                    .get(&id)
                    .map(|entry| (entry.generation, entry.byte_len))
            },
            generation,
        )?;
        readback::check_not_waiting(
            &buffers.reads,
            &buffers.blocking_reads,
            groups
                .iter()
                .flatten()
                .flat_map(TransferRecord::buffers)
                .map(|buffer| buffer.buffer_id),
        )?;
        query::check_recorded_query_sets(
            groups
                .iter()
                .flatten()
                .filter_map(TransferRecord::query_set),
            |id| buffers.queries.generation_of(id),
            generation,
        )?;
        let resolve_dsts = query::check_submission_resolves(groups, &buffers.resolves)?;
        #[cfg(feature = "graphics")]
        let copies = self.prepare_target_copies(buffers, state, &mut jobs)?;
        // コピーだけの投入は、ここでは `create_pipeline` が握る錠を待たない（feature `hot-reload` のビルドでは、
        // この前の `retire_finished` が待つ）。
        let mut pipelines = jobs
            .iter()
            .flatten()
            .any(|job| matches!(job, TransferJob::Dispatch { .. }))
            .then(|| {
                self.pipelines
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
            });
        let mut taken = compute::TakenSets::new();
        if let Some(table) = pipelines.as_deref_mut() {
            self.assign_dispatch_targets(
                buffers, state, table, &mut jobs, &mut taken, generation, call,
            )?;
        }
        let buffer_of = |id: u64| {
            let buffer = buffers.map.get(&id).map(|entry| entry.raw.buffer);
            #[cfg(feature = "graphics")]
            let buffer = buffer.or_else(|| copies.staging_buffer(id));
            buffer
        };
        let commands = jobs
            .iter()
            .map(|group| command_plan(group, buffer_of, |id| buffers.queries.pool_of(id)))
            .collect::<Result<Vec<_>, _>>()?;
        let used: BTreeSet<u64> = query::used_query_sets(&jobs);
        let commands = query::prepend_query_heads(
            commands,
            !used.is_empty(),
            &buffers.queries.first_use_resets(&used),
        );
        let queue = state.queue;
        let record = |device: &ash::Device, index: usize, command_buffer| {
            #[cfg(feature = "graphics")]
            if index == 0 {
                render_submit::record_zero_fills(device, command_buffer, copies.fills());
            }
            for command in &commands[index] {
                record_transfer_command(device, command_buffer, *command);
            }
        };
        buffers
            .queries
            .forget_finished(&used, |sequence| state.submissions.is_unfinished(sequence));
        let first_used = buffers.queries.uninitialized(&used);
        let mut handed = None;
        let hand_over = || {
            if let Some(table) = pipelines.as_deref_mut() {
                handed = Some(table.hand_over(ids)?);
            }
            Ok(())
        };
        let sequence = query::issue_marking(&mut buffers.queries, &used, || {
            state.submissions.issue(|| {
                self.submit_recorded(queue, commands.len(), record, hand_over, generation, call)
            })
        })?;
        // 番号を払い出したら、積まれていないと言えない失敗でも結ぶ。その投入の fence の完了を確かめるまで残る。
        // 払い出さなかった失敗では結ばずに捨て、中身は device の `Drop` まで残す。
        if let (Some(table), Some(handed)) = (pipelines.as_deref_mut(), handed) {
            table.issued(handed, sequence);
        }
        mark_buffers(
            &mut buffers.map,
            jobs.iter().flatten().flat_map(TransferJob::buffer_ids),
            sequence,
            &state.submissions,
        );
        #[cfg(feature = "graphics")]
        copies.commit(buffers, sequence, state);
        for id in resolve_dsts {
            buffers.resolves.register_resolve(id, sequence);
        }
        if let Some(table) = pipelines.as_deref_mut() {
            table.mark_submitted(&taken, sequence);
        }
        // 触った資源の全部に番号を付けた後に確かめる。中間のバッファも、`copies.commit` が持つ列へ移している。
        let confirmed = state
            .submissions
            .confirm_queued(sequence, |submitted| submitted.refused.take());
        if confirmed.is_err() {
            // 最初のリセットが走ったか分からないので、次の投入でもう 1 回リセットする。
            buffers.queries.require_reset(&first_used);
        }
        confirmed
    }

    /// 全部の dispatch の件の書き込みの列を作ってから、件ごとに記述子セットを取って `target` を埋める。
    ///
    /// バッファの表・投入済みの表・パイプラインの表の錠を握る `issue_recorded` から呼ぶ。
    #[allow(clippy::too_many_arguments)]
    fn assign_dispatch_targets(
        &self,
        buffers: &Buffers,
        state: &QueueState,
        table: &mut compute::PipelineTable,
        jobs: &mut [Vec<TransferJob<'_>>],
        taken: &mut compute::TakenSets,
        generation: u64,
        call: &'static str,
    ) -> Result<(), ContractError> {
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::BackendFailure {
                op: call,
                backend: BACKEND,
                detail: "device is not available".into(),
            });
        };
        let planned = jobs
            .iter_mut()
            .flatten()
            .filter_map(|job| match job {
                TransferJob::Dispatch { record, target } => Some(
                    dispatch::binding_writes(record, |id| {
                        buffers
                            .map
                            .get(&id)
                            .map(|entry| (entry.raw.buffer, entry.byte_len))
                    })
                    .map(|writes| (record.pipeline, writes, target)),
                ),
                _ => None,
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (key, writes, target) in planned {
            let found = table
                .take_target(device, key, &writes, taken, |sequence| {
                    state.submissions.is_unfinished(sequence)
                })
                .map_err(|error| {
                    if let compute::TakeTargetError::Allocation(result) = error {
                        self.note_loss(result);
                    }
                    take_target_failure(error, generation)
                })?;
            *target = Some(found);
        }
        Ok(())
    }

    /// `submit`・`submit_many` の錠の中の段。錠はバッファの表、次に投入済みの表の順に取り、関数を出るときに放す。
    ///
    /// 世代を取得し、投入済みの表と解放の保留を回収する。回収でロストの印が立っていれば、何も投入せずに取得した世代の
    /// `DeviceLost`（呼び出し側が錠の外でロストへ移してから値を決める）。立っていなければ `check` を通し、記録先を受け取って
    /// 投入し、取得した世代と通し番号を返す。ロストの後は投入せず、token を返さない。
    fn issue_locked(
        &self,
        ids: &[u64],
        call: &'static str,
        check: impl FnOnce(u64) -> Result<(), ContractError>,
    ) -> Result<(u64, u64), ContractError> {
        let mut buffers = self.lock();
        let mut state = self.lock_submit();
        let generation = self.current_generation();
        self.reclaim_submitted(&mut state);
        self.retire_finished(&mut buffers, &state);
        if self.loss_seen.load(Ordering::Acquire) {
            return Err(ContractError::DeviceLost { generation });
        }
        check(generation)?;
        let groups = self.open.claim(ids)?;
        // どの戻り道でも、取り出した記録先を控える。付け替えた分には効かない。
        #[cfg(feature = "hot-reload")]
        let _claimed = crate::pipeline_artifacts::ClaimedEncoders::new(&self.open.closed, ids);
        let sequence =
            self.issue_recorded(&mut buffers, &mut state, ids, &groups, generation, call)?;
        Ok((generation, sequence))
    }
}

/// device の要る試験が確保の回数を読む口。試験のビルドだけにある。
#[cfg(test)]
impl VulkanDevice {
    /// 試験のビルドだけにある確保の回数の計数を読む。
    fn test_native_allocation_calls(&self) -> u64 {
        self.native_allocation_calls.load(Ordering::SeqCst)
    }
}

/// device の要る試験が再利用の証拠を読む口。試験のビルドだけにある。
#[cfg(all(test, feature = "native-blocking-wait"))]
impl VulkanDevice {
    fn test_pool_reuse_count(&self) -> u64 {
        self.lock().pool.reuse_count
    }

    fn test_pool_slot_match_count(&self) -> u64 {
        self.lock().pool.slot_match_count
    }

    fn test_pool_len(&self) -> usize {
        self.lock().pool.entries
    }

    fn test_slot_of(&self, handle: &BufferHandle) -> Option<u64> {
        self.lock()
            .map
            .get(&handle.__backend_id())
            .map(|entry| entry.slot)
    }
}

impl CommandQueue for VulkanDevice {
    /// 記録先の識別子を払い出し、この device の開いている集合に入れる。下位の API は呼ばない。
    fn create_encoder(&self) -> CommandEncoder {
        let closer: Arc<dyn __BackendSharedEncoderCloser> = self.open.clone();
        match __backend_next_encoder_id() {
            Some(id) => {
                self.open.open(id);
                CommandEncoder::__backend_new_shared(id, closer)
            }
            // 識別子が尽きたときの 0 は集合に入れない。投入は `InvalidArgument` で拒まれる。
            None => CommandEncoder::__backend_new_shared(0, closer),
        }
    }

    /// 記録先を投入し、完了を待たずに印を返す。
    ///
    /// 錠はバッファの表、次に投入済みの表の順に取る。最初に投入済みの表と解放の保留を回収する。空でない `wait` は
    /// `Unsupported`、記録先がこの device の開いている表に無ければ `InvalidArgument` で、どちらも何も投入しない。
    /// 記録の列のバッファが 1 本でも解放済みなら、何も積まずに `InvalidArgument`。通れば、記録の列を command buffer に
    /// 積んで fence 付きで投入して表に積む。失敗したときは番号を消費せず、投入済みの表を変えない。ただし、下位の投入が
    /// メモリ不足のほかの失敗を返したときは、積まれた可能性があるものとして番号を使い切り、記録が触ったバッファ・描画先・
    /// 問合せの組を、その投入の完了を確かめるまで使用中のまま持つ（確かめられなければ device の破棄まで）。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn submit(
        &self,
        mut commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.check_not_lost()?;
        let issued = self.issue_locked(&[commands.__backend_id()], "submit", |_| {
            reject_wait("submit(wait)", wait)
        });
        // 駆動が観測したロストは、積んだ投入の印を捨てずに後の呼び出しと通知で伝える。
        self.drive_now();
        let (generation, sequence) = match issued {
            Ok(issued) => issued,
            Err(error) => {
                self.settle_observed_loss()?;
                return Err(error);
            }
        };
        commands.__backend_disarm_closer();
        Ok(SubmitToken::__backend_new(generation, sequence, self.id))
    }

    /// 複数の記録先を 1 回の投入に積み、印を 1 つ返す。
    ///
    /// 錠の順と回収は `submit` と同じ。続けて `after` の持ち主・空の列・空でない `wait` の順に照らし、
    /// 開いていない記録先（重複を含む）が 1 つでもあれば `InvalidArgument`。全部の記録先の記録の列のバッファを照らし直し、
    /// 1 本でも解放済みなら `InvalidArgument`。どれも何も投入せず、番号を消費しない（下位の投入の失敗は `submit` と同じ）。通れば、記録先ごとの command buffer を
    /// 渡した順で 1 回の fence 付きの投入に積み、印を 1 つ返す。
    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す（`check_not_lost`）。
    fn submit_many(
        &self,
        mut commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.check_not_lost()?;
        let ids: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
        let issued = self.issue_locked(&ids, "submit_many", |generation| {
            precheck_submit_many(ids.len(), after, wait, self.id, generation)
        });
        // 駆動が観測したロストは、積んだ投入の印を捨てずに後の呼び出しと通知で伝える。
        self.drive_now();
        let (generation, sequence) = match issued {
            Ok(issued) => issued,
            Err(error) => {
                self.settle_observed_loss()?;
                return Err(error);
            }
        };
        for command in &mut commands {
            command.__backend_disarm_closer();
        }
        Ok(SubmitToken::__backend_new(generation, sequence, self.id))
    }

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        if residency_sets.is_empty() {
            return self.submit_many(commands, after, wait);
        }
        self.check_not_lost()?;
        Err(unsupported("submit_with_residency_sets"))
    }

    /// 待たずに印の完了の状態を答える。
    ///
    /// 印の持ち主を照らして通らなければ `Lost`。通れば解放の保留と投入済みの表を回収してから、`Pending`・`Complete`・
    /// `Lost` を返す。
    /// 答えを決める観測と同じ錠の中で終端の登録を外し、答えが終端ならその登録を戻る前にこの呼び出しの中で呼ぶ。
    /// 持ち主の合わない印でも、ロストしていなければ登録済みの完了を戻る前に呼ぶ。
    /// ロスト済みなら、ロストの前の印にも今の世代の印にも `Lost` を返す。
    fn poll(&self, token: SubmitToken) -> CompletionState {
        let state = self.poll_state(token);
        if state == CompletionState::Complete {
            self.lock().resolves.observe_poll(token.sequence, state);
        }
        state
    }

    /// 印の投入の完了を、1 回だけ通知先へ渡す。`Pending` は渡さない。錠を持ったまま呼ばない。
    ///
    /// 登録の時点で終端なら、この呼び出しの中で呼んで登録しない。終わっていなければ登録して戻り、後の `submit`・`submit_many`・
    /// `poll`・`poll_ex`・`poll_device`・`wait_blocking`・`wait_device`（`wait_*` は feature `native-blocking-wait` の下）・
    /// `allocate`・`on_complete`・device の破棄の中で終端と分かった時に、その呼び出しを行ったスレッドで呼ぶ。値は `poll` と同じ判定で、別の device の印・世代違いの印・
    /// 払い出していない番号・ロストした device は、登録せずにその場で `Lost`。ロストへ移った時は、登録した世代の古い
    /// ものにも `Lost` を 1 回渡す。回収はしない。登録した通知先は device が持つので、通知先が同じ device を共有する強い参照
    /// （`Arc` など）を持つと循環して破棄が走らない。通知先は device を強く参照しない。
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        let _drive = self.drive_on_return();
        let mut first_panic = None;
        // ロストの照らし。古い登録への通知が panic しても、この呼び出しの通知先へ状態を渡してから再送出する。
        let lost = match catch_unwind(AssertUnwindSafe(|| self.check_not_lost())) {
            Ok(checked) => checked.is_err(),
            Err(payload) => {
                first_panic = Some(payload);
                true
            }
        };
        let ready = if lost {
            Some((callback, CompletionState::Lost))
        } else {
            let ready = {
                let mut state = self.lock_submit();
                let state = &mut *state;
                let current = self.current_generation();
                let owner_ok = check_token_owner(&token, self.id, current).is_ok();
                register_or_settle(
                    &state.submissions,
                    &mut state.registrations,
                    owner_ok,
                    self.lost.is_lost(),
                    token.generation,
                    token.sequence,
                    callback,
                    |submitted| self.classify(submitted),
                )
            };
            // 錠を放してから、`classify` が観測したロストを確定する（`poll` と同じ）。
            if let Some(payload) = self.settle_catching() {
                keep_first_panic(&mut first_panic, payload);
            }
            ready
        };
        if let Some((callback, state)) = ready {
            let delivered = vec![(callback, token.generation, state)];
            if let Some(payload) = run_callbacks(delivered, || self.current_generation()) {
                keep_first_panic(&mut first_panic, payload);
            }
        }
        if let Some(payload) = first_panic {
            resume_unwind(payload);
        }
    }

    /// 印の投入の完了を、投入済みの表の錠を握ったまま `vkWaitForFences` で待つ。
    ///
    /// 錠の中で、回収 → ロスト済み（呼んだ時点の世代の `DeviceLost`）→ 別 device（`DeviceMismatch`）→ 世代違い（印の世代の
    /// `DeviceLost`）→ 払い出していない番号（待たずに `InvalidArgument`）→ 待ちの失敗の印（記録した値）→ 失敗の集合
    /// （`DeviceLost`）→ 回収済み（`Ok`）の順に照らし、どれにも当たらなければ待つ。`None` は締め切りなし。
    /// feature `fault-injection` のビルドは `WAIT_SLICE` 以下の小分けで待ち、小分けの前ごとに門の見張りが残した失敗を見て、
    /// 残っていれば `wait_blocking` の名前の `BackendFailure` を返す（印は付けない）。ほかのビルドは 1 回で待つ。
    /// 待った後は、完了なら回収して `Ok`、`TIMEOUT` は `Timeout`、`ERROR_DEVICE_LOST` は `DeviceLost`（device はロストへ移り、
    /// 世代を取り直す）、ほかの失敗は
    /// `BackendFailure` を返して番号に印を付ける（印を付けるかは `WaitFailure` の型で決める）。印の付いた番号の資源は
    /// 表から外して持ち、後の回収がその投入自身の fence の完了を確かめたら手放す（使ったバッファは使用中でなくなる）。
    /// device のロストと状態の取得の失敗では `Drop` まで持つ。後ろの番号の回収は続ける。印の値は、手放した後も変わらない。どの結果でも、投入済みの表の錠を放してから解放の保留を回収する。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.wait_and_drive(token, timeout, true)
    }

    /// 引数を照らし、全部を通れば dispatch を記録先に積む。GPU への記録と投入は `submit`・`submit_many` が行う。
    /// 拒否では記録先もパイプラインの中身も変えない。
    ///
    /// 照らす順は、ロスト、生成の門（閉じたビルドは `Unsupported`）、記録先、パイプラインの device と表、束縛のハンドル
    /// （渡された順）、用途、`dispatch_dims`、slot と定数、`offset`、カーネルの事実、記述子セットの上限。
    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !compute::PIPELINE_CREATION_ENABLED {
            return Err(unsupported("dispatch_ex"));
        }
        self.ensure_encoder_open(encoder)?;
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = pipeline.__backend_id();
        let info = self
            .pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .dispatch_info(id);
        let Some((key, slots, facts)) = info else {
            return Err(ContractError::InvalidArgument(
                "dispatch_ex: unknown pipeline".into(),
            ));
        };
        let mut usages = Vec::with_capacity(bindings.len());
        let buffer_args = {
            let buffers = self.lock();
            bindings
                .iter()
                .map(|binding| {
                    let entry =
                        check_transfer_operand(self.transfer_operand(&buffers, binding.buffer))?;
                    usages.push(entry.usage);
                    Ok(dispatch::DispatchBufferArg {
                        slot: binding.slot,
                        buffer: RecordedBuffer {
                            buffer_id: entry.buffer_id,
                            generation: entry.generation,
                        },
                        offset: binding.offset,
                        buffer_len: entry.allocation_len,
                    })
                })
                .collect::<Result<Vec<_>, ContractError>>()?
        };
        for usage in usages {
            check_transfer_usage("dispatch_ex", usage, UsageRole::StorageBinding)?;
        }
        dispatch::check_dispatch_dims(dispatch_dims, self.limits.max_dispatch_dims)?;
        let const_args: Vec<(u32, &[u8])> = consts.iter().map(|c| (c.slot, c.bytes)).collect();
        let mut record =
            dispatch::check_dispatch_record(key, &slots, &buffer_args, &const_args, dispatch_dims)?;
        dispatch::check_binding_offsets(&buffer_args, self.min_storage_buffer_offset_alignment)?;
        let memory: Vec<u32> = threadgroup_memory.iter().map(|m| m.bytes).collect();
        record.narrowed = dispatch::check_kernel_facts(
            facts,
            &record,
            &buffer_args,
            threads_per_threadgroup,
            &memory,
        )?;
        // 上限の照らしと記録は、投入済みの表の同じ錠の中で行う。
        let recorded = {
            let mut state = self.lock_submit();
            check_set_limit(
                &mut *state,
                |state| {
                    let pipelines = self
                        .pipelines
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    let in_flight = pipelines
                        .unfinished_sets(key, |sequence| state.submissions.is_unfinished(sequence));
                    self.open.dispatch_count(key).saturating_add(in_flight)
                },
                |state| self.reclaim_submitted(state),
            )
            .and_then(|()| {
                if self.loss_seen.load(Ordering::Acquire) {
                    return Err(ContractError::DeviceLost {
                        generation: self.current_generation(),
                    });
                }
                // 照らした `slots` と事実は鍵 `key` の中身の物なので、いまの中身が違えば記録しない。
                if !self
                    .pipelines
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .record(encoder.__backend_id(), id, key)
                {
                    return Err(ContractError::BackendFailure {
                        op: "dispatch_ex",
                        backend: BACKEND,
                        detail: "the pipeline changed while the dispatch was checked".into(),
                    });
                }
                self.record_transfer(encoder, Ok(Some(TransferRecord::Dispatch(record))))
            })
        };
        // 失敗のときだけ、観測したロストを錠を全部放してから移す。積んだ記録を残したまま失敗を返さないため。
        if recorded.is_err() {
            self.settle_observed_loss()?;
        }
        recorded
    }

    /// `limits()` の `max_buffer_bytes` と同じ値を返す。
    fn max_buffer_bytes(&self) -> u64 {
        self.limits.max_buffer_bytes
    }

    /// 属性を付ける口は無い。何も指定しない組は `dispatch_ex` と同じで、何かを指定した組はロストの照らしの後に `Unsupported`。
    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[fandhe_silicon_core::execution::Binding<'_>],
        consts: &[fandhe_silicon_core::execution::ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
        attributes: &fandhe_silicon_core::launch_attributes::LaunchAttributes,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !attributes.kinds().is_empty() {
            return Err(unsupported("dispatch_with_attributes"));
        }
        self.dispatch_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }
}

/// `poll` の本体。
impl VulkanDevice {
    /// `poll_state` の値を `poll_ex` の値の型で返す。解決先の台帳へは渡さない。`poll_device` が使う。
    fn poll_state_ex(&self, token: SubmitToken) -> CompletionStateEx {
        match self.poll_state(token) {
            CompletionState::Pending => CompletionStateEx::Pending,
            CompletionState::Complete => CompletionStateEx::Complete,
            CompletionState::Lost | CompletionState::Cancelled => CompletionStateEx::Lost,
        }
    }

    /// 答えを決めるだけで、確かめた印は付けない（`poll` が `Complete` のときだけ付ける）。
    fn poll_state(&self, token: SubmitToken) -> CompletionState {
        // ロストの照らし（`check_not_lost`）。
        if self.check_not_lost().is_err() {
            return CompletionState::Lost;
        }
        if check_token_owner(&token, self.id, self.current_generation()).is_err() {
            // 持ち主の合わない印でも、登録済みの完了は答えを返す前に通知する。
            self.drive_now();
            return CompletionState::Lost;
        }
        self.release_finished();
        {
            let mut state = self.lock_submit();
            self.reclaim_submitted(&mut state);
        }
        // 返す値を決める前に駆動し、駆動が観測したロストと終端を、通知先へ渡す状態と揃えて答えに反映する。
        self.drive_now();
        if self.settle_observed_loss().is_err() {
            return CompletionState::Lost;
        }
        // 答えと通知の取り出しを同じ錠の中で行う。答えを先に観測し、その後に終端の登録を外すので、答えが終端なら
        // その登録も外れて、この呼び出しの中で呼ばれる。
        let (answer, ready) = {
            let mut state = self.lock_submit();
            let state = &mut *state;
            let answer = state
                .submissions
                .state_of(token.sequence, |submitted| self.classify(submitted));
            let ready = take_ready(
                &state.submissions,
                &mut state.registrations,
                self.current_generation(),
                |submitted| self.classify(submitted),
            );
            (answer, ready)
        };
        // 最後の分類が観測したロストは、錠を放してから確定し、確定の結果を答えに使う（通知先の登録も `Lost` で掃かれる）。
        let mut first_panic = self.settle_catching();
        if let Some(payload) = run_callbacks(ready, || self.current_generation()) {
            keep_first_panic(&mut first_panic, payload);
        }
        // 答えの後に終わった投入を待つ読み戻しも、この呼び出しの中で配達する。
        if let Some(payload) = self.drive_readbacks() {
            keep_first_panic(&mut first_panic, payload);
        }
        if let Some(payload) = first_panic {
            resume_unwind(payload);
        }
        if self.lost.is_lost() {
            return CompletionState::Lost;
        }
        answer
    }
}

/// `poll_device`・`wait_device` の部品。
impl VulkanDevice {
    /// 終わりを確かめていない投入の印を、番号の小さい順に写す。投入済みの表の錠は写す間だけ持つ。
    fn unfinished_tokens(&self) -> Vec<SubmitToken> {
        let state = self.lock_submit();
        let generation = self.current_generation();
        state
            .submissions
            .unfinished_sequences()
            .into_iter()
            .map(|sequence| SubmitToken::__backend_new(generation, sequence, self.id))
            .collect()
    }

    /// 印が 1 つも無いときの確かめ。ほかの操作が先に回収した投入の保留の解放と通知先の呼び出しを済ませ、ロストを照らす。
    fn settle_without_tokens(&self) -> Result<(), ContractError> {
        self.release_finished();
        self.drive_now();
        self.settle_observed_loss()
    }
}

/// `wait_blocking` の本体。
impl VulkanDevice {
    /// 1 つの印を待ち、解放の保留の回収と通知先の駆動をして結果を返す。`wait_blocking` と `wait_device` が使う。
    ///
    /// `for_caller` は、結果を呼び出し側がこの印の値として受けるとき真で、そのときだけ解決先の台帳へ渡す。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_and_drive(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
        for_caller: bool,
    ) -> Result<(), ContractError> {
        let waited = self.current_generation();
        // ロストの照らし（`check_not_lost`・`settle_observed_loss`）。
        let result = self
            .check_not_lost()
            .and_then(|()| self.wait_on_token(token, timeout));
        // 台帳は `Ok` のときだけ確かめた状態にする。通知先の呼び出しより先に渡す。
        if for_caller {
            self.lock()
                .resolves
                .observe_completion_result(token.sequence, &result);
        }
        self.release_finished();
        // 駆動の中でロストの印を確定する。待ちの結果は置き換えず、待ち自身の `DeviceLost` の世代だけを取り直す。
        self.drive_now();
        with_moved_generation(result, waited, self.current_generation())
    }

    /// `vkWaitForFences` の結果を見て、`VK_ERROR_DEVICE_LOST` ならロストの印を立てる。結果はそのまま返す
    /// （試験のビルドは差し込みの値を先に当てる）。
    #[cfg(feature = "native-blocking-wait")]
    fn observe_wait(&self, result: Result<(), vk::Result>) -> Result<(), vk::Result> {
        #[cfg(test)]
        let result = substitute_wait(result, self.injected_result("wait_for_fences"));
        if let Err(code) = result {
            self.note_loss(code);
        }
        result
    }

    /// 投入済みの表の fence 1 つの完了を待つ。`wait_blocking` と `download_blocking` の待ちが使う。
    ///
    /// `device` はこの値の `native` の device、`fence` は呼び出し側が投入済みの表から取り出した値で、待ちが戻るまで
    /// 呼び出し側は回収を呼ばない。`op` は門の見張りが残した失敗に付ける操作の名前。表の錠は取らず、変えない。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_fence(
        &self,
        device: &ash::Device,
        fence: vk::Fence,
        timeout: Option<std::time::Duration>,
        generation: u64,
        op: &'static str,
    ) -> Result<(), WaitFailure> {
        // SAFETY: `fence` はこの device から作り、投入済みの表が持つ fence。表から外して破棄するのは、回収
        // （`reclaim_submitted`）と `&mut self` の `Drop` だけで、どちらもこの device への呼び出しの中で起きる。呼び出し側は、
        // 投入済みの表の錠を握ったまま待つ（`wait_on_token`）か、錠を持たずに待つ（`wait_for_uses`）。後者でも
        // `VulkanDevice` は `Sync` でない（下の `const` が保つ）のでほかのスレッドはこの device を呼べず、待ちを呼んだスレッドは
        // 戻るまで回収を呼ばない（待ちの間に呼ぶのはロストの印を立てることと門の錠だけ）。device の中のスレッドは門の見張り
        // だけで、門の錠しか取らない（錠の順は投入の表、次に門）。fence の配列は呼び出しの間だけ生きる局所の値で、要素は
        // 1 つ。待ちは fence を変えず、queue と command pool には触らない。
        let wait_once = |nanos: u64| unsafe { device.wait_for_fences(&[fence], true, nanos) };
        let wait_once = |nanos: u64| self.observe_wait(wait_once(nanos));
        #[cfg(not(feature = "fault-injection"))]
        {
            let _ = op;
            wait_fence_result(wait_once(wait_timeout_nanos(timeout)), generation)
        }
        #[cfg(feature = "fault-injection")]
        wait_in_slices(
            timeout,
            WAIT_SLICE,
            generation,
            || {
                let gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
                gate_expiry_failure(&gate, op)
            },
            wait_once,
            std::time::Instant::now,
        )
    }

    /// `download_blocking` の待ち。番号ごとに fence を取り出して投入済みの表の錠を放して待つ。
    ///
    /// 表に無い番号は飛ばす（待った後の判定が値を決める）。待ちが印を付ける失敗を返したら、`wait_blocking` と同じく
    /// その番号に印を付ける。通知先は呼ばない。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_for_uses(&self, waits: &[u64]) -> Result<(), ContractError> {
        let generation = self.current_generation();
        for &sequence in waits {
            // 錠の guard はこの文の終わりで放す。
            let fence = self
                .lock_submit()
                .submissions
                .pending
                .get(&sequence)
                .map(|submitted| submitted.fence);
            let Some(fence) = fence else { continue };
            let Some(device) = &self.native.device else {
                return Err(ContractError::BackendFailure {
                    op: "download_blocking",
                    backend: BACKEND,
                    detail: "device is not available".into(),
                });
            };
            match self.wait_fence(device, fence, None, generation, "download_blocking") {
                Ok(()) => {}
                Err(WaitFailure::Marked(error)) => {
                    self.lock_submit()
                        .submissions
                        .mark_wait_failure(sequence, error.clone());
                    return Err(error);
                }
                Err(WaitFailure::Unmarked(error)) => return Err(error),
            }
        }
        Ok(())
    }

    /// 投入済みの表の錠を握ったまま印の投入の完了を待つ。照らす順と結果は `wait_blocking` の説明のとおり。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_on_token(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        let mut state = self.lock_submit();
        let generation = self.current_generation();
        self.reclaim_submitted(&mut state);
        check_wait_token(self.lost.is_lost(), &token, self.id, generation)?;
        let sequence = token.sequence;
        match state.submissions.wait_step(sequence, generation) {
            WaitStep::Unissued { last } => return Err(unissued_wait_error(sequence, last)),
            WaitStep::Failed(error) => return Err(error),
            WaitStep::Done => return Ok(()),
            WaitStep::Wait => {}
        }
        let (Some(device), Some(fence)) = (
            &self.native.device,
            state.submissions.pending.get(&sequence).map(|s| s.fence),
        ) else {
            return Err(ContractError::BackendFailure {
                op: "wait_blocking",
                backend: BACKEND,
                detail: "device is not available".into(),
            });
        };
        match self.wait_fence(device, fence, timeout, generation, "wait_blocking") {
            Ok(()) => {
                self.reclaim_submitted(&mut state);
                Ok(())
            }
            Err(WaitFailure::Marked(error)) => {
                state.submissions.mark_wait_failure(sequence, error.clone());
                Err(error)
            }
            Err(WaitFailure::Unmarked(error)) => Err(error),
        }
    }
}

// `VulkanDevice` が `Sync` になると、下の型の選び方が曖昧になりコンパイルが落ちる。`wait_fence` の SAFETY の前提を保つ。
const _: fn() = || {
    trait AmbiguousIfSync<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}
    let _ = <VulkanDevice as AmbiguousIfSync<_>>::check;
};

#[cfg(test)]
mod tests {
    use super::*;

    // DEV-17
    /// 作る device の所有形態は、`Shared` の要求なら `Shared`、`ProductIndependent` ならそのまま。
    #[test]
    fn a_created_device_reports_the_requested_ownership() {
        assert!(matches!(
            created_ownership(&DeviceOwnership::Shared),
            DeviceOwnership::Shared
        ));
        assert!(matches!(
            created_ownership(&DeviceOwnership::ProductIndependent),
            DeviceOwnership::ProductIndependent
        ));
    }

    #[test]
    fn device_extension_names_covers_sixteen_combinations() {
        let atomic = vk::EXT_SHADER_ATOMIC_FLOAT_NAME.as_ptr();
        let hdr = vk::EXT_TEXTURE_COMPRESSION_ASTC_HDR_NAME.as_ptr();
        let int64 = vk::EXT_SHADER_IMAGE_ATOMIC_INT64_NAME.as_ptr();
        let robust = vk::EXT_IMAGE_ROBUSTNESS_NAME.as_ptr();
        for mask in 0..16u8 {
            let (a, h, i) = (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0);
            let r = mask & 8 != 0;
            let mut expected = Vec::new();
            if a {
                expected.push(atomic);
            }
            if h {
                expected.push(hdr);
            }
            if i {
                expected.push(int64);
            }
            if r {
                expected.push(robust);
            }
            assert_eq!(device_extension_names(a, h, i, r), expected);
        }
    }

    #[test]
    fn group_state_of_classifies_fence_status() {
        assert_eq!(group_state_of(Ok(true)), GroupState::Completed);
        assert_eq!(group_state_of(Ok(false)), GroupState::Pending);
        assert_eq!(
            group_state_of(Err(vk::Result::ERROR_DEVICE_LOST)),
            GroupState::Failed
        );
        assert_eq!(
            group_state_of(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
            GroupState::Pending
        );
        assert_eq!(
            group_state_of(Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)),
            GroupState::Pending
        );
    }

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
    fn required_dynamic_rendering_accepts_a_supporting_device() {
        for version in [(1 << 22) | (3 << 12), (1 << 22) | (4 << 12)] {
            let mut calls = 0;
            let r = required_dynamic_rendering(Profile::Graphics, version, || {
                calls += 1;
                true
            });
            assert!(matches!(r, Ok(true)));
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn required_dynamic_rendering_rejects_a_missing_feature() {
        let r = required_dynamic_rendering(Profile::Graphics, (1 << 22) | (3 << 12), || false);
        assert!(
            matches!(&r, Err(ContractError::DeviceUnavailable(m)) if m.starts_with("get_physical_device_features2: "))
        );
    }

    #[test]
    fn required_dynamic_rendering_rejects_an_old_version_without_reading() {
        const V1_3: u32 = (1 << 22) | (3 << 12);
        for version in [1 << 22, (1 << 22) | (2 << 12), (1 << 29) | V1_3] {
            let r =
                required_dynamic_rendering(Profile::Graphics, version, || panic!("must not read"));
            assert!(
                matches!(&r, Err(ContractError::DeviceUnavailable(m)) if m.starts_with("get_physical_device_properties: "))
            );
        }
    }

    #[test]
    fn required_dynamic_rendering_ignores_compute_only() {
        for version in [1 << 22, (1 << 22) | (3 << 12)] {
            let r = required_dynamic_rendering(Profile::ComputeOnly, version, || {
                panic!("must not read")
            });
            assert!(matches!(r, Ok(false)));
        }
    }

    #[test]
    fn select_queue_family_graphics_without_a_graphics_family_is_device_unavailable() {
        let fams = [
            family(vk::QueueFlags::COMPUTE, 1),
            family(vk::QueueFlags::GRAPHICS, 1),
        ];
        let r = select_queue_family(&fams, Profile::Graphics);
        assert!(matches!(&r, Err(ContractError::DeviceUnavailable(_))));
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
        assert!(!enabled_features(&on).texture_compression_bc);
        assert!(!enabled_features(&off).texture_compression_bc);
        assert!(!enabled_features(&on).texture_compression_etc2);
        assert!(!enabled_features(&on).texture_compression_astc_ldr);
        assert!(!enabled_features(&off).texture_compression_etc2);
        assert!(!enabled_features(&off).texture_compression_astc_ldr);
        let bc_on = vk::PhysicalDeviceFeatures {
            texture_compression_bc: vk::TRUE,
            ..Default::default()
        };
        assert!(enabled_features(&bc_on).texture_compression_bc);
        assert!(!enabled_features(&bc_on).texture_compression_etc2);
        assert!(!enabled_features(&bc_on).texture_compression_astc_ldr);
        assert!(!enabled_features(&bc_on).draw_indirect_first_instance);
        assert_eq!(
            to_vk_features(enabled_features(&bc_on)).texture_compression_bc,
            vk::TRUE
        );
        assert_eq!(
            to_vk_features(enabled_features(&bc_on)).draw_indirect_first_instance,
            vk::FALSE
        );

        let written = to_vk_features(enabled_features(&on));
        assert_eq!(written.draw_indirect_first_instance, vk::TRUE);
        assert_eq!(written.robust_buffer_access, vk::TRUE);
        assert_eq!(written.geometry_shader, vk::FALSE);
        assert_eq!(written.shader_float64, vk::FALSE);
        let none = to_vk_features(enabled_features(&off));
        assert_eq!(none.draw_indirect_first_instance, vk::FALSE);
        assert_eq!(none.robust_buffer_access, vk::FALSE);
        assert_eq!(none.texture_compression_bc, vk::FALSE);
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
            formats: None,
            compression: None,
            out_of_bounds: None,
        }
    }

    /// 範囲外のアクセスの 2 つの鍵が、有効にした守りに従い、残りの 3 つは表に行の無い鍵のままであることを確かめる。
    #[test]
    fn out_of_bounds_keys_follow_the_enabled_guards() {
        use fandhe_silicon_core::out_of_bounds_access::{
            OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO, OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
            OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
        };
        const ENABLED: CapabilityQuery = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        };
        const NOT_READ: CapabilityQuery = CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        };
        let expected = |guard: Option<bool>| match guard {
            Some(true) => ENABLED,
            Some(false) => NOT_SUPPORTED,
            None => NOT_READ,
        };
        let mut cases = vec![None];
        for buffer in [false, true] {
            for image in [None, Some(false), Some(true)] {
                cases.push(Some(OutOfBoundsGuards { buffer, image }));
            }
        }
        for out_of_bounds in cases {
            let snap = CapabilitySnapshot {
                out_of_bounds,
                ..snapshot(vk::API_VERSION_1_3, None)
            };
            let query = |key| vulkan_capability_of(Some(&snap), key);
            assert_eq!(
                query(OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED),
                expected(out_of_bounds.map(|g| g.buffer))
            );
            assert_eq!(
                query(OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO),
                expected(out_of_bounds.and_then(|g| g.image))
            );
            for key in [
                OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
                OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING,
                OUT_OF_BOUNDS_ACCESS_PER_PIPELINE,
            ] {
                assert_eq!(
                    query(key),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY
                );
            }
        }
        for key in [
            OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
            OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
        ] {
            assert_eq!(vulkan_capability_of(None, key), NOT_READ);
        }
    }

    /// 実機の device が、範囲外のアクセスの 2 つの鍵に「有効にした」か「持たない」のどちらかを答え、鍵の値の規則を守ることを確かめる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn out_of_bounds_keys_of_an_opened_device_are_read_and_follow_the_rules() {
        use fandhe_silicon_core::out_of_bounds_access::check_out_of_bounds_access_rules;
        for profile in [Profile::ComputeOnly, Profile::Graphics] {
            let device = open_device(&DeviceRequest {
                backend: BackendKind::Vulkan,
                profile,
                ownership: DeviceOwnership::ProductIndependent,
            })
            .expect("open_device");
            assert_eq!(check_out_of_bounds_access_rules(&device), Ok(()));
            for key in [
                OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED,
                OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO,
            ] {
                let level = device.query(key);
                eprintln!("{profile:?} {} {level:?}", key.0);
                assert!(
                    matches!(level, CapabilityLevel::S2 | CapabilityLevel::Unsupported),
                    "{key:?}: {level:?}"
                );
            }
        }
    }

    /// 深度・ステンシルの鍵が、捕捉の記録に従って `vulkan_capability_of` から返ることを確かめる。
    #[test]
    fn capability_of_routes_depth_stencil_keys() {
        use fandhe_silicon_core::texture_format_key::{
            TEXFORMAT_DEPTH16_UNORM, TEXFORMAT_DEPTH24_PLUS, TEXFORMAT_STENCIL8,
        };
        let v1_1 = (1 << 22) | (1 << 12);
        let with = |holder: Option<vk::Format>| CapabilitySnapshot {
            formats: format_query::capture_format_features(
                v1_1,
                v1_1,
                format_query::captured_formats(),
                |f| {
                    if Some(f) == holder {
                        vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT
                    } else {
                        vk::FormatFeatureFlags::empty()
                    }
                },
            ),
            ..snapshot(v1_1, None)
        };
        let holding = with(Some(vk::Format::D24_UNORM_S8_UINT));
        let lacking = with(None);
        for _ in 0..2 {
            let q = vulkan_capability_of(Some(&holding), TEXFORMAT_STENCIL8);
            assert_eq!(q.level, CapabilityLevel::S2);
            assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
            let q = vulkan_capability_of(Some(&holding), TEXFORMAT_DEPTH16_UNORM);
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NotSupported));
            let q = vulkan_capability_of(Some(&lacking), TEXFORMAT_DEPTH24_PLUS);
            assert_eq!(q.level, CapabilityLevel::Unsupported);
        }
        let none_formats = snapshot(v1_1, None);
        for key in [TEXFORMAT_STENCIL8, TEXFORMAT_DEPTH16_UNORM] {
            assert_eq!(
                vulkan_capability_of(Some(&none_formats), key).level,
                CapabilityLevel::S0
            );
            assert_eq!(vulkan_capability_of(None, key).level, CapabilityLevel::S0);
        }
    }

    /// `vulkan_capability_of` が形式の鍵を表へ回す分岐と、表に無い鍵の既存の扱いへの戻りを確かめる。
    #[test]
    fn capability_of_routes_format_keys() {
        use fandhe_silicon_core::texture_format_key::{
            TEXFORMAT_R8_UNORM, TEXTURE_FORMAT_QUERY_KEYS,
        };
        let v1_1 = (1 << 22) | (1 << 12);
        let with_formats = |flags| CapabilitySnapshot {
            formats: format_query::capture_format_features(
                v1_1,
                v1_1,
                format_query::table_formats(),
                |_| flags,
            ),
            ..snapshot(v1_1, None)
        };
        let yes = with_formats(vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let no = with_formats(vk::FormatFeatureFlags::BLIT_SRC);
        // formats が Some で SAMPLED_IMAGE あり。
        let q = vulkan_capability_of(Some(&yes), TEXFORMAT_R8_UNORM);
        assert_eq!(q.level, CapabilityLevel::S2);
        // formats が Some で SAMPLED_IMAGE なし。
        let q = vulkan_capability_of(Some(&no), TEXFORMAT_R8_UNORM);
        assert_eq!(q.level, CapabilityLevel::Unsupported);
        // formats が None（捕捉なし）と snapshot が None は S0。
        let none_formats = snapshot(v1_1, None);
        assert_eq!(
            vulkan_capability_of(Some(&none_formats), TEXFORMAT_R8_UNORM).level,
            CapabilityLevel::S0
        );
        assert_eq!(
            vulkan_capability_of(None, TEXFORMAT_R8_UNORM).level,
            CapabilityLevel::S0
        );
        // 表に無い形式の鍵は形式の分岐を通らず、捕捉の有無によらず同じ（既存の未登録の扱い）。
        let missing = TEXTURE_FORMAT_QUERY_KEYS
            .iter()
            .copied()
            .find(|k| {
                fandhe_silicon_core::capability_table::find_row(
                    &format_query::TEXTURE_FORMAT_TABLE,
                    *k,
                )
                .is_none()
            })
            .expect("a key without a row");
        let miss = vulkan_capability_of(None, missing);
        let miss_yes = vulkan_capability_of(Some(&yes), missing);
        assert_eq!(miss.level, miss_yes.level);
        assert_eq!(miss.evidence, miss_yes.evidence);
        assert_eq!(miss.unsupported_reason, miss_yes.unsupported_reason);
    }

    /// 形式の捕捉を差し替えた組。`flags` が `None` なら捕捉なし。
    fn with_format_capture(
        s: &CapabilitySnapshot,
        flags: Option<vk::FormatFeatureFlags>,
    ) -> CapabilitySnapshot {
        CapabilitySnapshot {
            formats: flags.and_then(|f| {
                format_query::capture_format_features(
                    vk::API_VERSION_1_1,
                    vk::API_VERSION_1_1,
                    format_query::table_formats(),
                    |_| f,
                )
            }),
            ..*s
        }
    }

    type QueryTriple = (
        CapabilityLevel,
        Option<UnsupportedReason>,
        Option<CapabilityEvidence>,
    );

    fn triple(q: CapabilityQuery) -> QueryTriple {
        (q.level, q.unsupported_reason, q.evidence)
    }

    /// 形式の捕捉の 3 状態（なし・`SAMPLED_IMAGE` あり・なし）ごとに、表の鍵の値が `vulkan_capability_of` 越しに決まる。
    #[test]
    fn capability_of_returns_the_value_table_for_every_format_key() {
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        for s in snapshots().into_iter().flatten() {
            let states = [
                (None, s0),
                (Some(vk::FormatFeatureFlags::SAMPLED_IMAGE), s2),
                (Some(vk::FormatFeatureFlags::BLIT_SRC), no),
            ];
            for (flags, expected) in states {
                let snap = with_format_capture(&s, flags);
                for row in &format_query::TEXTURE_FORMAT_TABLE {
                    if !matches!(row.rule, format_query::FormatRule::SampledImage { .. }) {
                        continue;
                    }
                    assert_eq!(
                        triple(vulkan_capability_of(Some(&snap), row.feature)),
                        expected
                    );
                    assert_eq!(triple(vulkan_capability_of(None, row.feature)), s0);
                }
            }
        }
    }

    /// 3 つの圧縮形式の機能を同じ値にした組。
    fn all_compression(on: bool) -> format_query::CompressionFeatures {
        format_query::CompressionFeatures {
            bc: on,
            etc2: on,
            astc_ldr: on,
            astc_hdr: Some(on),
            image_int64_atomic: Some(on),
            sampler_ycbcr_conversion: Some(on),
        }
    }

    /// ETC2・EAC の行と ASTC の LDR の行は、それぞれ自分の機能の真偽だけで決まる。
    #[test]
    fn capability_of_returns_etc2_and_astc_ldr_values_from_their_features() {
        use format_query::CompressionKind as K;
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s = snapshots().into_iter().flatten().next().expect("snapshot");
        let (mut etc2_rows, mut astc_rows) = (0, 0);
        for mask in 0..4u8 {
            let compression = Some(format_query::CompressionFeatures {
                bc: false,
                astc_hdr: Some(true),
                image_int64_atomic: Some(true),
                sampler_ycbcr_conversion: Some(true),
                etc2: mask & 1 != 0,
                astc_ldr: mask & 2 != 0,
            });
            let snap = CapabilitySnapshot { compression, ..s };
            let none = CapabilitySnapshot {
                compression: None,
                ..s
            };
            for row in &format_query::TEXTURE_FORMAT_TABLE {
                let on = match row.rule {
                    format_query::FormatRule::Compression(K::Etc2) => mask & 1 != 0,
                    format_query::FormatRule::Compression(K::AstcLdr) => mask & 2 != 0,
                    _ => continue,
                };
                assert_eq!(
                    triple(vulkan_capability_of(Some(&snap), row.feature)),
                    if on { s2 } else { no }
                );
                assert_eq!(triple(vulkan_capability_of(Some(&none), row.feature)), s0);
                if mask == 0 {
                    match row.rule {
                        format_query::FormatRule::Compression(K::Etc2) => etc2_rows += 1,
                        _ => astc_rows += 1,
                    }
                }
            }
        }
        assert_eq!((etc2_rows, astc_rows), (10, 28));
    }

    /// 物理 device の ETC2・ASTC の LDR の機能の 4 通りで、有効にする欄が物理 device の値に従う。
    #[test]
    fn enabled_features_follow_etc2_and_astc_ldr_support() {
        for etc2 in [false, true] {
            for astc_ldr in [false, true] {
                let supported = vk::PhysicalDeviceFeatures {
                    texture_compression_etc2: vk::Bool32::from(etc2),
                    texture_compression_astc_ldr: vk::Bool32::from(astc_ldr),
                    ..Default::default()
                };
                let enabled = enabled_features(&supported);
                assert_eq!(enabled.texture_compression_etc2, etc2);
                assert_eq!(enabled.texture_compression_astc_ldr, astc_ldr);
                assert!(!enabled.texture_compression_bc);
                assert!(!enabled.draw_indirect_first_instance);
                let written = to_vk_features(enabled);
                assert_eq!(written.texture_compression_etc2, vk::Bool32::from(etc2));
                assert_eq!(
                    written.texture_compression_astc_ldr,
                    vk::Bool32::from(astc_ldr)
                );
                assert_eq!(written.texture_compression_bc, vk::FALSE);
                assert_eq!(written.draw_indirect_first_instance, vk::FALSE);
                assert_eq!(written.robust_buffer_access, vk::FALSE);
            }
        }
    }

    /// ASTC の Hdr の行は欄 `astc_hdr` だけで決まり、ETC2・LDR の行は影響を受けない。
    #[test]
    fn capability_of_returns_astc_hdr_values_from_the_capture() {
        use format_query::CompressionKind as K;
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        for s in snapshots().into_iter().flatten() {
            let mut hdr_rows = 0;
            for (astc_hdr, expected) in [(None, s0), (Some(false), no), (Some(true), s2)] {
                let snap = CapabilitySnapshot {
                    compression: Some(format_query::CompressionFeatures {
                        bc: true,
                        etc2: true,
                        astc_ldr: true,
                        astc_hdr,
                        image_int64_atomic: Some(true),
                        sampler_ycbcr_conversion: Some(true),
                    }),
                    ..s
                };
                hdr_rows = 0;
                for row in &format_query::TEXTURE_FORMAT_TABLE {
                    let want = match row.rule {
                        format_query::FormatRule::Compression(K::AstcHdr) => {
                            hdr_rows += 1;
                            expected
                        }
                        format_query::FormatRule::Compression(K::Etc2 | K::AstcLdr) => s2,
                        _ => continue,
                    };
                    assert_eq!(triple(vulkan_capability_of(Some(&snap), row.feature)), want);
                }
            }
            assert_eq!(hdr_rows, 14);
            let none = CapabilitySnapshot {
                compression: None,
                ..s
            };
            for row in &format_query::TEXTURE_FORMAT_TABLE {
                if matches!(row.rule, format_query::FormatRule::Compression(K::AstcHdr)) {
                    assert_eq!(triple(vulkan_capability_of(Some(&none), row.feature)), s0);
                }
            }
        }
    }

    /// `R64Uint` の行は、捕捉の有無・拡張と機能の真偽・形式特性の bit で値が決まる。
    #[test]
    fn capability_of_returns_r64_uint_values_from_the_capture() {
        use fandhe_silicon_core::texture_format_key::TEXFORMAT_R64_UINT;
        let v1_1 = (1 << 22) | (1 << 12);
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        let storage =
            vk::FormatFeatureFlags::STORAGE_IMAGE | vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC;
        let with = |flags, int64| CapabilitySnapshot {
            formats: format_query::capture_format_features(
                v1_1,
                v1_1,
                format_query::table_formats(),
                |_| flags,
            ),
            compression: Some(format_query::CompressionFeatures {
                image_int64_atomic: int64,
                sampler_ycbcr_conversion: Some(true),
                ..all_compression(true)
            }),
            ..snapshot(v1_1, None)
        };
        let want = |snap: &CapabilitySnapshot| {
            triple(vulkan_capability_of(Some(snap), TEXFORMAT_R64_UINT))
        };
        assert_eq!(want(&with(storage, Some(true))), s2);
        assert_eq!(
            want(&with(vk::FormatFeatureFlags::STORAGE_IMAGE, Some(true))),
            no
        );
        assert_eq!(
            want(&with(
                vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC,
                Some(true)
            )),
            no
        );
        assert_eq!(want(&with(storage, Some(false))), no);
        assert_eq!(want(&with(storage, None)), s0);
        let none = CapabilitySnapshot {
            formats: None,
            ..with(storage, Some(true))
        };
        assert_eq!(want(&none), s0);
        let bare = snapshot(v1_1, None);
        assert_eq!(want(&bare), s0);
        assert_eq!(triple(vulkan_capability_of(None, TEXFORMAT_R64_UINT)), s0);
    }

    /// `NV12`・`P010` の行は、捕捉の有無・機能の真偽・形式特性の 3 つの bit で値が決まる。
    #[test]
    fn capability_of_returns_nv12_p010_values_from_the_capture() {
        use fandhe_silicon_core::texture_format_key::{TEXFORMAT_NV12, TEXFORMAT_P010};
        let v1_1 = (1 << 22) | (1 << 12);
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        let three = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::TRANSFER_SRC
            | vk::FormatFeatureFlags::TRANSFER_DST;
        let with = |flags, ycbcr| CapabilitySnapshot {
            formats: format_query::capture_format_features(
                v1_1,
                v1_1,
                format_query::table_formats(),
                |_| flags,
            ),
            compression: Some(format_query::CompressionFeatures {
                sampler_ycbcr_conversion: ycbcr,
                ..all_compression(true)
            }),
            ..snapshot(v1_1, None)
        };
        for key in [TEXFORMAT_NV12, TEXFORMAT_P010] {
            let want = |snap: &CapabilitySnapshot| triple(vulkan_capability_of(Some(snap), key));
            assert_eq!(want(&with(three, Some(true))), s2);
            for missing in [
                vk::FormatFeatureFlags::SAMPLED_IMAGE,
                vk::FormatFeatureFlags::TRANSFER_SRC,
                vk::FormatFeatureFlags::TRANSFER_DST,
            ] {
                let partial = vk::FormatFeatureFlags::from_raw(three.as_raw() & !missing.as_raw());
                assert_eq!(want(&with(partial, Some(true))), no);
            }
            assert_eq!(want(&with(three, Some(false))), no);
            assert_eq!(want(&with(three, None)), s0);
            let none = CapabilitySnapshot {
                formats: None,
                ..with(three, Some(true))
            };
            assert_eq!(want(&none), s0);
            assert_eq!(want(&snapshot(v1_1, None)), s0);
            assert_eq!(triple(vulkan_capability_of(None, key)), s0);
        }
    }

    /// ycbcr 変換の機能は実効の版が 1.1 以上のときだけ捕捉し、拡張名の列には入らない。
    #[test]
    fn ycbcr_feature_is_captured_only_from_1_1() {
        for (minor, i_variant) in [(0u32, 0u32), (1, 0), (2, 0), (3, 0), (1, 1)] {
            let version = vk::make_api_version(i_variant, 1, minor, 0);
            for feature in [false, true] {
                let got =
                    format_query::capture_sampler_ycbcr_conversion(version, version, || feature);
                let expected = (i_variant == 0 && minor >= 1).then_some(feature);
                assert_eq!(got, expected, "1.{minor} variant {i_variant}");
            }
        }
        for mask in 0..16u8 {
            let names =
                device_extension_names(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0);
            assert_eq!(names.len(), mask.count_ones() as usize);
        }
    }

    /// 64 ビット整数の image atomic の拡張名は、機能が真と読めたときだけ有効にする拡張の列に入る。
    #[test]
    fn int64_image_atomic_extension_is_named_only_when_the_feature_is_read_true() {
        let int64 = vk::EXT_SHADER_IMAGE_ATOMIC_INT64_NAME.as_ptr();
        for minor in 0..=3u32 {
            let version = vk::make_api_version(0, 1, minor, 0);
            for listed in [false, true] {
                for feature in [false, true] {
                    let got = format_query::capture_image_int64_atomic(
                        version,
                        version,
                        || Ok(listed),
                        || feature,
                    )
                    .expect("capture");
                    let enabled = got == Some(true);
                    assert_eq!(enabled, minor >= 1 && listed && feature);
                    let names = device_extension_names(false, false, enabled, false);
                    assert_eq!(names.contains(&int64), enabled);
                }
            }
        }
    }

    /// 拡張名は、捕捉が拡張を要るとしたときだけ有効にする拡張の列に入る。
    #[test]
    fn hdr_extension_is_named_only_when_the_capture_needs_it() {
        let hdr = vk::EXT_TEXTURE_COMPRESSION_ASTC_HDR_NAME.as_ptr();
        let atomic = vk::EXT_SHADER_ATOMIC_FLOAT_NAME.as_ptr();
        for minor in 0..=3u32 {
            let version = vk::make_api_version(0, 1, minor, 0);
            for listed in [false, true] {
                for feature in [false, true] {
                    let cap =
                        format_query::capture_astc_hdr(version, version, || Ok(listed), || feature)
                            .expect("capture");
                    if cap.needs_extension {
                        assert_eq!(cap.supported, Some(true));
                        assert!(minor < 3);
                    }
                    if minor == 0 || minor == 3 {
                        assert!(!cap.needs_extension);
                    }
                    let names = device_extension_names(false, cap.needs_extension, false, false);
                    assert_eq!(names.contains(&hdr), cap.needs_extension);
                    let names = device_extension_names(true, cap.needs_extension, false, false);
                    assert_eq!(names[0], atomic);
                    assert_eq!(names.contains(&hdr), cap.needs_extension);
                }
            }
        }
    }

    /// 圧縮の 3 つの機能と `draw_indirect_first_instance` の 16 通りで、有効にする欄が物理 device の同じ欄だけに従う。
    #[test]
    fn enabled_features_follow_each_compression_field_independently() {
        for mask in 0..16u8 {
            let on = |bit: u8| mask & bit != 0;
            let supported = vk::PhysicalDeviceFeatures {
                draw_indirect_first_instance: vk::Bool32::from(on(1)),
                texture_compression_bc: vk::Bool32::from(on(2)),
                texture_compression_etc2: vk::Bool32::from(on(4)),
                texture_compression_astc_ldr: vk::Bool32::from(on(8)),
                robust_buffer_access: vk::TRUE,
                geometry_shader: vk::TRUE,
                ..Default::default()
            };
            let enabled = enabled_features(&supported);
            assert_eq!(enabled.draw_indirect_first_instance, on(1));
            assert_eq!(enabled.texture_compression_bc, on(2));
            assert_eq!(enabled.texture_compression_etc2, on(4));
            assert_eq!(enabled.texture_compression_astc_ldr, on(8));
            let written = to_vk_features(enabled);
            assert_eq!(
                written.draw_indirect_first_instance,
                vk::Bool32::from(on(1))
            );
            assert_eq!(written.texture_compression_bc, vk::Bool32::from(on(2)));
            assert_eq!(written.texture_compression_etc2, vk::Bool32::from(on(4)));
            assert_eq!(
                written.texture_compression_astc_ldr,
                vk::Bool32::from(on(8))
            );
            assert_eq!(written.robust_buffer_access, vk::TRUE);
            assert_eq!(written.geometry_shader, vk::FALSE);
            assert_eq!(written.shader_float64, vk::FALSE);
        }
    }

    /// BC 系の行は物理 device の機能の真偽だけで決まり、形式の捕捉に影響されない。
    #[test]
    fn capability_of_returns_the_bc_values_from_the_compression_feature() {
        let s0: QueryTriple = (CapabilityLevel::S0, None, None);
        let s2: QueryTriple = (
            CapabilityLevel::S2,
            None,
            Some(CapabilityEvidence::RuntimeApi),
        );
        let no: QueryTriple = (
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        );
        let mut checked = 0;
        for s in snapshots().into_iter().flatten() {
            for flags in [None, Some(vk::FormatFeatureFlags::SAMPLED_IMAGE)] {
                let base = with_format_capture(&s, flags);
                for (compression, expected) in [
                    (None, s0),
                    (Some(all_compression(true)), s2),
                    (Some(all_compression(false)), no),
                ] {
                    let snap = CapabilitySnapshot {
                        compression,
                        ..base
                    };
                    for row in &format_query::TEXTURE_FORMAT_TABLE {
                        if row.rule
                            == format_query::FormatRule::Compression(
                                format_query::CompressionKind::Bc,
                            )
                        {
                            assert_eq!(
                                triple(vulkan_capability_of(Some(&snap), row.feature)),
                                expected
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(checked % 14, 0);
        assert!(checked > 0);
        for row in &format_query::TEXTURE_FORMAT_TABLE {
            assert_eq!(triple(vulkan_capability_of(None, row.feature)), s0);
        }
    }

    /// 表に行の無い鍵と機能の鍵の値は、形式の捕捉の有無に影響されない。
    #[test]
    fn capability_of_leaves_keys_without_a_format_row_unchanged() {
        use fandhe_silicon_core::feature_key::{FEATURE_QUERY_KEYS, FEATURE_SURFACE};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        for s in snapshots().into_iter().flatten() {
            let bare = with_format_capture(&s, None);
            for flags in [
                None,
                Some(vk::FormatFeatureFlags::SAMPLED_IMAGE),
                Some(vk::FormatFeatureFlags::BLIT_SRC),
            ] {
                let snap = with_format_capture(&s, flags);
                let unlisted = TEXTURE_FORMAT_QUERY_KEYS.iter().filter(|&&key| {
                    !format_query::TEXTURE_FORMAT_TABLE
                        .iter()
                        .any(|r| r.feature == key)
                });
                for &key in unlisted {
                    let got = triple(vulkan_capability_of(Some(&snap), key));
                    assert_eq!(got, triple(vulkan_capability_of(Some(&bare), key)));
                    assert_eq!(got, triple(vulkan_capability_of(None, key)));
                }
                for &key in FEATURE_QUERY_KEYS.iter().chain([&FEATURE_SURFACE]) {
                    assert_eq!(
                        triple(vulkan_capability_of(Some(&snap), key)),
                        triple(vulkan_capability_of(Some(&bare), key))
                    );
                }
            }
        }
    }

    /// 圧縮の機能の状態を変えても、BC 系以外の鍵の値は変わらない。
    #[test]
    fn capability_of_keeps_existing_values_for_every_compression_state() {
        use fandhe_silicon_core::feature_key::{FEATURE_QUERY_KEYS, FEATURE_SURFACE};
        use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;
        let is_listed = |key: FeatureId| {
            format_query::TEXTURE_FORMAT_TABLE
                .iter()
                .any(|r| r.feature == key)
        };
        let mut compared = 0;
        for s in snapshots().into_iter().flatten() {
            for flags in [
                None,
                Some(vk::FormatFeatureFlags::SAMPLED_IMAGE),
                Some(vk::FormatFeatureFlags::BLIT_SRC),
            ] {
                let base = with_format_capture(&s, flags);
                let plain = CapabilitySnapshot {
                    compression: None,
                    ..base
                };
                for compression in [
                    None,
                    Some(all_compression(true)),
                    Some(all_compression(false)),
                ] {
                    let snap = CapabilitySnapshot {
                        compression,
                        ..base
                    };
                    let sampled = format_query::TEXTURE_FORMAT_TABLE
                        .iter()
                        .filter(|r| matches!(r.rule, format_query::FormatRule::SampledImage { .. }))
                        .map(|r| r.feature);
                    let unlisted = TEXTURE_FORMAT_QUERY_KEYS
                        .iter()
                        .copied()
                        .filter(|&key| !is_listed(key));
                    let others = FEATURE_QUERY_KEYS.iter().copied().chain([FEATURE_SURFACE]);
                    for key in sampled.chain(unlisted).chain(others) {
                        assert_eq!(
                            triple(vulkan_capability_of(Some(&snap), key)),
                            triple(vulkan_capability_of(Some(&plain), key)),
                            "{key:?} {compression:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert!(compared > 0);
    }

    /// 対応の有無の 4 通りで、有効にする欄は物理 device の値に従い、ほかの欄は立てない。
    #[test]
    fn enabled_features_cover_the_four_support_combinations() {
        for first_instance in [false, true] {
            for bc in [false, true] {
                let supported = vk::PhysicalDeviceFeatures {
                    draw_indirect_first_instance: vk::Bool32::from(first_instance),
                    texture_compression_bc: vk::Bool32::from(bc),
                    texture_compression_etc2: vk::TRUE,
                    texture_compression_astc_ldr: vk::TRUE,
                    robust_buffer_access: vk::TRUE,
                    geometry_shader: vk::TRUE,
                    ..Default::default()
                };
                let enabled = enabled_features(&supported);
                assert_eq!(enabled.draw_indirect_first_instance, first_instance);
                assert_eq!(enabled.texture_compression_bc, bc);
                let written = to_vk_features(enabled);
                assert_eq!(
                    written.draw_indirect_first_instance,
                    vk::Bool32::from(first_instance)
                );
                assert_eq!(written.texture_compression_bc, vk::Bool32::from(bc));
                assert_eq!(written.texture_compression_etc2, vk::TRUE);
                assert_eq!(written.texture_compression_astc_ldr, vk::TRUE);
                assert_eq!(written.robust_buffer_access, vk::TRUE);
                assert_eq!(written.geometry_shader, vk::FALSE);
            }
        }
    }

    const ROWS: [FeatureId; 5] = [
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_MAPPABLE_PRIMARY_BUFFERS,
        FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
        FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
    ];

    /// feature `vulkan-shader-arith` で開いた device が、有効にした組を試験用の欄に残す。
    #[cfg(feature = "vulkan-shader-arith")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn opened_device_keeps_the_enabled_shader_arith_set() {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let device = open_device(&req).expect("open_device");
        let e = device.shader_arith.enabled;
        eprintln!(
            "shader_float16={} storage_buffer_16bit_access={} shader_buffer_float32_atomic_add={}",
            e.shader_float16, e.storage_buffer_16bit_access, e.shader_buffer_float32_atomic_add
        );
    }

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
        let enumerated = unsafe {
            device
                .native
                ._entry
                .as_ref()
                .expect("loader")
                .try_enumerate_instance_version()
        };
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

    /// device が保持する物理 device から独立に取得した値で、`open_device` が捕捉した `max_buffer_bytes`・
    /// 1 回の確保の上限・束縛の番号の上限を突き合わせる。実効の版が 1.3 未満なら、どれも 0 であることを確かめる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn max_buffer_bytes_of_an_opened_device_follows_an_independent_query() {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let device = open_device(&req).expect("open_device");
        let api_version = device.capabilities.expect("capture").api_version;
        let at_least_1_3 = (
            vk::api_version_variant(api_version),
            vk::api_version_major(api_version),
            vk::api_version_minor(api_version),
        ) >= (0, 1, 3)
            && vk::api_version_variant(api_version) == 0;
        let (expected, expected_allocation, expected_descriptors) = if at_least_1_3 {
            let mut maintenance3 = vk::PhysicalDeviceMaintenance3Properties::default();
            let mut maintenance4 = vk::PhysicalDeviceMaintenance4Properties::default();
            let range = {
                let mut properties2 = vk::PhysicalDeviceProperties2::default()
                    .push_next(&mut maintenance3)
                    .push_next(&mut maintenance4);
                // SAFETY: `physical` は `open_device` が選んだ、この instance の物理 device。実効の版が 1.3 以上なので
                // core の関数として呼べ、つないだ 2 つの構造体も core の型。`properties2` とつないだ 2 つは呼び出しの間だけ
                // 生きる局所の値で、つなぐ型は `VkPhysicalDeviceProperties2` を拡張できるものだけ。
                unsafe {
                    device
                        .native
                        .instance
                        .get_physical_device_properties2(device.physical, &mut properties2)
                };
                properties2.properties.limits.max_storage_buffer_range
            };
            let allocation = maintenance3.max_memory_allocation_size;
            let expected = [u64::from(range), maintenance4.max_buffer_size, allocation]
                .into_iter()
                .min()
                .expect("three values")
                .min(MAX_MAPPED_BYTES);
            (expected, allocation, maintenance3.max_per_set_descriptors)
        } else {
            (0, 0, 0)
        };
        assert_eq!(device.limits().max_buffer_bytes, expected);
        assert_eq!(device.max_buffer_bytes(), expected);
        assert_eq!(device.max_memory_allocation_size, expected_allocation);
        assert_eq!(device.max_per_set_descriptors, expected_descriptors);
        println!(
            "vulkan max_buffer_bytes={expected} max_memory_allocation_size={expected_allocation}"
        );
    }

    /// device が保持する物理 device から独立に取得した限界値で、`limits()` の `max_dispatch_dims` と
    /// `max_texture_size` を突き合わせる。照らす前に 3 項目と取得した値を 1 行に出す。
    // DEV-112
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn limits_of_an_opened_device_follow_an_independent_query() {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let device = open_device(&req).expect("open_device");
        // SAFETY: `physical` は `open_device` が選んだ、この instance の物理 device。出力は値で返り、device の生存中に呼ぶ。
        let properties = unsafe {
            device
                .native
                .instance
                .get_physical_device_properties(device.physical)
        };
        let limits = *device.limits();
        println!(
            "limits: max_buffer_bytes={} max_dispatch_dims={:?} max_texture_size={} native_max_storage_buffer_range={} native_max_compute_work_group_count={:?} native_max_image_dimension2_d={}",
            limits.max_buffer_bytes,
            limits.max_dispatch_dims,
            limits.max_texture_size,
            properties.limits.max_storage_buffer_range,
            properties.limits.max_compute_work_group_count,
            properties.limits.max_image_dimension2_d
        );
        assert_eq!(
            limits.max_dispatch_dims,
            properties.limits.max_compute_work_group_count
        );
        assert_eq!(
            limits.max_texture_size,
            properties.limits.max_image_dimension2_d
        );

        use fandhe_silicon_core::value_key::{
            LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
            LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z,
        };
        let [x, y, z] = properties.limits.max_compute_work_group_size;
        for (key, expected) in [
            (
                LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP,
                properties.limits.max_compute_work_group_invocations,
            ),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X, x),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, y),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, z),
        ] {
            let answer = device.query_value(key);
            assert_eq!(
                answer.value(),
                Some(LimitValue::Integer(u64::from(expected))),
                "{key:?}"
            );
            assert_eq!(answer.query(), device.query_ex(FeatureId(key.0)), "{key:?}");
        }
    }

    /// instance に指定する版は 1.3 で頭打ちになり、1.0 のローダは 1.0、問合せの失敗はそのまま `Err` で返る。
    #[test]
    fn instance_api_version_caps_and_propagates_failures() {
        let v1_4 = vk::make_api_version(0, 1, 4, 329);
        let v1_2 = vk::make_api_version(0, 1, 2, 198);
        assert_eq!(
            instance_api_version::<()>(Ok(Some(v1_4))),
            Ok(vk::API_VERSION_1_3)
        );
        assert_eq!(instance_api_version::<()>(Ok(Some(v1_2))), Ok(v1_2));
        // variant が 0 以外のローダの版は 1.0 として扱う（variant 1 の 1.3.0 と 1.4.0）。
        assert_eq!(
            instance_api_version::<()>(Ok(Some((1 << 29) | (1 << 22) | (3 << 12)))),
            Ok(1 << 22)
        );
        assert_eq!(
            instance_api_version::<()>(Ok(Some((1 << 29) | (1 << 22) | (4 << 12)))),
            Ok(1 << 22)
        );
        assert_eq!(
            instance_api_version::<()>(Ok(None)),
            Ok(vk::API_VERSION_1_0)
        );
        assert_eq!(
            instance_api_version(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
            Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
        );
    }

    /// subgroup の性質は、実効の版が 1.1 以上のときだけ読まれる。1.0 の側・variant が 0 以外の版では読まれない。
    #[test]
    fn capture_reads_subgroup_only_from_1_1() {
        const V1_0: u32 = 1 << 22;
        const V1_1: u32 = (1 << 22) | (1 << 12);
        const V1_3: u32 = (1 << 22) | (3 << 12);
        let read = || subgroup(spec_operations(), vk::ShaderStageFlags::COMPUTE);
        let c = capture_capabilities(V1_0, V1_3, || panic!("must not read"));
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        let c = capture_capabilities(V1_3, V1_0, || panic!("must not read"));
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        let c = capture_capabilities(V1_3, V1_1, read);
        assert_eq!(c.api_version, V1_1);
        assert!(c.subgroup == Some(read()));
        let c = capture_capabilities(V1_3, V1_3, read);
        assert_eq!(c.api_version, V1_3);
        assert!(c.subgroup == Some(read()));
        let foreign = (1 << 29) | V1_3;
        let c = capture_capabilities(V1_3, foreign, || panic!("must not read"));
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
        let c = capture_capabilities(foreign, V1_3, || panic!("must not read"));
        assert_eq!((c.api_version, c.subgroup.is_none()), (V1_0, true));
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

    #[test]
    fn the_binding_create_keys_follow_only_the_capture() {
        for key in [
            fandhe_silicon_core::capability::API_DEVICE_CREATE_BIND_GROUP,
            fandhe_silicon_core::capability::API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
            fandhe_silicon_core::capability::API_DEVICE_CREATE_PIPELINE_LAYOUT,
        ] {
            for version in [vk::API_VERSION_1_0, vk::API_VERSION_1_3] {
                let got = vulkan_capability_of(Some(&snapshot(version, None)), key);
                assert_eq!(got.level, CapabilityLevel::S2);
                assert_eq!((got.unsupported_reason, got.evidence), (None, None));
            }
            let got = vulkan_capability_of(None, key);
            assert_eq!(got.level, CapabilityLevel::S0);
            assert_eq!((got.unsupported_reason, got.evidence), (None, None));
        }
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

    /// 捕捉が無い（`None`）とき表の行が `S0`（理由・根拠なし）になり、行の無い鍵は `UNLISTED_FEATURE_QUERY` のまま（DEV-84）。公開 API からは届かず、表の関数に `None` を渡したときの値。
    #[test]
    fn missing_capture_gives_s0_on_the_rows() {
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

    pub(super) fn snapshots() -> Vec<Option<CapabilitySnapshot>> {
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

    /// どの鍵・捕捉の値の組でも、`S0`・`S1`・`Unsupported` だけが返る。アドレスモードの 2 つの鍵に限り `S2` も返る。`S3` 以上は返らない（DEV-89）。
    #[test]
    fn no_key_returns_s3_or_above() {
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            let allows_s2 = key == FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO
                || key == FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER;
            for s in snapshots() {
                let q = vulkan_capability_of(s.as_ref(), key);
                assert!(
                    matches!(
                        q.level,
                        CapabilityLevel::S0 | CapabilityLevel::S1 | CapabilityLevel::Unsupported
                    ) || (allows_s2 && q.level == CapabilityLevel::S2),
                    "{key:?} {q:?}"
                );
            }
        }
    }

    /// 外部テクスチャの作成を断る間、その鍵の問合せは、どの捕捉の値でも使える段階を返さない（TASK-373）。
    /// 作成の返しと問合せの答えの突き合わせは、device の要る `tests/backend_vulkan_texture.rs` が持つ。
    #[test]
    fn the_external_texture_feature_is_not_usable_for_any_capture() {
        for (i, s) in snapshots().into_iter().enumerate() {
            let q = vulkan_capability_of(
                s.as_ref(),
                fandhe_silicon_core::feature_key::FEATURE_EXTERNAL_TEXTURE,
            );
            assert!(
                matches!(q.level, CapabilityLevel::S0 | CapabilityLevel::Unsupported),
                "snapshots()[{i}] {q:?}"
            );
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

    /// パイプラインのキャッシュの鍵は、どの捕捉の値でも、表に行の無い鍵の値を返す（TASK-506）。
    #[test]
    fn the_pipeline_cache_answers_like_an_unlisted_key() {
        for s in snapshots() {
            assert_eq!(
                vulkan_capability_of(
                    s.as_ref(),
                    fandhe_silicon_core::feature_key::FEATURE_PIPELINE_CACHE
                ),
                fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY
            );
        }
    }

    // TASK-2070 のポインタ。
    /// スレッドの総数の dispatch の鍵は、どの捕捉の値でも、表に行の無い鍵の値を返す。
    #[test]
    fn the_thread_dispatch_keys_are_unlisted() {
        for &key in fandhe_silicon_core::thread_dispatch_key::THREAD_DISPATCH_KEYS {
            for s in snapshots() {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), key),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                    "{key:?}"
                );
            }
        }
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

    const ADDRESS_MODE_KEYS: [FeatureId; 2] = [
        FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
        FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
    ];

    // COVF-94・COVF-95
    /// 捕捉のあるどの値でも、アドレスモードの 2 つの鍵は `S2`・理由なし・根拠 `RuntimeApi`。
    #[test]
    fn address_mode_keys_are_s2_with_runtime_api_for_every_capture() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        };
        for s in snapshots().into_iter().flatten() {
            for key in ADDRESS_MODE_KEYS {
                assert_eq!(vulkan_capability_of(Some(&s), key), expected, "{key:?}");
            }
        }
    }

    // COVF-94・COVF-95
    /// 捕捉が無いとき、アドレスモードの 2 つの鍵は `S0`・理由なし・根拠なし。
    #[test]
    fn address_mode_keys_are_s0_without_a_capture() {
        for key in ADDRESS_MODE_KEYS {
            let q = vulkan_capability_of(None, key);
            assert_eq!(q.level, CapabilityLevel::S0, "{key:?}");
            assert_eq!(q.unsupported_reason, None, "{key:?}");
            assert_eq!(q.evidence, None, "{key:?}");
        }
    }

    // COVF-94・COVF-95
    /// アドレスモードの 2 つの鍵の行は `VULKAN_FEATURE_TABLE` の末尾にあり、`VULKAN_SURFACE_TABLE` には無い。
    #[test]
    fn address_mode_keys_have_rows_only_in_the_feature_table() {
        assert_eq!(VULKAN_FEATURE_TABLE.len(), 5);
        assert_eq!(
            VULKAN_FEATURE_TABLE[3].feature,
            FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO
        );
        assert_eq!(
            VULKAN_FEATURE_TABLE[4].feature,
            FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER
        );
        for key in ADDRESS_MODE_KEYS {
            let row = find_row(&VULKAN_FEATURE_TABLE, key).expect("row");
            assert_eq!(row.rule, VulkanRule::CoreEnumerant, "{key:?}");
            assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none(), "{key:?}");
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

    // --- TASK-155: WebGPU の 2 つの口の鍵（device の要らない試験） ---

    const WEBGPU_PORTS: [FeatureId; 2] = [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT];

    /// 捕捉の値は `snapshots()` の全部と、`Some` それぞれの形式の捕捉 2 通りの変種。
    fn webgpu_port_captures() -> Vec<Option<CapabilitySnapshot>> {
        let mut all = snapshots();
        let variants: Vec<_> = all
            .iter()
            .flatten()
            .flat_map(|s| {
                [
                    with_format_capture(s, Some(vk::FormatFeatureFlags::SAMPLED_IMAGE)),
                    with_format_capture(s, Some(vk::FormatFeatureFlags::BLIT_SRC)),
                ]
            })
            .map(Some)
            .collect();
        all.extend(variants);
        all
    }

    // TASK-155 のポインタ。
    #[test]
    fn webgpu_ports_return_the_unsupported_value_for_every_capture() {
        for (i, s) in webgpu_port_captures().iter().enumerate() {
            for key in WEBGPU_PORTS {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), key),
                    WEBGPU_PORT_UNSUPPORTED,
                    "{key:?} #{i}"
                );
            }
        }
    }

    // TASK-153 のポインタ。
    #[test]
    fn the_language_features_port_is_available_for_every_capture() {
        use fandhe_silicon_core::capability::{
            API_INSTANCE_WGSL_LANGUAGE_FEATURES, CUSTOM_PORT_AVAILABLE,
        };

        let key = API_INSTANCE_WGSL_LANGUAGE_FEATURES;
        for (i, s) in webgpu_port_captures().iter().enumerate() {
            assert_eq!(
                vulkan_capability_of(s.as_ref(), key),
                CUSTOM_PORT_AVAILABLE,
                "#{i}"
            );
        }
        assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none());
        assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none());
    }

    const BINDING_CUSTOM_PORTS: [FeatureId; 3] = [
        fandhe_silicon_core::capability::API_BIND_GROUP_AS_CUSTOM,
        fandhe_silicon_core::capability::API_BIND_GROUP_LAYOUT_AS_CUSTOM,
        fandhe_silicon_core::capability::API_PIPELINE_LAYOUT_AS_CUSTOM,
    ];

    // TASK-440 のポインタ。
    #[test]
    fn binding_custom_ports_are_no_api_for_every_capture() {
        for (i, s) in webgpu_port_captures().iter().enumerate() {
            for key in BINDING_CUSTOM_PORTS {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), key),
                    fandhe_silicon_core::capability::NATIVE_PORT_NO_API,
                    "{key:?} #{i}"
                );
            }
        }
    }

    // TASK-440 のポインタ。
    #[test]
    fn binding_custom_ports_are_outside_every_table() {
        for key in BINDING_CUSTOM_PORTS {
            assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none(), "{key:?}");
            assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none(), "{key:?}");
            assert!(
                find_row(&format_query::TEXTURE_FORMAT_TABLE, key).is_none(),
                "{key:?}"
            );
        }
    }

    // TASK-1570 のポインタ。
    #[test]
    fn the_shader_validation_key_is_unsupported_outside_every_table() {
        let key = fandhe_silicon_core::debug_capability_key::PIPELINE_SHADER_VALIDATION;
        assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none());
        assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none());
        for (i, s) in webgpu_port_captures().iter().enumerate() {
            assert_eq!(
                vulkan_capability_of(s.as_ref(), key),
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NotSupported),
                    evidence: None,
                },
                "#{i}"
            );
        }
    }

    // TASK-1773 のポインタ。
    /// 単体試験のビルドは生成の門が開いているので、捕捉の値によらず使えると答える。
    #[cfg(feature = "hot-reload")]
    #[test]
    fn the_replace_key_follows_the_creation_gate_outside_every_table() {
        let key = fandhe_silicon_core::pipeline_replace_key::PIPELINE_REPLACE;
        assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none());
        assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none());
        for (i, s) in webgpu_port_captures().iter().enumerate() {
            assert_eq!(
                vulkan_capability_of(s.as_ref(), key),
                fandhe_silicon_core::capability::CUSTOM_PORT_AVAILABLE,
                "#{i}"
            );
        }
    }

    // TASK-155 のポインタ。
    #[test]
    fn webgpu_ports_are_outside_every_key_list_and_table() {
        use fandhe_silicon_core::capability::KeyList;

        for key in WEBGPU_PORTS {
            for list in [
                KeyList::Features,
                KeyList::Downlevel,
                KeyList::Limits,
                KeyList::TextureFormats,
            ] {
                assert!(!list.keys().contains(&key), "{key:?} {list:?}");
            }
            assert!(find_row(&VULKAN_FEATURE_TABLE, key).is_none(), "{key:?}");
            assert!(find_row(&VULKAN_SURFACE_TABLE, key).is_none(), "{key:?}");
            assert!(
                find_row(&format_query::TEXTURE_FORMAT_TABLE, key).is_none(),
                "{key:?}"
            );
            assert!(
                format_query::format_query_of(None, None, key).is_none(),
                "{key:?}"
            );
            for (i, s) in webgpu_port_captures().iter().enumerate() {
                let formats = s.as_ref().and_then(|s| s.formats.as_ref());
                let compression = s.as_ref().and_then(|s| s.compression);
                assert!(
                    format_query::format_query_of(formats, compression, key).is_none(),
                    "{key:?} #{i}"
                );
            }
        }
    }

    /// 捕捉の値を固定して `query_ex` を委ねる、device に触らない口。
    pub(super) struct Captured(pub(super) Option<CapabilitySnapshot>);

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0; 3],
        max_texture_size: 0,
    };

    impl Capabilities for Captured {
        fn query(&self, f: FeatureId) -> CapabilityLevel {
            self.query_ex(f).level
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
        fn query_ex(&self, f: FeatureId) -> CapabilityQuery {
            vulkan_capability_of(self.0.as_ref(), f)
        }
    }

    // TASK-2070 のポインタ。
    /// subgroup の幅の指定の照らしは、捕捉が無いときも `CapabilityInsufficient` で、`actual` は問合せの答えと同じ。
    #[test]
    fn the_subgroup_size_request_is_short_for_every_capture() {
        use fandhe_silicon_core::compute_extension::SUBGROUP_SIZE_CONTROL;

        for (i, s) in snapshots().into_iter().enumerate() {
            let caps = Captured(s);
            assert_eq!(
                fandhe_silicon_core::launch_attributes::check_subgroup_size_control(&caps),
                Err(ContractError::CapabilityInsufficient {
                    feature: SUBGROUP_SIZE_CONTROL,
                    required: CapabilityLevel::S1,
                    actual: CapabilityLevel::Unsupported,
                }),
                "#{i}"
            );
            assert_eq!(
                caps.query_ex(SUBGROUP_SIZE_CONTROL).level,
                CapabilityLevel::Unsupported,
                "#{i}"
            );
        }
    }

    // TASK-155 のポインタ。
    #[cfg(feature = "test-support")]
    #[test]
    fn webgpu_ports_pass_the_common_check() {
        use fandhe_silicon_core::capability_rule::check_webgpu_ports;

        for (i, s) in webgpu_port_captures().into_iter().enumerate() {
            assert_eq!(check_webgpu_ports(&Captured(s)), Ok(()), "#{i}");
        }
    }

    // --- TASK-180: 表示先の鍵と `limits()` の 3 項目（device の要らない試験） ---

    /// 表示先の鍵は能力の表（`VULKAN_FEATURE_TABLE`）に行が無い。
    #[test]
    fn surface_key_has_no_row_in_the_feature_table() {
        assert!(find_row(&VULKAN_FEATURE_TABLE, FEATURE_SURFACE).is_none());
        assert!(find_row(&VULKAN_SURFACE_TABLE, FEATURE_SURFACE).is_some());
    }

    /// 捕捉のあるどの値でも、表示先の鍵は `Unsupported`・`NotSupported`・根拠なし。
    #[test]
    fn surface_key_is_not_supported_for_every_capture() {
        for s in snapshots().into_iter().flatten() {
            assert_eq!(
                vulkan_capability_of(Some(&s), FEATURE_SURFACE),
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NotSupported),
                    evidence: None,
                }
            );
        }
    }

    /// 捕捉が無いとき、表示先の鍵は `S0`・理由なし・根拠なし。
    #[test]
    fn surface_key_is_s0_without_a_capture() {
        assert_eq!(
            vulkan_capability_of(None, FEATURE_SURFACE),
            CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            }
        );
    }

    /// 表示先の鍵の値は、捕捉が無い場合を含めて共通の規則の検査を通る。
    #[cfg(feature = "test-support")]
    #[test]
    fn surface_key_passes_the_common_checks() {
        use fandhe_silicon_core::capability_rule::check_query;
        for s in snapshots() {
            check_query(
                FEATURE_SURFACE,
                vulkan_capability_of(s.as_ref(), FEATURE_SURFACE),
            )
            .unwrap_or_else(|e| panic!("{e:?}"));
        }
    }

    // --- TASK-2356: 表示の拡張の 20 の鍵（device の要らない試験） ---

    /// 捕捉があれば `Unsupported`・`NotSupported`・根拠なし、無ければ `S0`・理由なし・根拠なしで、
    /// 表示先の鍵の答えと等しい。
    #[test]
    fn surface_extension_keys_answer_like_the_surface_key() {
        assert_eq!(SURFACE_EXTENSION_KEYS.len(), 20);
        let mut seen = [0usize; 2];
        for s in snapshots() {
            let expected = if s.is_some() {
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NotSupported),
                    evidence: None,
                }
            } else {
                CapabilityQuery {
                    level: CapabilityLevel::S0,
                    unsupported_reason: None,
                    evidence: None,
                }
            };
            seen[usize::from(s.is_some())] += 1;
            let surface = vulkan_capability_of(s.as_ref(), FEATURE_SURFACE);
            for &key in SURFACE_EXTENSION_KEYS {
                let answer = vulkan_capability_of(s.as_ref(), key);
                assert_eq!(answer, expected, "{key:?}");
                assert_eq!(answer, surface, "{key:?}");
            }
        }
        assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
    }

    /// 表示の拡張の鍵に名前の近い ID は、行の無い鍵の値のまま。
    #[test]
    fn ids_next_to_the_surface_extension_keys_stay_unlisted() {
        for id in [
            "cap:SURFACE",
            "cap:SURFACE_PRESENT",
            "cap:surface_present_fence",
            "cap:SURFACE_PRESENT_FENCE ",
        ] {
            for s in snapshots() {
                assert_eq!(
                    vulkan_capability_of(s.as_ref(), FeatureId(id)),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                    "{id:?}"
                );
            }
        }
    }

    /// 表示の拡張の鍵の値は、捕捉が無い場合を含めて共通の規則の検査を通る。
    #[cfg(feature = "test-support")]
    #[test]
    fn surface_extension_keys_pass_the_common_checks() {
        use fandhe_silicon_core::capability_rule::check_query;
        for s in snapshots() {
            for &key in SURFACE_EXTENSION_KEYS {
                check_query(key, vulkan_capability_of(s.as_ref(), key))
                    .unwrap_or_else(|e| panic!("{key:?}: {e:?}"));
            }
        }
    }

    /// `limits()` の 3 項目は、渡した確保の上限と物理 device の 2 つの上限だけから決まる。
    #[test]
    fn limit_values_come_from_the_physical_device_limits() {
        let physical = vk::PhysicalDeviceLimits {
            max_image_dimension2_d: 16384,
            max_compute_work_group_count: [65535, 32768, 1024],
            max_image_dimension1_d: 111,
            max_image_dimension3_d: 222,
            max_storage_buffer_range: 333,
            ..Default::default()
        };
        let table = limits_table(4096, &physical);
        assert_eq!(table.max_buffer_bytes, 4096);
        assert_eq!(table.max_dispatch_dims, [65535, 32768, 1024]);
        assert_eq!(table.max_texture_size, 16384);
    }

    // --- TASK-327: 確保の上限・メモリ型・旗・再利用の一覧（device の要らない試験） ---

    fn allocation_properties(
        max_memory_allocation_size: u64,
        max_buffer_size: u64,
    ) -> AllocationProperties {
        AllocationProperties {
            max_memory_allocation_size,
            max_buffer_size,
            max_per_set_descriptors: 1024,
        }
    }

    /// 実効の版が 1.3 以上なら 3 つの値の最小を上限にし、1 回の確保の上限と束縛の番号の上限も持つ。
    /// どの値が最小でもその値になる。
    #[test]
    fn buffer_limits_take_the_minimum_of_the_three_values_from_1_3() {
        let v1_3 = vk::make_api_version(0, 1, 3, 0);
        let v1_4 = vk::make_api_version(0, 1, 4, 0);
        let cases = [
            // (maxStorageBufferRange, maxMemoryAllocationSize, maxBufferSize, 期待)
            (
                u32::MAX,
                1 << 40,
                1 << 41,
                MAX_MAPPED_BYTES.min(u64::from(u32::MAX)),
            ),
            (u32::MAX, 1 << 20, 1 << 41, 1 << 20),
            (u32::MAX, 1 << 41, 1 << 30, 1 << 30),
            (4096, 4096, 4096, 4096),
        ];
        for version in [v1_3, v1_4] {
            for (range, alloc, buffer, expected) in cases {
                let mut calls = 0;
                let limits = capture_buffer_limits(version, range, || {
                    calls += 1;
                    allocation_properties(alloc, buffer)
                });
                assert_eq!(calls, 1);
                assert_eq!(limits.max_buffer_bytes, expected);
                assert_eq!(limits.max_memory_allocation_size, alloc);
                assert_eq!(limits.max_per_set_descriptors, 1024);
            }
        }
    }

    /// 確保の上限は `isize::MAX` を超えない（マップした領域を `&mut [u8]` で借りる前提）。
    #[test]
    fn buffer_limits_never_exceed_isize_max() {
        let v1_3 = vk::make_api_version(0, 1, 3, 0);
        let limits =
            capture_buffer_limits(v1_3, u32::MAX, || allocation_properties(u64::MAX, u64::MAX));
        assert!(limits.max_buffer_bytes <= isize::MAX as u64);
        assert_eq!(MAX_MAPPED_BYTES, isize::MAX as u64);
    }

    /// `maxMemoryAllocationCount` に届く前は確保でき、届いたら一覧の解放で空きができるときだけ解放し、
    /// 使用中だけで届くなら拒む。
    #[test]
    fn allocation_count_plan_follows_max_memory_allocation_count() {
        use AllocationCountPlan::{Exhausted, Proceed, ReleasePool};
        assert_eq!(plan_allocation_count(0, 0, 1), Proceed);
        assert_eq!(plan_allocation_count(2, 1, 4), Proceed);
        assert_eq!(plan_allocation_count(2, 2, 4), ReleasePool);
        assert_eq!(plan_allocation_count(0, 1, 1), ReleasePool);
        assert_eq!(plan_allocation_count(4, 0, 4), Exhausted);
        assert_eq!(plan_allocation_count(4, 3, 4), Exhausted);
        assert_eq!(plan_allocation_count(5, 0, 4), Exhausted);
        assert_eq!(plan_allocation_count(0, 0, 0), Exhausted);
        // 表の 2 件と解放を保留中の 2 件（メモリを持ったまま）を足して上限に達する。
        assert_eq!(
            plan_allocation_count(2usize.saturating_add(2), 0, 4),
            Exhausted
        );
    }

    /// 一覧の `len` は入れた数と取り出した数に従う。
    #[test]
    fn reuse_pool_len_tracks_entries() {
        let mut pool = ReusePool::<u8>::default();
        assert_eq!(pool.len(), 0);
        assert!(pool.put((8, 1), 1, 0).is_none());
        assert!(pool.put((8, 1), 2, 0).is_none());
        assert_eq!(pool.len(), 2);
        pool.take((8, 1));
        assert_eq!(pool.len(), 1);
        pool.drain();
        assert_eq!(pool.len(), 0);
    }

    /// 実効の版が 1.3 未満（variant が 0 以外を含む）なら性質を読まず、どの値も 0 にする。
    #[test]
    fn buffer_limits_stay_zero_below_1_3_without_reading() {
        for version in [
            vk::API_VERSION_1_0,
            vk::API_VERSION_1_1,
            vk::make_api_version(0, 1, 2, 999),
            vk::make_api_version(1, 1, 3, 0),
        ] {
            let limits = capture_buffer_limits(version, u32::MAX, || {
                panic!("must not read the properties below 1.3")
            });
            assert_eq!(
                limits,
                BufferLimits {
                    max_buffer_bytes: 0,
                    max_memory_allocation_size: 0,
                    max_per_set_descriptors: 0,
                }
            );
        }
    }

    fn memory_type(flags: vk::MemoryPropertyFlags, heap_index: u32) -> vk::MemoryType {
        vk::MemoryType {
            property_flags: flags,
            heap_index,
        }
    }

    /// ヒープの旗は、ヒープ自身の device local と、そのヒープを指すメモリ型の性質だけから立つ。
    #[test]
    fn heap_kinds_join_the_heap_flag_with_its_memory_types() {
        use vk::MemoryPropertyFlags as P;
        let mut properties = vk::PhysicalDeviceMemoryProperties {
            memory_type_count: 4,
            memory_heap_count: 3,
            ..Default::default()
        };
        properties.memory_types[..4].copy_from_slice(&[
            memory_type(P::DEVICE_LOCAL, 1),
            memory_type(P::HOST_VISIBLE | P::HOST_COHERENT, 0),
            memory_type(P::HOST_VISIBLE | P::HOST_CACHED, 0),
            memory_type(P::DEVICE_LOCAL | P::HOST_VISIBLE, 2),
        ]);
        // 数に入らない型は見ない。
        properties.memory_types[4] = memory_type(P::HOST_CACHED, 1);
        properties.memory_heaps[1].flags = vk::MemoryHeapFlags::DEVICE_LOCAL;
        assert_eq!(
            heap_kinds(&properties),
            [
                HeapKinds::HOST_VISIBLE | HeapKinds::HOST_COHERENT | HeapKinds::HOST_CACHED,
                HeapKinds::DEVICE_LOCAL,
                HeapKinds::HOST_VISIBLE,
            ]
        );
    }

    /// メモリ型は `type_bits` が許すものの中から、`HOST_VISIBLE | HOST_COHERENT` を両方持つ最初のものを選ぶ。
    #[test]
    fn select_memory_type_requires_host_visible_and_coherent_within_the_type_bits() {
        let types = [
            memory_type(vk::MemoryPropertyFlags::DEVICE_LOCAL, 0),
            memory_type(vk::MemoryPropertyFlags::HOST_VISIBLE, 0),
            memory_type(vk::MemoryPropertyFlags::HOST_COHERENT, 0),
            memory_type(HOST_MEMORY_PROPERTIES, 0),
            memory_type(
                HOST_MEMORY_PROPERTIES | vk::MemoryPropertyFlags::DEVICE_LOCAL,
                0,
            ),
        ];
        let memory = MemoryTable {
            types: &types,
            heap_sizes: &[1],
            max_allocation_size: 1,
        };
        let select = |type_bits| memory.select(HOST_MEMORY_PROPERTIES, 1, type_bits);
        assert_eq!(select(0b11111), Ok(3));
        assert_eq!(select(0b10000), Ok(4));
        assert_eq!(select(0b00111), Err(MemoryTypeMiss::NoType));
        assert_eq!(select(0), Err(MemoryTypeMiss::NoType));
        let empty = MemoryTable {
            types: &[],
            ..memory
        };
        assert_eq!(
            empty.select(HOST_MEMORY_PROPERTIES, 1, u32::MAX),
            Err(MemoryTypeMiss::NoType)
        );
    }

    /// 除く性質を持つ型とヒープに入らない型を飛ばし、条件を満たす後ろの型を選ぶ。無ければ理由を分ける。
    #[test]
    fn select_memory_type_skips_excluded_types_and_heaps_that_are_too_small() {
        const HOST: vk::MemoryPropertyFlags = HOST_MEMORY_PROPERTIES;
        let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
        let excluded = [
            vk::MemoryPropertyFlags::PROTECTED,
            vk::MemoryPropertyFlags::LAZILY_ALLOCATED,
            vk::MemoryPropertyFlags::DEVICE_COHERENT_AMD,
            vk::MemoryPropertyFlags::DEVICE_UNCACHED_AMD,
        ];
        // ヒープ 0 は 10、ヒープ 1 は 20。9 番のヒープは無い。1 回の確保の上限は 30。
        let select = |types: &[vk::MemoryType], required, size| {
            MemoryTable {
                types,
                heap_sizes: &[10, 20],
                max_allocation_size: 30,
            }
            .select(required, size, u32::MAX)
        };
        for required in [HOST, local] {
            let small = memory_type(required, 0);
            let large = memory_type(required, 1);
            let too_large = Err(MemoryTypeMiss::TooLarge);
            // ヒープの大きさちょうどは入り、1 つ超えると次の型を見る。
            assert_eq!(select(&[small, large], required, 10), Ok(0));
            assert_eq!(select(&[small, large], required, 11), Ok(1));
            assert_eq!(select(&[small, large], required, 20), Ok(1));
            // どのヒープにも入らない。性質の合わない型の大きいヒープは使わない。
            assert_eq!(select(&[small, large], required, 21), too_large);
            let unrelated = memory_type(vk::MemoryPropertyFlags::HOST_CACHED, 1);
            assert_eq!(select(&[small, unrelated], required, 11), too_large);
            // 1 回の確保の上限の超過は、型の有無より先に返す。
            assert_eq!(select(&[small, large], required, 31), too_large);
            assert_eq!(select(&[], required, 31), too_large);
            // 表に無いヒープの型は使わない。
            assert_eq!(select(&[memory_type(required, 9)], required, 1), too_large);
            for flag in excluded {
                let bad = memory_type(required | flag, 1);
                let label = flag.as_raw();
                assert_eq!(select(&[bad, large], required, 1), Ok(1), "{label:#x}");
                assert_eq!(
                    select(&[bad, small, large], required, 11),
                    Ok(2),
                    "{label:#x}"
                );
                // 除く型しか無ければ、大きさによらず性質の合う型が無い扱い。
                for size in [1, 21] {
                    assert_eq!(
                        select(&[bad], required, size),
                        Err(MemoryTypeMiss::NoType),
                        "{label:#x}"
                    );
                }
            }
        }
    }

    /// 要る大きさが 1 回の確保の上限かヒープの大きさを超えれば `AllocationFailed`、ちょうどは通り、合う型が無ければ `BackendFailure`。
    #[test]
    fn memory_type_for_rejects_an_oversized_requirement_before_choosing_a_type() {
        let types = [memory_type(HOST_MEMORY_PROPERTIES, 0)];
        let find = |heap: u64, limit: u64, size: u64, type_bits: u32| {
            let memory = MemoryTable {
                types: &types,
                heap_sizes: &[heap],
                max_allocation_size: limit,
            };
            memory_type_for(memory, size, type_bits, 4000)
        };
        let too_large = Err(ContractError::AllocationFailed {
            requested_bytes: 4000,
        });
        assert_eq!(find(8192, 4096, 4096, 1), Ok(0));
        assert_eq!(find(8192, 4096, 4097, 1), too_large);
        assert_eq!(find(8192, 0, 1, 1), too_large);
        assert_eq!(find(4096, 8192, 4096, 1), Ok(0));
        assert_eq!(find(4096, 8192, 4097, 1), too_large);
        assert!(matches!(
            find(8192, 4096, 4096, 0b10),
            Err(ContractError::BackendFailure {
                op: "allocate",
                backend: BackendKind::Vulkan,
                ..
            })
        ));
    }

    /// 1.0 core の `VkBufferUsageFlagBits`（ビット 0〜8）。
    const CORE_1_0_BUFFER_USAGE: u32 = 0x1FF;

    /// 用途の旗は 1.0 core の値だけで、`TRANSFER_SRC`・`TRANSFER_DST` を常に含み、各用途は決めた旗だけを足す。
    #[test]
    fn buffer_usage_flags_use_only_1_0_core_flags() {
        let base = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
        let singles = [
            (BufferUsage::STORAGE, vk::BufferUsageFlags::STORAGE_BUFFER),
            (BufferUsage::UPLOAD, vk::BufferUsageFlags::empty()),
            (BufferUsage::DOWNLOAD, vk::BufferUsageFlags::empty()),
            (BufferUsage::VERTEX, vk::BufferUsageFlags::VERTEX_BUFFER),
            (BufferUsage::INDEX, vk::BufferUsageFlags::INDEX_BUFFER),
            (BufferUsage::UNIFORM, vk::BufferUsageFlags::UNIFORM_BUFFER),
            (BufferUsage::EXPORTABLE, vk::BufferUsageFlags::empty()),
            (BufferUsage::MAP_READ, vk::BufferUsageFlags::empty()),
            (BufferUsage::MAP_WRITE, vk::BufferUsageFlags::empty()),
            (BufferUsage::INDIRECT, vk::BufferUsageFlags::INDIRECT_BUFFER),
            (BufferUsage::QUERY_RESOLVE, vk::BufferUsageFlags::empty()),
            (BufferUsage::BLAS_INPUT, vk::BufferUsageFlags::empty()),
            (BufferUsage::TLAS_INPUT, vk::BufferUsageFlags::empty()),
            (
                BufferUsage::EXPORTABLE_DMA_BUF,
                vk::BufferUsageFlags::empty(),
            ),
        ];
        assert_eq!(
            buffer_usage_flags(BufferUsage::empty()).as_raw(),
            base.as_raw()
        );
        for (usage, flag) in singles {
            assert_eq!(
                buffer_usage_flags(usage).as_raw(),
                (base | flag).as_raw(),
                "{usage:?}"
            );
        }
        for bits in 0..(1_u32 << 14) {
            let usage = singles
                .iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .fold(BufferUsage::empty(), |u, (_, (s, _))| u | *s);
            let flags = buffer_usage_flags(usage).as_raw();
            assert_eq!(flags & !CORE_1_0_BUFFER_USAGE, 0, "{usage:?}");
            assert!(vk::BufferUsageFlags::from_raw(flags).contains(base));
        }
    }

    /// メモリ不足の 2 つは `AllocationFailed`、ほかは呼び出しの名前を前置した `BackendFailure`。
    #[test]
    fn allocation_failure_maps_out_of_memory_to_allocation_failed() {
        for result in [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            assert_eq!(
                allocation_failure("allocate_memory", 7, result),
                ContractError::AllocationFailed { requested_bytes: 7 }
            );
        }
        let e = allocation_failure("map_memory", 7, vk::Result::ERROR_MEMORY_MAP_FAILED);
        assert!(matches!(
            &e,
            ContractError::BackendFailure { op: "allocate", backend: BackendKind::Vulkan, detail }
                if detail.starts_with("map_memory: ")
        ));
    }

    /// 用途は範囲より先に照らし、記録した用途で決める。範囲は確保長ちょうどまで通る。
    #[test]
    fn access_range_checks_the_usage_before_the_range() {
        let up = BufferUsage::UPLOAD;
        assert_eq!(
            access_range("upload", UsageRole::UploadDestination, up, 8, 0, 8),
            Ok((0, 8))
        );
        assert_eq!(
            access_range("upload", UsageRole::UploadDestination, up, 8, 8, 0),
            Ok((8, 8))
        );
        assert!(matches!(
            access_range("upload", UsageRole::UploadDestination, up, 8, 4, 5),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            access_range("upload", UsageRole::UploadDestination, up, 8, u64::MAX, 1),
            Err(ContractError::InvalidArgument(_))
        ));
        let usage_first = access_range("download_blocking", UsageRole::ReadbackSource, up, 8, 4, 5);
        assert!(matches!(
            &usage_first,
            Err(ContractError::InvalidArgument(m)) if m.starts_with("download_blocking: ")
        ));
    }

    /// 共通の型の用途の 14 値。1 ビットずつ試すための一覧。
    const ALL_USAGES: [BufferUsage; 14] = [
        BufferUsage::STORAGE,
        BufferUsage::UPLOAD,
        BufferUsage::DOWNLOAD,
        BufferUsage::VERTEX,
        BufferUsage::INDEX,
        BufferUsage::UNIFORM,
        BufferUsage::EXPORTABLE,
        BufferUsage::MAP_READ,
        BufferUsage::MAP_WRITE,
        BufferUsage::INDIRECT,
        BufferUsage::QUERY_RESOLVE,
        BufferUsage::BLAS_INPUT,
        BufferUsage::TLAS_INPUT,
        BufferUsage::EXPORTABLE_DMA_BUF,
    ];

    /// `access_range` を呼ぶ操作の組。操作の名前・役割・要る用途・文字列に含まれる用途の名前。
    const ACCESS_OPS: [(&str, UsageRole, BufferUsage, &str); 2] = [
        (
            "upload",
            UsageRole::UploadDestination,
            BufferUsage::UPLOAD,
            "UPLOAD",
        ),
        (
            "download_blocking",
            UsageRole::ReadbackSource,
            BufferUsage::DOWNLOAD,
            "DOWNLOAD",
        ),
    ];

    fn all_usages_union() -> BufferUsage {
        ALL_USAGES
            .iter()
            .fold(BufferUsage::empty(), |acc, &u| acc | u)
    }

    /// 用途の拒否であること（操作の名前で始まり、要る用途の名前を含む）を確かめる。
    fn assert_usage_rejection(
        result: Result<(usize, usize), ContractError>,
        op: &str,
        usage_name: &str,
    ) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => {
                assert!(msg.starts_with(&format!("{op}: ")), "{msg}");
                assert!(msg.contains(usage_name), "{msg}");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    /// 要る 1 ビットだけと 14 値の和で通り、空と、要るビットを除く 13 値の 1 ビットだけは用途の拒否になる。
    #[test]
    fn access_range_accepts_the_required_bit_and_rejects_every_other_single_bit() {
        let all = all_usages_union();
        assert_eq!(all.bits().count_ones(), 14);
        for (op, role, required, name) in ACCESS_OPS {
            assert_eq!(access_range(op, role, required, 16, 0, 16), Ok((0, 16)));
            assert_eq!(access_range(op, role, all, 16, 0, 16), Ok((0, 16)));
            assert_usage_rejection(
                access_range(op, role, BufferUsage::empty(), 16, 0, 16),
                op,
                name,
            );
            let mut rejected = 0;
            for &single in ALL_USAGES.iter().filter(|&&u| u != required) {
                assert_usage_rejection(access_range(op, role, single, 16, 0, 16), op, name);
                rejected += 1;
            }
            assert_eq!(rejected, 13);
        }
    }

    /// 用途が足りるとき、範囲は終端の境界と `u64` のあふれで決まる。
    #[test]
    fn access_range_range_boundaries_with_a_sufficient_usage() {
        let accepted: [(u64, u64, (usize, usize)); 3] =
            [(8, 8, (8, 16)), (0, 16, (0, 16)), (16, 0, (16, 16))];
        let rejected: [(u64, u64); 5] = [
            (8, 9),
            (17, 0),
            (u64::MAX, 1),
            (1, u64::MAX),
            (u64::MAX - 7, 16),
        ];
        for (op, role, required, _) in ACCESS_OPS {
            for (offset, len, expected) in accepted {
                assert_eq!(
                    access_range(op, role, required, 16, offset, len),
                    Ok(expected),
                    "{op} {offset} {len}"
                );
            }
            for (offset, len) in rejected {
                assert!(
                    matches!(
                        access_range(op, role, required, 16, offset, len),
                        Err(ContractError::InvalidArgument(_))
                    ),
                    "{op} {offset} {len}"
                );
            }
        }
    }

    /// 用途が足りないときは、範囲が外れていても用途の拒否が返る。
    #[test]
    fn access_range_reports_the_usage_rejection_before_the_range() {
        for (op, role, required, name) in ACCESS_OPS {
            for (offset, len) in [(17_u64, 1_u64), (u64::MAX, 1)] {
                assert_usage_rejection(
                    access_range(op, role, BufferUsage::STORAGE, 16, offset, len),
                    op,
                    name,
                );
                assert!(matches!(
                    access_range(op, role, required, 16, offset, len),
                    Err(ContractError::InvalidArgument(_))
                ));
            }
        }
    }

    /// 同じ引数でも、判定は渡した記録の用途だけで替わる。
    #[test]
    fn access_range_decides_by_the_recorded_usage_only() {
        let up = UsageRole::UploadDestination;
        let down = UsageRole::ReadbackSource;
        assert_usage_rejection(
            access_range("upload", up, BufferUsage::STORAGE, 16, 4, 8),
            "upload",
            "UPLOAD",
        );
        assert_eq!(
            access_range(
                "upload",
                up,
                BufferUsage::STORAGE | BufferUsage::UPLOAD,
                16,
                4,
                8
            ),
            Ok((4, 12))
        );
        assert_usage_rejection(
            access_range("download_blocking", down, BufferUsage::UPLOAD, 16, 4, 8),
            "download_blocking",
            "DOWNLOAD",
        );
        assert_eq!(
            access_range(
                "download_blocking",
                down,
                BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                16,
                4,
                8
            ),
            Ok((4, 12))
        );
    }

    /// 同じ鍵のバッファだけを、後に入れたものから取り出し、再利用の回数と番号の一致の回数を数える。
    #[test]
    fn reuse_pool_takes_the_same_key_last_in_first_and_counts() {
        let mut pool = ReusePool::<&str>::default();
        assert_eq!(pool.put((8, 1), 1, "a"), None);
        assert_eq!(pool.put((8, 1), 2, "b"), None);
        assert_eq!(pool.put((8, 2), 3, "c"), None);
        assert_eq!(pool.take((16, 1)), None);
        assert_eq!(pool.take((8, 1)), Some((2, "b")));
        assert_eq!(pool.take((8, 1)), Some((1, "a")));
        assert_eq!(pool.take((8, 1)), None);
        assert_eq!(pool.reuse_count, 2);
        // 直前に入れたのは番号 3 なので、2 回とも一致しない。
        assert_eq!(pool.slot_match_count, 0);
        assert_eq!(pool.put((8, 1), 4, "d"), None);
        assert_eq!(pool.take((8, 1)), Some((4, "d")));
        assert_eq!(pool.slot_match_count, 1);
        assert_eq!(pool.entries, 1);
        assert_eq!(pool.bytes, 8);
    }

    /// 件数の上限と合計の上限を超える `put` は、入れずにバッファを返す。`drain` は全部を返して空にする。
    #[test]
    fn reuse_pool_is_bounded_and_drains() {
        let mut pool = ReusePool::<u64>::default();
        for i in 0..POOL_MAX_ENTRIES as u64 {
            assert_eq!(pool.put((1, 0), i, i), None);
        }
        assert_eq!(pool.put((1, 0), 99, 99), Some(99));
        assert_eq!(pool.entries, POOL_MAX_ENTRIES);
        let mut drained = pool.drain();
        drained.sort_unstable();
        let expected: Vec<_> = (0..POOL_MAX_ENTRIES as u64).map(|i| (i, i)).collect();
        assert_eq!(drained, expected);
        assert_eq!((pool.entries, pool.bytes), (0, 0));

        assert_eq!(pool.put((POOL_MAX_BYTES, 0), 1, 1), None);
        assert_eq!(pool.put((1, 0), 2, 2), Some(2));
        assert_eq!(pool.put((POOL_MAX_BYTES + 1, 0), 3, 3), Some(3));
        assert_eq!(pool.take((POOL_MAX_BYTES, 0)), Some((1, 1)));
        assert_eq!(pool.put((u64::MAX, 0), 4, 4), Some(4));
    }

    /// 識別子と払い出しの世代がともに合う項目だけを外す。
    #[test]
    fn remove_issued_matches_the_id_and_the_generation() {
        let mut map = BTreeMap::from([(1_u64, 10_u64), (2, 20)]);
        assert_eq!(remove_issued(&mut map, 1, 11, |g| *g), None);
        assert_eq!(remove_issued(&mut map, 3, 10, |g| *g), None);
        assert_eq!(remove_issued(&mut map, 1, 10, |g| *g), Some(10));
        assert_eq!(remove_issued(&mut map, 1, 10, |g| *g), None);
        assert_eq!(map.len(), 1);
    }

    /// 投入済みの表の試験用の偽の資源。`Submissions` の型引数に入れ、device に触らない。
    #[derive(Debug, PartialEq, Eq)]
    struct FakeGroup(u32, GroupState);

    fn fake_state(group: &FakeGroup) -> GroupState {
        group.1
    }

    fn fake_failure() -> ContractError {
        ContractError::BackendFailure {
            op: "submit",
            backend: BACKEND,
            detail: "fake".into(),
        }
    }

    #[test]
    fn submissions_issue_numbers_from_one_and_a_failed_make_consumes_none() {
        let mut table = Submissions::<FakeGroup>::new();
        assert_eq!(
            table.issue(|| Ok(FakeGroup(10, GroupState::Pending))),
            Ok(1)
        );
        assert_eq!(table.issue(|| Err(fake_failure())), Err(fake_failure()));
        assert_eq!(
            table.issue(|| Ok(FakeGroup(11, GroupState::Pending))),
            Ok(2)
        );
        assert_eq!(table.pending.len(), 2);
    }

    #[test]
    fn submissions_issue_fails_without_calling_make_when_numbers_run_out() {
        let mut table = Submissions::<FakeGroup>::new();
        table.next_sequence = u64::MAX;
        let mut called = false;
        let result = table.issue(|| {
            called = true;
            Ok(FakeGroup(0, GroupState::Pending))
        });
        assert!(!called);
        assert!(matches!(
            result,
            Err(ContractError::BackendFailure {
                op: "submit",
                backend: BackendKind::Vulkan,
                ..
            })
        ));
        assert_eq!(table.next_sequence, u64::MAX);
        assert_eq!(table.pending.len(), 0);
    }

    #[test]
    fn reclaim_stops_at_a_pending_head_even_when_later_entries_are_completed() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Completed)));
        let mut released = Vec::new();
        table.reclaim(fake_state, |group| released.push(group.0), || false);
        assert_eq!(released, Vec::<u32>::new());
        assert_eq!(table.pending.len(), 2);
    }

    #[test]
    fn reclaim_releases_completed_and_failed_heads_in_order() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Failed)));
        let _ = table.issue(|| Ok(FakeGroup(3, GroupState::Pending)));
        let mut released = Vec::new();
        table.reclaim(fake_state, |group| released.push(group.0), || false);
        assert_eq!(released, vec![1, 2]);
        assert_eq!(table.pending.keys().copied().collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn reclaim_moves_failed_heads_aside_and_advances_the_watermark() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Failed)));
        let _ = table.issue(|| Ok(FakeGroup(3, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(4, GroupState::Completed)));
        table.reclaim(fake_state, |_| {}, || false);
        assert_eq!(table.watermark, 2);
        assert_eq!(table.failed.iter().copied().collect::<Vec<_>>(), vec![2]);
        assert_eq!(
            table.pending.keys().copied().collect::<Vec<_>>(),
            vec![3, 4]
        );
    }

    #[test]
    fn states_cover_pending_complete_failed_reclaimed_and_unissued() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Failed)));
        let _ = table.issue(|| Ok(FakeGroup(3, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(4, GroupState::Completed)));
        table.reclaim(fake_state, |_| {}, || false);
        assert_eq!(table.state_of(3, fake_state), CompletionState::Pending);
        assert_eq!(table.state_of(4, fake_state), CompletionState::Complete);
        assert_eq!(table.state_of(2, fake_state), CompletionState::Lost);
        assert_eq!(table.state_of(1, fake_state), CompletionState::Complete);
        assert_eq!(table.state_of(0, fake_state), CompletionState::Lost);
        assert_eq!(table.state_of(5, fake_state), CompletionState::Lost);
    }

    #[test]
    fn the_owner_check_accepts_the_own_token_and_rejects_foreign_and_stale_ones() {
        let own = SubmitToken::__backend_new(1, 1, 7);
        assert_eq!(check_token_owner(&own, 7, 1), Ok(()));
        let foreign = SubmitToken::__backend_new(1, 1, 8);
        assert_eq!(
            check_token_owner(&foreign, 7, 1),
            Err(ContractError::DeviceMismatch)
        );
        let stale = SubmitToken::__backend_new(2, 1, 7);
        assert_eq!(
            check_token_owner(&stale, 7, 1),
            Err(ContractError::DeviceLost { generation: 2 })
        );
    }

    #[test]
    fn claim_removes_every_open_id_and_rejects_the_rest_without_changing_the_set() {
        let open = OpenEncoders::default();
        open.open(1);
        open.open(2);
        let rejected =
            || ContractError::InvalidArgument("encoder is not open on this device".into());
        assert_eq!(open.claim(&[1, 3]), Err(rejected()));
        assert_eq!(open.claim(&[0]), Err(rejected()));
        assert_eq!(open.claim(&[2, 2]), Err(rejected()));
        assert_eq!(open.lock().keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(open.claim(&[2, 1]), Ok(vec![Vec::new(), Vec::new()]));
        assert_eq!(open.lock().len(), 0);
    }

    #[test]
    fn close_removes_an_id_and_ignores_an_unknown_one_and_zero_is_never_opened() {
        let open = OpenEncoders::default();
        open.open(0);
        assert_eq!(open.lock().len(), 0);
        open.open(5);
        open.close(9);
        assert_eq!(open.lock().keys().copied().collect::<Vec<_>>(), vec![5]);
        open.close(5);
        assert_eq!(open.lock().len(), 0);
    }

    #[test]
    fn submit_failure_maps_device_lost_with_the_generation_and_others_to_backend_failure() {
        assert_eq!(
            submit_failure("queue_submit", vk::Result::ERROR_DEVICE_LOST, 7),
            ContractError::DeviceLost { generation: 7 }
        );
        assert_eq!(
            submit_failure("queue_submit", vk::Result::ERROR_OUT_OF_DEVICE_MEMORY, 7),
            ContractError::BackendFailure {
                op: "queue_submit",
                backend: BackendKind::Vulkan,
                detail: "ERROR_OUT_OF_DEVICE_MEMORY".into(),
            }
        );
    }

    #[test]
    fn submit_many_prechecks_after_then_an_empty_list_then_wait() {
        let semaphore = || ImportedSemaphoreHandle::__backend_new(1);
        let foreign = SubmitToken::__backend_new(1, 1, 8);
        assert_eq!(
            precheck_submit_many(0, &[foreign], &[semaphore()], 7, 1),
            Err(ContractError::DeviceMismatch)
        );
        let stale = SubmitToken::__backend_new(2, 1, 7);
        assert_eq!(
            precheck_submit_many(0, &[stale], &[semaphore()], 7, 1),
            Err(ContractError::DeviceLost { generation: 2 })
        );
        assert!(matches!(
            precheck_submit_many(0, &[], &[semaphore()], 7, 1),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            precheck_submit_many(1, &[], &[semaphore()], 7, 1),
            Err(ContractError::Unsupported {
                op: "submit_many(wait)",
                backend: BackendKind::Vulkan,
            })
        );
        let own = SubmitToken::__backend_new(1, 1, 7);
        assert_eq!(precheck_submit_many(1, &[own], &[], 7, 1), Ok(()));
    }

    #[test]
    fn claim_of_a_list_takes_every_encoder_or_none() {
        let open = OpenEncoders::default();
        open.open(1);
        open.open(2);
        open.open(3);
        assert!(matches!(
            open.claim(&[1, 2, 4]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            open.claim(&[1, 0]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            open.lock().keys().copied().collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(
            open.claim(&[3, 1, 2]),
            Ok(vec![Vec::new(), Vec::new(), Vec::new()])
        );
        assert_eq!(open.lock().len(), 0);
    }

    #[test]
    fn reject_wait_passes_an_empty_list_and_rejects_the_rest_as_unsupported() {
        assert_eq!(reject_wait("submit(wait)", &[]), Ok(()));
        let semaphore = ImportedSemaphoreHandle::__backend_new(1);
        assert_eq!(
            reject_wait("submit(wait)", &[semaphore]),
            Err(ContractError::Unsupported {
                op: "submit(wait)",
                backend: BackendKind::Vulkan,
            })
        );
    }

    /// 3 鍵の値が `S2` になる捕捉では、device の作成で有効にする側の判定も立つ。逆向きも同じ。
    #[test]
    fn three_rows_reach_s2_only_when_creation_enables_their_feature() {
        use fandhe_silicon_core::texture_format_key::{
            TEXFORMAT_NV12, TEXFORMAT_P010, TEXFORMAT_R64_UINT,
        };
        let int64_name = vk::EXT_SHADER_IMAGE_ATOMIC_INT64_NAME.as_ptr();
        let ycbcr_name = vk::KHR_SAMPLER_YCBCR_CONVERSION_NAME.as_ptr();
        let all_bits = vk::FormatFeatureFlags::STORAGE_IMAGE
            | vk::FormatFeatureFlags::STORAGE_IMAGE_ATOMIC
            | vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::TRANSFER_SRC
            | vk::FormatFeatureFlags::TRANSFER_DST;
        let s2 = |q: CapabilityQuery| q.level == CapabilityLevel::S2;
        for (variant, minor) in [(0u32, 0u32), (0, 1), (0, 2), (0, 3), (1, 1)] {
            let version = vk::make_api_version(variant, 1, minor, 0);
            for listed in [false, true] {
                for feature in [false, true] {
                    let int64 = format_query::capture_image_int64_atomic(
                        version,
                        version,
                        || Ok(listed),
                        || feature,
                    )
                    .expect("capture");
                    let ycbcr =
                        format_query::capture_sampler_ycbcr_conversion(version, version, || {
                            feature
                        });
                    let enable_int64 = int64 == Some(true);
                    let enable_ycbcr = ycbcr == Some(true);
                    let names = device_extension_names(false, false, enable_int64, false);
                    assert_eq!(names.contains(&int64_name), enable_int64);
                    assert!(!names.contains(&ycbcr_name));
                    assert_eq!(names.len(), usize::from(enable_int64));
                    let snap = CapabilitySnapshot {
                        formats: format_query::capture_format_features(
                            version,
                            version,
                            format_query::table_formats(),
                            |_| all_bits,
                        ),
                        compression: Some(format_query::compression_features_of(
                            &vk::PhysicalDeviceFeatures::default(),
                            None,
                            int64,
                            ycbcr,
                        )),
                        ..snapshot(version, None)
                    };
                    let value = |key| vulkan_capability_of(Some(&snap), key);
                    assert_eq!(s2(value(TEXFORMAT_R64_UINT)), enable_int64);
                    assert_eq!(s2(value(TEXFORMAT_NV12)), enable_ycbcr);
                    assert_eq!(s2(value(TEXFORMAT_P010)), enable_ycbcr);
                    if s2(value(TEXFORMAT_R64_UINT)) {
                        assert!(minor >= 1 && variant == 0 && listed && feature);
                    }
                }
            }
        }
    }
}

/// コピー・クリアの記録の照らし・投入の組み立て・解放の保留の判定を、device に触らずに照らす試験（TASK-618 のポインタ）。
#[cfg(test)]
mod copy_clear_tests {
    use super::*;

    fn both() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn invalid(msg: &str) -> ContractError {
        ContractError::InvalidArgument(msg.into())
    }

    /// 表に 16 バイトで載った、世代 1 のバッファ `id` の事実。
    fn operand(id: u64, usage: BufferUsage) -> TransferOperand {
        TransferOperand {
            same_device: true,
            generation_current: true,
            entry: Some(TransferEntry {
                buffer_id: id,
                generation: 1,
                issued_matches: true,
                size_matches: true,
                usage,
                allocation_len: 16,
            }),
        }
    }

    fn recorded(id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id: id,
            generation: 1,
        }
    }

    #[test]
    fn copy_record_checks_each_row_in_order() {
        let ok = operand(1, both());
        let other = operand(2, both());
        let foreign = TransferOperand {
            same_device: false,
            ..ok
        };
        let stale = TransferOperand {
            generation_current: false,
            ..other
        };
        let unknown = TransferOperand {
            entry: None,
            ..other
        };
        let mut reissued = other;
        if let Some(entry) = reissued.entry.as_mut() {
            entry.issued_matches = false;
        }
        let mut resized = other;
        if let Some(entry) = resized.entry.as_mut() {
            entry.size_matches = false;
        }
        assert_eq!(
            check_copy_record(stale, 0, foreign, 0, 4),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            check_copy_record(ok, 0, stale, 0, 4),
            Err(invalid(
                "buffer handle generation does not match the device"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 0, unknown, 0, 4),
            Err(invalid("unknown buffer handle"))
        );
        assert_eq!(
            check_copy_record(ok, 0, reissued, 0, 4),
            Err(invalid("unknown buffer handle"))
        );
        assert_eq!(
            check_copy_record(ok, 0, resized, 0, 4),
            Err(invalid(
                "buffer handle size does not match the buffer length"
            ))
        );
        assert_eq!(
            check_copy_record(operand(1, BufferUsage::UPLOAD), 0, other, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: buffer usage lacks DOWNLOAD required for copy-buffer-source"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 0, operand(2, BufferUsage::DOWNLOAD), 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: buffer usage lacks UPLOAD required for copy-buffer-destination"
            ))
        );
        assert_eq!(
            check_copy_record(operand(1, BufferUsage::UPLOAD), 20, other, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: buffer usage lacks DOWNLOAD required for copy-buffer-source"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 16, other, 0, 4),
            Err(invalid(
                "buffer range end (20) exceeds allocation length (16)"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 0, other, u64::MAX, 4),
            Err(invalid(
                "buffer range end overflows u64 (offset 18446744073709551615, len 4)"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 2, other, 0, 4),
            Err(invalid(
                "copy_buffer_to_buffer: offset and size must be multiples of 4"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 0, other, 0, 6),
            Err(invalid(
                "copy_buffer_to_buffer: offset and size must be multiples of 4"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 0, ok, 8, 4),
            Err(invalid(
                "copy_buffer_to_buffer: source and destination must be different buffers"
            ))
        );
        assert_eq!(check_copy_record(ok, 16, other, 16, 0), Ok(None));
        assert_eq!(
            check_copy_record(ok, 0, ok, 0, 0),
            Err(invalid(
                "copy_buffer_to_buffer: source and destination must be different buffers"
            ))
        );
        assert_eq!(
            check_copy_record(ok, 4, other, 8, 8),
            Ok(Some(TransferRecord::Copy {
                src: recorded(1),
                src_offset: 4,
                dst: recorded(2),
                dst_offset: 8,
                size: 8,
            }))
        );
    }

    #[test]
    fn clear_record_checks_each_row_in_order() {
        let ok = operand(3, BufferUsage::UPLOAD);
        assert_eq!(
            check_clear_record(
                TransferOperand {
                    same_device: false,
                    generation_current: false,
                    ..ok
                },
                0,
                4
            ),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            check_clear_record(
                TransferOperand {
                    generation_current: false,
                    ..ok
                },
                0,
                4
            ),
            Err(invalid(
                "buffer handle generation does not match the device"
            ))
        );
        assert_eq!(
            check_clear_record(operand(3, BufferUsage::DOWNLOAD), 20, 3),
            Err(invalid("clear_buffer: buffer usage lacks UPLOAD"))
        );
        assert_eq!(
            check_clear_record(ok, 12, 8),
            Err(invalid(
                "buffer range end (20) exceeds allocation length (16)"
            ))
        );
        assert_eq!(
            check_clear_record(ok, 4, 3),
            Err(invalid(
                "clear_buffer: offset and size must be multiples of 4"
            ))
        );
        assert_eq!(check_clear_record(ok, 16, 0), Ok(None));
        assert_eq!(
            check_clear_record(ok, 4, 12),
            Ok(Some(TransferRecord::Clear {
                buffer: recorded(3),
                offset: 4,
                size: 12,
            }))
        );
    }

    fn copy(src: u64, dst: u64, size: u64) -> TransferRecord {
        TransferRecord::Copy {
            src: recorded(src),
            src_offset: 0,
            dst: recorded(dst),
            dst_offset: 0,
            size,
        }
    }

    fn clear(buffer: u64, offset: u64, size: u64) -> TransferRecord {
        TransferRecord::Clear {
            buffer: recorded(buffer),
            offset,
            size,
        }
    }

    /// 識別子 1・2・3 が世代 1 で表にあり、長さは 16。
    fn table(id: u64) -> Option<(u64, u64)> {
        (1..=3).contains(&id).then_some((1, 16))
    }

    #[test]
    fn plan_keeps_the_groups_and_the_recorded_order() {
        let groups = vec![
            vec![copy(1, 2, 8), clear(2, 4, 4)],
            Vec::new(),
            vec![copy(2, 3, 16)],
        ];
        assert_eq!(
            plan_transfers(&groups, table, 1),
            Ok(vec![
                vec![
                    TransferJob::Copy {
                        src: 1,
                        src_offset: 0,
                        dst: 2,
                        dst_offset: 0,
                        size: 8,
                    },
                    TransferJob::Clear {
                        buffer: 2,
                        offset: 4,
                        size: 4,
                    },
                ],
                Vec::new(),
                vec![TransferJob::Copy {
                    src: 2,
                    src_offset: 0,
                    dst: 3,
                    dst_offset: 0,
                    size: 16,
                }],
            ])
        );
    }

    #[test]
    fn plan_rejects_a_freed_buffer_in_any_group_before_the_ranges() {
        let freed = invalid("a copied or cleared buffer was freed before submit");
        // 前の記録先の範囲外の記録より、後の記録先の解放済みのバッファが先に当たる。
        let groups = vec![vec![clear(1, 8, 16)], vec![copy(2, 4, 4)]];
        assert_eq!(plan_transfers(&groups, table, 1), Err(freed.clone()));
        let reissued = |id: u64| table(id).map(|(_, len)| (if id == 2 { 2 } else { 1 }, len));
        assert_eq!(
            plan_transfers(&[vec![copy(1, 2, 4)]], reissued, 1),
            Err(freed.clone())
        );
        assert_eq!(plan_transfers(&[vec![copy(1, 2, 4)]], table, 2), Err(freed));
        assert_eq!(
            plan_transfers(&[vec![clear(1, 8, 16)]], table, 1),
            Err(invalid("recorded transfer range exceeds the buffer"))
        );
        assert_eq!(
            plan_transfers(&[vec![clear(1, u64::MAX, 4)]], table, 1),
            Err(invalid("recorded transfer range exceeds the buffer"))
        );
        assert_eq!(
            plan_transfers(&[Vec::new()], table, 1),
            Ok(vec![Vec::new()])
        );
    }

    #[test]
    fn command_plan_puts_a_transfer_barrier_before_each_job_and_a_host_barrier_last() {
        let jobs = [
            TransferJob::Copy {
                src: 1,
                src_offset: 4,
                dst: 2,
                dst_offset: 8,
                size: 4,
            },
            TransferJob::Clear {
                buffer: 2,
                offset: 0,
                size: 8,
            },
        ];
        let native = |id: u64| (id <= 2).then_some(id * 10);
        assert_eq!(
            command_plan(&jobs, native, |_| None),
            Ok(vec![
                TransferCommand::TransferBarrier,
                TransferCommand::Copy {
                    src: 10,
                    src_offset: 4,
                    dst: 20,
                    dst_offset: 8,
                    size: 4,
                },
                TransferCommand::TransferBarrier,
                TransferCommand::Fill {
                    buffer: 20,
                    offset: 0,
                    size: 8,
                },
                TransferCommand::HostBarrier,
            ])
        );
        assert_eq!(command_plan(&[], native, |_| None), Ok(Vec::new()));
        assert_eq!(
            command_plan(
                &[TransferJob::Clear {
                    buffer: 3,
                    offset: 0,
                    size: 4,
                }],
                native,
                |_| None
            ),
            Err(invalid("unknown buffer handle"))
        );
    }

    #[test]
    fn command_plan_puts_query_barrier_before_each_timestamp() {
        let job = TransferJob::Timestamp {
            query_set: 1,
            index: 0,
        };
        let pool = vk::QueryPool::null();
        let plan = command_plan::<u64>(&[job, job], |_| None, |_| Some(pool)).unwrap();
        let one = [
            TransferCommand::QueryBarrier,
            TransferCommand::ResetQueries {
                pool,
                first: 0,
                count: 1,
            },
            TransferCommand::WriteTimestamp { pool, index: 0 },
        ];
        let mut expected = one.to_vec();
        expected.extend(one);
        expected.push(TransferCommand::HostBarrier);
        assert_eq!(plan, expected);
    }

    #[test]
    fn barrier_masks_order_transfer_writes_before_transfers_and_host_reads() {
        // ash の旗は `Debug` を持たないので、生の値で比べる。
        let raw = |host: bool| {
            let (src_stage, dst_stage, src_access, dst_access) = barrier_masks(host);
            (
                src_stage.as_raw(),
                dst_stage.as_raw(),
                src_access.as_raw(),
                dst_access.as_raw(),
            )
        };
        let stages =
            (vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::COMPUTE_SHADER).as_raw();
        let writes = (vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::SHADER_WRITE).as_raw();
        assert_eq!(
            raw(false),
            (
                stages,
                stages,
                writes,
                (vk::AccessFlags::TRANSFER_READ
                    | vk::AccessFlags::TRANSFER_WRITE
                    | vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::SHADER_WRITE)
                    .as_raw(),
            )
        );
        assert_eq!(
            raw(true),
            (
                stages,
                vk::PipelineStageFlags::HOST.as_raw(),
                writes,
                (vk::AccessFlags::HOST_READ | vk::AccessFlags::HOST_WRITE).as_raw(),
            )
        );
    }

    #[test]
    fn pending_releases_take_only_finished_items_in_order() {
        let mut pending = PendingReleases::default();
        assert!(pending.is_empty());
        pending.push(3, "a");
        pending.push(1, "b");
        pending.push(3, "c");
        pending.push(2, "d");
        assert_eq!(
            pending.take_finished(|sequence| sequence == 3),
            vec!["b", "d"]
        );
        assert!(!pending.is_empty());
        assert_eq!(pending.take_finished(|_| true), Vec::<&str>::new());
        assert_eq!(pending.drain(), vec!["a", "c"]);
        assert!(pending.is_empty());
    }

    fn fake_entry(slot: u64, generation: u64, release_to: ReleaseTo) -> BufferEntry {
        BufferEntry {
            raw: RawBuffer {
                buffer: vk::Buffer::null(),
                memory: vk::DeviceMemory::null(),
                mapped: NonNull::dangling(),
                len: 0,
                memory_bytes: 0,
            },
            slot,
            byte_len: 0,
            usage: BufferUsage::UPLOAD,
            generation,
            uses: InFlightUses::default(),
            release_to,
        }
    }

    #[test]
    fn plan_release_decides_now_or_after_from_the_last_submission() {
        assert_eq!(
            plan_release(&InFlightUses::default(), |_| panic!(
                "no submission to ask about"
            )),
            ReleaseStep::Now
        );
        let uses = InFlightUses::from(4);
        assert_eq!(plan_release(&uses, |_| false), ReleaseStep::Now);
        assert_eq!(plan_release(&uses, |s| s == 4), ReleaseStep::After);
    }

    #[test]
    fn release_action_follows_release_to() {
        assert_eq!(release_action(ReleaseTo::Pool), ReleaseAction::Retire);
        assert_eq!(
            release_action(ReleaseTo::Native),
            ReleaseAction::DestroyNative
        );
    }

    #[test]
    fn pending_releases_keep_order_and_release_to() {
        let mut pending = PendingReleases::default();
        pending.push(1, fake_entry(10, 0, ReleaseTo::Pool));
        pending.push(2, fake_entry(11, 0, ReleaseTo::Native));
        pending.push(1, fake_entry(12, 0, ReleaseTo::Native));
        pending.push(1, fake_entry(13, 0, ReleaseTo::Pool));
        let finished = pending.take_finished(|sequence| sequence == 2);
        let got: Vec<(u64, ReleaseTo)> = finished.iter().map(|e| (e.slot, e.release_to)).collect();
        assert_eq!(
            got,
            vec![
                (10, ReleaseTo::Pool),
                (12, ReleaseTo::Native),
                (13, ReleaseTo::Pool)
            ]
        );
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn pending_len_counts_entries_from_both_paths() {
        let mut buffers = Buffers::default();
        buffers.pending.push(1, fake_entry(1, 0, ReleaseTo::Pool));
        buffers.pending.push(1, fake_entry(2, 0, ReleaseTo::Pool));
        buffers.pending.push(2, fake_entry(3, 0, ReleaseTo::Native));
        assert_eq!(buffers.pending.len(), 3);
    }

    #[test]
    fn take_issued_buffer_ignores_foreign_unknown_and_stale_handles() {
        let mut buffers = Buffers::default();
        buffers.map.insert(1, fake_entry(1, 0, ReleaseTo::Pool));
        let usage = BufferUsage::UPLOAD;
        let handle =
            |generation, id, device| BufferHandle::__backend_new(generation, id, device, 0, usage);
        assert!(take_issued_buffer(&mut buffers, 7, &handle(0, 1, 8)).is_none());
        assert!(take_issued_buffer(&mut buffers, 7, &handle(0, 2, 7)).is_none());
        assert!(take_issued_buffer(&mut buffers, 7, &handle(1, 1, 7)).is_none());
        assert_eq!(buffers.map.len(), 1);
        assert!(take_issued_buffer(&mut buffers, 7, &handle(0, 1, 7)).is_some());
        assert!(buffers.map.is_empty());
    }

    #[derive(Debug)]
    struct FakeGroup(GroupState);

    fn fake_state(group: &FakeGroup) -> GroupState {
        group.0
    }

    #[test]
    fn unfinished_sequences_lists_the_table_and_the_marked_numbers_in_order() {
        let mut table = Submissions::<FakeGroup>::new();
        assert_eq!(table.unfinished_sequences(), Vec::<u64>::new());
        for state in [
            GroupState::Completed,
            GroupState::Failed,
            GroupState::Pending,
            GroupState::Pending,
            GroupState::Completed,
        ] {
            let _ = table.issue(|| Ok(FakeGroup(state)));
        }
        assert_eq!(table.unfinished_sequences(), vec![1, 2, 3, 4, 5]);
        table.reclaim(fake_state, |_| {}, || false);
        assert_eq!(table.unfinished_sequences(), vec![3, 4, 5]);
        table.mark_wait_failure(3, ContractError::Timeout);
        assert_eq!(table.unfinished_sequences(), vec![3, 4, 5]);
        table.pending.clear();
        assert_eq!(table.unfinished_sequences(), vec![3]);
    }

    #[test]
    fn unfinished_covers_the_table_and_the_marked_numbers_only() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(GroupState::Failed)));
        let _ = table.issue(|| Ok(FakeGroup(GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(GroupState::Pending)));
        table.reclaim(fake_state, |_| {}, || false);
        table.mark_wait_failure(5, ContractError::Timeout);
        assert!(!table.is_unfinished(1));
        assert!(!table.is_unfinished(2));
        assert!(table.is_unfinished(3));
        // 回収が先頭で止まった後ろの番号は、完了していても終わっていないと扱う。
        assert!(table.is_unfinished(4));
        assert!(table.is_unfinished(5));
        assert!(!table.is_unfinished(6));
    }

    #[test]
    fn host_access_checks_the_usage_then_in_use_then_the_range() {
        let calls = std::cell::Cell::new(0);
        let in_use = |answer: bool| {
            calls.set(calls.get() + 1);
            answer
        };
        let usage_first = host_access_range(
            "upload",
            UsageRole::UploadDestination,
            BufferUsage::DOWNLOAD,
            || in_use(true),
            8,
            4,
            8,
        );
        assert_eq!(
            usage_first,
            Err(invalid(
                "upload: buffer usage lacks UPLOAD required for upload-destination"
            ))
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(
            host_access_range(
                "upload",
                UsageRole::UploadDestination,
                BufferUsage::UPLOAD,
                || in_use(true),
                8,
                4,
                8
            ),
            Err(invalid("buffer is in use by an unfinished submission"))
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(
            host_access_range(
                "upload",
                UsageRole::UploadDestination,
                BufferUsage::UPLOAD,
                || in_use(false),
                8,
                4,
                8
            ),
            Err(invalid(
                "buffer range end (12) exceeds allocation length (8)"
            ))
        );
        assert_eq!(
            host_access_range(
                "upload",
                UsageRole::UploadDestination,
                BufferUsage::UPLOAD,
                || in_use(false),
                8,
                4,
                4
            ),
            Ok((4, 8))
        );
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn records_go_to_an_open_encoder_and_come_back_with_the_claim() {
        let open = OpenEncoders::default();
        open.open(1);
        open.open(2);
        assert!(open.is_open(1));
        assert!(!open.is_open(3));
        assert_eq!(
            open.record(3, clear(1, 0, 4)),
            Err(invalid("encoder is not open on this device"))
        );
        assert_eq!(open.record(1, clear(1, 0, 4)), Ok(()));
        assert_eq!(open.record(1, copy(1, 2, 4)), Ok(()));
        assert_eq!(open.record(2, clear(2, 4, 4)), Ok(()));
        assert_eq!(
            open.claim(&[2, 3]),
            Err(invalid("encoder is not open on this device"))
        );
        assert_eq!(
            open.claim(&[2, 1]),
            Ok(vec![
                vec![clear(2, 4, 4)],
                vec![clear(1, 0, 4), copy(1, 2, 4)],
            ])
        );
        assert!(!open.is_open(1));
        open.open(4);
        assert_eq!(open.record(4, clear(1, 0, 4)), Ok(()));
        open.close(4);
        assert_eq!(
            open.record(4, clear(1, 0, 4)),
            Err(invalid("encoder is not open on this device"))
        );
    }
}

/// `vkQueueSubmit` の失敗の後に、投入の資源を手放すか持ち続けるかの試験。device に触らない。
#[cfg(test)]
mod refused_submit_tests {
    use super::*;
    use std::cell::RefCell;

    /// 投入の資源の代わり。状態と、`vkQueueSubmit` の失敗の値。
    #[derive(Debug, PartialEq, Eq)]
    struct FakeGroup {
        state: GroupState,
        refused: Option<ContractError>,
    }

    /// 影響なしと言えない失敗。
    const UNCERTAIN: [vk::Result; 4] = [
        vk::Result::ERROR_DEVICE_LOST,
        vk::Result::ERROR_UNKNOWN,
        vk::Result::ERROR_VALIDATION_FAILED_EXT,
        vk::Result::ERROR_INITIALIZATION_FAILED,
    ];

    fn failure(code: vk::Result) -> ContractError {
        submit_failure("queue_submit", code, 3)
    }

    /// `submit_recorded` の終わりと、番号を付けた後の確かめを、偽の資源で通す。手放した回数も返す。
    fn submit(
        table: &mut Submissions<FakeGroup>,
        queued: Result<(), vk::Result>,
        state: GroupState,
        mark: impl FnOnce(u64, &Submissions<FakeGroup>),
    ) -> (Result<u64, ContractError>, usize) {
        let released = RefCell::new(0);
        let group = FakeGroup {
            state,
            refused: None,
        };
        let issued = table.issue(|| {
            after_queue_submit(
                queued,
                group,
                failure,
                |_| *released.borrow_mut() += 1,
                |group, error| group.refused = Some(error),
            )
        });
        let result = issued.and_then(|sequence| {
            mark(sequence, table);
            table.confirm_queued(sequence, |group| group.refused.take())
        });
        (result, released.into_inner())
    }

    /// 影響なしと言えるのはメモリ不足の 2 つだけ。
    #[test]
    fn only_the_two_memory_failures_have_no_effect() {
        assert!(submit_had_no_effect(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
        assert!(submit_had_no_effect(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
        for code in UNCERTAIN {
            assert!(!submit_had_no_effect(code), "{code:?}");
        }
    }

    /// メモリ不足の失敗は、その場で 1 回だけ手放し、番号も印も残さない。
    #[test]
    fn a_memory_failure_releases_at_once_and_consumes_no_number() {
        for code in [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            let mut table = Submissions::new();
            let (result, released) = submit(&mut table, Err(code), GroupState::Pending, |_, _| {
                panic!("marked on {code:?}")
            });
            assert_eq!((result, released), (Err(failure(code)), 1));
            assert_eq!(table.next_sequence, 1);
            assert!(table.pending.is_empty() && table.held.is_empty());
            assert!(table.unfinished_sequences().is_empty());
        }
        let mut table = Submissions::new();
        let (result, released) = submit(&mut table, Ok(()), GroupState::Pending, |_, _| {});
        assert_eq!((result, released), (Ok(1), 0));
        assert!(table.pending.contains_key(&1) && table.held.is_empty());
        assert!(!table.has_wait_failure(1));
    }

    /// ほかの失敗は手放さず、番号を使い切って待避させる。番号を付けた資源は、後の投入が終わっても使用中で、番号は
    /// `Complete` にならない。
    #[test]
    fn an_uncertain_failure_keeps_everything_the_submission_may_use() {
        for code in UNCERTAIN {
            let mut table = Submissions::new();
            let mut buffer = InFlightUses::default();
            let (result, released) =
                submit(&mut table, Err(code), GroupState::Pending, |used, table| {
                    buffer.add(used, |s| table.is_remembered(s));
                });
            assert_eq!((result, released), (Err(failure(code)), 0), "{code:?}");
            assert_eq!(table.held.keys().copied().collect::<Vec<_>>(), vec![1]);

            let (later, _) = submit(&mut table, Ok(()), GroupState::Completed, |_, _| {});
            assert_eq!(later, Ok(2), "{code:?}");
            let mut reclaimed = 0;
            table.reclaim(|group| group.state, |_| reclaimed += 1, || false);
            assert_eq!((reclaimed, table.watermark), (1, 2), "{code:?}");
            assert_eq!(
                plan_release(&buffer, |used| table.is_unfinished(used)),
                ReleaseStep::After,
                "{code:?}"
            );
            assert_eq!(
                table.state_of(1, |group| group.state),
                CompletionState::Lost,
                "{code:?}"
            );
            assert_eq!(table.unfinished_sequences(), vec![1], "{code:?}");
            assert_eq!(
                table.wait_step(1, 3),
                WaitStep::Failed(failure(code)),
                "{code:?}"
            );
            assert_eq!(
                blocking_read_refusal(&table, &buffer, || false),
                Some(ReadRefusal::Unconfirmed),
                "{code:?}"
            );

            // その投入自身の fence の完了を確かめた後だけ、1 回手放す。
            let done = |_: &FakeGroup| GroupState::Completed;
            table.reclaim(done, |_| reclaimed += 1, || false);
            table.reclaim(done, |_| reclaimed += 1, || false);
            assert_eq!(reclaimed, 2, "{code:?}");
            assert_eq!(
                plan_release(&buffer, |used| table.is_unfinished(used)),
                ReleaseStep::Now,
                "{code:?}"
            );
            assert_eq!(
                table.state_of(1, |group| group.state),
                CompletionState::Lost,
                "{code:?}"
            );
        }
    }

    /// ロストを知っている間は、fence が完了と答えても `Drop` が表に戻すまで持つ。
    #[test]
    fn a_lost_submission_stays_until_the_drop_takes_it_back() {
        let mut table = Submissions::new();
        let lost = Err(vk::Result::ERROR_DEVICE_LOST);
        let (result, _) = submit(&mut table, lost, GroupState::Completed, |_, _| {});
        assert_eq!(result, Err(ContractError::DeviceLost { generation: 3 }));
        table.reclaim(
            |group| group.state,
            |_| panic!("released while lost"),
            || true,
        );
        assert!(table.is_unfinished(1) && table.pending.is_empty());
        table.restore_held();
        assert!(table.pending.contains_key(&1) && table.held.is_empty());
    }
}

/// `wait_blocking` の待つ前の段・待ちの結果の写し・小分けの待ち・待ちの失敗の印の試験。device に触らない。
#[cfg(test)]
mod wait_value_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, Instant};

    /// 投入済みの表の試験用の偽の資源。2 つ目の値が `classify` の答え。
    #[derive(Debug, PartialEq, Eq)]
    struct FakeGroup(u32, GroupState);

    fn fake_state(group: &FakeGroup) -> GroupState {
        group.1
    }

    fn other_failure() -> ContractError {
        ContractError::BackendFailure {
            op: "wait_for_fences",
            backend: BACKEND,
            detail: "ERROR_OUT_OF_HOST_MEMORY".into(),
        }
    }

    fn gate_failure() -> ContractError {
        ContractError::BackendFailure {
            op: "wait_blocking",
            backend: BACKEND,
            detail: "gate expiry signal_semaphore: ERROR_DEVICE_LOST".into(),
        }
    }

    /// `wait_in_slices` を偽の時計で流す。`answers` を順に返し、尽きたら `TIMEOUT`。待った時間だけ時計を進める。
    /// 返す値と、`wait_once` に渡した待ちの時間（ナノ秒）の列と、`gate_failure` を呼んだ回数。
    fn run_slices(
        timeout: Option<Duration>,
        answers: Vec<Result<(), vk::Result>>,
        gate_fails_at: Option<usize>,
    ) -> (Result<(), WaitFailure>, Vec<u64>, usize) {
        let start = Instant::now();
        let elapsed = Cell::new(Duration::ZERO);
        let waits = RefCell::new(Vec::new());
        let gates = Cell::new(0_usize);
        let mut answers = answers.into_iter();
        let result = wait_in_slices(
            timeout,
            Duration::from_millis(50),
            4,
            || {
                gates.set(gates.get() + 1);
                if gate_fails_at == Some(gates.get()) {
                    Err(gate_failure())
                } else {
                    Ok(())
                }
            },
            |nanos| {
                waits.borrow_mut().push(nanos);
                elapsed.set(elapsed.get() + Duration::from_nanos(nanos));
                answers.next().unwrap_or(Err(vk::Result::TIMEOUT))
            },
            || start + elapsed.get(),
        );
        (result, waits.into_inner(), gates.get())
    }

    #[test]
    fn wait_step_rejects_zero_and_unissued_numbers_with_the_last_issued_number() {
        let mut table = Submissions::<FakeGroup>::new();
        assert_eq!(table.wait_step(0, 1), WaitStep::Unissued { last: 0 });
        assert_eq!(table.wait_step(1, 1), WaitStep::Unissued { last: 0 });
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
        assert_eq!(table.wait_step(0, 1), WaitStep::Unissued { last: 1 });
        assert_eq!(table.wait_step(2, 1), WaitStep::Unissued { last: 1 });
        assert_eq!(table.wait_step(u64::MAX, 1), WaitStep::Unissued { last: 1 });
    }

    #[test]
    fn wait_step_covers_pending_reclaimed_failed_and_marked_numbers() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Failed)));
        let _ = table.issue(|| Ok(FakeGroup(3, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(4, GroupState::Pending)));
        table.reclaim(fake_state, |_| {}, || false);
        assert_eq!(table.wait_step(1, 5), WaitStep::Done);
        assert_eq!(
            table.wait_step(2, 5),
            WaitStep::Failed(ContractError::DeviceLost { generation: 5 })
        );
        assert_eq!(table.wait_step(3, 5), WaitStep::Wait);
        table.mark_wait_failure(4, other_failure());
        assert_eq!(table.wait_step(4, 5), WaitStep::Failed(other_failure()));
    }

    /// 世代を取り直すのは、待つ前の世代を載せた `DeviceLost` だけ。印の世代違いと、ほかの結果は変えない。
    #[test]
    fn only_the_loss_found_by_the_wait_takes_the_moved_generation() {
        let lost = |generation| Err(ContractError::DeviceLost { generation });
        assert_eq!(with_moved_generation(lost(4), 4, 9), lost(9));
        // ロストへ移っていなければ同じ値のまま。
        assert_eq!(with_moved_generation(lost(4), 4, 4), lost(4));
        // 印の世代（待つ前の世代と違う）と、待つ前にロストへ移した後の世代。
        for generation in [3, 9] {
            assert_eq!(
                with_moved_generation(lost(generation), 4, 9),
                lost(generation)
            );
        }
        for kept in [Ok(()), Err(ContractError::Timeout), Err(other_failure())] {
            assert_eq!(with_moved_generation(kept.clone(), 4, 9), kept);
        }
        // 待つ前の照らしと、回収と待ちが見つけたロストの値を、そのまま通したとき。
        let stale = SubmitToken::__backend_new(3, 1, 7);
        assert_eq!(
            with_moved_generation(check_wait_token(false, &stale, 7, 4), 4, 9),
            lost(3)
        );
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Failed)));
        table.reclaim(fake_state, |_| {}, || false);
        let WaitStep::Failed(reclaimed) = table.wait_step(1, 4) else {
            panic!("the submission failed");
        };
        assert_eq!(with_moved_generation(Err(reclaimed), 4, 9), lost(9));
        let Err(WaitFailure::Unmarked(waited)) =
            wait_fence_result(Err(vk::Result::ERROR_DEVICE_LOST), 4)
        else {
            panic!("the wait lost the device");
        };
        assert_eq!(with_moved_generation(Err(waited), 4, 9), lost(9));
    }

    #[test]
    fn a_marked_number_keeps_the_first_value_and_reads_as_lost() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
        table.mark_wait_failure(1, other_failure());
        table.mark_wait_failure(1, ContractError::Timeout);
        assert_eq!(table.wait_step(1, 1), WaitStep::Failed(other_failure()));
        assert_eq!(table.state_of(1, fake_state), CompletionState::Lost);
    }

    #[test]
    fn a_marked_number_is_held_aside_and_later_numbers_are_reclaimed() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(3, GroupState::Completed)));
        table.mark_wait_failure(2, other_failure());
        let mut released = Vec::new();
        table.reclaim(fake_state, |group| released.push(group.0), || false);
        assert_eq!(released, vec![1, 3]);
        assert_eq!(table.watermark, 3);
        assert_eq!(table.pending.len(), 0);
        assert_eq!(table.held.keys().copied().collect::<Vec<_>>(), vec![2]);
        assert_eq!(table.state_of(2, fake_state), CompletionState::Lost);
        assert_eq!(table.wait_step(2, 1), WaitStep::Failed(other_failure()));
        assert_eq!(table.state_of(3, fake_state), CompletionState::Complete);
        assert_eq!(table.wait_step(3, 1), WaitStep::Done);
    }

    /// 待避した資源は、その投入自身が完了したときに 1 回だけ手放す。ほかの投入の完了では手放さない。
    #[test]
    fn a_held_submission_is_released_once_its_own_fence_completes() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Completed)));
        table.mark_wait_failure(1, other_failure());
        let mut released = Vec::new();
        table.reclaim(fake_state, |group| released.push(group.0), || false);
        assert_eq!(released, vec![2]);
        assert!(table.is_unfinished(1));
        assert_eq!(table.state_of(1, fake_state), CompletionState::Lost);
        assert_eq!(table.unfinished_sequences(), vec![1]);

        let done = |_: &FakeGroup| GroupState::Completed;
        table.reclaim(done, |group| released.push(group.0), || false);
        table.reclaim(done, |group| released.push(group.0), || false);
        table.restore_held();
        assert_eq!(released, vec![2, 1]);
        assert!(table.pending.is_empty());
        assert!(!table.is_unfinished(1));
        assert!(table.is_remembered(1) && table.has_wait_failure(1));
        assert!(!table.is_remembered(2));
        // 値は手放す前と同じ。
        assert_eq!(table.state_of(1, done), CompletionState::Lost);
        assert_eq!(table.wait_step(1, 1), WaitStep::Failed(other_failure()));
        assert_eq!(table.unfinished_sequences(), vec![1]);
    }

    /// device のロストと、状態の取得の失敗では手放さない。
    #[test]
    fn a_held_submission_stays_on_loss_or_a_failed_status_query() {
        for code in [
            vk::Result::ERROR_DEVICE_LOST,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            let mut table = Submissions::<FakeGroup>::new();
            let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
            table.mark_wait_failure(1, other_failure());
            table.reclaim(
                |_| group_state_of(Err(code)),
                |_| panic!("released on {code:?}"),
                || false,
            );
            assert!(table.is_unfinished(1), "{code:?}");
            assert_eq!(table.held.len(), 1, "{code:?}");
        }
    }

    /// ロストを知っている間は、完了した待避の資源も手放さない。ほかの番号の照らしが立てた印も拾う。
    #[test]
    fn a_held_submission_stays_while_the_loss_is_known() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Completed)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Failed)));
        table.mark_wait_failure(1, other_failure());
        table.mark_wait_failure(2, other_failure());
        let lost = Cell::new(false);
        table.reclaim(
            |group| {
                if group.1 == GroupState::Failed {
                    lost.set(true);
                }
                group.1
            },
            |group| panic!("released {}", group.0),
            || lost.get(),
        );
        assert_eq!(table.held.len(), 2);
    }

    #[test]
    fn held_resources_return_to_the_table_for_drop() {
        let mut table = Submissions::<FakeGroup>::new();
        let _ = table.issue(|| Ok(FakeGroup(1, GroupState::Pending)));
        let _ = table.issue(|| Ok(FakeGroup(2, GroupState::Pending)));
        table.mark_wait_failure(1, other_failure());
        assert_eq!(table.pending.keys().copied().collect::<Vec<_>>(), vec![2]);
        table.restore_held();
        assert_eq!(
            table.pending.keys().copied().collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(table.held.is_empty());
    }

    #[test]
    fn the_pre_wait_check_puts_lost_before_the_owner_check() {
        let foreign_stale = SubmitToken::__backend_new(1, 1, 8);
        assert_eq!(
            check_wait_token(true, &foreign_stale, 7, 2),
            Err(ContractError::DeviceLost { generation: 2 })
        );
        assert_eq!(
            check_wait_token(false, &foreign_stale, 7, 2),
            Err(ContractError::DeviceMismatch)
        );
        let stale = SubmitToken::__backend_new(1, 1, 7);
        assert_eq!(
            check_wait_token(false, &stale, 7, 2),
            Err(ContractError::DeviceLost { generation: 1 })
        );
        let own = SubmitToken::__backend_new(2, 1, 7);
        assert_eq!(check_wait_token(false, &own, 7, 2), Ok(()));
    }

    #[test]
    fn the_unissued_error_names_the_requested_and_last_numbers() {
        assert_eq!(
            unissued_wait_error(9, 3),
            ContractError::InvalidArgument(
                "wait_blocking: sequence 9 was not returned by submit on this device (last returned: 3)"
                    .into()
            )
        );
    }

    #[test]
    fn the_timeout_becomes_nanoseconds_and_saturates() {
        assert_eq!(wait_timeout_nanos(None), u64::MAX);
        assert_eq!(
            wait_timeout_nanos(Some(Duration::from_millis(100))),
            100_000_000
        );
        assert_eq!(wait_timeout_nanos(Some(Duration::ZERO)), 0);
        assert_eq!(wait_timeout_nanos(Some(Duration::MAX)), u64::MAX);
    }

    #[test]
    fn the_fence_wait_result_maps_to_contract_values() {
        assert_eq!(wait_fence_result(Ok(()), 3), Ok(()));
        assert_eq!(
            wait_fence_result(Err(vk::Result::TIMEOUT), 3),
            Err(WaitFailure::Unmarked(ContractError::Timeout))
        );
        assert_eq!(
            wait_fence_result(Err(vk::Result::ERROR_DEVICE_LOST), 3),
            Err(WaitFailure::Unmarked(ContractError::DeviceLost {
                generation: 3
            }))
        );
        assert_eq!(
            wait_fence_result(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY), 3),
            Err(WaitFailure::Marked(other_failure()))
        );
        for other in [
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
            vk::Result::ERROR_UNKNOWN,
        ] {
            assert_eq!(
                wait_fence_result(Err(other), 3),
                Err(WaitFailure::Marked(ContractError::BackendFailure {
                    op: "wait_for_fences",
                    backend: BACKEND,
                    detail: format!("{other:?}"),
                }))
            );
        }
    }

    #[test]
    fn each_slice_is_capped_by_the_slice_and_the_remaining_time() {
        let slice = Duration::from_millis(50);
        assert_eq!(WAIT_SLICE, slice);
        assert_eq!(wait_slice_nanos(None, slice), 50_000_000);
        assert_eq!(
            wait_slice_nanos(Some(Duration::from_millis(80)), slice),
            50_000_000
        );
        assert_eq!(
            wait_slice_nanos(Some(Duration::from_millis(10)), slice),
            10_000_000
        );
        assert_eq!(wait_slice_nanos(Some(Duration::ZERO), slice), 0);
    }

    #[test]
    fn sliced_waits_time_out_when_a_slice_reaches_the_deadline() {
        assert_eq!(
            run_slices(Some(Duration::from_millis(120)), vec![], None),
            (
                Err(WaitFailure::Unmarked(ContractError::Timeout)),
                vec![50_000_000, 50_000_000, 20_000_000],
                3
            )
        );
        assert_eq!(
            run_slices(Some(Duration::ZERO), vec![], None),
            (
                Err(WaitFailure::Unmarked(ContractError::Timeout)),
                vec![0],
                1
            )
        );
    }

    #[test]
    fn sliced_waits_without_a_limit_continue_until_the_fence_signals() {
        let answers = vec![
            Err(vk::Result::TIMEOUT),
            Err(vk::Result::TIMEOUT),
            Err(vk::Result::TIMEOUT),
            Ok(()),
        ];
        assert_eq!(
            run_slices(None, answers, None),
            (Ok(()), vec![50_000_000; 4], 4)
        );
    }

    #[test]
    fn a_gate_failure_between_slices_ends_the_wait_with_its_value() {
        assert_eq!(
            run_slices(None, vec![], Some(3)),
            (
                Err(WaitFailure::Unmarked(gate_failure())),
                vec![50_000_000; 2],
                3
            )
        );
    }

    #[test]
    fn a_gate_failure_before_the_first_slice_returns_without_waiting() {
        assert_eq!(
            run_slices(Some(Duration::from_secs(5)), vec![], Some(1)),
            (Err(WaitFailure::Unmarked(gate_failure())), vec![], 1)
        );
    }

    #[test]
    fn sliced_waits_map_lost_and_other_failures_like_a_single_wait() {
        assert_eq!(
            run_slices(None, vec![Err(vk::Result::ERROR_DEVICE_LOST)], None),
            (
                Err(WaitFailure::Unmarked(ContractError::DeviceLost {
                    generation: 4
                })),
                vec![50_000_000],
                1
            )
        );
        assert_eq!(
            run_slices(
                Some(Duration::from_secs(1)),
                vec![
                    Err(vk::Result::TIMEOUT),
                    Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
                ],
                None
            ),
            (
                Err(WaitFailure::Marked(other_failure())),
                vec![50_000_000; 2],
                2
            )
        );
    }

    #[test]
    fn a_deadline_that_cannot_be_represented_waits_without_a_limit() {
        let answers = vec![Err(vk::Result::TIMEOUT), Ok(())];
        assert_eq!(
            run_slices(Some(Duration::MAX), answers, None),
            (Ok(()), vec![50_000_000; 2], 2)
        );
    }
}

/// バッファの確保・ゼロ化・再利用の device の要る試験（TASK-327 のポインタ）。
///
/// 読み戻しに `download_blocking` を使うので、feature `native-blocking-wait` の下だけにある。どれも小さいバッファで、
/// 1 つの試験の中で開く device は 1 つだけ。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod memory_device_tests {
    use super::*;

    /// 読み書きの両方を申告した用途。
    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn read_all(device: &VulkanDevice, handle: &BufferHandle) -> Vec<u8> {
        device
            .download_blocking(handle, 0, handle.size())
            .expect("download_blocking")
    }

    fn nonzero(bytes: &[u8]) -> usize {
        bytes.iter().filter(|&&b| b != 0).count()
    }

    /// 再利用の一覧が空の device で新しく確保したバッファは、全バイトが 0 で読める（MEM-2）。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_fresh_allocation_reads_back_all_zero() {
        let device = open();
        for len in [1_u64, 4, 4097, 65_536] {
            let handle = device.memory().allocate(len, rw()).expect("allocate");
            assert_eq!(device.test_pool_reuse_count(), 0);
            let bytes = read_all(&device, &handle);
            assert_eq!(bytes.len() as u64, len);
            assert_eq!(nonzero(&bytes), 0, "len {len}");
        }
    }

    /// 確保したバッファへの `upload` の内容が `download_blocking` で同じに読める（MEM-1）。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn allocate_upload_and_download_blocking_round_trip() {
        let device = open();
        let len = 4097_u64;
        let handle = device.memory().allocate(len, rw()).expect("allocate");
        assert_eq!(handle.size(), len);
        let pattern: Vec<u8> = (0..len).map(|i| (i % 251) as u8 + 1).collect();
        device.upload(&handle, 0, &pattern).expect("upload");
        assert_eq!(read_all(&device, &handle), pattern);
        device
            .upload(&handle, 4000, &[0xEE; 97])
            .expect("upload at an offset");
        let tail = device
            .download_blocking(&handle, 4000, 97)
            .expect("download_blocking at an offset");
        assert_eq!(tail, vec![0xEE; 97]);
        device.free(handle);
    }

    /// `upload` → `free` → `allocate` を 1,000 回くり返し、再利用されたバッファの全バイトを読む。以前の内容は 1 バイトも
    /// 読めず、再利用が 1 回以上と、取り出したバッファが直前に入れたものと同じ番号だった回が 1 回以上ある（MEM-17）。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn reused_buffers_never_expose_previous_contents_over_1000_rounds() {
        let device = open();
        let len = 4097_u64;
        let mut handle = device.memory().allocate(len, rw()).expect("allocate");
        let mut leaked = 0_usize;
        for round in 0..1000_u32 {
            let fill = vec![(round % 255) as u8 + 1; len as usize];
            device.upload(&handle, 0, &fill).expect("upload");
            device.free(handle);
            handle = device.memory().allocate(len, rw()).expect("allocate");
            leaked += nonzero(&read_all(&device, &handle));
        }
        let reuse = device.test_pool_reuse_count();
        let slot_match = device.test_pool_slot_match_count();
        println!(
            "vulkan pool rounds=1000 reuse_count={reuse} slot_match_count={slot_match} nonzero_bytes={leaked}"
        );
        assert_eq!(leaked, 0);
        assert!(reuse >= 1, "the pool was never reused");
        assert!(
            slot_match >= 1,
            "no reused buffer matched the last freed slot"
        );
        device.free(handle);
    }

    /// 同じ長さでも用途が違えば再利用しない（再利用の鍵は長さと用途）。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_different_usage_is_not_reused() {
        let device = open();
        let a = device.memory().allocate(256, rw()).expect("allocate");
        let slot = device.test_slot_of(&a).expect("slot");
        device.free(a);
        let b = device
            .memory()
            .allocate(256, rw() | BufferUsage::UNIFORM)
            .expect("allocate");
        assert_eq!(device.test_pool_reuse_count(), 0);
        assert_ne!(device.test_slot_of(&b), Some(slot));
        assert_eq!(device.test_pool_len(), 1);
        let c = device.memory().allocate(256, rw()).expect("allocate");
        assert_eq!(device.test_pool_reuse_count(), 1);
        assert_eq!(device.test_slot_of(&c), Some(slot));
        device.free(b);
        device.free(c);
    }

    /// 解放したハンドルの識別子は再利用したバッファに当たらない。古いハンドルへの `upload` は拒まれ、新しいバッファは 0 のまま。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_freed_handle_does_not_alias_the_reused_buffer() {
        let device = open();
        let a = device.memory().allocate(64, rw()).expect("allocate");
        let forged = BufferHandle::__backend_new(
            a.__backend_generation(),
            a.__backend_id(),
            a.__backend_device_id(),
            64,
            rw(),
        );
        device.free(a);
        let b = device.memory().allocate(64, rw()).expect("allocate");
        assert_eq!(device.test_pool_reuse_count(), 1);
        assert_ne!(b.__backend_id(), forged.__backend_id());
        assert!(matches!(
            device.upload(&forged, 0, &[0xFF; 64]),
            Err(ContractError::InvalidArgument(_))
        ));
        device.free(forged);
        assert_eq!(nonzero(&read_all(&device, &b)), 0);
        device.free(b);
    }

    /// 一覧は件数の上限までしか持たず、長さの一致するバッファだけを取り出す。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_pool_is_bounded_and_matches_only_the_same_length() {
        let device = open();
        let handles: Vec<_> = (0..=POOL_MAX_ENTRIES)
            .map(|_| device.memory().allocate(128, rw()).expect("allocate"))
            .collect();
        for handle in handles {
            device.free(handle);
        }
        assert_eq!(device.test_pool_len(), POOL_MAX_ENTRIES);
        let other = device.memory().allocate(129, rw()).expect("allocate");
        assert_eq!(device.test_pool_reuse_count(), 0);
        let same = device.memory().allocate(128, rw()).expect("allocate");
        assert_eq!(device.test_pool_reuse_count(), 1);
        assert_eq!(device.test_pool_len(), POOL_MAX_ENTRIES - 1);
        device.free(other);
        device.free(same);
    }
}

/// `allocate` の上限の device の要る試験（TASK-328 の 1/3）。上限を 1 MiB に下げた具体型の device で、上限を
/// 1 バイト超える確保が `InvalidArgument` で拒まれて確保の回数が 0 のままであることと、拒んだ device で上限ちょうどの
/// 確保が通って確保の回数が 1 になることを照らす。
#[cfg(test)]
mod allocate_limit_device_tests {
    use super::*;

    /// 下げた上限（1 MiB）。
    const SMALL_LIMIT: u64 = 1 << 20;

    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `open_device` の device の `max_buffer_bytes` を `SMALL_LIMIT` に下げる。捕捉した上限が `SMALL_LIMIT` より
    /// 小さい device では上げずに失敗する。
    fn device_with_small_limit() -> VulkanDevice {
        let mut device = open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device");
        assert!(
            device.limits.max_buffer_bytes >= SMALL_LIMIT,
            "the captured max_buffer_bytes ({}) is below the lowered limit",
            device.limits.max_buffer_bytes
        );
        device.limits.max_buffer_bytes = SMALL_LIMIT;
        device
    }

    /// 上限を超える確保の拒否の値（共通の `validate_allocation_size` の文言）。
    fn over_the_limit(byte_len: u64) -> Option<ContractError> {
        Some(ContractError::InvalidArgument(format!(
            "allocation size ({byte_len}) exceeds max_buffer_bytes ({SMALL_LIMIT})"
        )))
    }

    /// (バッファの表の件数, 再利用の一覧の件数, 解放の保留の件数)。
    fn tables(device: &VulkanDevice) -> (usize, usize, usize) {
        let buffers = device.lock();
        (buffers.map.len(), buffers.pool.len(), buffers.pending.len())
    }

    /// 上限を 1 バイト超える確保は `InvalidArgument` で、確保の回数は 0。表と 2 つの一覧は 0 件のまま。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn one_byte_over_the_limit_is_rejected_without_the_native_call() {
        let device = device_with_small_limit();
        assert_eq!(device.max_buffer_bytes(), SMALL_LIMIT);
        let over = SMALL_LIMIT + 1;
        assert_eq!(device.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(device.test_native_allocation_calls(), 0);
        assert_eq!(tables(&device), (0, 0, 0));
    }

    /// 上限を 1 バイト超える確保を 2 回拒んだ device でも、上限ちょうどの確保は通り、確保の回数は 1 になる。
    /// ハンドルの大きさは上限と同じ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
        let device = device_with_small_limit();
        let over = SMALL_LIMIT + 1;
        assert_eq!(device.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(device.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(device.test_native_allocation_calls(), 0);
        let handle = device.allocate(SMALL_LIMIT, rw()).expect("allocate");
        assert_eq!(handle.size(), SMALL_LIMIT);
        assert_eq!(device.test_native_allocation_calls(), 1);
        assert_eq!(tables(&device), (1, 0, 0));
        device.free(handle);
    }
}

/// 模擬の OOM の後の継続の device の要る試験（TASK-328 の 2/3）。故障の差し込みのデコレータを具体型の device に
/// 2 つかぶせ、筋書き `AllocationFails` のデコレータ越しの 3 回目の `allocate` を失敗させる（このデコレータは内側の
/// device を呼ばずに `AllocationFailed` を返す）。失敗した呼び出しで再利用の件数と確保の回数が変わらないことと、
/// 同じ device で `allocate`・`submit` が通ることを照らす。`wait_blocking` は 5 秒の上限つきで呼ぶ。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod oom_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

    const LEN: u64 = 16;
    const WAIT_LIMIT: Duration = Duration::from_secs(5);

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 0, 1, 2, ... の `LEN` バイト。
    fn ramp() -> Vec<u8> {
        (0..LEN as u8).collect()
    }

    /// デコレータ越しに `LEN` バイトを確保する。
    fn allocate_through(
        decorator: &FaultInjecting<&VulkanDevice>,
    ) -> Result<BufferHandle, ContractError> {
        decorator.allocate_with(LEN, |device, byte_len| device.allocate(byte_len, rw()))
    }

    /// (解放の保留の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 確保の回数)。
    ///
    /// 錠は解放の保留の件数を読む文の中だけで持つ（`test_pool_reuse_count`・`test_pool_len` も同じ錠を取る）。
    fn counts(device: &VulkanDevice) -> (usize, u64, usize, u64) {
        let pending = device.lock().pending.len();
        (
            pending,
            device.test_pool_reuse_count(),
            device.test_pool_len(),
            device.test_native_allocation_calls(),
        )
    }

    /// 3 回目の `allocate` を差し込みで失敗させると `AllocationFailed { requested_bytes: 16 }` で、再利用の件数と
    /// 確保の回数は変わらない。同じ device で `allocate`・`submit` は通り、写した先が元の並びと一致する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_third_allocation_fails_and_the_device_keeps_working() {
        let device = open();
        let pass = FaultInjecting::new(&device, FaultScript::PassThrough);
        let oom = FaultInjecting::new(&device, FaultScript::AllocationFails);
        let first = allocate_through(&pass).expect("first allocate");
        assert_eq!(counts(&device), (0, 0, 0, 1));
        device.free(first);
        assert_eq!(counts(&device), (0, 0, 1, 1));
        let src = allocate_through(&pass).expect("second allocate");
        let snapshot = counts(&device);
        assert_eq!(snapshot, (0, 1, 0, 1));
        assert_eq!(
            allocate_through(&oom).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: LEN
            })
        );
        assert_eq!(counts(&device), snapshot);
        let dst = allocate_through(&pass).expect("allocate after the failure");
        assert_eq!(dst.size(), LEN);
        assert_eq!(counts(&device), (0, 1, 0, 2));
        device.upload(&src, 0, &ramp()).expect("upload");
        let token = pass
            .submit_with(|device| {
                let mut encoder = device.create_encoder();
                device.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN)?;
                device.submit(encoder, &[])
            })
            .expect("submit");
        assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(
            device.download_blocking(&dst, 0, LEN).expect("download"),
            ramp()
        );
        assert_eq!(pass.submit_call_count(), 1);
        assert_eq!(oom.submit_call_count(), 0);
        device.free(src);
        device.free(dst);
    }
}

/// device に触る投入の試験（TASK-598 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 非公開の欄（払い出した番号・表・開いている集合）を読むので lib の中に置く。
#[cfg(test)]
mod submit_device_tests {
    use super::*;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// これまでに払い出した通し番号の数。
    fn issued_count(device: &VulkanDevice) -> u64 {
        device.lock_submit().submissions.next_sequence - 1
    }

    /// 投入済みの表の件数。
    fn pending_len(device: &VulkanDevice) -> usize {
        device.lock_submit().submissions.pending.len()
    }

    /// 開いている記録先の件数。
    fn open_len(device: &VulkanDevice) -> usize {
        device.open.lock().len()
    }

    // CMD-1
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_an_encoder_closes_it_and_submits_nothing() {
        let device = open();
        assert_eq!(open_len(&device), 0);
        let encoder = device.create_encoder();
        assert_eq!(open_len(&device), 1);
        drop(encoder);
        assert_eq!(open_len(&device), 0);
        assert_eq!(issued_count(&device), 0);
    }

    // MEM-25
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_unsubmitted_encoder_leaves_no_open_encoder() {
        let device = open();
        assert_eq!(open_len(&device), 0);
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let src = device.allocate(64, usage).expect("allocate");
        let dst = device.allocate(64, usage).expect("allocate");
        let mut encoder = device.create_encoder();
        assert_eq!(open_len(&device), 1);
        assert_eq!(
            device.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 64),
            Ok(())
        );
        drop(encoder);
        assert_eq!(open_len(&device), 0);
        assert_eq!(issued_count(&device), 0);
        assert_eq!(pending_len(&device), 0);
        device.free(src);
        device.free(dst);
    }

    // CMD-12
    // CMD-67
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_submissions_do_not_change_the_submitted_count() {
        let device = open();
        let other = open();
        let check = |device: &VulkanDevice| {
            assert_eq!(issued_count(device), 0);
            assert_eq!(pending_len(device), 0);
        };

        assert!(matches!(
            device.submit(other.create_encoder(), &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        check(&device);
        assert!(matches!(
            device.submit(
                device.create_encoder(),
                &[ImportedSemaphoreHandle::__backend_new(1)]
            ),
            Err(ContractError::Unsupported {
                backend: BackendKind::Vulkan,
                ..
            })
        ));
        check(&device);
        assert!(matches!(
            device.submit_many(Vec::new(), &[], &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        check(&device);
        let foreign_token = other
            .submit(other.create_encoder(), &[])
            .expect("submit on the other device");
        assert_eq!(
            device.submit_many(vec![device.create_encoder()], &[foreign_token], &[]),
            Err(ContractError::DeviceMismatch)
        );
        check(&device);
        assert!(matches!(
            device.submit_many(
                vec![device.create_encoder()],
                &[],
                &[ImportedSemaphoreHandle::__backend_new(1)]
            ),
            Err(ContractError::Unsupported {
                backend: BackendKind::Vulkan,
                ..
            })
        ));
        check(&device);
        assert!(matches!(
            device.submit_many(
                vec![device.create_encoder(), other.create_encoder()],
                &[],
                &[]
            ),
            Err(ContractError::InvalidArgument(_))
        ));
        check(&device);
        assert_eq!(open_len(&device), 0);
        assert_eq!(open_len(&other), 0);
    }
}

/// 模擬のロストの状態 `LostState` の、device に触らない単体試験（TASK-2933 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
mod lost_state_tests {
    use super::*;

    type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn recorder(seen: &Seen) -> LostCallback {
        let seen = Arc::clone(seen);
        Box::new(move |r| seen.lock().unwrap().push(r))
    }

    fn seen_of(seen: &Seen) -> Vec<DeviceLostReason> {
        seen.lock().unwrap().clone()
    }

    #[test]
    fn the_first_loss_takes_the_generation_and_calls_once() {
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(5);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(true)
        );
        assert_eq!(generation.load(Ordering::Acquire), 5);
        assert_eq!(source.load(Ordering::Relaxed), 6);
        assert_eq!(state.reason(), Some(DeviceLostReason::Unknown));
        assert_eq!(seen_of(&seen), vec![DeviceLostReason::Unknown]);
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(false)
        );
        assert_eq!(generation.load(Ordering::Acquire), 5);
        assert_eq!(source.load(Ordering::Relaxed), 6);
        assert_eq!(state.reason(), Some(DeviceLostReason::Unknown));
        assert_eq!(seen_of(&seen), vec![DeviceLostReason::Unknown]);
    }

    #[test]
    fn an_exhausted_source_leaves_the_state_unchanged() {
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(u64::MAX);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Err(GenerationExhausted)
        );
        assert_eq!(generation.load(Ordering::Acquire), 1);
        assert_eq!(source.load(Ordering::Relaxed), u64::MAX);
        assert_eq!(state.reason(), None);
        assert_eq!(seen_of(&seen), Vec::<DeviceLostReason>::new());
    }

    #[test]
    fn a_later_registration_replaces_the_earlier_one() {
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(2);
        let a: Seen = Arc::default();
        let b: Seen = Arc::default();
        state.set_callback(recorder(&a));
        state.set_callback(recorder(&b));
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(true)
        );
        assert_eq!(seen_of(&a), Vec::<DeviceLostReason>::new());
        assert_eq!(seen_of(&b), vec![DeviceLostReason::Destroyed]);
    }

    #[test]
    fn a_callback_registered_after_the_loss_is_not_called() {
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(2);
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(true)
        );
        let c: Seen = Arc::default();
        state.set_callback(recorder(&c));
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(false)
        );
        assert_eq!(seen_of(&c), Vec::<DeviceLostReason>::new());
    }

    #[test]
    fn the_callback_runs_after_the_lock_is_released() {
        let state = Arc::new(LostState::default());
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(2);
        let seen: Arc<Mutex<Vec<Option<DeviceLostReason>>>> = Arc::default();
        {
            let state = Arc::clone(&state);
            let seen = Arc::clone(&seen);
            state.clone().set_callback(Box::new(move |_| {
                seen.lock().unwrap().push(state.reason());
            }));
        }
        let reason = DeviceLostReason::ValidationError("simulated".into());
        assert_eq!(state.lose(reason, &generation, &source), Ok(true));
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![Some(DeviceLostReason::ValidationError("simulated".into()))]
        );
    }
}

/// ロストの後の操作の照らし `lost_result` の、device に触らない試験（TASK-187 のポインタ）。
#[cfg(test)]
mod lost_check_tests {
    use super::*;

    #[test]
    fn lost_result_passes_when_not_lost() {
        for g in [1_u64, 7, u64::MAX] {
            assert_eq!(lost_result(false, g), Ok(()));
        }
    }

    #[test]
    fn lost_result_carries_the_given_generation_when_lost() {
        for g in [1_u64, 7, u64::MAX] {
            assert_eq!(
                lost_result(true, g),
                Err(ContractError::DeviceLost { generation: g })
            );
        }
    }
}

/// 模擬のロストを device で通す試験（TASK-2933 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 通知先の登録 `set_lost_callback` は `Device` の口から届かないので、具象の型を扱える lib の中に置く。
#[cfg(all(test, feature = "fault-injection"))]
mod lost_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::time::{Duration, Instant};

    type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 受けた理由を列へ積む通知先。
    fn recorder(seen: &Seen) -> LostCallback {
        let seen = Arc::clone(seen);
        Box::new(move |reason| seen.lock().unwrap().push(reason))
    }

    fn seen_of(seen: &Seen) -> Vec<DeviceLostReason> {
        seen.lock().unwrap().clone()
    }

    /// バッファの表の件数。錠はこの中で放す。
    fn buffer_count(device: &VulkanDevice) -> usize {
        device.lock().map.len()
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD
    }

    /// `Complete` になるまで `poll` を回す（上限 30 秒）。`wait_blocking` は使わない。
    fn poll_until_complete(device: &VulkanDevice, token: SubmitToken) {
        let start = Instant::now();
        loop {
            match device.poll(token) {
                CompletionState::Complete => return,
                CompletionState::Pending => {
                    assert!(
                        start.elapsed() < Duration::from_secs(30),
                        "the submission did not complete in time"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
                other => panic!("unexpected completion state: {other:?}"),
            }
        }
    }

    /// 理由ごとに 1 回目だけが世代を取り直して通知先を 1 回呼び、2 回目は何も変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_simulated_loss_advances_the_generation_and_notifies_once_per_reason() {
        let cases = [
            (DeviceLostReason::Destroyed, DeviceLostReason::Unknown),
            (DeviceLostReason::Unknown, DeviceLostReason::Destroyed),
            (
                DeviceLostReason::ValidationError("simulated".into()),
                DeviceLostReason::Destroyed,
            ),
        ];
        for (reason, other) in cases {
            let device = open();
            let seen: Seen = Arc::default();
            device.set_lost_callback(recorder(&seen));
            let before = device.generation();
            assert_eq!(
                inject(device.fault_hooks(), HookFault::DeviceLost(reason.clone())),
                Ok(())
            );
            let after = device.generation();
            assert!(after > before);
            assert_eq!(seen_of(&seen), vec![reason.clone()]);
            assert_eq!(
                inject(device.fault_hooks(), HookFault::DeviceLost(other)),
                Ok(())
            );
            assert_eq!(device.generation(), after);
            assert_eq!(seen_of(&seen), vec![reason]);
        }
    }

    /// ロストの前に確保したバッファは、ロストの後の `free` が 1 回だけ解放する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn free_after_a_simulated_loss_releases_a_buffer_allocated_before_it_once() {
        let device = open();
        let handle = device.memory().allocate(64, usage()).expect("allocate");
        let again = BufferHandle::__backend_new(
            handle.__backend_generation(),
            handle.__backend_id(),
            handle.__backend_device_id(),
            64,
            usage(),
        );
        assert_eq!(buffer_count(&device), 1);
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        device.free(handle);
        assert_eq!(buffer_count(&device), 0);
        device.free(again);
        assert_eq!(buffer_count(&device), 0);
    }

    /// ロストの前に投入して完了まで待った印は、ロストの後の `poll` が `Lost` を返す。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn poll_reports_lost_for_a_token_submitted_before_a_simulated_loss() {
        let device = open();
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        poll_until_complete(&device, token);
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        assert_eq!(device.poll(token), CompletionState::Lost);
    }
}

/// 模擬のロストの後の操作の拒否を device で通す試験（TASK-187 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 非公開の表（バッファ・払い出した番号・開いている記録先）が変わらないことを読むので lib の中に置く。
#[cfg(all(test, feature = "fault-injection"))]
mod lost_invalidation_device_tests {
    use super::*;
    use fandhe_silicon_core::error::CompletionStateEx;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// バッファの表の件数。錠はこの中で放す。
    fn buffer_count(device: &VulkanDevice) -> usize {
        device.lock().map.len()
    }

    /// これまでに払い出した通し番号の数。
    fn issued_count(device: &VulkanDevice) -> u64 {
        device.lock_submit().submissions.next_sequence - 1
    }

    /// 開いている記録先の件数。
    fn open_len(device: &VulkanDevice) -> usize {
        device.open.lock().len()
    }

    fn lose(device: &VulkanDevice) {
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
    }

    /// `Complete` になるまで `poll` を回す（上限 30 秒）。
    fn poll_until_complete(device: &VulkanDevice, token: SubmitToken) {
        let start = Instant::now();
        loop {
            match device.poll(token) {
                CompletionState::Complete => return,
                CompletionState::Pending => {
                    assert!(
                        start.elapsed() < Duration::from_secs(30),
                        "the submission did not complete in time"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
                other => panic!("unexpected completion state: {other:?}"),
            }
        }
    }

    /// ロストの後は、確保・転送・記録・投入・dispatch が呼んだ時点の世代の `DeviceLost` を返し、表を変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operations_after_a_simulated_loss_return_device_lost_and_change_no_table() {
        let device = open();
        let src = device.allocate(64, usage()).expect("allocate");
        let dst = device.allocate(64, usage()).expect("allocate");
        assert_eq!(device.upload(&src, 0, &[0x5A; 64]), Ok(()));
        let mut encoder = device.create_encoder();
        let buffers = buffer_count(&device);
        let issued = issued_count(&device);
        let opened = open_len(&device);
        lose(&device);
        let lost = Err(ContractError::DeviceLost {
            generation: device.generation(),
        });
        assert_eq!(device.allocate(64, usage()).map(|_| ()), lost);
        assert_eq!(device.upload(&src, 0, &[0; 64]), lost);
        #[cfg(feature = "native-blocking-wait")]
        assert_eq!(device.download_blocking(&src, 0, 64).map(|_| ()), lost);
        let (sender, receiver) = mpsc::channel();
        device.download_async(
            &src,
            0,
            64,
            Box::new(move |result| {
                let _ = sender.send(result.map(|_| ()));
            }),
        );
        assert_eq!(receiver.recv().expect("callback"), lost);
        assert_eq!(
            device.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 64),
            lost
        );
        assert_eq!(device.clear_buffer(&mut encoder, &dst, 0, 64), lost);
        let pipeline = PipelineHandle::__backend_new(1, device.id);
        assert_eq!(
            device.dispatch_ex(&mut encoder, &pipeline, &[], &[], [1, 1, 1], [1, 1, 1], &[]),
            lost
        );
        assert_eq!(
            device.submit(device.create_encoder(), &[]).map(|_| ()),
            lost
        );
        assert_eq!(
            device
                .submit_many(vec![device.create_encoder()], &[], &[])
                .map(|_| ()),
            lost
        );
        assert_eq!(buffer_count(&device), buffers);
        assert_eq!(issued_count(&device), issued);
        assert_eq!(open_len(&device), opened);
        drop(encoder);
    }

    /// ロストの後の `poll`・`poll_ex` は、今の世代を載せた印にも `Lost` を返す。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn poll_reports_lost_for_a_token_of_the_current_generation_after_a_simulated_loss() {
        let device = open();
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        poll_until_complete(&device, token);
        lose(&device);
        let current = SubmitToken::__backend_new(device.generation(), 1, device.id);
        assert_eq!(device.poll(token), CompletionState::Lost);
        assert_eq!(device.poll(current), CompletionState::Lost);
        assert_eq!(device.poll_ex(current), CompletionStateEx::Lost);
    }
}

/// 門の値の状態と、門を張れるかの判定の試験。device に触らず、Vulkan の API を呼ばない。
#[cfg(all(test, feature = "fault-injection"))]
mod gate_value_tests {
    use super::*;

    #[test]
    fn retry_gate_signal_stops_at_the_first_success() {
        let mut calls = 0;
        let r = retry_gate_signal(
            3,
            || {
                calls += 1;
                if calls < 2 {
                    Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
                } else {
                    Ok(())
                }
            },
            || {},
        );
        assert_eq!(r, Ok(()));
        assert_eq!(calls, 2);
    }

    #[test]
    fn retry_gate_signal_returns_the_last_failure_after_the_limit() {
        let mut calls = 0;
        let r = retry_gate_signal(
            3,
            || {
                calls += 1;
                Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
            },
            || {},
        );
        assert_eq!(r, Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
        assert_eq!(calls, 3);
    }

    #[test]
    fn gate_expiry_failure_is_reported_as_a_backend_failure() {
        let mut inner = GateInner::default();
        assert!(gate_expiry_failure(&inner, "arm_gate").is_ok());
        inner.expiry_failure = Some(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
        assert!(matches!(
            gate_expiry_failure(&inner, "arm_gate"),
            Err(ContractError::BackendFailure { op: "arm_gate", .. })
        ));
    }

    #[test]
    fn gate_values_without_an_arm_wait_for_nothing() {
        let values = GateValues::default();
        assert_eq!(values.next_wait(), Ok(None));
    }

    #[test]
    fn gate_values_arm_twice_make_one_gate_and_issue_clears_the_arm() {
        let mut values = GateValues::default();
        values.arm();
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(1)));
        values.issue(1);
        assert_eq!(values.next_wait(), Ok(None));
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(2)));
    }

    #[test]
    fn gate_values_skip_keeps_the_arm_and_consumes_the_value() {
        let mut values = GateValues::default();
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(1)));
        values.skip(1);
        assert_eq!(values.next_wait(), Ok(Some(2)));
    }

    #[test]
    fn gate_values_open_all_without_issued_gates_is_none_and_clears_the_arm() {
        let mut values = GateValues::default();
        values.arm();
        assert_eq!(values.open_all(), None);
        assert_eq!(values.next_wait(), Ok(None));
    }

    #[test]
    fn gate_values_open_all_returns_the_highest_issued_value_once() {
        let mut values = GateValues::default();
        values.arm();
        values.issue(1);
        values.arm();
        values.issue(2);
        values.arm();
        assert_eq!(values.open_all(), Some(2));
        assert_eq!(values.next_wait(), Ok(None));
        values.opened(2);
        assert_eq!(values.open_all(), None);
    }

    #[test]
    fn gate_values_expire_opens_only_a_closed_gate() {
        let mut values = GateValues::default();
        assert_eq!(values.expire(1), Some(1));
        values.opened(1);
        assert_eq!(values.expire(1), None);
        assert_eq!(values.expire(2), Some(2));
    }

    #[test]
    fn gate_values_opened_never_lowers() {
        let mut values = GateValues::default();
        values.opened(3);
        values.opened(1);
        assert_eq!(values.opened, 3);
    }

    #[test]
    fn gate_values_next_wait_fails_when_the_values_run_out() {
        let mut values = GateValues::default();
        values.arm();
        values.skip(u64::MAX);
        assert_eq!(values.next_wait(), Err(()));
    }

    #[test]
    fn gate_available_requires_variant_zero_version_1_2_and_the_feature() {
        let v1_1 = vk::make_api_version(0, 1, 1, 0);
        let v1_2 = vk::make_api_version(0, 1, 2, 0);
        let v1_3 = vk::make_api_version(0, 1, 3, 0);
        let other_variant = vk::make_api_version(1, 1, 3, 0);
        assert!(gate_available(v1_2, true));
        assert!(gate_available(v1_3, true));
        assert!(!gate_available(v1_2, false));
        assert!(!gate_available(v1_1, true));
        assert!(!gate_available(other_variant, true));
    }

    #[test]
    fn gate_expiry_is_500_ms() {
        assert_eq!(GATE_EXPIRY, Duration::from_millis(500));
    }
}
/// 試験用の門で止めた投入を device で通す試験（TASK-332 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 門の口は `FaultHooks` 越しに `inject` から呼ぶ。投入の完了は `poll` で確かめる。
#[cfg(all(test, feature = "fault-injection"))]
mod gate_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::time::{Duration, Instant};

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn arm(device: &VulkanDevice) {
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
    }

    fn open_gate(device: &VulkanDevice) {
        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    }

    /// 空の記録先を 1 つ投入して印を返す。
    fn submit_empty_encoder(device: &VulkanDevice) -> SubmitToken {
        device.submit(device.create_encoder(), &[]).expect("submit")
    }

    /// `Complete` になるまで `poll` を回す（上限 30 秒）。`wait_blocking` は使わない。
    fn poll_until_complete(device: &VulkanDevice, token: SubmitToken) {
        let start = Instant::now();
        loop {
            match device.poll(token) {
                CompletionState::Complete => return,
                CompletionState::Pending => {
                    assert!(
                        start.elapsed() < Duration::from_secs(30),
                        "the submission did not complete in time"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
                other => panic!("unexpected completion state: {other:?}"),
            }
        }
    }

    /// 仕込んだ後の投入は、門を開けるまで `GATE_EXPIRY / 4` の間ずっと `Pending` のまま。
    /// 開けた後の完了は自動失効（`GATE_EXPIRY`）より前で、明示の開放で通ったことを確かめる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_armed_gate_holds_a_submission_pending_until_open_gate() {
        let device = open();
        arm(&device);
        let start = Instant::now();
        let token = submit_empty_encoder(&device);
        while start.elapsed() < GATE_EXPIRY / 4 {
            assert_eq!(device.poll(token), CompletionState::Pending);
            std::thread::sleep(Duration::from_millis(1));
        }
        open_gate(&device);
        poll_until_complete(&device, token);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
        open_gate(&device);
    }

    /// 門を開けてから投入した印は、自動失効より前（`GATE_EXPIRY / 2` 未満）に `Complete` に届く。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_gate_opened_before_the_submission_lets_it_complete() {
        let device = open();
        arm(&device);
        open_gate(&device);
        let start = Instant::now();
        let token = submit_empty_encoder(&device);
        poll_until_complete(&device, token);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }

    /// 門を開けずに待つと、`Complete` に届くまでの時間は `GATE_EXPIRY` 以上。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_unopened_gate_completes_no_sooner_than_the_gate_expiry() {
        let device = open();
        arm(&device);
        let start = Instant::now();
        let token = submit_empty_encoder(&device);
        poll_until_complete(&device, token);
        assert!(start.elapsed() >= GATE_EXPIRY);
    }

    /// 拒まれた投入は仕込みを消費せず、次の投入が門で止まる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_rejected_submission_leaves_the_gate_armed_for_the_next_one() {
        let device = open();
        arm(&device);
        assert!(matches!(
            device.submit(
                device.create_encoder(),
                &[ImportedSemaphoreHandle::__backend_new(1)]
            ),
            Err(ContractError::Unsupported {
                backend: BackendKind::Vulkan,
                ..
            })
        ));
        let start = Instant::now();
        let token = submit_empty_encoder(&device);
        while start.elapsed() < GATE_EXPIRY / 4 {
            assert_eq!(device.poll(token), CompletionState::Pending);
            std::thread::sleep(Duration::from_millis(1));
        }
        open_gate(&device);
        poll_until_complete(&device, token);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }

    /// 印が `Pending` のまま device を `drop` すると、`GATE_EXPIRY / 2` より短い時間で返る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_the_device_opens_the_gate_without_waiting_for_the_expiry() {
        let device = open();
        arm(&device);
        let token = submit_empty_encoder(&device);
        assert_eq!(device.poll(token), CompletionState::Pending);
        let start = Instant::now();
        drop(device);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }
}

/// 解放の保留の数の数え方の、device に触らない試験（TASK-332 のポインタ）。
#[cfg(test)]
mod pending_release_count_tests {
    use super::*;

    /// 同じ投入に使ったバッファも 1 つずつ数え、終わった投入の分だけ減る。
    #[test]
    fn each_held_buffer_counts_once_even_for_the_same_submission() {
        let mut pending = PendingReleases::<char>::default();
        pending.push(7, 'a');
        pending.push(7, 'b');
        pending.push(8, 'c');
        assert_eq!(pending.len(), 3);
        assert_eq!(
            pending.take_finished(|sequence| sequence == 8),
            vec!['a', 'b']
        );
        assert_eq!(pending.len(), 1);
    }
}

/// 使った投入の通し番号の組の、device に触らない試験（TASK-326 のポインタ）。
#[cfg(test)]
mod in_flight_uses_tests {
    use super::*;

    /// 投入を足しながら覚える。`finished` の番号は終わったものとする。
    fn uses(sequences: &[u64]) -> InFlightUses {
        let mut uses = InFlightUses::default();
        for &sequence in sequences {
            uses.add(sequence, |_| true);
        }
        uses
    }

    fn entry(slot: u64, used: &[u64]) -> BufferEntry {
        BufferEntry {
            raw: RawBuffer {
                buffer: vk::Buffer::null(),
                memory: vk::DeviceMemory::null(),
                mapped: NonNull::dangling(),
                len: 0,
                memory_bytes: 0,
            },
            slot,
            byte_len: 0,
            usage: BufferUsage::UPLOAD,
            generation: 0,
            uses: uses(used),
            release_to: ReleaseTo::Pool,
        }
    }

    /// 最後に使った投入の失敗だけを見る。後の使いは前の失敗を隠し、待ちの失敗の印の番号は使用中のままにする。
    #[test]
    fn only_a_reclaimed_failure_of_the_last_use_is_reported() {
        let mut subs = Submissions::<GroupState>::new();
        subs.issue(|| Ok(GroupState::Failed)).unwrap();
        subs.issue(|| Ok(GroupState::Completed)).unwrap();
        subs.issue(|| Ok(GroupState::Pending)).unwrap();
        subs.mark_wait_failure(3, unsupported("wait_blocking"));
        subs.reclaim(|state| *state, |_| {}, || false);
        assert!(last_use_failed(&subs, &uses(&[1])));
        assert!(!last_use_failed(&subs, &uses(&[1, 2])));
        assert!(!last_use_failed(&subs, &uses(&[])));
        assert!(!last_use_failed(&subs, &uses(&[1, 3])));
        assert!(uses(&[1, 3]).in_use(|s| subs.is_unfinished(s)));
    }

    #[test]
    fn every_unfinished_submission_is_remembered() {
        let uses = uses(&[1, 2, 2, 3]);
        assert_eq!(uses.sequences, [1, 2, 3]);
        assert_eq!(uses.newest(), Some(3));
    }

    /// 途中の番号だけ、または新しい番号だけが終わった間は使用中のままで、全部が終わると空く。
    #[test]
    fn it_stays_in_use_until_every_submission_is_finished() {
        let uses = uses(&[1, 2, 3]);
        for unfinished in [1, 2, 3] {
            assert!(uses.in_use(|s| s == unfinished));
            assert_eq!(plan_release(&uses, |s| s == unfinished), ReleaseStep::After);
        }
        assert!(!uses.in_use(|_| false));
        assert_eq!(plan_release(&uses, |_| false), ReleaseStep::Now);
    }

    #[test]
    fn finished_submissions_are_forgotten_when_one_is_added() {
        let mut uses = InFlightUses::default();
        for sequence in 1..=1_000u64 {
            uses.add(sequence, |s| s + 2 >= sequence);
            assert!(uses.sequences.len() <= 3);
        }
        assert_eq!(uses.sequences, [998, 999, 1_000]);
    }

    #[test]
    fn a_marked_buffer_keeps_earlier_submissions() {
        let mut map = BTreeMap::from([(1, entry(1, &[])), (2, entry(2, &[]))]);
        let mut subs = Submissions::<GroupState>::new();
        for _ in 0..6 {
            subs.issue(|| Ok(GroupState::Pending)).unwrap();
        }
        mark_buffers(&mut map, [1, 9], 4, &subs);
        mark_buffers(&mut map, [1, 2], 5, &subs);
        assert_eq!(map[&1].uses.sequences, [4, 5]);
        assert_eq!(map[&2].uses.sequences, [5]);
        for group in subs.pending.values_mut().take(5) {
            *group = GroupState::Completed;
        }
        subs.reclaim(|state| *state, |_| {}, || false);
        mark_buffers(&mut map, [1], 6, &subs);
        assert_eq!(map[&1].uses.sequences, [6]);
    }

    #[test]
    fn a_pending_release_waits_for_every_submission() {
        let mut pending = PendingReleases::default();
        pending.push(uses(&[1, 3]), 'a');
        pending.push(uses(&[2]), 'b');
        assert_eq!(pending.take_finished(|s| s == 1), vec!['b']);
        assert!(pending.take_finished(|s| s == 3).is_empty());
        assert_eq!(pending.take_finished(|_| false), vec!['a']);
    }

    /// 待避した投入が完了すると使用中でなくなるが、バッファの組は次の投入を足した後も印の番号を覚える。
    #[test]
    fn a_completed_held_use_is_free_but_still_remembered() {
        let mut subs = Submissions::<GroupState>::new();
        subs.issue(|| Ok(GroupState::Pending)).unwrap();
        subs.mark_wait_failure(1, unsupported("wait_blocking"));
        let mut map = BTreeMap::from([(1, entry(1, &[1]))]);
        assert!(map[&1].uses.in_use(|s| subs.is_unfinished(s)));
        subs.reclaim(|_| GroupState::Completed, |_| {}, || false);
        assert!(!map[&1].uses.in_use(|s| subs.is_unfinished(s)));
        assert_eq!(
            plan_release(&map[&1].uses, |s| subs.is_unfinished(s)),
            ReleaseStep::Now
        );
        subs.issue(|| Ok(GroupState::Completed)).unwrap();
        mark_buffers(&mut map, [1], 2, &subs);
        assert_eq!(map[&1].uses.sequences, [1, 2]);
        subs.reclaim(|state| *state, |_| {}, || false);
        assert!(!map[&1].uses.in_use(|s| subs.is_unfinished(s)));
        assert_eq!(
            blocking_read_refusal(&subs, &map[&1].uses, || false),
            Some(ReadRefusal::Unconfirmed)
        );
        assert_eq!(
            blocking_read_refusal(&subs, &map[&1].uses, || true),
            Some(ReadRefusal::Lost)
        );
        assert_eq!(
            blocking_read_refusal(&subs, &uses(&[2]), || panic!("no mark")),
            None
        );
    }

    /// device が要る呼び出し側が判定の部品を通すことを、ソースの字句で守る。
    ///
    /// 探すのは各ファイルの `mod tests` より前だけなので、関数の名前が変わると、この試験の中の文字列には当たらず落ちる。
    #[test]
    fn the_device_callers_consult_the_decisions() {
        let backend = include_str!("backend_vulkan.rs");
        let readback = include_str!("backend_vulkan/readback.rs");
        for (source, start, calls) in [
            (
                backend,
                "fn reclaim_submitted(",
                &["|| self.loss_seen.load(Ordering::Acquire) || self.lost.is_lost()"][..],
            ),
            (
                readback,
                "fn read_after_wait(",
                &[
                    "if entry.uses.newest().is_some() {",
                    "blocking_read_refusal(",
                ][..],
            ),
            (
                readback,
                "fn start_readback(",
                &["waits_of(&state.submissions, &uses)"][..],
            ),
        ] {
            let (product, _) = source.split_once("\nmod tests {").expect("mod tests");
            let (_, rest) = product.split_once(start).expect(start);
            let (body, _) = rest.split_once("\n    }\n").expect(start);
            for call in calls {
                assert!(body.contains(call), "{start}: {call}");
            }
        }
    }

    /// 待ちの失敗の印の番号は、後の番号の投入が回収された後も使用中に数える。
    #[test]
    fn a_marked_wait_failure_keeps_the_use_after_later_ones_are_reclaimed() {
        let mut subs = Submissions::<GroupState>::new();
        subs.issue(|| Ok(GroupState::Pending)).unwrap();
        subs.issue(|| Ok(GroupState::Completed)).unwrap();
        let used = uses(&[1, 2]);
        subs.mark_wait_failure(1, unsupported("wait_blocking"));
        subs.reclaim(|state| *state, |_| {}, || false);
        assert!(!subs.is_unfinished(2));
        assert!(used.in_use(|s| subs.is_unfinished(s)));
    }
}

/// 実際のロストの検出の device に触らない試験（TASK-193 のポインタ）。
#[cfg(test)]
mod loss_detection_tests {
    use super::*;

    type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn recorder(seen: &Seen) -> LostCallback {
        let seen = Arc::clone(seen);
        Box::new(move |r| seen.lock().unwrap().push(r))
    }

    fn seen_of(seen: &Seen) -> Vec<DeviceLostReason> {
        seen.lock().unwrap().clone()
    }

    #[test]
    fn only_device_lost_is_a_loss_code() {
        assert!(is_device_loss(vk::Result::ERROR_DEVICE_LOST));
        for code in [
            vk::Result::SUCCESS,
            vk::Result::NOT_READY,
            vk::Result::TIMEOUT,
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
            vk::Result::ERROR_INITIALIZATION_FAILED,
            vk::Result::ERROR_UNKNOWN,
        ] {
            assert!(!is_device_loss(code), "{code:?}");
        }
    }

    #[test]
    fn a_fence_status_is_substituted_only_when_signaled() {
        let lost = vk::Result::ERROR_DEVICE_LOST;
        assert_eq!(substitute_fence_status(Ok(true), Some(lost)), Err(lost));
        assert_eq!(substitute_fence_status(Ok(false), Some(lost)), Ok(false));
        assert_eq!(
            substitute_fence_status(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY), Some(lost)),
            Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)
        );
        assert_eq!(substitute_fence_status(Ok(true), None), Ok(true));
        assert_eq!(substitute_wait(Ok(()), Some(lost)), Err(lost));
        assert_eq!(
            substitute_wait(Err(vk::Result::TIMEOUT), Some(lost)),
            Err(lost)
        );
        assert_eq!(
            substitute_wait(Err(vk::Result::TIMEOUT), None),
            Err(vk::Result::TIMEOUT)
        );
    }

    #[test]
    fn a_raised_mark_moves_the_state_once_with_unknown() {
        let seen_mark = AtomicBool::new(true);
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(5);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        for _ in 0..3 {
            assert_eq!(
                enter_marked_loss(&seen_mark, &state, &generation, &source),
                Ok(())
            );
        }
        assert_eq!(generation.load(Ordering::Acquire), 5);
        assert_eq!(source.load(Ordering::Relaxed), 6);
        assert_eq!(state.reason(), Some(DeviceLostReason::Unknown));
        assert_eq!(seen_of(&seen), vec![DeviceLostReason::Unknown]);
        assert_eq!(
            lost_result(state.is_lost(), 5),
            Err(ContractError::DeviceLost { generation: 5 })
        );
    }

    #[test]
    fn no_mark_leaves_the_state_unchanged() {
        let seen_mark = AtomicBool::new(false);
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(5);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            enter_marked_loss(&seen_mark, &state, &generation, &source),
            Ok(())
        );
        assert!(!state.is_lost());
        assert_eq!(generation.load(Ordering::Acquire), 1);
        assert_eq!(source.load(Ordering::Relaxed), 5);
        assert!(seen_of(&seen).is_empty());
    }

    #[test]
    fn a_mark_after_a_simulated_loss_does_not_notify_again() {
        let seen_mark = AtomicBool::new(true);
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(5);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(true)
        );
        assert_eq!(
            enter_marked_loss(&seen_mark, &state, &generation, &source),
            Ok(())
        );
        assert_eq!(generation.load(Ordering::Acquire), 5);
        assert_eq!(state.reason(), Some(DeviceLostReason::Destroyed));
        assert_eq!(seen_of(&seen), vec![DeviceLostReason::Destroyed]);
    }

    // DEV-17
    /// 印だけでも、ロスト済みだけでも真。読むだけでは、ロストへ移らず通知先も呼ばれない。
    #[test]
    fn a_mark_or_a_recorded_loss_is_known_without_a_notification() {
        let (clear, marked) = (AtomicBool::new(false), AtomicBool::new(true));
        let state = LostState::default();
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert!(!loss_known(&clear, &state));
        assert!(loss_known(&marked, &state));
        assert!(!state.is_lost());
        assert!(seen_of(&seen).is_empty());
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(5));
        let moved = state.lose(DeviceLostReason::Destroyed, &generation, &source);
        assert_eq!(moved, Ok(true));
        assert!(loss_known(&clear, &state));
        assert_eq!(seen_of(&seen), vec![DeviceLostReason::Destroyed]);
    }

    #[test]
    fn an_exhausted_generation_source_keeps_the_state() {
        let seen_mark = AtomicBool::new(true);
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(u64::MAX);
        let seen: Seen = Arc::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            enter_marked_loss(&seen_mark, &state, &generation, &source),
            Err(ContractError::BackendFailure {
                op: "device_loss_detection",
                backend: BackendKind::Vulkan,
                detail: "device generation space is exhausted".into(),
            })
        );
        assert!(!state.is_lost());
        assert_eq!(generation.load(Ordering::Acquire), 1);
        assert!(seen_of(&seen).is_empty());
    }

    #[test]
    fn a_held_lock_is_skipped_and_a_free_or_poisoned_lock_is_observed() {
        let lock = Mutex::new(7_u32);
        let mut observed = Vec::new();
        {
            let _held = lock.lock().unwrap();
            assert!(!observe_if_free(&lock, |value| observed.push(*value)));
        }
        assert_eq!(observed, Vec::<u32>::new());
        assert!(observe_if_free(&lock, |value| observed.push(*value)));
        assert_eq!(observed, vec![7]);
        let poisoned = Mutex::new(9_u32);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = poisoned.lock().unwrap();
            panic!("poison the lock");
        }));
        assert!(poisoned.is_poisoned());
        assert!(observe_if_free(&poisoned, |value| observed.push(*value)));
        assert_eq!(observed, vec![7, 9]);
    }
}

/// `poll_device`・`wait_device` を device で通す試験（TASK-1891 のポインタ）。`#[ignore]` を付け、通常の確認では走らない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod device_wide_device_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        if receiver.recv_timeout(LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
            panic!("the test body did not end within {LIMIT:?}");
        }
        if let Err(payload) = handle.join() {
            std::panic::resume_unwind(payload);
        }
    }

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 空の記録先を投入して印を返す。
    fn submit_empty(d: &VulkanDevice) -> SubmitToken {
        d.submit(d.create_encoder(), &[]).expect("submit")
    }

    fn unfinished(d: &VulkanDevice) -> Vec<u64> {
        d.lock_submit().submissions.unfinished_sequences()
    }

    /// 番号の投入が GPU で終わるまで、回収も通知先の呼び出しもせずに待つ。
    fn settle(d: &VulkanDevice, sequence: u64) {
        let finished = || {
            let state = d.lock_submit();
            let group = state
                .submissions
                .pending
                .get(&sequence)
                .expect("in the table");
            d.classify(group) == GroupState::Completed
        };
        while !finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    type Seen = Arc<Mutex<Vec<CompletionState>>>;

    /// 受けた状態を積む通知先を `token` に登録し、その記録を返す。
    fn watch(d: &VulkanDevice, token: SubmitToken) -> Seen {
        let seen: Seen = Arc::default();
        let sink = Arc::clone(&seen);
        d.on_complete(
            token,
            Box::new(move |state| sink.lock().unwrap().push(state)),
        );
        seen
    }

    const TIMEOUTS: [Option<Duration>; 3] = [None, Some(Duration::ZERO), Some(LIMIT)];

    /// 投入が無い device は `Complete` と `Ok`。完了を待った後も同じ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_idle_device_is_complete_and_waits_ok() {
        within(|| {
            let d = open();
            for _ in 0..2 {
                assert_eq!(d.poll_device(), CompletionStateEx::Complete);
                for timeout in TIMEOUTS {
                    assert_eq!(d.wait_device(timeout), Ok(()), "{timeout:?}");
                }
                let token = submit_empty(&d);
                assert_eq!(d.wait_blocking(token, None), Ok(()));
            }
        });
    }

    /// 門で止めた投入がある間は `Pending` と `Timeout` で、門を開けると 2 つの投入の両方が終わってから `Ok` と `Complete`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn gated_submissions_are_pending_time_out_and_complete_after_the_gate_opens() {
        within(|| {
            let d = open();
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let tokens = [submit_empty(&d), submit_empty(&d)];
            assert_eq!(d.poll_device(), CompletionStateEx::Pending);
            assert_eq!(
                d.wait_device(Some(Duration::ZERO)),
                Err(ContractError::Timeout)
            );
            let limit = Duration::from_millis(100);
            let waited = Instant::now();
            assert_eq!(d.wait_device(Some(limit)), Err(ContractError::Timeout));
            assert!(waited.elapsed() >= limit);
            assert_eq!(d.poll_device(), CompletionStateEx::Pending);
            assert!(started.elapsed() < GATE_EXPIRY);
            assert_eq!(d.open_gate(), Ok(()));
            assert_eq!(d.wait_device(None), Ok(()));
            assert_eq!(unfinished(&d), Vec::<u64>::new());
            assert_eq!(d.poll_device(), CompletionStateEx::Complete);
            for token in tokens {
                assert_eq!(d.poll(token), CompletionState::Complete);
            }
        });
    }

    /// ロストの後は、投入の有無と期限によらず `Lost` と、呼んだ時点の世代の `DeviceLost`。門で止めた投入を待たない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_device_is_lost_with_and_without_submissions() {
        within(|| {
            for gated in [false, true] {
                let d = open();
                if gated {
                    assert_eq!(d.arm_gate(), Ok(()));
                    submit_empty(&d);
                }
                let started = Instant::now();
                assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
                assert_eq!(d.poll_device(), CompletionStateEx::Lost);
                let generation = d.generation();
                for timeout in TIMEOUTS {
                    assert_eq!(
                        d.wait_device(timeout),
                        Err(ContractError::DeviceLost { generation }),
                        "{gated} {timeout:?}"
                    );
                }
                assert!(started.elapsed() < GATE_EXPIRY);
                assert_eq!(d.open_gate(), Ok(()));
            }
        });
    }

    fn inject(d: &VulkanDevice, call: &'static str, code: vk::Result) {
        d.injected_results.lock().unwrap().insert(call, code);
    }

    fn clear(d: &VulkanDevice) {
        d.injected_results.lock().unwrap().clear();
    }

    /// 全バイトが `byte` の、写し元にも写し先にもなる 64 バイトのバッファ。
    fn filled(d: &VulkanDevice, byte: u8) -> BufferHandle {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = d.allocate(64, usage).expect("allocate");
        assert_eq!(d.upload(&buffer, 0, &[byte; 64]), Ok(()));
        buffer
    }

    /// `src` を `dst` へ写す投入。
    fn submit_copy(d: &VulkanDevice, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, 64),
            Ok(())
        );
        d.submit(encoder, &[]).expect("submit")
    }

    type Delivered = Arc<Mutex<Option<Result<Vec<u8>, ContractError>>>>;

    /// 呼び出しの中で配達される `download_async` の値。
    fn read_async(d: &VulkanDevice, buffer: &BufferHandle) -> Result<Vec<u8>, ContractError> {
        let seen = Delivered::default();
        let sink = Arc::clone(&seen);
        d.download_async(
            buffer,
            0,
            64,
            Box::new(move |value| *sink.lock().unwrap() = Some(value)),
        );
        let value = seen.lock().unwrap().take();
        value.expect("delivered in the call")
    }

    fn unconfirmed(op: &'static str) -> ContractError {
        ContractError::BackendFailure {
            op,
            backend: BackendKind::Vulkan,
            detail: "completion of a submission using the buffer is not confirmed".into(),
        }
    }

    fn held_count(d: &VulkanDevice) -> usize {
        d.lock_submit().submissions.held.len()
    }

    /// 投入の待ちを失敗させ、値を返す。状態の取得の失敗の差し込みは残すので、`clear` するまで投入は手放されない。
    /// 投入の前に `keep_unfinished` を呼ぶこと。
    fn fail_wait(d: &VulkanDevice, token: SubmitToken) -> Result<(), ContractError> {
        inject(d, "wait_for_fences", vk::Result::ERROR_OUT_OF_HOST_MEMORY);
        let failure = d.wait_blocking(token, Some(Duration::ZERO));
        d.injected_results.lock().unwrap().remove("wait_for_fences");
        assert!(matches!(failure, Err(ContractError::BackendFailure { .. })));
        failure
    }

    /// 完了した fence の状態の取得も失敗にする。fence がいつ完了しても、投入は未完了のまま表に残る。
    fn keep_unfinished(d: &VulkanDevice) {
        inject(d, "get_fence_status", vk::Result::ERROR_OUT_OF_HOST_MEMORY);
    }

    /// 後の投入の待ちが成功すれば、投入の順により、先の投入の fence も signal されている。
    fn wait_for_later(d: &VulkanDevice) {
        let later = submit_empty(d);
        assert_eq!(d.wait_blocking(later, None), Ok(()));
    }

    /// 待ちに失敗した投入が使ったバッファは、その投入の完了を確かめるまで使用中で、確かめた後に使える。投入の待ち・
    /// `poll`・`download_async`・`poll_device`・`wait_device` の値は前後で同じで、`download_blocking` は
    /// `InvalidArgument` から `download_async` と同じ失敗になる。状態の取得の失敗では使用中のまま。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_wait_frees_the_buffers_after_the_fence_completes_and_keeps_the_values() {
        within(|| {
            let d = open();
            let (src, dst) = (filled(&d, 7), filled(&d, 1));
            keep_unfinished(&d);
            let token = submit_copy(&d, &src, &dst);
            let failure = fail_wait(&d, token);
            let values = |failure: &Result<(), ContractError>| {
                assert_eq!(d.wait_blocking(token, None), *failure);
                assert_eq!(d.poll(token), CompletionState::Lost);
                assert_eq!(d.poll_ex(token), CompletionStateEx::Lost);
                assert_eq!(d.poll_device(), CompletionStateEx::Lost);
                assert_eq!(d.wait_device(Some(LIMIT)), *failure);
                for buffer in [&src, &dst] {
                    assert_eq!(read_async(&d, buffer), Err(unconfirmed("download_async")));
                }
            };
            values(&failure);
            for buffer in [&src, &dst] {
                assert!(matches!(
                    d.download_blocking(buffer, 0, 64),
                    Err(ContractError::InvalidArgument(_))
                ));
            }

            // fence が完了した後も、状態の取得が失敗する間は手放さない。
            wait_for_later(&d);
            assert!(matches!(
                d.upload(&dst, 0, &[2; 64]),
                Err(ContractError::InvalidArgument(_))
            ));
            assert_eq!(held_count(&d), 1);
            clear(&d);

            for buffer in [&src, &dst] {
                assert_eq!(
                    d.download_blocking(buffer, 0, 64),
                    Err(unconfirmed("download_blocking"))
                );
            }
            assert_eq!(held_count(&d), 0);
            values(&failure);

            // 後の投入が全体を上書きして成功しても、読み出しは失敗のまま。
            assert_eq!(d.upload(&src, 0, &[3; 64]), Ok(()));
            let overwrite = submit_copy(&d, &src, &dst);
            assert_eq!(d.wait_blocking(overwrite, None), Ok(()));
            assert_eq!(
                d.download_blocking(&dst, 0, 64),
                Err(unconfirmed("download_blocking"))
            );
            assert_eq!(read_async(&d, &dst), Err(unconfirmed("download_async")));
            d.free(src);
            d.free(dst);
        });
    }

    /// `download_blocking` の待ちが失敗した投入にも印が付く。完了を確かめるまでは待たずに `InvalidArgument`、確かめた後は
    /// `download_async` と同じ失敗。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_wait_inside_a_blocking_read_marks_the_submission() {
        within(|| {
            let d = open();
            let (src, dst) = (filled(&d, 7), filled(&d, 1));
            keep_unfinished(&d);
            let token = submit_copy(&d, &src, &dst);
            inject(&d, "wait_for_fences", vk::Result::ERROR_OUT_OF_HOST_MEMORY);
            let failed = d.download_blocking(&dst, 0, 64);
            d.injected_results.lock().unwrap().remove("wait_for_fences");
            assert!(
                matches!(failed, Err(ContractError::BackendFailure { .. })),
                "{failed:?}"
            );
            assert!(d.lock().blocking_reads.is_empty());
            assert_eq!(held_count(&d), 1);
            assert_eq!(d.poll(token), CompletionState::Lost);
            for buffer in [&src, &dst] {
                assert!(matches!(
                    d.download_blocking(buffer, 0, 64),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert_eq!(d.download_blocking(buffer, 64, 0), Ok(Vec::new()));
            }
            wait_for_later(&d);
            clear(&d);
            assert_eq!(
                d.download_blocking(&dst, 0, 64),
                Err(unconfirmed("download_blocking"))
            );
        });
    }

    /// 待った後も fence の状態の取得が失敗して完了を確かめられない投入があれば、`download_blocking` は内容を渡さず
    /// `BackendFailure`。確かめられるようになった後は読める。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_blocking_read_of_an_unconfirmed_use_gives_no_bytes() {
        within(|| {
            let d = open();
            let (src, dst) = (filled(&d, 7), filled(&d, 1));
            keep_unfinished(&d);
            submit_copy(&d, &src, &dst);
            assert_eq!(
                d.download_blocking(&dst, 0, 64),
                Err(unconfirmed("download_blocking"))
            );
            assert!(d.lock().blocking_reads.is_empty());
            assert_eq!(held_count(&d), 0);
            clear(&d);
            assert_eq!(d.download_blocking(&dst, 0, 64), Ok(vec![7; 64]));
        });
    }

    /// 完了の後に状態の取得が `VK_ERROR_DEVICE_LOST` を返す投入は、破棄まで持つ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_wait_keeps_the_submission_when_the_device_is_lost() {
        within(|| {
            let d = open();
            keep_unfinished(&d);
            let token = submit_empty(&d);
            fail_wait(&d, token).unwrap_err();
            inject(&d, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
            // 差し込みは本物の fence が完了したときだけ効くので、ロストの印が立てば完了の後。
            while !d.loss_seen.load(Ordering::Acquire) {
                d.reclaim_submitted(&mut d.lock_submit());
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(held_count(&d), 1);
            clear(&d);
        });
    }

    /// 模擬のロストの後は、fence が完了していても待避の資源を手放さない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_wait_keeps_the_submission_after_a_simulated_loss() {
        within(|| {
            let d = open();
            keep_unfinished(&d);
            let token = submit_empty(&d);
            fail_wait(&d, token).unwrap_err();
            wait_for_later(&d);
            assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
            clear(&d);
            d.reclaim_submitted(&mut d.lock_submit());
            assert_eq!(held_count(&d), 1);
        });
    }

    /// 待ちの失敗の印の付いた投入が 2 つあると、残りを待った後に番号の小さい方の値を返し、`poll_device` は未完了があれば
    /// `Pending`、無ければ `Lost`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn marked_submissions_return_the_first_failure_after_waiting_for_the_rest() {
        within(|| {
            let d = open();
            let inject = |code| {
                d.injected_results
                    .lock()
                    .unwrap()
                    .insert("wait_for_fences", code)
            };
            assert_eq!(d.arm_gate(), Ok(()));
            let first = submit_empty(&d);
            inject(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
            let failure = d.wait_blocking(first, Some(Duration::ZERO));
            assert!(matches!(failure, Err(ContractError::BackendFailure { .. })));
            let second = submit_empty(&d);
            inject(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
            assert_ne!(d.wait_blocking(second, Some(Duration::ZERO)), failure);
            d.injected_results.lock().unwrap().clear();
            let last = submit_empty(&d);
            assert_eq!(d.poll_device(), CompletionStateEx::Pending);
            assert_eq!(d.open_gate(), Ok(()));
            assert_eq!(d.wait_device(None), failure);
            assert_eq!(unfinished(&d), vec![first.sequence, second.sequence]);
            assert_eq!(d.poll(last), CompletionState::Complete);
            assert_eq!(d.poll_device(), CompletionStateEx::Lost);
        });
    }

    /// ほかの操作が先に回収した投入の通知先は、印が 1 つも残っていなくても、2 つの操作の中で 1 回だけ呼ばれる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_registration_of_a_reclaimed_submission_is_called_without_tokens() {
        within(|| {
            for wait in [false, true] {
                let d = open();
                assert_eq!(d.arm_gate(), Ok(()));
                let token = submit_empty(&d);
                let seen = watch(&d, token);
                assert_eq!(d.open_gate(), Ok(()));
                settle(&d, token.sequence);
                d.reclaim_submitted(&mut d.lock_submit());
                assert_eq!(unfinished(&d), Vec::<u64>::new());
                assert!(seen.lock().unwrap().is_empty());
                for _ in 0..2 {
                    if wait {
                        assert_eq!(d.wait_device(Some(Duration::ZERO)), Ok(()));
                    } else {
                        assert_eq!(d.poll_device(), CompletionStateEx::Complete);
                    }
                    assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Complete]);
                }
            }
        });
    }

    /// 呼び出しの中で通知先が積んだ投入は、その呼び出しの対象に入らない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn submissions_made_during_the_call_are_not_counted() {
        // 通知先は `Send` を求めるので、`Send` でない device はスレッドローカルから読む。
        thread_local! {
            static DEVICE: RefCell<Option<Rc<VulkanDevice>>> = const { RefCell::new(None) };
        }
        within(|| {
            for wait in [false, true] {
                let d = Rc::new(open());
                DEVICE.set(Some(Rc::clone(&d)));
                assert_eq!(d.arm_gate(), Ok(()));
                let first = submit_empty(&d);
                d.on_complete(
                    first,
                    Box::new(|_| {
                        let d = DEVICE.take().expect("device");
                        assert_eq!(d.arm_gate(), Ok(()));
                        submit_empty(&d);
                    }),
                );
                assert_eq!(d.open_gate(), Ok(()));
                if wait {
                    assert_eq!(d.wait_device(None), Ok(()));
                } else {
                    settle(&d, first.sequence);
                    assert_eq!(d.poll_device(), CompletionStateEx::Complete);
                }
                assert_eq!(unfinished(&d), vec![first.sequence + 1]);
                assert_eq!(d.poll_device(), CompletionStateEx::Pending);
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(d.wait_device(None), Ok(()));
            }
        });
    }

    /// 期限の無い待ちは、門を開けなくても、門の見張りのスレッドが `GATE_EXPIRY` で開けると終わる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_wait_without_a_limit_ends_when_the_gate_expires() {
        within(|| {
            let d = open();
            assert_eq!(d.arm_gate(), Ok(()));
            submit_empty(&d);
            submit_empty(&d);
            assert_eq!(d.wait_device(None), Ok(()));
            assert_eq!(d.poll_device(), CompletionStateEx::Complete);
        });
    }

    /// ロストの世代の口は、ロストへ移した後だけ値を返す。失敗の印だけの間は `None` で、通知先も呼ばない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_lost_generation_is_given_only_after_the_device_moved_to_lost() {
        within(|| {
            let d = open();
            let seen: Arc<Mutex<Vec<DeviceLostReason>>> = Arc::default();
            let sink = Arc::clone(&seen);
            d.lost
                .set_callback(Box::new(move |reason| sink.lock().unwrap().push(reason)));
            let before = d.generation();
            assert_eq!(d.lost_generation(), None);
            d.loss_seen.store(true, Ordering::Release);
            assert_eq!(d.lost_generation(), None);
            assert_eq!(d.generation(), before);
            assert!(seen.lock().unwrap().is_empty());
            assert_eq!(d.poll_device(), CompletionStateEx::Lost);
            assert!(d.generation() > before);
            assert_eq!(d.lost_generation(), Some(d.generation()));
            assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Unknown]);
        });
    }

    /// 待ちの失敗の印が付くと `poll_device` は `Lost` を返すが、device は生きていて、ロストの世代の口は `None`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_lost_generation_stays_none_after_a_failed_wait() {
        within(|| {
            let d = open();
            let (src, dst) = (filled(&d, 7), filled(&d, 1));
            keep_unfinished(&d);
            let token = submit_copy(&d, &src, &dst);
            assert!(fail_wait(&d, token).is_err());
            clear(&d);
            assert_eq!(d.poll_device(), CompletionStateEx::Lost);
            assert_eq!(d.lost_generation(), None);
            let later = submit_empty(&d);
            assert_eq!(d.wait_blocking(later, None), Ok(()));
            assert_eq!(d.lost_generation(), None);
            d.free(src);
            d.free(dst);
        });
    }
}

/// 実際のロストの検出を device で通す試験（TASK-193 のポインタ）。`#[ignore]` を付け、通常の確認では走らない。
///
/// 試験のビルドだけの差し込みの表（`injected_results`）で下位の呼び出しに結果コードを持たせ、実際の故障は起こさない。
/// `injected_results` を使う試験は lib の中に置く。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod loss_detection_device_tests {
    use super::*;
    use fandhe_silicon_core::error::CompletionStateEx;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::time::{Duration, Instant};

    type Log = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 通知を受けた理由を順に積む通知先を登録し、その列を返す。
    fn log_losses(device: &VulkanDevice) -> Log {
        let log: Log = Arc::default();
        let sink = Arc::clone(&log);
        device.set_lost_callback(Box::new(move |reason| sink.lock().unwrap().push(reason)));
        log
    }

    fn entries(log: &Log) -> Vec<DeviceLostReason> {
        log.lock().unwrap().clone()
    }

    /// 下位の呼び出し `call` に結果コードを差し込む。外すまで残る。
    fn inject_result(device: &VulkanDevice, call: &'static str, code: vk::Result) {
        device.injected_results.lock().unwrap().insert(call, code);
    }

    fn clear_injected(device: &VulkanDevice) {
        device.injected_results.lock().unwrap().clear();
    }

    /// これまでに払い出した通し番号の数。
    fn issued_count(device: &VulkanDevice) -> u64 {
        device.lock_submit().submissions.next_sequence - 1
    }

    /// 空の記録先を 1 つ投入し、その fence が signaled になるまで回収せずに待ってから印を返す（上限 30 秒）。
    fn prepared(device: &VulkanDevice) -> SubmitToken {
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        wait_signaled(device, &token);
        token
    }

    /// `token` の投入の fence が signaled になるまで、回収せずに待つ（上限 30 秒）。差し込みは signaled の結果にだけ当たる。
    fn wait_signaled(device: &VulkanDevice, token: &SubmitToken) {
        let start = Instant::now();
        loop {
            let signaled = {
                let state = device.lock_submit();
                let submitted = state
                    .submissions
                    .pending
                    .get(&token.sequence)
                    .expect("the submission is still in the table");
                device.classify(submitted) == GroupState::Completed
            };
            if signaled {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "the submission did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn lost_at(device: &VulkanDevice) -> Result<(), ContractError> {
        Err(ContractError::DeviceLost {
            generation: device.generation(),
        })
    }

    /// 最後に使った投入の失敗を、ほかの呼び出しがまだ見ていなくても、読み出しは内容を返さず `DeviceLost` になる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn reads_of_a_buffer_whose_last_use_failed_unobserved_are_lost() {
        for asynchronous in [false, true] {
            let device = open();
            let usage = usage() | BufferUsage::STORAGE;
            let src = device.allocate(64, usage).expect("allocate");
            let dst = device.allocate(64, usage).expect("allocate");
            let mut encoder = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 64)
                .expect("copy");
            let token = device.submit(encoder, &[]).expect("submit");
            wait_signaled(&device, &token);
            inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
            let read = if asynchronous {
                let (sender, receiver) = std::sync::mpsc::channel();
                device.download_async(
                    &dst,
                    0,
                    64,
                    Box::new(move |result| sender.send(result).expect("send")),
                );
                receiver.try_recv().expect("called in the call")
            } else {
                device.download_blocking(&dst, 0, 64)
            };
            assert_eq!(
                read,
                Err(ContractError::DeviceLost {
                    generation: device.generation(),
                })
            );
            clear_injected(&device);
        }
    }

    /// 入口のロストの照らしを通った後、呼び出しの中の回収で最後に使った投入の失敗が分かれば、`download_blocking` は
    /// 内容を返さない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_blocking_read_does_not_return_bytes_of_a_failure_found_inside_the_call() {
        let device = open();
        let usage = usage() | BufferUsage::STORAGE;
        let src = device.allocate(64, usage).expect("allocate");
        let dst = device.allocate(64, usage).expect("allocate");
        let mut encoder = device.create_encoder();
        device
            .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 64)
            .expect("copy");
        let token = device.submit(encoder, &[]).expect("submit");
        wait_signaled(&device, &token);
        inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
        // 入口の照らしの問合せ 1 回を通し、呼び出しの中の回収の問合せでロストを返す。
        device.fence_status_passes.store(1, Ordering::SeqCst);
        let read = device.download_blocking(&dst, 0, 64);
        assert_eq!(device.fence_status_passes.load(Ordering::SeqCst), 0);
        assert_eq!(
            read,
            Err(ContractError::DeviceLost {
                generation: device.generation(),
            })
        );
        clear_injected(&device);
    }

    // DEV-145
    /// `vkGetFenceStatus` の `VK_ERROR_DEVICE_LOST` で、通知が `Unknown` で 1 回、世代が進み、その後の操作が `DeviceLost`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_fence_status_notifies_once_and_later_operations_are_lost() {
        let device = open();
        let log = log_losses(&device);
        let buffer = device.allocate(64, usage()).expect("allocate");
        let token = prepared(&device);
        let before = device.generation();
        inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
        assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
        let after = device.generation();
        assert_ne!(after, before);
        let lost = Err(ContractError::DeviceLost { generation: after });
        for _ in 0..2 {
            assert_eq!(device.allocate(64, usage()).map(|_| ()), lost);
            assert_eq!(device.upload(&buffer, 0, &[1; 64]), lost);
            assert_eq!(device.download_blocking(&buffer, 0, 64).map(|_| ()), lost);
            assert_eq!(
                device.submit(device.create_encoder(), &[]).map(|_| ()),
                lost
            );
            assert_eq!(
                device
                    .submit_many(vec![device.create_encoder()], &[], &[])
                    .map(|_| ()),
                lost
            );
            assert_eq!(device.wait_blocking(token, None), lost);
            assert_eq!(device.poll(token), CompletionState::Lost);
            assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
        }
        assert_eq!(device.generation(), after);
        assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
    }

    /// 入口ごとに新しい device で、その入口の最初の呼び出しが `vkGetFenceStatus` の `VK_ERROR_DEVICE_LOST` を見つけ、
    /// `Lost`（`poll`・`poll_ex`）か、呼んだ後の世代の `DeviceLost` を返す。世代が進み、通知は 1 回。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn each_entry_point_that_observes_a_lost_fence_moves_the_device() {
        let entry_points = [
            "poll",
            "poll_ex",
            "wait_blocking(None)",
            "wait_blocking(Some)",
            "allocate",
            "upload",
            "download_blocking",
            "submit",
            "submit_many",
        ];
        for entry_point in entry_points {
            let device = open();
            let log = log_losses(&device);
            let buffer = device.allocate(64, usage()).expect("allocate");
            let token = prepared(&device);
            let before = device.generation();
            inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
            let result = match entry_point {
                "poll" => {
                    assert_eq!(device.poll(token), CompletionState::Lost);
                    lost_at(&device)
                }
                "poll_ex" => {
                    assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
                    lost_at(&device)
                }
                "wait_blocking(None)" => device.wait_blocking(token, None),
                "wait_blocking(Some)" => device.wait_blocking(token, Some(Duration::from_secs(5))),
                "allocate" => device.allocate(64, usage()).map(|_| ()),
                "upload" => device.upload(&buffer, 0, &[1; 64]),
                "download_blocking" => device.download_blocking(&buffer, 0, 64).map(|_| ()),
                "submit" => device.submit(device.create_encoder(), &[]).map(|_| ()),
                _ => device
                    .submit_many(vec![device.create_encoder()], &[], &[])
                    .map(|_| ()),
            };
            assert_ne!(device.generation(), before, "{entry_point}");
            assert_eq!(result, lost_at(&device), "{entry_point}");
            assert_eq!(
                entries(&log),
                vec![DeviceLostReason::Unknown],
                "{entry_point}"
            );
        }
    }

    /// `vkQueueSubmit` の `VK_ERROR_DEVICE_LOST` で、`submit`・`submit_many` が移した後の世代の `DeviceLost` を返し、
    /// 番号を消費しない。通知は 1 回。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_queue_submit_moves_the_device() {
        for many in [false, true] {
            let device = open();
            let log = log_losses(&device);
            let before = device.generation();
            inject_result(&device, "queue_submit", vk::Result::ERROR_DEVICE_LOST);
            let result = if many {
                device
                    .submit_many(vec![device.create_encoder()], &[], &[])
                    .map(|_| ())
            } else {
                device.submit(device.create_encoder(), &[]).map(|_| ())
            };
            assert_ne!(device.generation(), before);
            assert_eq!(result, lost_at(&device));
            assert_eq!(issued_count(&device), 0);
            assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
        }
    }

    /// 門で止めたコピーを実際に積んだ後に、`vkQueueSubmit` の結果だけを `code` に置き換えて投入する。
    fn submit_gated_copy_as(
        device: &VulkanDevice,
        src: &BufferHandle,
        dst: &BufferHandle,
        code: vk::Result,
    ) -> Result<(), ContractError> {
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let mut encoder = device.create_encoder();
        assert_eq!(
            device.copy_buffer_to_buffer(&mut encoder, src, 0, dst, 0, 64),
            Ok(())
        );
        inject_result(device, "queue_submit_result", code);
        let result = device.submit(encoder, &[]).map(|_| ());
        clear_injected(device);
        result
    }

    fn held_count(device: &VulkanDevice) -> usize {
        device.lock_submit().submissions.held.len()
    }

    /// 積まれた投入が `VK_ERROR_DEVICE_LOST` を返したら、投入の資源と、使ったバッファを device の破棄まで持つ。返す値・世代・
    /// 通知は、投入せずに返したときと同じ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_result_of_a_queued_submission_keeps_what_it_uses() {
        let device = open();
        let log = log_losses(&device);
        let before = device.generation();
        let src = device.allocate(64, usage()).expect("allocate");
        let dst = device.allocate(64, usage()).expect("allocate");
        let result = submit_gated_copy_as(&device, &src, &dst, vk::Result::ERROR_DEVICE_LOST);
        assert_ne!(device.generation(), before);
        assert_eq!(result, lost_at(&device));
        assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
        assert_eq!((issued_count(&device), held_count(&device)), (1, 1));
        device.free(src);
        device.free(dst);
        assert_eq!(device.pending_release_count(), Some(2));
        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        assert!(device.allocate(64, usage()).is_err());
        assert_eq!(device.pending_release_count(), Some(2));
        assert_eq!(held_count(&device), 1);
    }

    /// 積まれた投入が `ERROR_UNKNOWN` を返したら、device はロストへ移らず、使ったバッファはその投入の fence が完了するまで
    /// 使用中で、完了の後に使える。後の投入は続けて通る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_unknown_result_of_a_queued_submission_keeps_the_buffers_until_it_completes() {
        let device = open();
        let log = log_losses(&device);
        let before = device.generation();
        let src = device.allocate(64, usage()).expect("allocate");
        let dst = device.allocate(64, usage()).expect("allocate");
        let code = vk::Result::ERROR_UNKNOWN;
        let failure = Err(submit_failure("queue_submit", code, before));
        assert_eq!(submit_gated_copy_as(&device, &src, &dst, code), failure);
        assert_eq!((issued_count(&device), held_count(&device)), (1, 1));
        assert!(matches!(
            device.upload(&dst, 0, &[1; 64]),
            Err(ContractError::InvalidArgument(_))
        ));
        device.free(src);
        assert_eq!(device.pending_release_count(), Some(1));

        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        let started = Instant::now();
        while device.upload(&dst, 0, &[1; 64]).is_err() {
            assert!(started.elapsed() < Duration::from_secs(30), "never free");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(held_count(&device), 0);
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        assert_eq!(token.sequence, 2);
        assert_eq!(device.pending_release_count(), Some(0));
        assert_eq!(device.wait_blocking(token, None), Ok(()));
        assert_eq!(device.wait_device(None), failure);
        assert_eq!(device.generation(), before);
        assert!(entries(&log).is_empty());
    }

    /// 門で止めた投入の `vkWaitForFences` の `VK_ERROR_DEVICE_LOST` で、`wait_blocking` が移した後の世代の `DeviceLost`
    /// を返す。通知は 1 回。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_fence_wait_moves_the_device() {
        let device = open();
        let log = log_losses(&device);
        assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = device.submit(device.create_encoder(), &[]).expect("submit");
        let before = device.generation();
        inject_result(&device, "wait_for_fences", vk::Result::ERROR_DEVICE_LOST);
        let result = device.wait_blocking(token, Some(Duration::from_secs(5)));
        assert_ne!(device.generation(), before);
        assert_eq!(result, lost_at(&device));
        assert_eq!(device.poll(token), CompletionState::Lost);
        assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
        assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
    }

    /// 待ちの中の回収か待ちが見つけたロストで、`wait_blocking` と `wait_device` が移した後の世代の `DeviceLost` を返す。
    /// 通知と、登録した完了の通知先は 1 回ずつ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_loss_found_inside_either_wait_returns_the_moved_generation() {
        for whole_device in [false, true] {
            for reclaimed in [false, true] {
                let name = format!("{whole_device} {reclaimed}");
                let device = open();
                let log = log_losses(&device);
                let token = prepared(&device);
                let before = device.generation();
                let states: Arc<Mutex<Vec<CompletionState>>> = Arc::default();
                if reclaimed {
                    inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
                    // 入口の照らし（`wait_device` は自分の分も足して 2 回）だけを通し、待ちの中の回収に見つけさせる。
                    let passes = if whole_device { 2 } else { 1 };
                    device.fence_status_passes.store(passes, Ordering::SeqCst);
                } else {
                    inject_result(&device, "wait_for_fences", vk::Result::ERROR_DEVICE_LOST);
                    inject_result(&device, "get_fence_status", vk::Result::ERROR_UNKNOWN);
                    let sink = Arc::clone(&states);
                    device.on_complete(
                        token,
                        Box::new(move |state| sink.lock().unwrap().push(state)),
                    );
                    assert!(states.lock().unwrap().is_empty(), "{name}");
                }
                let result = if whole_device {
                    device.wait_device(None)
                } else {
                    device.wait_blocking(token, None)
                };
                assert_ne!(device.generation(), before, "{name}");
                assert_eq!(result, lost_at(&device), "{name}");
                assert_eq!(entries(&log), vec![DeviceLostReason::Unknown], "{name}");
                let expected = if reclaimed {
                    Vec::new()
                } else {
                    vec![CompletionState::Lost]
                };
                assert_eq!(*states.lock().unwrap(), expected, "{name}");
            }
        }
    }

    /// ロストでない結果コードでは、device はロストへ移らず、世代は変わらず、通知は 0 回。差し込みを外すと続けて使える。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn results_that_are_not_a_loss_keep_the_device_usable() {
        let codes = [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
            vk::Result::ERROR_UNKNOWN,
        ];
        for code in codes {
            let device = open();
            let log = log_losses(&device);
            let before = device.generation();

            inject_result(&device, "queue_submit", code);
            assert_eq!(
                device.submit(device.create_encoder(), &[]).map(|_| ()),
                Err(ContractError::BackendFailure {
                    op: "queue_submit",
                    backend: BackendKind::Vulkan,
                    detail: format!("{code:?}"),
                })
            );
            assert_eq!(issued_count(&device), 0);
            clear_injected(&device);

            let token = prepared(&device);
            inject_result(&device, "get_fence_status", code);
            assert_eq!(device.poll(token), CompletionState::Pending);
            clear_injected(&device);
            assert_eq!(device.wait_blocking(token, None), Ok(()));

            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let held = device.submit(device.create_encoder(), &[]).expect("submit");
            inject_result(&device, "wait_for_fences", code);
            assert_eq!(
                device.wait_blocking(held, Some(Duration::from_secs(5))),
                Err(ContractError::BackendFailure {
                    op: "wait_for_fences",
                    backend: BackendKind::Vulkan,
                    detail: format!("{code:?}"),
                })
            );
            assert_eq!(device.poll(held), CompletionState::Lost);
            clear_injected(&device);
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));

            assert_eq!(device.generation(), before);
            assert!(entries(&log).is_empty());
            let buffer = device.allocate(64, usage()).expect("allocate");
            assert_eq!(device.upload(&buffer, 0, &[1; 64]), Ok(()));
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.wait_blocking(token, None), Ok(()));
        }
    }

    // DEV-17
    /// 操作が見つける前のロストも、次の `Shared` の要求の中で見つかり、その device は使い回されない。通知は次の操作まで来ない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_shared_request_does_not_reuse_a_device_whose_loss_was_not_seen() {
        let request = || DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        };
        let held = SHARED_DEVICES.with(|table| {
            table.get_or_create(Profile::ComputeOnly, |_| false, || open_device(&request()))
        });
        let held = held.expect("open_device");
        let before = held.generation();
        let same = VulkanDeviceProvider::request(request()).expect("shared");
        assert_eq!(same.generation(), before);

        let log = log_losses(&held);
        let _token = prepared(&held);
        inject_result(&held, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
        assert!(entries(&log).is_empty());
        let next = VulkanDeviceProvider::request(request()).expect("a new device");
        assert!(entries(&log).is_empty());
        assert_ne!(next.generation(), held.generation());
        assert!(next.memory().allocate(64, usage()).is_ok());
        let refused = same.memory().allocate(64, usage()).err();
        let generation = held.generation();
        assert_eq!(refused, Some(ContractError::DeviceLost { generation }));
        assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
    }

    /// 検出の後の `Device::destroy` と `Drop` は、通知を重ねて呼ばない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_or_dropping_after_a_detected_loss_does_not_notify_again() {
        for destroy in [true, false] {
            let device = open();
            let log = log_losses(&device);
            let token = prepared(&device);
            inject_result(&device, "get_fence_status", vk::Result::ERROR_DEVICE_LOST);
            assert_eq!(device.poll(token), CompletionState::Lost);
            assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
            if destroy {
                Device::destroy(Box::new(device));
            } else {
                drop(device);
            }
            assert_eq!(entries(&log), vec![DeviceLostReason::Unknown]);
        }
    }
}

/// 解放の保留の数と投入済みの表の件数を、くり返しの投入で照らす Vulkan の device に触る試験。どの試験も `#[ignore]` 付き（TASK-333 のポインタ）。
#[cfg(test)]
mod release_backlog_device_tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    const LEN: u64 = 64;

    /// 同時に未完了にしておく投入の数。
    const WINDOW: usize = 8;

    /// 各回の後の 2 つの数の上限。
    const BOUND: u64 = WINDOW as u64 + 1;

    /// くり返しの回数。
    const ROUNDS: usize = 10_000;

    /// くり返しの試験の上限。本体が各回の初めにこの上限を照らす。
    const ROUNDS_LIMIT: Duration = Duration::from_secs(120);

    /// `within` の打ち切り。本体の照らしより先に打ち切らないよう、`ROUNDS_LIMIT` より長くする。
    const WITHIN_LIMIT: Duration = Duration::from_secs(130);

    /// `body` を別のスレッドで流し、`limit` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(limit) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {limit:?}")
            }
        }
    }

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `pending_release_count` の値。`None` なら失敗とする。
    fn held(d: &VulkanDevice) -> u64 {
        match d.pending_release_count() {
            Some(n) => n,
            None => panic!("pending_release_count returned None"),
        }
    }

    /// 投入済みの表の件数。
    fn submitted(d: &VulkanDevice) -> u64 {
        u64::try_from(d.lock_submit().submissions.pending.len()).unwrap_or(u64::MAX)
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &VulkanDevice, t: &SubmitToken) {
        let start = Instant::now();
        loop {
            match d.poll(copy_of(t)) {
                CompletionState::Complete => return,
                CompletionState::Pending => {}
                other => panic!("unexpected state: {other:?}"),
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the token did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// `buffer` 全体の 0 埋めを記録して投入する。
    fn submit_clear(d: &VulkanDevice, buffer: &BufferHandle) -> SubmitToken {
        let mut enc = d.create_encoder();
        assert_eq!(d.clear_buffer(&mut enc, buffer, 0, LEN), Ok(()));
        d.submit(enc, &[]).expect("submit")
    }

    // MEM-11
    /// 待っていない印を 8 つまでに保ち、確保・0 埋めの投入・`free` を 10,000 回くり返すと、各回の後の解放の保留の数と
    /// 投入済みの表の件数はどちらも 9 以下。全部の印を `poll` で `Complete` まで待ち、もう 1 回 `poll` を呼ぶと、どちらも 0。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero() {
        within(WITHIN_LIMIT, || {
            let start = Instant::now();
            let d = open();
            let mut window = VecDeque::with_capacity(WINDOW + 1);
            let mut max_held = 0;
            let mut max_submitted = 0;
            for round in 0..ROUNDS {
                assert!(
                    start.elapsed() < ROUNDS_LIMIT,
                    "round {round} started after {ROUNDS_LIMIT:?}"
                );
                if window.len() == WINDOW
                    && let Some(oldest) = window.pop_front()
                {
                    poll_until_complete(&d, &oldest);
                }
                let buffer = d.allocate(LEN, usage()).expect("allocate");
                let token = submit_clear(&d, &buffer);
                d.free(buffer);
                window.push_back(token);
                let now_held = held(&d);
                let now_submitted = submitted(&d);
                assert!(
                    now_held <= BOUND,
                    "round {round}: pending_release_count={now_held}"
                );
                assert!(
                    now_submitted <= BOUND,
                    "round {round}: submissions={now_submitted}"
                );
                max_held = max_held.max(now_held);
                max_submitted = max_submitted.max(now_submitted);
            }
            println!("max_pending_release_count={max_held} max_submissions={max_submitted}");
            assert!(
                max_submitted >= 1,
                "the submitted table was empty after every round"
            );
            let last = match window.back() {
                Some(t) => copy_of(t),
                None => panic!("no token is left in the window"),
            };
            for token in window.drain(..) {
                poll_until_complete(&d, &token);
            }
            assert_eq!(d.poll(last), CompletionState::Complete);
            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(submitted(&d), 0);
        });
    }

    /// 窓の始まりどうしの間の下限。
    #[cfg(feature = "fault-injection")]
    const WINDOW_GAP: Duration = Duration::from_millis(25);

    /// 門を開け、窓の全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ。
    /// その後の `pending_release_count` が `Some(0)`、投入済みの表の件数が 0 であることを照らす。
    #[cfg(feature = "fault-injection")]
    fn open_and_drain(d: &VulkanDevice, window: &mut VecDeque<SubmitToken>) {
        assert_eq!(d.open_gate(), Ok(()));
        let last = match window.back() {
            Some(t) => copy_of(t),
            None => panic!("no token is left in the window"),
        };
        for token in window.drain(..) {
            poll_until_complete(d, &token);
        }
        assert_eq!(d.poll(last), CompletionState::Complete);
        assert_eq!(d.pending_release_count(), Some(0));
        assert_eq!(submitted(d), 0);
    }

    // MEM-11
    /// 確保・門の仕込み・0 埋めの投入・`free` を行う回を 10,000 回くり返す。印が 8 つたまるごとに門を開けて全部を
    /// 待ち、最後の印にもう 1 回 `poll` を呼ぶ。各回の後の解放の保留の数と投入済みの表の件数はどちらも 9 以下で、
    /// 印が 8 つたまった回の後はどちらも 8、待った後はどちらも 0。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_backlog_reaches_eight_under_the_gate_over_ten_thousand_rounds_and_ends_at_zero() {
        within(WITHIN_LIMIT, || {
            let start = Instant::now();
            let d = open();
            let full = WINDOW as u64;
            let mut window = VecDeque::with_capacity(WINDOW);
            let mut window_start = Instant::now();
            let mut max_held = 0;
            let mut max_submitted = 0;
            for round in 0..ROUNDS {
                assert!(
                    start.elapsed() < ROUNDS_LIMIT,
                    "round {round} started after {ROUNDS_LIMIT:?}"
                );
                if window.is_empty() {
                    let since = window_start.elapsed();
                    if round > 0 && since < WINDOW_GAP {
                        std::thread::sleep(WINDOW_GAP - since);
                    }
                    window_start = Instant::now();
                }
                let buffer = d.allocate(LEN, usage()).expect("allocate");
                assert_eq!(d.arm_gate(), Ok(()));
                let token = submit_clear(&d, &buffer);
                d.free(buffer);
                window.push_back(token);
                let now_held = held(&d);
                let now_submitted = submitted(&d);
                assert!(
                    now_held <= BOUND,
                    "round {round}: pending_release_count={now_held}"
                );
                assert!(
                    now_submitted <= BOUND,
                    "round {round}: submissions={now_submitted}"
                );
                max_held = max_held.max(now_held);
                max_submitted = max_submitted.max(now_submitted);
                if window.len() == WINDOW {
                    let filled = window_start.elapsed();
                    assert!(
                        filled < GATE_EXPIRY / 2,
                        "round {round}: the window filled after {filled:?}"
                    );
                    assert_eq!((now_held, now_submitted), (full, full), "round {round}");
                    open_and_drain(&d, &mut window);
                }
            }
            println!("max_pending_release_count={max_held} max_submissions={max_submitted}");
            assert_eq!((max_held, max_submitted), (full, full));
            assert!(window.is_empty(), "tokens are left in the window");
        });
    }
}
/// 明示の破棄の内部の入口を Vulkan の device で照らす試験。どの試験も `#[ignore]` 付き（TASK-337 のポインタ）。
#[cfg(test)]
mod buffer_destroy_device_tests {
    use super::*;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 試験 1 本の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    const LEN: u64 = 64;

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn alloc(d: &VulkanDevice) -> BufferHandle {
        d.allocate(LEN, usage()).expect("allocate")
    }

    /// 解放を遅らせているバッファの数。
    fn held(d: &VulkanDevice) -> Option<u64> {
        d.pending_release_count()
    }

    /// 再利用の一覧の長さ。
    fn pool_len(d: &VulkanDevice) -> usize {
        d.lock().pool.entries
    }

    /// バッファの表の件数。
    fn table_len(d: &VulkanDevice) -> usize {
        d.lock().map.len()
    }

    /// 表にそのバッファの識別子があるか。
    fn in_table(d: &VulkanDevice, h: &BufferHandle) -> bool {
        d.lock().map.contains_key(&h.__backend_id())
    }

    /// 投入済みの表の件数。
    fn submitted(d: &VulkanDevice) -> usize {
        d.lock_submit().submissions.pending.len()
    }

    /// 同じ欄を持つハンドルの写し。
    fn copy_of(h: &BufferHandle) -> BufferHandle {
        forged(
            h,
            h.__backend_generation(),
            h.__backend_id(),
            h.__backend_device_id(),
        )
    }

    fn forged(h: &BufferHandle, generation: u64, id: u64, device_id: u64) -> BufferHandle {
        BufferHandle::__backend_new(generation, id, device_id, h.size(), h.usage())
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &VulkanDevice, t: &SubmitToken) {
        let start = Instant::now();
        loop {
            let copy =
                SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id());
            match d.poll(copy) {
                CompletionState::Complete => return,
                CompletionState::Pending => {}
                other => panic!("unexpected state: {other:?}"),
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the token did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // MEM-43
    /// 使われていないバッファの破棄は、再利用の一覧に入れず表から外す。`free` は一覧に 1 つ入れる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_an_unused_buffer_releases_it_without_the_reuse_pool() {
        within(|| {
            let d = open();
            let a = alloc(&d);
            d.destroy_buffer(a);
            assert_eq!(held(&d), Some(0));
            assert_eq!(pool_len(&d), 0);
            assert_eq!(table_len(&d), 0);
            let b = alloc(&d);
            d.free(b);
            assert_eq!(held(&d), Some(0));
            assert_eq!(pool_len(&d), 1);
            assert_eq!(table_len(&d), 0);
        });
    }

    // MEM-43
    /// 別の device・表に無い・破棄済み・世代違いのハンドルの破棄は何も変えず、自分のバッファは残って後で破棄できる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_foreign_unknown_or_stale_handles_is_ignored() {
        within(|| {
            let d = open();
            let own = alloc(&d);
            let gone = alloc(&d);
            let gone_copy = copy_of(&gone);
            d.destroy_buffer(gone);
            assert_eq!(table_len(&d), 1);
            let bad = [
                forged(
                    &own,
                    own.__backend_generation(),
                    0,
                    own.__backend_device_id(),
                ),
                forged(
                    &own,
                    own.__backend_generation(),
                    u64::MAX,
                    own.__backend_device_id(),
                ),
                gone_copy,
                forged(
                    &own,
                    own.__backend_generation() + 1,
                    own.__backend_id(),
                    own.__backend_device_id(),
                ),
                forged(
                    &own,
                    own.__backend_generation(),
                    own.__backend_id(),
                    own.__backend_device_id() ^ u64::MAX,
                ),
            ];
            for h in bad {
                d.destroy_buffer(h);
                assert!(in_table(&d, &own));
                assert_eq!(table_len(&d), 1);
                assert_eq!(held(&d), Some(0));
                assert_eq!(pool_len(&d), 0);
            }
            assert_eq!(d.upload(&own, 0, &[0x5A; LEN as usize]), Ok(()));

            let a = open();
            let b = open();
            let on_a = alloc(&a);
            let on_b = alloc(&b);
            assert_eq!(on_a.__backend_id(), on_b.__backend_id());
            b.destroy_buffer(copy_of(&on_a));
            assert!(in_table(&b, &on_b));
            assert!(in_table(&a, &on_a));

            d.destroy_buffer(own);
            assert_eq!(table_len(&d), 0);
        });
    }

    // MEM-43
    /// 破棄したバッファを使う新しい記録と、破棄の前に記録したコピーを含む投入は `InvalidArgument` で、投入済みの表は増えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_destroyed_buffer_is_rejected_by_later_records_and_submissions() {
        within(|| {
            let d = open();
            let invalid = |m: &str| Err(ContractError::InvalidArgument(m.into()));
            let src = alloc(&d);
            let dst = alloc(&d);
            let src_copy = copy_of(&src);
            d.destroy_buffer(src);
            let mut enc = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut enc, &src_copy, 0, &dst, 0, 16),
                invalid("unknown buffer handle")
            );

            let before = d.submit(d.create_encoder(), &[]).expect("submit");
            poll_until_complete(&d, &before);
            let count = submitted(&d);
            let src2 = alloc(&d);
            let mut enc = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut enc, &src2, 0, &dst, 0, 16),
                Ok(())
            );
            d.destroy_buffer(src2);
            assert_eq!(
                d.submit(enc, &[]).map(|_| ()),
                invalid("a copied or cleared buffer was freed before submit")
            );
            assert_eq!(submitted(&d), count);
            let after = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(after.sequence, before.sequence + 1);
            poll_until_complete(&d, &after);
        });
    }

    // MEM-43
    /// 模擬のロストの後の破棄は panic せず、バッファは表から 1 回だけ外れる。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_after_a_simulated_loss_removes_the_buffer_once() {
        within(|| {
            let d = open();
            let h = alloc(&d);
            let again = copy_of(&h);
            assert_eq!(table_len(&d), 1);
            assert_eq!(
                inject(
                    d.fault_hooks(),
                    HookFault::DeviceLost(DeviceLostReason::Unknown)
                ),
                Ok(())
            );
            d.destroy_buffer(h);
            assert_eq!(table_len(&d), 0);
            d.destroy_buffer(again);
            assert_eq!(table_len(&d), 0);
            assert_eq!(pool_len(&d), 0);
        });
    }

    /// 手放しを native の資源として行った回数。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    fn destroy_calls(d: &VulkanDevice) -> u64 {
        d.native_destroy_calls.load(Ordering::SeqCst)
    }

    /// 0 でない並び。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    fn pattern() -> Vec<u8> {
        (0..LEN).map(|i| i as u8 ^ 0xA5).collect()
    }

    /// 10 秒の期限つきで待ち、`Ok` を求める。待った後に回収の点を 1 回通る。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    fn wait_ok(d: &VulkanDevice, t: SubmitToken) {
        assert_eq!(d.wait_blocking(t, Some(Duration::from_secs(10))), Ok(()));
    }

    /// 門を張って `buffers` 全体の 0 埋めを 1 回の投入で記録する。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    fn gated_clear(d: &VulkanDevice, buffers: &[&BufferHandle]) -> SubmitToken {
        let mut enc = d.create_encoder();
        for b in buffers {
            assert_eq!(d.clear_buffer(&mut enc, b, 0, LEN), Ok(()));
        }
        assert_eq!(d.arm_gate(), Ok(()));
        d.submit(enc, &[]).expect("submit")
    }

    /// 門を張らずに `buffers` 全体の 0 埋めを投入して完了まで待つ。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    fn plain_clear_and_wait(d: &VulkanDevice, buffers: &[&BufferHandle]) {
        let mut enc = d.create_encoder();
        for b in buffers {
            assert_eq!(d.clear_buffer(&mut enc, b, 0, LEN), Ok(()));
        }
        let t = d.submit(enc, &[]).expect("submit");
        wait_ok(d, t);
    }

    // MEM-43
    /// 門で止めたコピーの元の破棄は、完了の前は手放さず、完了の後の回収の点で 1 回手放す。コピー先の内容は変わらない。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_a_source_of_a_gated_copy_waits_for_completion_and_keeps_the_copy() {
        within(|| {
            let d = open();
            let src = alloc(&d);
            let dst = alloc(&d);
            assert_eq!(d.upload(&src, 0, &pattern()), Ok(()));
            let mut enc = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN),
                Ok(())
            );
            let start = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(enc, &[]).expect("submit");
            d.destroy_buffer(src);
            assert_eq!(held(&d), Some(1));
            assert_eq!(submitted(&d), 1);
            assert_eq!(d.poll(token), CompletionState::Pending);
            assert_eq!(destroy_calls(&d), 0);
            assert_eq!(pool_len(&d), 0);
            assert!(start.elapsed() < GATE_EXPIRY / 2, "the gate expired");
            assert_eq!(d.open_gate(), Ok(()));
            assert_eq!(held(&d), Some(1));
            assert_eq!(destroy_calls(&d), 0);
            wait_ok(&d, token);
            assert_eq!(held(&d), Some(0));
            assert_eq!(submitted(&d), 0);
            assert_eq!(destroy_calls(&d), 1);
            assert_eq!(pool_len(&d), 0);
            assert_eq!(d.download_blocking(&dst, 0, LEN), Ok(pattern()));
        });
    }

    // MEM-43
    /// 期限つきの待ちが `Timeout` を返した後も手放さず、門を開けて完了を待った後に手放す。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn destroying_a_buffer_keeps_it_while_a_timed_wait_returns_timeout() {
        within(|| {
            let d = open();
            let a = alloc(&d);
            let start = Instant::now();
            let token = gated_clear(&d, &[&a]);
            d.destroy_buffer(a);
            assert_eq!(
                d.wait_blocking(token, Some(Duration::from_millis(20))),
                Err(ContractError::Timeout)
            );
            assert_eq!(held(&d), Some(1));
            assert_eq!(destroy_calls(&d), 0);
            assert_eq!(submitted(&d), 1);
            assert_eq!(d.poll(token), CompletionState::Pending);
            assert!(start.elapsed() < GATE_EXPIRY / 2, "the gate expired");
            assert_eq!(d.open_gate(), Ok(()));
            wait_ok(&d, token);
            assert_eq!(held(&d), Some(0));
            assert_eq!(destroy_calls(&d), 1);
            assert_eq!(submitted(&d), 0);
        });
    }

    // MEM-43
    /// `free` は再利用の一覧の長さを 1 増やし、破棄は増やさず手放す。使用中に呼んだ場合も、完了の後に同じ差が出る。
    #[cfg(all(feature = "fault-injection", feature = "native-blocking-wait"))]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn free_returns_a_used_buffer_to_the_reuse_pool_but_destroy_does_not() {
        within(|| {
            let d = open();
            let a = alloc(&d);
            let b = alloc(&d);
            let c = alloc(&d);
            let e = alloc(&d);
            plain_clear_and_wait(&d, &[&a, &b]);
            d.free(a);
            assert_eq!(pool_len(&d), 1);
            assert_eq!(destroy_calls(&d), 0);
            assert_eq!(held(&d), Some(0));
            d.destroy_buffer(b);
            assert_eq!(pool_len(&d), 1);
            assert_eq!(destroy_calls(&d), 1);
            assert_eq!(held(&d), Some(0));

            let start = Instant::now();
            let token = gated_clear(&d, &[&c, &e]);
            d.free(c);
            d.destroy_buffer(e);
            assert_eq!(held(&d), Some(2));
            assert_eq!(pool_len(&d), 1);
            assert_eq!(destroy_calls(&d), 1);
            assert!(start.elapsed() < GATE_EXPIRY / 2, "the gate expired");
            assert_eq!(d.open_gate(), Ok(()));
            wait_ok(&d, token);
            assert_eq!(held(&d), Some(0));
            assert_eq!(pool_len(&d), 2);
            assert_eq!(destroy_calls(&d), 2);
        });
    }
}
#[cfg(test)]
mod on_complete_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// 偽の資源は分類の値そのもの。
    type Fake = GroupState;

    fn classify(group: &Fake) -> GroupState {
        *group
    }

    /// 通し番号 1 を終わっていない投入として払い出した表。
    fn pending_table() -> Submissions<Fake> {
        let mut subs = Submissions::<Fake>::new();
        subs.issue(|| Ok(GroupState::Pending)).unwrap();
        subs
    }

    /// 渡された状態の列を残す通知先。
    fn recorder() -> (Arc<Mutex<Vec<CompletionState>>>, CompletionCallback) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        (
            seen,
            Box::new(move |state| sink.lock().unwrap().push(state)),
        )
    }

    fn register(
        subs: &Submissions<Fake>,
        regs: &mut Registrations,
        sequence: u64,
        generation: u64,
        callback: CompletionCallback,
    ) -> Option<(CompletionCallback, CompletionState)> {
        register_or_settle(
            subs, regs, true, false, generation, sequence, callback, classify,
        )
    }

    fn deliver(ready: Vec<Ready>, generation: u64) {
        assert!(run_callbacks(ready, || generation).is_none());
    }

    #[test]
    fn a_terminal_registration_is_returned_at_once_and_not_stored() {
        let mut subs = Submissions::<Fake>::new();
        subs.issue(|| Ok(GroupState::Completed)).unwrap();
        subs.issue(|| Ok(GroupState::Failed)).unwrap();
        subs.issue(|| Ok(GroupState::Pending)).unwrap();
        subs.reclaim(classify, |_| {}, || false);
        subs.wait_failures.insert(
            3,
            ContractError::BackendFailure {
                op: "wait_blocking",
                backend: BACKEND,
                detail: String::new(),
            },
        );
        let cases = [
            (1, CompletionState::Complete),
            (2, CompletionState::Lost),
            (3, CompletionState::Lost),
            (0, CompletionState::Lost),
            (9, CompletionState::Lost),
        ];
        for (sequence, expected) in cases {
            let mut regs = Registrations::default();
            let (_seen, callback) = recorder();
            let (_, state) = register(&subs, &mut regs, sequence, 1, callback).unwrap();
            assert_eq!(state, expected, "sequence {sequence}");
            assert!(regs.0.is_empty());
        }
        for (owner_ok, lost) in [(false, false), (true, true)] {
            let mut regs = Registrations::default();
            let (_seen, callback) = recorder();
            let (_, state) =
                register_or_settle(&subs, &mut regs, owner_ok, lost, 1, 1, callback, classify)
                    .unwrap();
            assert_eq!(state, CompletionState::Lost);
            assert!(regs.0.is_empty());
        }
    }

    #[test]
    fn a_pending_registration_is_stored_and_called_once_by_the_drive() {
        let mut subs = pending_table();
        let mut regs = Registrations::default();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        assert_eq!(regs.0.len(), 1);
        // 終わらないままの駆動では呼ばれず、`Pending` は渡さない。
        assert!(take_ready(&subs, &mut regs, 1, classify).is_empty());
        assert_eq!(regs.0.len(), 1);
        subs.pending.insert(1, GroupState::Completed);
        deliver(take_ready(&subs, &mut regs, 1, classify), 1);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Complete]);
        // 2 回目の駆動では増えない。
        deliver(take_ready(&subs, &mut regs, 1, classify), 1);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_terminal_answer_is_followed_by_the_registration_in_the_same_observation() {
        let mut subs = pending_table();
        let mut regs = Registrations::default();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        subs.pending.insert(1, GroupState::Completed);
        // `poll` と同じ順: 答えを観測し、その後に終端の登録を外す。
        let answer = subs.state_of(1, classify);
        let ready = take_ready(&subs, &mut regs, 1, classify);
        assert_eq!(answer, CompletionState::Complete);
        assert_eq!(ready.len(), 1);
        deliver(ready, 1);
        assert_eq!(*seen.lock().unwrap(), vec![answer]);
        assert!(regs.0.is_empty());
    }

    #[test]
    fn a_stale_sweep_calls_lost_once() {
        let subs = pending_table();
        let mut regs = Registrations::default();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        assert!(take_stale(&mut regs, 1).is_empty());
        deliver(take_stale(&mut regs, 2), 2);
        deliver(take_stale(&mut regs, 2), 2);
        deliver(take_ready(&subs, &mut regs, 2, classify), 2);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
    }

    #[test]
    fn a_drive_after_a_generation_change_gives_lost() {
        let mut subs = pending_table();
        let mut regs = Registrations::default();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        subs.pending.insert(1, GroupState::Completed);
        deliver(take_ready(&subs, &mut regs, 2, classify), 2);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
    }

    #[test]
    fn the_rest_are_called_when_one_panics_and_the_first_panic_is_returned() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut ready: Vec<Ready> = Vec::new();
        for index in 0..3_u32 {
            let calls = Arc::clone(&calls);
            let callback: CompletionCallback = Box::new(move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                if index < 2 {
                    std::panic::panic_any(index);
                }
            });
            ready.push((callback, 1, CompletionState::Complete));
        }
        let payload = run_callbacks(ready, || 1).expect("a panic is returned");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(*payload.downcast::<u32>().unwrap(), 0);
    }

    #[test]
    fn callbacks_run_after_the_lock_is_released() {
        let table = Arc::new(Mutex::new(Registrations::default()));
        let observed = Arc::new(Mutex::new(None));
        let (probe_table, probe_slot) = (Arc::clone(&table), Arc::clone(&observed));
        let callback: CompletionCallback = Box::new(move |_| {
            *probe_slot.lock().unwrap() = Some(probe_table.try_lock().is_ok());
        });
        let mut taken = Some(callback);
        let panic = drive_locked(
            &table,
            |_| vec![(taken.take().unwrap(), 1, CompletionState::Complete)],
            || 1,
        );
        assert!(panic.is_none());
        assert_eq!(*observed.lock().unwrap(), Some(true));
    }

    #[test]
    fn a_panicking_lost_notice_still_sweeps_and_resumes_its_panic() {
        let lost = LostState::default();
        lost.set_callback(Box::new(|_| std::panic::panic_any("notice")));
        let table = Mutex::new(Registrations::default());
        let subs = pending_table();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut table.lock().unwrap(), 1, 1, callback).is_none());
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(2);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _sweep = OnReturn(|| {
                drive_locked(
                    &table,
                    |regs| take_stale(regs, generation.load(Ordering::Acquire)),
                    || generation.load(Ordering::Acquire),
                )
            });
            let _ = lost.lose(DeviceLostReason::Unknown, &generation, &source);
        }));
        let payload = outcome.expect_err("the notice panic continues");
        assert_eq!(*payload.downcast::<&str>().unwrap(), "notice");
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
        assert!(table.lock().is_ok());
    }

    #[test]
    fn a_late_panic_is_dropped_while_another_panic_unwinds() {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _drive = OnReturn(|| Some(Box::new("late") as PanicPayload));
            std::panic::panic_any("first");
        }));
        assert_eq!(*outcome.unwrap_err().downcast::<&str>().unwrap(), "first");
    }

    #[test]
    fn drop_gives_lost_to_pending_and_to_everything_when_unsettled() {
        for settled in [true, false] {
            let mut subs = Submissions::<Fake>::new();
            subs.issue(|| Ok(GroupState::Pending)).unwrap();
            subs.issue(|| Ok(GroupState::Completed)).unwrap();
            let mut regs = Registrations::default();
            let (seen, first) = recorder();
            let (seen_done, second) = recorder();
            assert!(register(&subs, &mut regs, 1, 1, first).is_none());
            assert!(register(&subs, &mut regs, 2, 1, second).is_some());
            let ready = take_remaining(&subs, &mut regs, settled, 1, classify);
            assert!(regs.0.is_empty());
            deliver(ready, 1);
            assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
            assert!(seen_done.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn drop_gives_lost_to_completed_registrations_when_loss_was_observed() {
        for lost in [false, true] {
            let mut subs = pending_table();
            let mut regs = Registrations::default();
            let (seen, callback) = recorder();
            assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
            subs.pending.insert(1, GroupState::Completed);
            let ready = take_remaining(&subs, &mut regs, true, 1, classify);
            deliver(demote_if_lost(ready, lost), 1);
            let expected = if lost {
                CompletionState::Lost
            } else {
                CompletionState::Complete
            };
            assert_eq!(*seen.lock().unwrap(), vec![expected]);
        }
    }

    #[test]
    fn settled_drop_passes_completed_registrations_their_value() {
        let mut subs = pending_table();
        let mut regs = Registrations::default();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        subs.pending.insert(1, GroupState::Completed);
        deliver(take_remaining(&subs, &mut regs, true, 1, classify), 1);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Complete]);
        let mut subs = pending_table();
        let (seen, callback) = recorder();
        assert!(register(&subs, &mut regs, 1, 1, callback).is_none());
        subs.pending.insert(1, GroupState::Pending);
        deliver(take_remaining(&subs, &mut regs, true, 1, classify), 1);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
    }

    #[test]
    fn the_vulkan_device_takes_a_validation_callback() {
        fn takes<T: ValidationIntake>() {}
        takes::<VulkanDevice>();
    }
}
/// Vulkan の device に触る、`on_complete` と検証の報告の受け口の試験（TASK-601 のポインタ）。
#[cfg(test)]
mod on_complete_device_tests {
    use super::*;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    const LEN: u64 = 16;

    /// 受けた状態と呼ばれたスレッドの記録。
    type Seen = Arc<Mutex<Vec<(CompletionState, ThreadId)>>>;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// 空の記録先を投入して印を返す。
    fn submit_empty(d: &VulkanDevice) -> SubmitToken {
        d.submit(d.create_encoder(), &[]).expect("submit")
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &VulkanDevice, t: &SubmitToken) {
        let start = Instant::now();
        loop {
            match d.poll(copy_of(t)) {
                CompletionState::Complete => return,
                CompletionState::Pending => {}
                other => panic!("unexpected state: {other:?}"),
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the token did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// 受けた状態と呼ばれたスレッドを積む callback と、その記録を返す。
    fn recorder() -> (Seen, Box<dyn FnOnce(CompletionState) + Send>) {
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        let callback = Box::new(move |state| {
            s.lock().unwrap().push((state, std::thread::current().id()));
        });
        (seen, callback)
    }

    /// 通常の操作では、登録した検証の報告の関数は呼ばれない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_validation_callback_is_not_called_by_normal_operations() {
        let d = open();
        let mut counts: Vec<Arc<AtomicU64>> = Vec::new();
        for _ in 0..2 {
            let count = Arc::new(AtomicU64::new(0));
            counts.push(Arc::clone(&count));
            let c = Arc::clone(&count);
            let callback: ValidationCallback = Box::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            });
            ValidationIntake::set_validation_callback(&d, callback);
            let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
            let h = d.allocate(LEN, usage).expect("allocate");
            d.upload(&h, 0, &[0u8; LEN as usize]).expect("upload");
            let t = submit_empty(&d);
            poll_until_complete(&d, &t);
            let (_seen, cb) = recorder();
            d.on_complete(copy_of(&t), cb);
            d.free(h);
            for c in &counts {
                assert_eq!(c.load(Ordering::SeqCst), 0);
            }
            assert_eq!(d.validation.delivered_count(), 0);
            assert_eq!(d.validation.undelivered_count(), 0);
        }
    }

    /// 登録を残したまま device を破棄すると、登録は `Pending` でなく 1 回だけ、破棄したスレッドで呼ばれる。
    #[test]
    #[cfg(feature = "fault-injection")]
    #[ignore = "requires a Vulkan device"]
    fn a_registration_left_at_drop_is_called_once_by_the_dropping_thread() {
        let d = open();
        assert_eq!(FaultHooks::arm_gate(&d), Ok(()));
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let src = d.allocate(LEN, usage).expect("allocate");
        let dst = d.allocate(LEN, usage).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN),
            Ok(())
        );
        let t = d.submit(enc, &[]).expect("submit");
        let (seen, cb) = recorder();
        d.on_complete(copy_of(&t), cb);
        assert!(seen.lock().unwrap().is_empty());
        assert_eq!(d.lock_submit().registrations.0.len(), 1);
        drop(d);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_ne!(seen[0].0, CompletionState::Pending);
        assert_eq!(seen[0].1, std::thread::current().id());
    }
}

/// dispatch の記録と投入の計画を、device に触らずに確かめる試験。
#[cfg(test)]
mod dispatch_plan_tests {
    use ash::vk::Handle;

    use super::*;

    fn recorded(buffer_id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id,
            generation: 1,
        }
    }

    /// 束縛が `(slot, バッファ, offset)` の dispatch。
    fn dispatch_of(
        pipeline: compute::RunKey,
        buffers: &[(u32, u64, u64)],
    ) -> dispatch::DispatchRecord {
        dispatch::DispatchRecord {
            pipeline,
            buffers: buffers
                .iter()
                .map(|&(slot, id, offset)| (slot, recorded(id), offset))
                .collect(),
            constants: dispatch::DispatchConstants {
                bytes: [0; 128],
                len: 0,
            },
            dims: [2, 3, 4],
            narrowed: Vec::new(),
        }
    }

    fn key() -> compute::RunKey {
        let [key] = compute::run_keys();
        key
    }

    fn bound(buffers: &[(u32, u64, u64)]) -> TransferRecord {
        TransferRecord::Dispatch(dispatch_of(key(), buffers))
    }

    fn copy(src: u64, dst: u64) -> TransferRecord {
        TransferRecord::Copy {
            src: recorded(src),
            src_offset: 0,
            dst: recorded(dst),
            dst_offset: 0,
            size: 4,
        }
    }

    /// 識別子 1・2・3 が世代 1 で表にあり、長さは 16。
    fn table(id: u64) -> Option<(u64, u64)> {
        (1..=3).contains(&id).then_some((1, 16))
    }

    fn invalid(message: &str) -> ContractError {
        ContractError::InvalidArgument(message.into())
    }

    // COMP-39
    #[test]
    fn a_freed_buffer_is_reported_by_the_first_record_that_uses_it() {
        let copied = invalid("a copied or cleared buffer was freed before submit");
        let slot = |n: u32| {
            invalid(&format!(
                "a bound buffer was freed before submit (binding slot {n})"
            ))
        };
        let plan = |groups: &[Vec<TransferRecord>]| plan_transfers(groups, table, 1).map(|_| ());
        assert_eq!(
            plan(&[vec![bound(&[(0, 9, 0)])], vec![copy(9, 1)]]),
            Err(slot(0))
        );
        assert_eq!(
            plan(&[vec![copy(9, 1)], vec![bound(&[(0, 9, 0)])]]),
            Err(copied)
        );
        assert_eq!(
            plan(&[vec![copy(1, 2), bound(&[(0, 1, 0), (3, 9, 0)])]]),
            Err(slot(3))
        );
        let reissued = |id: u64| table(id).map(|(_, len)| (2, len));
        assert_eq!(
            plan_transfers(&[vec![bound(&[(5, 1, 0)])]], reissued, 1).map(|_| ()),
            Err(slot(5))
        );
        // 解放済みの照らしは、前の記録の範囲の照らしより先。
        let wide = TransferRecord::Clear {
            buffer: recorded(1),
            offset: 8,
            size: 16,
        };
        assert_eq!(plan(&[vec![wide, bound(&[(0, 9, 0)])]]), Err(slot(0)));
    }

    #[test]
    fn dispatch_offsets_are_rechecked_and_the_target_is_left_unset() {
        let outside = invalid("recorded transfer range exceeds the buffer");
        for offset in [16, 17, u64::MAX] {
            let groups = [vec![bound(&[(0, 1, offset)])]];
            assert_eq!(
                plan_transfers(&groups, table, 1).map(|_| ()),
                Err(outside.clone())
            );
        }
        let groups = [vec![bound(&[(0, 1, 15), (1, 2, 0)])]];
        let jobs = plan_transfers(&groups, table, 1).expect("plan");
        assert!(matches!(
            jobs[0][..],
            [TransferJob::Dispatch { target: None, .. }]
        ));
        assert_eq!(jobs[0][0].buffer_ids(), [1, 2]);
    }

    #[test]
    fn dispatch_jobs_get_a_transfer_barrier_and_need_a_target() {
        let record = dispatch_of(key(), &[(0, 1, 0)]);
        let target = dispatch::DispatchTarget {
            pipeline: vk::Pipeline::from_raw(1),
            layout: vk::PipelineLayout::from_raw(2),
            set: vk::DescriptorSet::from_raw(3),
        };
        let pool = vk::QueryPool::from_raw(4);
        let copy = TransferJob::Copy {
            src: 1,
            src_offset: 0,
            dst: 2,
            dst_offset: 0,
            size: 4,
        };
        let bound = TransferJob::Dispatch {
            record: &record,
            target: Some(target),
        };
        let resolve = TransferJob::Resolve {
            query_set: 1,
            first: 0,
            count: 1,
            dst: 2,
            dst_offset: 0,
        };
        let command = TransferCommand::Dispatch {
            target,
            constants: record.constants,
            dims: [2, 3, 4],
        };
        assert_eq!(
            command_plan(&[copy, bound, bound, resolve, bound], Some, |_| Some(pool)),
            Ok(vec![
                TransferCommand::TransferBarrier,
                TransferCommand::Copy {
                    src: 1,
                    src_offset: 0,
                    dst: 2,
                    dst_offset: 0,
                    size: 4,
                },
                TransferCommand::TransferBarrier,
                command,
                TransferCommand::TransferBarrier,
                command,
                TransferCommand::ResolveBarrier,
                TransferCommand::CopyQueryResults {
                    pool,
                    first: 0,
                    count: 1,
                    dst: 2,
                    dst_offset: 0,
                },
                TransferCommand::TransferBarrier,
                command,
                TransferCommand::HostBarrier,
            ])
        );
        let unset = TransferJob::Dispatch {
            record: &record,
            target: None,
        };
        assert_eq!(
            command_plan(&[unset], Some, |_| None),
            Err(ContractError::BackendFailure {
                op: "submit",
                backend: BackendKind::Vulkan,
                detail: "dispatch target is not resolved".into(),
            })
        );
    }

    #[test]
    fn dispatch_bindings_count_as_uses_of_an_unconfirmed_destination() {
        let mut ledger = ResolveLedger::new();
        ledger.register_resolve(2, 1);
        let used = [vec![bound(&[(0, 1, 0), (1, 2, 0)])]];
        assert!(query::check_submission_resolves(&used, &ledger).is_err());
        let unused = [vec![bound(&[(0, 1, 0)])]];
        assert_eq!(
            query::check_submission_resolves(&unused, &ledger),
            Ok(Vec::new())
        );
    }

    // BIND-32
    #[test]
    fn set_limit_counts_every_open_encoder_and_reclaims_only_when_full() {
        let open = OpenEncoders::default();
        for id in [1, 2] {
            open.open(id);
        }
        let [key, other] = compute::run_keys();
        let record = |encoder: u64, pipeline: compute::RunKey| {
            let record = TransferRecord::Dispatch(dispatch_of(pipeline, &[]));
            assert_eq!(open.record(encoder, record), Ok(()));
        };
        // `state` は（終わっていない投入のセットの数, 回収の回数）。回収は `freed` 個を空ける。
        let check = |in_flight: usize, freed: usize| {
            let mut state = (in_flight, 0);
            let result = check_set_limit(
                &mut state,
                |state| open.dispatch_count(key).saturating_add(state.0),
                |state| {
                    state.0 = state.0.saturating_sub(freed);
                    state.1 += 1;
                },
            );
            (result, state.1)
        };
        let full = Err(ContractError::CapacityExceeded {
            op: "dispatch_ex",
            backend: BackendKind::Vulkan,
            capacity: 4,
        });
        for encoder in [1, 1, 2] {
            record(encoder, key);
        }
        record(2, other);
        assert_eq!(check(0, 0), (Ok(()), 0));
        assert_eq!(check(1, 0), (full.clone(), 1));
        assert_eq!(check(1, 1), (Ok(()), 1));
        record(2, key);
        assert_eq!(check(0, 0), (full.clone(), 1));
        assert_eq!(check(usize::MAX, 0), (full, 1));
        __BackendSharedEncoderCloser::close(&open, 2);
        assert_eq!(check(0, 0), (Ok(()), 0));
    }
}

#[cfg(test)]
mod workgroup_limit_tests {
    //! 1 組のスレッドの上限の 4 つの写しと答え（TASK-1260）。device は要らない。

    use super::*;
    use fandhe_silicon_core::value_key::{
        LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, LIMIT_VALUE_KEYS,
    };

    #[test]
    fn four_keys_answer_and_the_rest_do_not() {
        let limits = WorkgroupLimits {
            invocations: 1024,
            size: [512, 256, 64],
        };
        let expected = [
            (LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, 1024),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X, 512),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, 256),
            (LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, 64),
        ];
        for (key, value) in expected {
            let answer = workgroup_limit_of(&limits, key).expect("answered key");
            assert_eq!(answer.value(), Some(LimitValue::Integer(value)), "{key:?}");
            let query = answer.query();
            assert_eq!(query.level, CapabilityLevel::S2, "{key:?}");
            assert_eq!(query.evidence, Some(CapabilityEvidence::RuntimeApi));
            assert_eq!(query.unsupported_reason, None, "{key:?}");
        }
        let rest: Vec<_> = LIMIT_VALUE_KEYS
            .iter()
            .filter(|k| expected.iter().all(|(key, _)| key != *k))
            .collect();
        assert_eq!(rest.len(), 53);
        for &key in rest {
            assert!(workgroup_limit_of(&limits, key).is_none(), "{key:?}");
        }
    }

    #[test]
    fn a_zero_is_device_unavailable() {
        let physical = |invocations, size| vk::PhysicalDeviceLimits {
            max_compute_work_group_invocations: invocations,
            max_compute_work_group_size: size,
            ..Default::default()
        };
        assert_eq!(
            workgroup_limits(&physical(1024, [512, 256, 64])),
            Ok(WorkgroupLimits {
                invocations: 1024,
                size: [512, 256, 64],
            })
        );
        for (invocations, size, name) in [
            (0, [512, 256, 64], "maxComputeWorkGroupInvocations"),
            (1024, [0, 256, 64], "maxComputeWorkGroupSize[0]"),
            (1024, [512, 0, 64], "maxComputeWorkGroupSize[1]"),
            (1024, [512, 256, 0], "maxComputeWorkGroupSize[2]"),
        ] {
            match workgroup_limits(&physical(invocations, size)) {
                Err(ContractError::DeviceUnavailable(message)) => {
                    assert!(message.contains(name), "{message}")
                }
                other => panic!("{name}: {other:?}"),
            }
        }
    }
}
