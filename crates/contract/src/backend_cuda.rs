//! CUDA の背後実装（下-1）。`backend-cuda` feature で有効になる。
//!
//! この背後実装の `unsafe` / FFI はこのモジュールに閉じ込め、外へは safe な API だけを出す。
//! ドライバは `cudarc` 経由で実行時に動的に読み込み、`CudaDeviceProvider::request` が device の
//! 取得・診断・確保を担う `CudaDevice`（非公開）を返す。`cudarc` の型は公開 API に出さない。
//! wasm32 ではコンパイル対象から外す（`lib.rs` の `cfg`）。
//!
//! spec との対応: TASK-5（ポインタ表記）。
//!
//! `CudaDeviceProvider` は CUDA の `DeviceProvider` の入口で、device を作る前に要求を検査し、
//! 通れば device を作る（TASK-160 のポインタ）。
//!
//! `CudaDevice` は `ComputeOps` を実装し、パイプラインの生成の口 `create_pipeline` を持つ
//! （TASK-803 のポインタ）。
//!
//! 公開の `Device` からは `compute()` でこの実装へ届く（TASK-166 のポインタ）。
//!
//! `CommandQueue` の実装は投入の窓口で、記録先の開いている集合と投入済みの表を持つ（TASK-604 のポインタ）。
//!
//! `free` したバッファは stream にゼロ化を積んでから再利用の一覧の待つ側に入り、`allocate` の入口で
//! 完了を確かめたものだけが、同じ長さ・同じ用途の確保に再利用される（TASK-340 のポインタ）。
//! 一覧の上限は件数と大きさの合計で、入れられないバッファは解放する。新規の確保は全バイトを 0 にし終えてから返す。
//! `copy_buffer_to_buffer`・`clear_buffer` は記録の時点に照らして記録先に積み、投入（`submit`・`submit_many`）が
//! 記録の順に stream へ積んでから event を記録する。投入はコピー・クリア・dispatch の束縛の各バッファに最後に使った投入の番号を付け、
//! その投入の完了を確かめられていない間の `free` は解放を保留し、`submit`・`submit_many`・`poll`・`allocate`・
//! `wait_blocking`（feature `native-blocking-wait` の下）の中で投入済みの表から外れて完了を確かめられたものを
//! 再利用の一覧へ回す。確かめられなかった投入（問い合わせの失敗・待ちの失敗）のバッファは device の破棄まで保留する
//! （TASK-624・TASK-606）。
//!
//! 表と一覧から外したバッファを GPU に返すのは `CudaDevice::release_slice` だけ（device の破棄は別）。memory pool を持つ device では
//! 同じ stream に解放を積む。持たない device では stream の同期の成功を確かめてから解放し、確かめられなければ解放せずに手放す
//! （TASK-340・TASK-346）。
//!
//! `query`・`query_ex` は、`request` の時点で捕捉した compute capability とホストメモリのマップの可否の属性と、
//! 能力の表から答える（TASK-175）。
//!
//! 能力の表の外部メモリの 3 機能（`FEATURE_VULKAN_EXTERNAL_MEMORY_FD`・`FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32`・
//! `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF`）の行は、捕捉した値を読まずに `Unsupported`・`NoApi`・根拠なしを返す（TASK-1227）。
//! 表示の時刻の `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` の行も捕捉した値を読まず、理由に、同じ GPU の Vulkan の
//! 背後実装が受け持つことを表す値（`ProvidedBySameGpu`）を返す（TASK-1227）。
//! ポリゴンの線・点の塗り・保守的ラスタライズ・深度クリップの制御・2 つ目の出力のブレンドの 5 機能の行も同じ値を返す（TASK-1193）。
//!
//! 表示先の鍵 `FEATURE_SURFACE` は、捕捉した値を読まずに `Unsupported`・同じ GPU の Vulkan の背後実装が受け持つことを表す値
//! （`ProvidedBySameGpu`）・根拠なしを返す（TASK-203。説明は `docs/cuda-surface-query.md`）。
//!
//! 能力の表の `FEATURE_IMMEDIATES` の行は、実行時の問合せではなく資料を根拠にし、compute capability が 7.5 以上なら
//! `S1`・`StaticVendorTable` を返す。資料を根拠にする行は資料の名前・版・節を持ち、どれかが空ならコンパイルできない（TASK-146）。
//!
//! `ext-interop` のビルドでは device の作成で UUID を 1 回読み、`physical_gpu_id` が返す（TASK-197）。
//!
//! `CudaDevice` は検証の報告の受け口の登録を受け付けて保持し、報告は出さない（TASK-607）。
//!
//! device の世代は書き換えられる値で、照合と払い出しは今の値を読む。`free` は表の項目を払い出したときの世代で照らし、
//! 完了の callback の登録は登録した印の世代を持つ（TASK-2934）。
//!
//! feature `fault-injection` のビルドでは `FaultHooks::simulate_device_lost` が模擬のロストを起こし、`DeviceLostNotify` で
//! 登録したコールバックを 1 回呼び、その後に登録の世代が古い完了の callback を `Lost` で 1 回ずつ呼ぶ（TASK-2934）。
//!
//! `CudaDevice` は `Device::destroy` を上書きし、登録済みの完了の callback を `Lost` で呼び切ってから stream を同期し、
//! `fault-injection` のビルドではロストの通知を `Destroyed` で 1 回呼んでから解放する（TASK-191）。
//!
//! `textures()` はテクスチャの作成と破棄の口を返し、作成の鍵 `API_DEVICE_CREATE_TEXTURE` に値を返す
//! （子 module `texture`。TASK-409 のポインタ。説明は `docs/cuda-texture-create.md`）。
//!
//! `upload` は確保のときの用途に `UPLOAD` が無ければ、`download_blocking`・`download_async` は `DOWNLOAD` が無ければ、
//! 範囲を見ずに `InvalidArgument` で拒み、下位の API を呼ばない。照らす順は別の device、世代、表に無いハンドル、用途、範囲で、
//! 判定には表に記録した用途を使いハンドルの申告は使わない（TASK-342）。
//!
//! `upload` は入力を `UPLOAD_CHUNK_BYTES` ごとに自前のメモリへ写してから転送し、呼ぶ側の借用を下位の API に渡さない。
//! `upload`・`download_blocking`・`download_async` は、転送を積む呼び出しかその後の同期が失敗または panic したら、
//! 前の失敗の記録を取り出してからもう 1 度同期し、最初の失敗を返す。それも失敗したときは、転送が触りうる自前のメモリを
//! 解放しない（TASK-342）。
//!
//! `download_async` は待たずに戻る。最後に使った投入が未完了なら登録し、`submit`・`submit_many`・`poll`・`on_complete`・
//! `allocate`・`wait_blocking` の中で投入の終端が分かった時に、呼んだスレッドが配達する（TASK-344）。
//! 待つ投入が無ければ別の stream に転送を積んで戻り、完了は同じ駆動の点が問い合わせて配達する。範囲が空ならその場で空の成功を
//! 1 回配達する。`wait_blocking` は期限なしのときだけ積んだ転送の完了を待ち、期限つきは完了したものだけを配る。
//! ロストと破棄は、登録した読み戻しと積んだ転送の callback を `DeviceLost` で 1 回ずつ配達し、バッファの印を外す。
//! `download_blocking` は検査と印を表の錠の中で済ませ、錠を放してから転送と同期を行う。読み戻しが領域を持つ間の `free` は保留に回る。
//!
//! `fault-injection` のビルドでは `arm_gate` が門を仕込み、次に成功する投入の event の前に stream へ門を待つ host の関数を積む。
//! `open_gate` が門を開け、門の待ちには上限があって、過ぎると門は開かずに stream が先へ進む。
//! `Drop`・`Device::destroy` は同期の前に門を開ける（TASK-345）。
//!
//! `pending_release_count` は `free` が解放を保留しているバッファの数を返し、読むだけで回収はしない（TASK-345）。
//!
//! feature `native-blocking-wait` のビルドの `wait_blocking` は、照らしの後に投入済みの表から待つかを決め、表の錠を放してから
//! `None` は投入の event を同期し、`Some` は期限まで event の完了を確かめ直す。戻る前に `submit` と同じく、解放を保留した
//! バッファを回し、終端になった登録済みの callback を呼ぶ（TASK-606）。
//!
//! `pipeline_cache_key` は `CudaC`・`CudaCWithOptions`・`Ptx` でキーを返す。`CudaCWithOptions` は置き場所（`include_paths`）が
//! 1 件でもあるときはキーを返さない（置き場所の先のヘッダの内容がキーに入らないため）。device の作成で `cuDriverGetVersion` を問い合わせ（失敗は
//! `DeviceUnavailable`）、NVRTC のライブラリが読めるときだけ `nvrtcVersion` を問い合わせて結果を保持する（device の作成は
//! 失敗させない）。NVRTC の版を保持していない device では `CudaC`・`CudaCWithOptions` のキーが
//! `None` で、`CudaC` の `create_pipeline` はライブラリが無ければ `Unsupported`、問合せの失敗は `BackendFailure` を返す（TASK-538）。
//!
//! `create_pipeline` は `Ptx` の入力を NVRTC に渡さず、テキストをそのままモジュールとして読み込む。`CudaC` の入力だけを
//! device の NVRTC の呼び出し口 `compile_with_nvrtc` に渡し、試験のビルドの device はその呼び出し口に入った回数と、成功して返した PTX の SHA-256 を持つ（TASK-804・TASK-536）。
//!
//! `dispatch_ex`（簡易版の `dispatch` を含む）は記録の時点に記録先・パイプライン・束縛のバッファ・slot・定数・共有メモリの合計を
//! 照らして記録先に積み、束縛のポインタは投入の時に解決する。投入は記録したバッファの解放済みの確かめの後に、利用者のカーネルを
//! 走らせる門（`DISPATCH_EXECUTION_ENABLED`。単体の試験のビルドだけで開く）に照らし、閉じていれば dispatch の記録を含む記録先を
//! `Unsupported` で拒んで何も積まない。開いていれば、全 dispatch のポインタの解決とカーネルの仮引数の大きさの照らしを積む前に済ませ、
//! 記録の順に起動する（TASK-805）。
//! `dispatch_ex` は束縛のバッファの後・slot の前に、`dispatch_dims` の 0 と `limits().max_dispatch_dims` を超える要素も
//! 記録の時点に照らす（TASK-806）。
//! 続けて `offset` が確保の長さを超えることと、定数の長さの合計が上限を超えることも記録の時点に照らす（TASK-454）。
//!
//! feature `fault-injection` のビルドで模擬のロストの後は、`allocate`・`upload`・`download_blocking`・`download_async`・
//! `copy_buffer_to_buffer`・`clear_buffer`・`dispatch_ex`・`submit`・`submit_many`・`wait_blocking` が、呼んだ時点の世代を
//! 載せた `DeviceLost` を返す（`download_async` は callback に渡す）。`allocate` の 0 の長さ、`upload` の表に無いハンドル、
//! `copy_buffer_to_buffer`・`clear_buffer` の開いていない記録先、`dispatch_ex` の開いていない記録先と 0 の要素、`submit` の
//! 空でない `wait`、空の `submit_many` でも同じ値を返す。`poll`・`poll_ex` はロストの前の印に、`poll` は今の世代の印にも
//! `Lost` を返す。`arm_gate` で止めた投入を待っている間に模擬のロストが起き、`open_gate` で門を開けると、`wait_blocking` は
//! `DeviceLost` を返す。`download_blocking`・`wait_blocking` は feature `native-blocking-wait` も有効なビルドにある（TASK-188）。
//!
//! feature `fault-injection` のビルドで模擬のロストの後は、`create_pipeline` と、引数の宣言が合う `create_pipeline_checked` も、
//! 呼んだ時点の世代を載せた `DeviceLost` を返し、NVRTC の呼び出し口とモジュールの読み込みに入らない。模擬のロストは、理由に
//! `Unknown`・`Unrecoverable` のどちらを指定してもその理由で通知し、検証の報告の受け口に登録した関数を呼ばない（TASK-561）。
//!
//! device の操作の中で CUDA の呼び出しが sticky error（`sticky_error_description` が説明を返す 11 値）を返すと、
//! 失敗を共通のエラー型へ写す 1 か所（`CudaDevice::enter_lost_if_sticky`）で device をロストへ移し、その呼び出しは
//! 移した後の世代を載せた `DeviceLost`（`poll` は `Lost`）を返す。ロストの通知と世代の古い完了の callback は、
//! 操作が device の錠を放してから呼ぶ（`LostDelivery`・`drive_callbacks`。TASK-194）。
//! sticky error を受けた後は、ロストの前に投入して門で止めていた印への `wait_blocking` を含め、`allocate`・`upload`・`download_blocking`・
//! `create_pipeline`・`submit` が `DeviceLost` を、`poll` が `Lost` を返し、登録済みの完了の callback は `Lost` を受ける（TASK-292）。
//!
//! `create_pipeline_checked`・`create_pipeline_checked_with_requirements` は、引数の宣言を `validate_declared_operands`
//! （C1・C3）で照らし、NVRTC を呼ぶ前に、保持した driver の版を仮引数の情報の問合せの下限（12040）と照らす。下回れば `Unsupported`（`op` は入口の名に `(C2)` を付けた値）。関数を取得した後・
//! パイプラインの表に登録する前に、カーネルの仮引数の数と大きさを、宣言を `slot` の昇順に並べた位置と照らし（C2。
//! `check_declared_params`）、食い違えば先頭が `C2:` の `InvalidArgument` を返して表に何も足さない。仮引数の位置と型は
//! 照らさない（TASK-458）。
//!
//! `Device::query_sets()` は `Some` を返し、`Timestamp` の問合せの組を作って破棄できる（刻みの周期は 1.0）。
//! `write_timestamp` は記録先に積み、投入で時刻つきの event を stream に記録して組の枠へ入れる。
//! device の作成で時刻の基準の event を 1 つ記録して同期する（TASK-623）。

mod nvrtc_diagnostics;
mod nvrtc_options;
mod ptx_entries;
mod query;
mod texture;

use self::ptx_entries::{EntryLookup, lookup_entry};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(feature = "fault-injection")]
use std::sync::{Condvar, PoisonError};
#[cfg(feature = "fault-injection")]
use std::time::Duration;

use cudarc::driver::{
    CudaContext, CudaEvent, CudaFunction, CudaModule, CudaSlice, CudaStream, DevicePtr,
    DriverError, PinnedHostSlice,
};
use cudarc::nvrtc::{CompileError, CompileOptions, Ptx};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    LimitsTable, WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT, WEBGPU_PORT_UNSUPPORTED,
};
use fandhe_silicon_core::capability_requirement::{
    Requirement, check_requirements, merge_requirements,
};
use fandhe_silicon_core::capability_table::{FeatureRow, query_from_table};
use fandhe_silicon_core::compile_diagnostic::CompileDiagnostic;
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider,
    DeviceRequest, Profile,
};
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::device_lost::DeviceLostNotify;
use fandhe_silicon_core::device_lost::LostCallback;
use fandhe_silicon_core::error::DeviceLostReason;
use fandhe_silicon_core::error::{CompletionState, ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, __backend_next_encoder_id, Binding, BindingLayout, CacheKey,
    CommandEncoder, CommandQueue, ComputeOps, ConstantBinding, CudaCOptions, GpuTiming,
    ImportedSemaphoreHandle, OperandSpec, PipelineHandle, PipelineInput, QUERY_SIZE, SubmitToken,
    ThreadgroupMemory, required_bytes, validate_declared_operands,
};
#[cfg(feature = "fault-injection")]
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::feature_key::{
    FEATURE_CONSERVATIVE_RASTERIZATION, FEATURE_DEPTH_CLIP_CONTROL, FEATURE_DUAL_SOURCE_BLENDING,
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_IMMEDIATES, FEATURE_MAPPABLE_PRIMARY_BUFFERS,
    FEATURE_POLYGON_MODE_LINE, FEATURE_POLYGON_MODE_POINT, FEATURE_SHADER_F16,
    FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
    FEATURE_SUBGROUP_VERTEX, FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
    FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
};
use fandhe_silicon_core::hash::sha256_u64;
#[cfg(feature = "ext-interop")]
use fandhe_silicon_core::interop::{
    ExternalInterop, ExternalMemoryHandle, ExternalSemaphoreHandle, PhysicalGpuId,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MemoryOps, UsageRole, validate_allocation_size,
    validate_buffer_range, validate_usage_for_role,
};
use fandhe_silicon_core::query_set::ResolveLedger;
use fandhe_silicon_core::validation::{ValidationCallback, ValidationIntake, ValidationReporter};
use nvrtc_options::nvrtc_options;

/// この provider が受け持つ背後実装。
const BACKEND: BackendKind = BackendKind::Cuda;

/// `DeviceDiagnostics::backend_name` に載せる名前。
const BACKEND_NAME: &str = "cuda";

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

/// この背後実装の provider（`CudaDeviceProvider` と差し込みの provider）の `request` が、プロセスの開始から呼ばれた回数。
///
/// 要求の検査で拒んだ呼び出しも数える。数は戻せない。試験・診断用で、feature `fault-injection` の裏にある。
#[cfg(feature = "fault-injection")]
pub fn request_call_count() -> u64 {
    REQUEST_CALLS.load(Ordering::SeqCst)
}

/// カウンタの現在値を返して 1 進める。使い切ったら `None`。`request_device` から呼ばれる。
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

/// 世代の源が尽きて、ロストの世代を取り直せなかったことを表す。状態は変わっていない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GenerationExhausted;

/// 門の待ちの上限。過ぎると門が閉じたままでも `gate_host_fn` が戻り、stream が先へ進む。
#[cfg(feature = "fault-injection")]
const GATE_EXPIRY: Duration = Duration::from_millis(500);

/// 門 1 つの開閉の印。`gate_host_fn` が待ち、`open` が開ける。
///
/// device に触らない純粋な型で、`GateState` が仕込みと積んだ門として持つ（TASK-345）。
#[cfg(feature = "fault-injection")]
#[derive(Default)]
struct GateLatch {
    opened: Mutex<bool>,
    wake: Condvar,
}

#[cfg(feature = "fault-injection")]
impl GateLatch {
    /// 門を開けて、待っているものを全部起こす。何度呼んでもよい。
    fn open(&self) {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        *opened = true;
        self.wake.notify_all();
    }

    /// 門が開いているか。
    fn is_open(&self) -> bool {
        *self.opened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 門が開くか `limit` が過ぎるまで待つ。開いていれば `true`、上限が過ぎたら `false`。
    fn wait_open(&self, limit: Duration) -> bool {
        let guard = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, _) = self
            .wake
            .wait_timeout_while(guard, limit, |opened| !*opened)
            .unwrap_or_else(PoisonError::into_inner);
        *guard
    }
}

/// 試験用の門の状態。仕込んだ門と、stream に積んだ門を錠の中に持つ。
///
/// `CudaDevice` が 1 つ持ち、`FaultHooks::arm_gate`・`open_gate` と `issue_event`・`Drop`・`Device::destroy` が使う。
/// device に触らない純粋な型なので、積む手段は呼び出し側が渡す（TASK-345）。
#[cfg(feature = "fault-injection")]
#[derive(Default)]
struct GateState {
    inner: Mutex<GateInner>,
}

#[cfg(feature = "fault-injection")]
#[derive(Default)]
struct GateInner {
    /// 仕込んだ門。次に成功する投入が積んで空になる。
    armed: Option<Arc<GateLatch>>,
    /// 積んだ門。`open_all` が開けて空にする。
    issued: Vec<Arc<GateLatch>>,
}

#[cfg(feature = "fault-injection")]
impl GateState {
    /// 錠を取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, GateInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 門を仕込む。仕込み済みなら何もしない。
    fn arm(&self) {
        let mut inner = self.lock();
        if inner.armed.is_none() {
            inner.armed = Some(Arc::new(GateLatch::default()));
        }
    }

    /// 仕込んだ門と積んだ門を全部開ける。錠は開ける前に放す。何度呼んでもよい。
    fn open_all(&self) {
        let (armed, issued) = {
            let mut inner = self.lock();
            (inner.armed.take(), std::mem::take(&mut inner.issued))
        };
        for latch in armed.iter().chain(issued.iter()) {
            latch.open();
        }
    }

    /// 仕込んだ門があれば `launch` に渡して積む。仕込みが無ければ何もしない。
    ///
    /// `launch` が `Ok` のときだけ仕込みを消費して積んだ門の一覧に移し、開いた門は一覧から外す。
    /// `Err` のときは仕込みを残して返す。
    fn attach_with<E>(
        &self,
        launch: impl FnOnce(&Arc<GateLatch>) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut inner = self.lock();
        let Some(latch) = inner.armed.clone() else {
            return Ok(());
        };
        launch(&latch)?;
        inner.armed = None;
        inner.issued.retain(|issued| !issued.is_open());
        inner.issued.push(latch);
        Ok(())
    }

    /// 試験専用。門が仕込まれているか。
    #[cfg(test)]
    fn is_armed(&self) -> bool {
        self.lock().armed.is_some()
    }

    /// 試験専用。積んだ門の数。
    #[cfg(test)]
    fn issued_len(&self) -> usize {
        self.lock().issued.len()
    }
}

/// stream に積む host の関数。門が開くか `GATE_EXPIRY` が過ぎるまで待つ。
///
/// CUDA の API を呼ばない。panic しない。`arg` の参照は借りるだけで、落とさない。
///
/// # Safety
///
/// `arg` は `CudaDevice::launch_gate` が `Arc::<GateLatch>::into_raw` で作ったポインタで、その参照はどこでも
/// 取り戻さないこと（指す `GateLatch` はプロセスの終わりまで生きる）。
#[cfg(feature = "fault-injection")]
unsafe extern "C" fn gate_host_fn(arg: *mut c_void) {
    // SAFETY: `arg` は `launch_gate` が `Arc::into_raw` で作ったポインタで、その参照はどこでも取り戻さない
    // （上の `# Safety`）。指す `GateLatch` は解放されないので、ここで借りる参照は呼ばれた回数に依らず有効。
    // `GateLatch` は `Sync` で、ここでは共有の参照だけを作る。
    let latch = unsafe { &*arg.cast_const().cast::<GateLatch>() };
    let _ = latch.wait_open(GATE_EXPIRY);
}

/// ロストの状態。最初のロストの理由と、登録されたコールバック 1 つと、呼んでいない通知を錠の中に持つ。
///
/// device に触らない純粋な型で、CUDA の device の型 `CudaDevice` が 1 つ持つ（TASK-2934）。
/// 世代の格納先と取り直しの源は呼び出し側が渡すので、device が無い環境でも単体で確かめられる。
/// ロストへ移す（`mark`）のと通知を呼ぶ（`take_notice` の後に呼ぶ側が呼ぶ）のを分け、device の錠を持ったまま
/// 移せるようにする。この型の錠はほかの錠を取らない（TASK-194）。`Drop` ではコールバックを呼ばない。
#[derive(Default)]
struct LostState {
    inner: Mutex<LostInner>,
}

#[derive(Default)]
struct LostInner {
    /// 最初のロストの理由。`Some` になったら 2 回目以降のロストは無視する。
    reason: Option<DeviceLostReason>,
    /// 登録されたコールバック。ロストで `take` されるので、ロストの後に登録したものは呼ばれない。
    callback: Option<LostCallback>,
    /// ロストへ移した後に呼んでいない通知。理由と、移した時点で登録されていたコールバック。
    notice: Option<(DeviceLostReason, Option<LostCallback>)>,
}

impl LostState {
    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, LostInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// コールバックを登録する。登録済みなら上書きし、ロスト済みなら保持するだけで呼ばない。
    #[cfg(any(test, feature = "fault-injection"))]
    fn set_callback(&self, callback: LostCallback) {
        // 上書きされた古いコールバックの `Drop` が再入しても詰まらないよう、錠を放してから捨てる。
        let old = self.lock().callback.replace(callback);
        drop(old);
    }

    /// ロストへ移したか。device の操作の照らし（`CudaDevice::is_lost`）と単体の試験が読む。
    fn is_lost(&self) -> bool {
        self.lock().reason.is_some()
    }

    /// 1 回目だけ、錠の中で世代を取り直してから理由を記録し、コールバックを取り出して未通知として残す。
    /// 1 回目なら `Ok(true)`、2 回目以降は何もせず `Ok(false)`。コールバックは呼ばない。
    ///
    /// 世代は `source` から 1 つ取って `generation` へ書く。`source` が尽きていたら、理由も世代も
    /// コールバックも変えずに `Err` を返す。
    fn mark(
        &self,
        reason: DeviceLostReason,
        generation: &AtomicU64,
        source: &AtomicU64,
    ) -> Result<bool, GenerationExhausted> {
        let mut inner = self.lock();
        if inner.reason.is_some() {
            return Ok(false);
        }
        let next = take_next(source).ok_or(GenerationExhausted)?;
        generation.store(next, Ordering::Release);
        inner.reason = Some(reason.clone());
        let callback = inner.callback.take();
        inner.notice = Some((reason, callback));
        Ok(true)
    }

    /// 呼んでいない通知を 1 回だけ取り出す。無ければ `None`。呼ぶのは錠を放してから。
    fn take_notice(&self) -> Option<(DeviceLostReason, Option<LostCallback>)> {
        self.lock().notice.take()
    }

    /// 1 回目だけ、理由の記録・世代の取り直し・コールバックの取り出しを錠の中で行い、錠を放してから
    /// 指定の理由でコールバックを 1 回呼ぶ。1 回目なら `Ok(true)`、2 回目以降は何もせず `Ok(false)`。
    ///
    /// 世代は原子の値として読まれる。理由とコールバックは錠の中だけで読む。
    ///
    /// 世代は `source` から 1 つ取って `generation` へ書く。`source` が尽きていたら、理由も世代も
    /// コールバックも変えずに `Err` を返す。コールバックの中から同じ状態を呼んでも詰まらない。
    #[cfg(all(test, feature = "fault-injection"))]
    fn lose(
        &self,
        reason: DeviceLostReason,
        generation: &AtomicU64,
        source: &AtomicU64,
    ) -> Result<bool, GenerationExhausted> {
        let (first, panic) = self.lose_catching(reason, generation, source)?;
        if let Some(payload) = panic {
            std::panic::resume_unwind(payload);
        }
        Ok(first)
    }

    /// `lose` と同じ手順だが、通知先のコールバックが panic したら再送出せず、その中身を返す。
    ///
    /// 理由と世代は panic の前に記録済みなので、呼ぶ側は返った中身を、後続の処理（古い世代の完了の
    /// callback の通知など）を終えてから再送出すること。
    #[cfg(feature = "fault-injection")]
    fn lose_catching(
        &self,
        reason: DeviceLostReason,
        generation: &AtomicU64,
        source: &AtomicU64,
    ) -> Result<(bool, Option<Box<dyn std::any::Any + Send>>), GenerationExhausted> {
        let first = self.mark(reason, generation, source)?;
        Ok((first, self.notify_catching()))
    }

    /// 未通知があれば錠を放してからその理由でコールバックを 1 回呼び、panic したらその中身を返す。
    #[cfg(feature = "fault-injection")]
    fn notify_catching(&self) -> Option<Box<dyn std::any::Any + Send>> {
        let (reason, callback) = self.take_notice()?;
        callback.and_then(|callback| catch_unwind(AssertUnwindSafe(|| callback(reason))).err())
    }
}

/// CUDA の driver の戻り値が sticky error に当たれば、通知の理由に載せる英語の説明を返す。当たらなければ `None`。
///
/// 当たるのは 11 値（`CUDA_ERROR_ILLEGAL_ADDRESS`・`LAUNCH_TIMEOUT`・`ASSERT`・`HARDWARE_STACK_ERROR`・
/// `ILLEGAL_INSTRUCTION`・`MISALIGNED_ADDRESS`・`INVALID_ADDRESS_SPACE`・`INVALID_PC`・`LAUNCH_FAILED`・
/// `MPS_CLIENT_TERMINATED`・`EXTERNAL_DEVICE`）。driver を呼ばない（TASK-194）。
fn sticky_error_description(code: cudarc::driver::sys::CUresult) -> Option<&'static str> {
    use cudarc::driver::sys::CUresult as R;
    match code {
        R::CUDA_ERROR_ILLEGAL_ADDRESS => Some("a kernel accessed an invalid memory address"),
        R::CUDA_ERROR_LAUNCH_TIMEOUT => Some("a kernel took too long to execute"),
        R::CUDA_ERROR_ASSERT => Some("a device-side assert triggered during kernel execution"),
        R::CUDA_ERROR_HARDWARE_STACK_ERROR => Some("a kernel hit a device stack error"),
        R::CUDA_ERROR_ILLEGAL_INSTRUCTION => Some("a kernel executed an illegal instruction"),
        R::CUDA_ERROR_MISALIGNED_ADDRESS => Some("a kernel accessed a misaligned memory address"),
        R::CUDA_ERROR_INVALID_ADDRESS_SPACE => {
            Some("a kernel used an address outside the allowed address space")
        }
        R::CUDA_ERROR_INVALID_PC => Some("the device program counter wrapped its address space"),
        R::CUDA_ERROR_LAUNCH_FAILED => Some("an exception occurred on the device during a kernel"),
        R::CUDA_ERROR_MPS_CLIENT_TERMINATED => Some("the MPS server terminated this client"),
        R::CUDA_ERROR_EXTERNAL_DEVICE => Some("a device outside CUDA reported an async error"),
        _ => None,
    }
}

/// sticky error を受けたときのロストの理由。名前（`CUresult` の `Debug`。driver を呼ばない）と説明を `: ` でつなぐ。
/// sticky error でなければ `None`。
fn sticky_lost_reason(code: cudarc::driver::sys::CUresult) -> Option<DeviceLostReason> {
    let description = sticky_error_description(code)?;
    Some(DeviceLostReason::Unrecoverable(format!(
        "{code:?}: {description}"
    )))
}

/// 試験のビルドだけで使う、driver の呼び出しの結果の差し替え。1 回分を `arm` で仕込み、名前の合う呼び出しの結果を
/// 1 回だけ失敗に置き換える（TASK-194）。
#[cfg(test)]
#[derive(Default)]
struct DriverInjection {
    armed: Mutex<Option<(&'static str, cudarc::driver::sys::CUresult)>>,
}

#[cfg(test)]
impl DriverInjection {
    /// 次に `op` の名前で通る呼び出しの結果を `code` の失敗にする。仕込み済みなら上書きする。
    fn arm(&self, op: &'static str, code: cudarc::driver::sys::CUresult) {
        *self
            .armed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((op, code));
    }

    /// 仕込みの名前が `op` と合えば、仕込みを外して仕込んだ値を返す。合わなければ `None`。
    fn take(&self, op: &'static str) -> Option<cudarc::driver::sys::CUresult> {
        let mut armed = self
            .armed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *armed {
            Some((target, code)) if target == op => {
                *armed = None;
                Some(code)
            }
            _ => None,
        }
    }

    /// 仕込みの名前が `op` と合えば、仕込みを外して `result` を捨て、仕込んだ値の失敗を返す。合わなければ `result` のまま。
    /// 呼び出し自体は済んでいる（結果だけを置き換える）。
    fn apply<T>(&self, op: &'static str, result: Result<T, DriverError>) -> Result<T, DriverError> {
        match self.take(op) {
            Some(code) => {
                drop(result);
                Err(DriverError(code))
            }
            None => result,
        }
    }
}

/// 要求の組み合わせを device を作る前に照らす。`DeviceProvider::request` から呼ばれる。
///
/// 照らす順は、背後実装、プロファイル、所有形態。最初に当たったものを返す。
/// `Graphics` は `graphics` feature の有無によらず拒む。
fn check_request(req: &DeviceRequest) -> Result<(), ContractError> {
    if req.backend != BACKEND {
        return Err(ContractError::InvalidCombination(format!(
            "CUDA provider cannot serve backend {:?}",
            req.backend
        )));
    }
    // ビルドに含まれない背後実装の要求を拒む（TASK-139 のポインタ）。
    crate::build_backends::check_backend_in_build(req)?;
    match req.profile {
        Profile::ComputeOnly => {}
        Profile::Graphics | Profile::CpuOnly => {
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

/// GPU の名前と compute capability から診断用の `adapter_name` を組み立てる。
fn adapter_name_of(name: &str, capability: (i32, i32)) -> String {
    format!(
        "{name} (cuda compute_capability={}.{})",
        capability.0, capability.1
    )
}

/// context から読み取った device の属性。
struct Attributes {
    adapter_name: String,
    compute_capability: (i32, i32),
    total_mem: u64,
}

/// 名前・compute capability・メモリの大きさを順に読み、1 つでも失敗したら `DeviceUnavailable` にする。
/// 読み取りは閉包で受けるので、単体試験からは device に触らず呼べる。
fn read_attributes<E: std::fmt::Debug>(
    name: impl FnOnce() -> Result<String, E>,
    capability: impl FnOnce() -> Result<(i32, i32), E>,
    total_mem: impl FnOnce() -> Result<usize, E>,
) -> Result<Attributes, ContractError> {
    let unavailable =
        |call: &str, e: &E| ContractError::DeviceUnavailable(format!("{call}: {e:?}"));
    let name = name().map_err(|e| unavailable("CudaContext::name", &e))?;
    let capability =
        capability().map_err(|e| unavailable("CudaContext::compute_capability", &e))?;
    let total = total_mem().map_err(|e| unavailable("CudaContext::total_mem", &e))?;
    let total_mem = u64::try_from(total).map_err(|_| {
        ContractError::DeviceUnavailable("CudaContext::total_mem: value exceeds u64".into())
    })?;
    Ok(Attributes {
        adapter_name: adapter_name_of(&name, capability),
        compute_capability: capability,
        total_mem,
    })
}

/// grid の各軸の上限を属性の閉包で順に読み、1 つでも失敗か負の値なら `DeviceUnavailable` にする。
/// 値は `u32` に収まる範囲で返す。
fn read_grid_dims<E: std::fmt::Debug>(
    mut attr: impl FnMut(usize) -> Result<i32, E>,
) -> Result<[u32; 3], ContractError> {
    let mut dims = [0_u32; 3];
    for (axis, slot) in dims.iter_mut().enumerate() {
        let v = attr(axis).map_err(|e| {
            ContractError::DeviceUnavailable(format!(
                "CudaContext::attribute(MAX_GRID_DIM[{axis}]): {e:?}"
            ))
        })?;
        *slot = u32::try_from(v).map_err(|_| {
            ContractError::DeviceUnavailable(format!(
                "CudaContext::attribute(MAX_GRID_DIM[{axis}]): invalid value {v}"
            ))
        })?;
    }
    Ok(dims)
}

/// driver の版の問合せの閉包を呼び、失敗を `DeviceUnavailable`（呼んだ関数の名前と結果コード）に写す。
/// 閉包の panic（cudarc が driver の関数を見つけられないときなど）も `guard_driver_panic` で
/// `DeviceUnavailable` に写す。閉包で受けるので、単体試験からは device に触らず呼べる。
/// `open_device` が属性の読み出しの後に呼ぶ。
fn read_driver_version<E: std::fmt::Debug>(
    query: impl FnOnce() -> Result<i32, E>,
) -> Result<i32, ContractError> {
    guard_driver_panic("cuDriverGetVersion", || {
        query().map_err(|e| ContractError::DeviceUnavailable(format!("cuDriverGetVersion: {e:?}")))
    })
}

/// `cuDriverGetVersion` を呼び、driver が対応する CUDA の版の値を返す。
/// `open_device` が、driver のライブラリが読めることを確かめて context を作った後にだけ呼ぶ。
fn query_driver_version() -> Result<i32, DriverError> {
    let mut version: std::ffi::c_int = 0;
    // SAFETY: `cuDriverGetVersion` は `int` の書き込み先のポインタを 1 つ受け、成功のときだけそこへ値を書く。
    // 渡すのはこの関数の局所変数 `version` への排他の参照から作ったポインタで、呼び出しの間だけ有効で、
    // ほかから読み書きされない。driver のライブラリか関数が見つからないとき、cudarc の読み込みは関数を呼ばずに
    // panic する（未定義動作にはならない）。
    let code = unsafe { cudarc::driver::sys::cuDriverGetVersion(&mut version) };
    code.result().map(|()| version)
}

/// 16 個の `c_char` をビットを変えずに 16 バイトに写す（`c_char` の符号の有無に依らない）。
#[cfg(feature = "ext-interop")]
fn uuid_bytes(raw: [std::ffi::c_char; 16]) -> [u8; 16] {
    raw.map(|b| b.to_ne_bytes()[0])
}

/// 閉包で UUID を読み、`driver_uuid` を持たない識別子にする。読めなければ `DeviceUnavailable`。
/// 閉包で受けるので、単体試験から device に触らず呼べる。
#[cfg(feature = "ext-interop")]
fn read_physical_gpu_id<E: std::fmt::Debug>(
    uuid: impl FnOnce() -> Result<[std::ffi::c_char; 16], E>,
) -> Result<PhysicalGpuId, ContractError> {
    let raw = uuid()
        .map_err(|e| ContractError::DeviceUnavailable(format!("CudaContext::uuid: {e:?}")))?;
    Ok(PhysicalGpuId {
        device_uuid: uuid_bytes(raw),
        driver_uuid: None,
    })
}

/// ドライバを呼ぶ閉包の panic を `DeviceUnavailable` に変える。panic の payload は載せない。
/// unwind するビルドで効く（`panic=abort` のビルドでは panic はそのまま abort になる）。
fn guard_driver_panic<T>(
    call: &str,
    f: impl FnOnce() -> Result<T, ContractError>,
) -> Result<T, ContractError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(ContractError::DeviceUnavailable(format!(
            "{call}: driver call panicked"
        )))
    })
}

/// CUDA ドライバの共有ライブラリが読み込めるかを返す。`request_device` が context を作る前に呼ぶ。
fn driver_library_present() -> bool {
    // SAFETY: `is_culib_present` は CUDA の共有ライブラリの名前の候補を順に読み込み、1 つでも読めれば
    // その場で閉じて `true` を返す。ポインタを受けず、呼び出しの前に満たす不変条件は無い。
    // 読み込みが走らせる初期化子は、以後の `CudaContext::new` が読み込むものと同じライブラリのものだけ。
    // 読み込み先は OS の検索規則で決まるので、検索パスの内容をプロセスの環境が信頼している前提に立つ。
    unsafe { cudarc::driver::sys::is_culib_present() }
}

/// 要求を検査し、ドライバが読めれば device 0 の context と stream を作って `CudaDevice` を返す。
/// 基準の event の作成・記録・同期の失敗は `BackendFailure`（`op` は `record_event`）、それ以外は `DeviceUnavailable`。
/// `CudaDeviceProvider::request` から呼ばれる。
fn request_device(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
    open_device(req).map(|d| Box::new(d) as Box<dyn Device>)
}

/// `request_device` の本体。具体の型 `CudaDevice` を返し、device の要る試験がこれを呼ぶ。
fn open_device(req: DeviceRequest) -> Result<CudaDevice, ContractError> {
    open_device_with(req, || {
        read_nvrtc_version(nvrtc_library_present(), query_nvrtc_version)
    })
}

/// `open_device` の本体。NVRTC の版の問合せの結果は `nvrtc` が返す値を保持する。
/// NVRTC の版の照らしが通れば、登録の表の probe を `capture_cuda_probe` で 1 回試して `probe` に保つ。
/// probe の失敗は `request` を失敗させない。
/// 差し込みの provider（feature `fault-injection`）は、`nvrtc` に差し込みの結果を返す閉包を渡す。
fn open_device_with(
    req: DeviceRequest,
    nvrtc: impl FnOnce() -> NvrtcVersion,
) -> Result<CudaDevice, ContractError> {
    check_request(&req)?;
    if !driver_library_present() {
        return Err(ContractError::DeviceUnavailable(
            "CudaContext::new(0): CUDA driver library is not loadable".into(),
        ));
    }
    guard_driver_panic("CudaContext::new(0)", || {
        let ctx = CudaContext::new(0)
            .map_err(|e| ContractError::DeviceUnavailable(format!("CudaContext::new(0): {e:?}")))?;
        let attributes = read_attributes(
            || ctx.name(),
            || ctx.compute_capability(),
            || ctx.total_mem(),
        )?;
        use cudarc::driver::sys::CUdevice_attribute as Attr;
        let grid_dims = read_grid_dims(|axis| {
            ctx.attribute(match axis {
                0 => Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X,
                1 => Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_Y,
                _ => Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_Z,
            })
        })?;
        let driver_version = read_driver_version(query_driver_version)?;
        let nvrtc_version = nvrtc();
        // 読み取りの失敗は device の作成を失敗させず、その機能の値だけを `S0` にする。
        let can_map_host_memory =
            can_map_host_memory_of(|| ctx.attribute(Attr::CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY));
        #[cfg(feature = "ext-interop")]
        let physical_gpu_id = read_physical_gpu_id(|| ctx.uuid().map(|u| u.bytes))?;
        let stream = ctx.new_stream().map_err(|e| {
            ContractError::DeviceUnavailable(format!("CudaContext::new_stream: {e:?}"))
        })?;
        let base_event = query::record_base_event(
            || ctx.new_event(Some(cudarc::driver::sys::CUevent_flags::CU_EVENT_DEFAULT)),
            |e| e.record(&stream),
            CudaEvent::synchronize,
        )?;
        let exhausted =
            || ContractError::DeviceUnavailable("device counter space is exhausted".into());
        let id = __backend_next_device_id().ok_or_else(exhausted)?;
        let generation = take_next(&NEXT_GENERATION).ok_or_else(exhausted)?;
        let mut device = CudaDevice {
            id,
            generation: AtomicU64::new(generation),
            lost: LostState::default(),
            #[cfg(test)]
            injection: DriverInjection::default(),
            #[cfg(feature = "fault-injection")]
            gate: GateState::default(),
            ownership: DeviceOwnership::ProductIndependent,
            adapter_name: attributes.adapter_name,
            limits: LimitsTable {
                max_buffer_bytes: attributes.total_mem,
                max_dispatch_dims: grid_dims,
                max_texture_size: 0,
            },
            #[cfg(feature = "ext-interop")]
            physical_gpu_id,
            compute_capability: attributes.compute_capability,
            driver_version,
            nvrtc_version,
            capabilities: CapabilitySnapshot {
                compute_capability: attributes.compute_capability,
                can_map_host_memory,
            },
            probe: None,
            #[cfg(test)]
            probe_compile_calls: AtomicU64::new(0),
            stream,
            buffers: Mutex::new(Buffers::default()),
            readback: Mutex::new(ReadbackMarks::default()),
            in_flight: Mutex::new(Vec::new()),
            held: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            native_allocation_calls: AtomicU64::new(0),
            pipelines: Mutex::new(Pipelines::default()),
            #[cfg(feature = "native-blocking-wait")]
            native_pipelines: Mutex::new(std::collections::HashMap::new()),
            textures: Mutex::new(texture::TextureTable::default()),
            base_event: Arc::new(base_event),
            query_sets: Mutex::new(query::QuerySetTable::default()),
            #[cfg(test)]
            nvrtc_calls: AtomicU64::new(0),
            #[cfg(test)]
            nvrtc_ptx_hashes: Mutex::new(Vec::new()),
            #[cfg(test)]
            pipeline_driver_calls: AtomicU64::new(0),
            #[cfg(test)]
            returned_buffers: AtomicU64::new(0),
            #[cfg(test)]
            leaked_buffers: AtomicU64::new(0),
            #[cfg(test)]
            release_as_without_pools: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            transfer_record: Mutex::new(None),
            #[cfg(test)]
            transfer_confirmations: Mutex::new(Vec::new()),
            open: Arc::new(OpenEncoders::default()),
            submissions: Mutex::new(Submissions::new()),
            validation: ValidationReporter::new(),
        };
        device.probe = capture_cuda_probe(&device.capabilities, device.nvrtc_version, |row, cc| {
            device.try_probe_row(row, cc)
        });
        Ok(device)
    })
}

/// 能力の判定の材料。`open_device` が device を作るときに 1 回だけ読み、`query` は読み直さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CapabilitySnapshot {
    /// device の compute capability（major, minor）。
    compute_capability: (i32, i32),
    /// ホストメモリのマップの可否。読み取りに失敗したときは `None`。
    can_map_host_memory: Option<bool>,
}

/// 能力の表の行の規則。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CudaRule {
    /// compute capability がこの値以上なら `S2`、未満なら `Unsupported`（`NotSupported`）。
    MinComputeCapability { major: i32, minor: i32 },
    /// ホストメモリのマップの可否の属性で決める。読み取りに失敗していれば `S0`。
    CanMapHostMemory,
    /// `Unsupported`・`NoApi`・根拠なし（`NO_API_QUERY`）。捕捉した値を読まない。
    NoApi,
    /// `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし（`PROVIDED_BY_VULKAN_QUERY`）。捕捉した値を読まない。
    ProvidedByVulkan,
    /// 資料だけを根拠に `S1`（`VENDOR_TABLE_QUERY`）。持つ値は根拠の資料。
    VendorTable(VendorSource),
}

/// `VendorTable` の行が根拠にする資料。3 つの欄はどれも空にできない（`vendor_sources_are_filled`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VendorSource {
    /// 資料の名前。
    document: &'static str,
    /// 資料の版。
    version: &'static str,
    /// その版での節の番号と見出し。
    section: &'static str,
}

/// compute capability がこれより低い device では、`NoApi`・`ProvidedByVulkan` のほかの表の行は `Unsupported`（`NotSupported`）を返す。
const MIN_COMPUTE_CAPABILITY: (i32, i32) = (7, 5);

/// `NoApi` の行が返す値。段階は `Unsupported`、理由は `NoApi`、根拠は無し。
const NO_API_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

/// `ProvidedByVulkan` の行が返す値。段階は `Unsupported`、理由は同じ GPU の Vulkan の背後実装が受け持つこと、根拠は無し。
const PROVIDED_BY_VULKAN_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
        backend: BackendKind::Vulkan,
    }),
    evidence: None,
};

/// compute capability が `MIN_COMPUTE_CAPABILITY` 以上の device で、`VendorTable` の行が返す値。
/// 段階は `S1`、理由は無し、根拠は `StaticVendorTable`。
const VENDOR_TABLE_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S1,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::StaticVendorTable),
};

/// CUDA の能力の表。行の無い鍵は `UNLISTED_FEATURE_QUERY` になる。
/// `VendorTable` の行の `source` は `<資料の名前> <版>: <節>` の形で書く。
static CUDA_FEATURE_TABLE: [FeatureRow<CudaRule>; 17] = [
    FeatureRow {
        feature: FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        rule: CudaRule::MinComputeCapability { major: 7, minor: 0 },
        source: "CUDA C++ Programming Guide: Warp Matrix Functions",
    },
    FeatureRow {
        feature: FEATURE_SHADER_F16,
        rule: CudaRule::MinComputeCapability { major: 5, minor: 3 },
        source: "CUDA C++ Programming Guide: Feature Support per Compute Capability",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP,
        rule: CudaRule::MinComputeCapability { major: 5, minor: 0 },
        source: "CUDA C++ Programming Guide: Warp Shuffle Functions",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP_BARRIER,
        rule: CudaRule::MinComputeCapability { major: 7, minor: 0 },
        source: "CUDA C++ Programming Guide: Independent Thread Scheduling",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP_VERTEX,
        rule: CudaRule::MinComputeCapability { major: 5, minor: 0 },
        source: "CUDA C++ Programming Guide: Warp Shuffle Functions",
    },
    FeatureRow {
        feature: FEATURE_SHADER_FLOAT32_ATOMIC,
        rule: CudaRule::MinComputeCapability { major: 2, minor: 0 },
        source: "CUDA C++ Programming Guide: atomicAdd()",
    },
    FeatureRow {
        feature: FEATURE_MAPPABLE_PRIMARY_BUFFERS,
        rule: CudaRule::CanMapHostMemory,
        source: "CUDA Driver API: CU_DEVICE_ATTRIBUTE_CAN_MAP_HOST_MEMORY",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        rule: CudaRule::NoApi,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
        rule: CudaRule::NoApi,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
        rule: CudaRule::NoApi,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
    // この節は、カーネルの仮引数が定数メモリで device に渡ることと、世代ごとの大きさの上限を書く。
    // 大きさの上限は `max_immediate_size` が持ち、`dispatch_ex` が照らす。
    FeatureRow {
        feature: FEATURE_IMMEDIATES,
        rule: CudaRule::VendorTable(VendorSource {
            document: "CUDA C++ Programming Guide",
            version: "12.6",
            section: "14.5.10.3 Function Parameters",
        }),
        source: "CUDA C++ Programming Guide 12.6: 14.5.10.3 Function Parameters",
    },
    FeatureRow {
        feature: FEATURE_POLYGON_MODE_LINE,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_POLYGON_MODE_POINT,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_CONSERVATIVE_RASTERIZATION,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_DEPTH_CLIP_CONTROL,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
    FeatureRow {
        feature: FEATURE_DUAL_SOURCE_BLENDING,
        rule: CudaRule::ProvidedByVulkan,
        source: "CUDA Driver API reference",
    },
];

/// `VendorTable` の行がどれも、資料の名前・版・節と行の `source` に空白でない文字を持つか。ほかの規則の行は見ない。
const fn vendor_sources_are_filled(table: &[FeatureRow<CudaRule>]) -> bool {
    let mut i = 0;
    while i < table.len() {
        if let CudaRule::VendorTable(vendor) = table[i].rule
            && (vendor.document.trim_ascii().is_empty()
                || vendor.version.trim_ascii().is_empty()
                || vendor.section.trim_ascii().is_empty()
                || table[i].source.trim_ascii().is_empty())
        {
            return false;
        }
        i += 1;
    }
    true
}

// 資料の名前・版・節のどれかが空の行を足すと、ここでコンパイルが止まる。
const _: () = assert!(
    vendor_sources_are_filled(&CUDA_FEATURE_TABLE),
    "a VendorTable row must name its document, version and section"
);

/// ホストメモリのマップの可否の属性の値を写す。1 は `true`、0 は `false`、読み取りの失敗とほかの値は `None`。
fn can_map_host_memory_of<E>(attr: impl FnOnce() -> Result<i32, E>) -> Option<bool> {
    match attr() {
        Ok(1) => Some(true),
        Ok(0) => Some(false),
        _ => None,
    }
}

/// 根拠が実行時の問合せで、`S2` か `Unsupported`（`NotSupported`）の値。
fn runtime_decided(supported: bool) -> CapabilityQuery {
    if supported {
        CapabilityQuery {
            level: CapabilityLevel::S2,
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

/// 1 つの行の規則を捕捉した値に当てる。`NoApi` の行は `NO_API_QUERY` を、`ProvidedByVulkan` の行は
/// `PROVIDED_BY_VULKAN_QUERY` を、捕捉した値を読まずに返す。
/// ほかの行は、compute capability が `MIN_COMPUTE_CAPABILITY` より低ければ、規則によらず `Unsupported`（`NotSupported`）を返す。
fn evaluate(rule: &CudaRule, snapshot: &CapabilitySnapshot) -> CapabilityQuery {
    if *rule == CudaRule::NoApi {
        return NO_API_QUERY;
    }
    if *rule == CudaRule::ProvidedByVulkan {
        return PROVIDED_BY_VULKAN_QUERY;
    }
    if snapshot.compute_capability < MIN_COMPUTE_CAPABILITY {
        return runtime_decided(false);
    }
    match *rule {
        CudaRule::NoApi => NO_API_QUERY,
        CudaRule::ProvidedByVulkan => PROVIDED_BY_VULKAN_QUERY,
        CudaRule::MinComputeCapability { major, minor } => {
            runtime_decided(snapshot.compute_capability >= (major, minor))
        }
        CudaRule::CanMapHostMemory => match snapshot.can_map_host_memory {
            Some(v) => runtime_decided(v),
            None => CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
        },
        CudaRule::VendorTable(_) => VENDOR_TABLE_QUERY,
    }
}

/// 捕捉した値と表から 1 つの機能の値を決める純粋な関数。下位の API を呼ばない。
/// `cuda_capability_with_probe` と `capture_cuda_probe` から呼ばれる。
/// WebGPU の 2 つの口の鍵は鍵の一覧の外にあり、表を引かず捕捉の値によらず `WEBGPU_PORT_UNSUPPORTED` を返す。
/// 表示先の鍵は鍵の一覧の外にあり、表を引かず捕捉の値によらず `PROVIDED_BY_VULKAN_QUERY` を返す（TASK-203）。
fn cuda_capability_of(snapshot: &CapabilitySnapshot, feature: FeatureId) -> CapabilityQuery {
    if feature == WEBGPU_DEVICE_PORT || feature == WEBGPU_HANDLE_PORT {
        return WEBGPU_PORT_UNSUPPORTED;
    }
    if feature == fandhe_silicon_core::capability::API_DEVICE_CREATE_TEXTURE {
        return texture::create_texture_query(true);
    }
    if feature == fandhe_silicon_core::feature_key::FEATURE_SURFACE {
        return PROVIDED_BY_VULKAN_QUERY;
    }
    query_from_table(&CUDA_FEATURE_TABLE, feature, |rule| {
        evaluate(rule, snapshot)
    })
}

/// `FEATURE_SHADER_FLOAT32_ATOMIC` の probe のソース。f32 の `atomicAdd` を使う。
const CUDA_PROBE_SOURCE_FLOAT32_ATOMIC: &str = "extern \"C\" __global__ void fandhe_probe_float32_atomic(float* out) { atomicAdd(out, 1.0f); }";

/// `FEATURE_SUBGROUP` の probe のソース。`__shfl_sync` と `__ballot_sync` を使う。
const CUDA_PROBE_SOURCE_SUBGROUP: &str = "extern \"C\" __global__ void fandhe_probe_subgroup(unsigned int* out) { unsigned int v = __shfl_sync(0xffffffffu, threadIdx.x, 0); unsigned int b = __ballot_sync(0xffffffffu, v == 0u); out[threadIdx.x] = v + b; }";

/// `FEATURE_SUBGROUP_BARRIER` の probe のソース。`__syncwarp` を使う。
const CUDA_PROBE_SOURCE_SUBGROUP_BARRIER: &str = "extern \"C\" __global__ void fandhe_probe_subgroup_barrier(unsigned int* out) { __syncwarp(); out[threadIdx.x] = 1u; }";

/// probe の登録の表の 1 行。機能を使う短いカーネルのソースと入口名を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CudaProbeRow {
    /// probe が確かめる機能の鍵。
    feature: FeatureId,
    /// NVRTC に渡す CUDA C のソース。
    source: &'static str,
    /// ソースの入口名。
    entry: &'static str,
}

/// probe の登録の表。ここに行のある鍵だけが `S3` を返しうる。
const CUDA_PROBE_TABLE: [CudaProbeRow; 3] = [
    CudaProbeRow {
        feature: FEATURE_SHADER_FLOAT32_ATOMIC,
        source: CUDA_PROBE_SOURCE_FLOAT32_ATOMIC,
        entry: "fandhe_probe_float32_atomic",
    },
    CudaProbeRow {
        feature: FEATURE_SUBGROUP,
        source: CUDA_PROBE_SOURCE_SUBGROUP,
        entry: "fandhe_probe_subgroup",
    },
    CudaProbeRow {
        feature: FEATURE_SUBGROUP_BARRIER,
        source: CUDA_PROBE_SOURCE_SUBGROUP_BARRIER,
        entry: "fandhe_probe_subgroup_barrier",
    },
];

/// probe の結果。登録の表の行の順に、通ったかどうかを持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CudaProbeSnapshot {
    passed: [bool; CUDA_PROBE_TABLE.len()],
}

impl CudaProbeSnapshot {
    /// 登録の表の行の順に並べた結果から作る。
    fn from_passed(passed: [bool; CUDA_PROBE_TABLE.len()]) -> Self {
        Self { passed }
    }

    /// その鍵の probe が通ったか。登録の無い鍵は `false`。
    fn passed(&self, feature: FeatureId) -> bool {
        CUDA_PROBE_TABLE
            .iter()
            .position(|row| row.feature == feature)
            .is_some_and(|i| self.passed[i])
    }
}

/// probe が通った機能の値。段階は `S3`、理由は無し、根拠は `ProbeCompile`。
const CUDA_PROBE_PASSED_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S3,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::ProbeCompile),
};

/// 表の戻りが `S2` で、その機能の probe が通っているときだけ `CUDA_PROBE_PASSED_QUERY` を返す。
/// ほかの組（`probe` が `None`・probe が通らない・`S2` でない戻り・登録の無い鍵）は `base` のまま返す。
fn cuda_probe_apply(
    base: CapabilityQuery,
    probe: Option<&CudaProbeSnapshot>,
    feature: FeatureId,
) -> CapabilityQuery {
    match probe {
        Some(p) if base.level == CapabilityLevel::S2 && p.passed(feature) => {
            CUDA_PROBE_PASSED_QUERY
        }
        _ => base,
    }
}

/// `cuda_capability_of` の値に probe の結果を重ねた値。下位の API を呼ばない。
/// `CudaDevice` の `query`・`query_ex` から呼ばれる。
fn cuda_capability_with_probe(
    snapshot: &CapabilitySnapshot,
    probe: Option<&CudaProbeSnapshot>,
    feature: FeatureId,
) -> CapabilityQuery {
    cuda_probe_apply(cuda_capability_of(snapshot, feature), probe, feature)
}

/// `CudaDevice::query` の本体。`cuda_capability_with_probe` の段階だけを返す。
fn cuda_query_level(
    snapshot: &CapabilitySnapshot,
    probe: Option<&CudaProbeSnapshot>,
    feature: FeatureId,
) -> CapabilityLevel {
    cuda_capability_with_probe(snapshot, probe, feature).level
}

/// 登録の表の各行を `try_row` で試し、結果を表の行の順に集める。
/// NVRTC の版の照らしが通らなければ、`try_row` を呼ばずに `None`（probe を実施しない）。
/// 表の戻りが `S2` でない行は、`try_row` を呼ばずに通らなかったことにする。
/// `try_row` には行と device の compute capability を渡す。
fn capture_cuda_probe(
    snapshot: &CapabilitySnapshot,
    nvrtc: NvrtcVersion,
    mut try_row: impl FnMut(&CudaProbeRow, (i32, i32)) -> bool,
) -> Option<CudaProbeSnapshot> {
    nvrtc_version_gate(nvrtc).ok()?;
    let mut passed = [false; CUDA_PROBE_TABLE.len()];
    for (slot, row) in passed.iter_mut().zip(CUDA_PROBE_TABLE.iter()) {
        if cuda_capability_of(snapshot, row.feature).level == CapabilityLevel::S2 {
            *slot = try_row(row, snapshot.compute_capability);
        }
    }
    Some(CudaProbeSnapshot::from_passed(passed))
}
/// CUDA の背後実装の `DeviceProvider`。
///
/// `request` は、背後実装が CUDA でない・`Graphics`・`CpuOnly` を `InvalidCombination` で、
/// `Shared`・`Imported` を `Unsupported` で拒む。検査を通った後は device を作り、ドライバが
/// 読めない・context や属性の取得に失敗したときは `DeviceUnavailable` を返す。
/// ホストメモリのマップの可否の属性の読み取りの失敗は `request` を失敗させず、その機能の `query` を `S0` にする。
#[derive(Debug, Clone, Copy, Default)]
pub struct CudaDeviceProvider;

impl DeviceProvider for CudaDeviceProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        note_request_call();
        request_device(req)
    }
}

/// 差し込みの失敗の文字列に載せる印。
#[cfg(feature = "fault-injection")]
const INJECTED: &str = "injected";

/// 指定した属性の読み取りだけを失敗させ、`read_attributes` の写し方を通した値を返す。
#[cfg(feature = "fault-injection")]
fn injected_attribute_failure(
    name_ok: bool,
    capability_ok: bool,
    total_mem_ok: bool,
) -> ContractError {
    let attributes = read_attributes(
        || name_ok.then(|| "GPU".to_string()).ok_or(INJECTED),
        || capability_ok.then_some((0, 0)).ok_or(INJECTED),
        || total_mem_ok.then_some(0_usize).ok_or(INJECTED),
    );
    match attributes {
        Err(e) => e,
        Ok(_) => ContractError::DeviceUnavailable(INJECTED.into()),
    }
}

/// driver の版の問合せの失敗を、`read_driver_version` の写し方を通した値で返す。
#[cfg(feature = "fault-injection")]
fn injected_driver_version_failure() -> ContractError {
    match read_driver_version(|| Err::<i32, _>(INJECTED)) {
        Err(e) => e,
        Ok(_) => ContractError::DeviceUnavailable(INJECTED.into()),
    }
}

// 初期化の失敗を差し込む provider を作る。各 `request` は検査の後に差し込みの失敗を返し、
// 実の `request` の経路（`CudaDeviceProvider`）には触れない。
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
    /// ドライバのライブラリが読めない失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaDriverMissingProvider => ContractError::DeviceUnavailable(
        "CudaContext::new(0): CUDA driver library is not loadable (injected)".into(),
    );
    /// context の作成の失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaContextNewFailsProvider => ContractError::DeviceUnavailable(
        "CudaContext::new(0): injected".into(),
    );
    /// GPU の名前の読み取りの失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaNameFailsProvider => injected_attribute_failure(false, true, true);
    /// compute capability の読み取りの失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaComputeCapabilityFailsProvider => injected_attribute_failure(true, false, true);
    /// メモリの大きさの読み取りの失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaTotalMemFailsProvider => injected_attribute_failure(true, true, false);
    /// driver の版の問合せの失敗を差し込む入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaDriverVersionFailsProvider => injected_driver_version_failure();
}

// NVRTC の版の問合せの結果を差し込んで device を作る provider を作る。各 `request` は検査の後に実の device を作り、
// NVRTC の版の問合せの結果だけを差し込みの値にする。実の `request` の経路（`CudaDeviceProvider`）には触れない。
macro_rules! injected_nvrtc_provider {
    ($($(#[$doc:meta])* $name:ident => $version:expr;)*) => {$(
        $(#[$doc])*
        #[cfg(feature = "fault-injection")]
        #[derive(Debug, Clone, Copy, Default)]
        pub struct $name;

        #[cfg(feature = "fault-injection")]
        impl DeviceProvider for $name {
            fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
                note_request_call();
                open_device_with(req, || $version).map(|d| Box::new(d) as Box<dyn Device>)
            }
        }
    )*};
}

injected_nvrtc_provider! {
    /// NVRTC のライブラリが読めない状態を差し込んで device を作る入口。実際の故障ではなく、feature `fault-injection` の裏にある。
    CudaNvrtcMissingProvider => NvrtcVersion::LibraryMissing;
    /// NVRTC の版の問合せの失敗（`NVRTC_ERROR_INTERNAL_ERROR`）を差し込んで device を作る入口。実際の故障ではなく、
    /// feature `fault-injection` の裏にある。
    CudaNvrtcVersionFailsProvider => NvrtcVersion::QueryFailed(
        cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR,
    );
}

/// `allocate` の中のドライバ呼び出しの失敗を写す。メモリ不足は `AllocationFailed`、それ以外は `BackendFailure`。
fn allocation_failure(op: &'static str, requested_bytes: u64, e: DriverError) -> ContractError {
    if e.0 == cudarc::driver::sys::CUresult::CUDA_ERROR_OUT_OF_MEMORY {
        ContractError::AllocationFailed { requested_bytes }
    } else {
        backend_failure(op, e)
    }
}

/// ドライバ呼び出しの失敗を `BackendFailure` に写す。
fn backend_failure(op: &'static str, e: impl std::fmt::Debug) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: format!("{e:?}"),
    }
}

/// メモリ操作のドライバを呼ぶ閉包の panic を `BackendFailure` に変える。panic の payload は載せない。
/// unwind するビルドで効く（`panic=abort` のビルドでは panic はそのまま abort になる）。
fn guard_memory_panic<T>(
    op: &'static str,
    f: impl FnOnce() -> Result<T, ContractError>,
) -> Result<T, ContractError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(ContractError::BackendFailure {
            op,
            backend: BACKEND,
            detail: "driver call panicked".into(),
        })
    })
}

/// `create_pipeline` が受け付けた入力。`classify_pipeline_input` が返し、`module_input` が読み込む PTX にする。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcceptedInput<'a> {
    /// NVRTC で PTX にする CUDA C のソースと入口名。
    CudaC {
        source: &'a str,
        entry_point: &'a str,
    },
    /// NVRTC で PTX にする、コンパイルの選択つきの CUDA C のソースと入口名。
    /// `CudaCOptions` の欄をそのまま写す。欄が増えたら、ここと `module_input` の組み直しを合わせて直す。
    CudaCWithOptions {
        source: &'a str,
        entry_point: &'a str,
        include_paths: &'a [&'a str],
        fmad: bool,
        seed: Option<u64>,
    },
    /// NVRTC に渡さずにそのまま読み込む PTX のテキストと入口名。
    Ptx {
        source: &'a str,
        entry_point: &'a str,
    },
}

/// `create_pipeline` の入力を分類し、受け付ける `CudaC`・`CudaCWithOptions`・`Ptx` の入力を返す。
/// device にも下位の API にも触らない。`ComputeOps::create_pipeline` から最初に呼ばれる。
/// `Msl` 系・`SpirV`・`Dxil` は `ArtifactRejected { kind: "unsupported-input" }` で、理由に受け取った variant と
/// 受け付ける `CudaC`・`CudaCWithOptions`・`Ptx` を載せる（`MslSpecializedWithOptions` は Metal 専用であることも載せる）。
fn classify_pipeline_input<'a>(
    input: &PipelineInput<'a>,
) -> Result<AcceptedInput<'a>, ContractError> {
    let (variant, note) = match input {
        PipelineInput::CudaC {
            source,
            entry_point,
        } => {
            return Ok(AcceptedInput::CudaC {
                source,
                entry_point,
            });
        }
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options,
        } => {
            return Ok(AcceptedInput::CudaCWithOptions {
                source,
                entry_point,
                include_paths: options.include_paths,
                fmad: options.fmad,
                seed: options.seed,
            });
        }
        PipelineInput::Ptx {
            source,
            entry_point,
        } => {
            return Ok(AcceptedInput::Ptx {
                source,
                entry_point,
            });
        }
        PipelineInput::Wgsl { .. } => {
            return Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            });
        }
        PipelineInput::Msl { .. } => ("Msl", ""),
        PipelineInput::SpirV { .. } => ("SpirV", ""),
        PipelineInput::Dxil { .. } => ("Dxil", ""),
        PipelineInput::MslSpecialized { .. } => ("MslSpecialized", ""),
        PipelineInput::MslWithOptions { .. } => ("MslWithOptions", ""),
        PipelineInput::MslSpecializedWithOptions { .. } => {
            ("MslSpecializedWithOptions", " is Metal-only and")
        }
        _ => {
            return Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            });
        }
    };
    Err(ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason: format!(
            "pipeline input {variant}{note} is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx"
        ),
    })
}

/// `layout.slots` に重複した番号が無いことを照らす。最初に重複した番号で `InvalidArgument`。
/// `create_pipeline` が入力の分類の次に呼ぶ。
fn check_unique_slots(slots: &[u32]) -> Result<(), ContractError> {
    let mut seen = HashSet::new();
    for &slot in slots {
        if !seen.insert(slot) {
            return Err(ContractError::InvalidArgument(format!(
                "duplicate slot in binding layout: {slot}"
            )));
        }
    }
    Ok(())
}

/// 能力の要求つきの生成の受け付け。宣言の誤り、入力の分類、`slots` の重複、能力の順に照らす。
/// 下位の API は呼ばない。`CudaDevice::create_pipeline_requiring` が NVRTC と下位の呼び出しの前に呼ぶ。
/// 通れば受け付けた入力と、宣言をまとめた要求の列を返す（TASK-178）。
fn accept_pipeline_request<'a, C: Capabilities + ?Sized>(
    caps: &C,
    input: &PipelineInput<'a>,
    layout: &BindingLayout,
    requirements: &[Requirement],
) -> Result<(AcceptedInput<'a>, Vec<Requirement>), ContractError> {
    let merged = merge_requirements(&[], requirements)?;
    let accepted = classify_pipeline_input(input)?;
    check_unique_slots(&layout.slots)?;
    check_requirements(caps, &merged)?;
    Ok((accepted, merged))
}

/// ソースと入口名に NUL のバイトが無いことを照らす。下位の API へ文字列を渡す前の検査で、
/// `module_input` が `CudaC` の入力でコンパイルの前に呼ぶ。ソースを先に見る。
fn check_no_nul(source: &str, entry_point: &str) -> Result<(), ContractError> {
    if source.contains('\0') {
        return Err(ContractError::ArtifactRejected {
            kind: "cuda-c",
            reason: "CUDA C source contains a NUL byte".to_string(),
        });
    }
    if entry_point.contains('\0') {
        return Err(ContractError::ArtifactRejected {
            kind: "function",
            reason: "entry point contains a NUL byte".to_string(),
        });
    }
    Ok(())
}

/// PTX のテキストと入口名に NUL のバイトが無いことを照らす。下位の API へ文字列を渡す前の検査で、
/// `module_input` が `Ptx` の入力で読み込む PTX を作る前に呼ぶ。テキストを先に見る。
fn check_ptx_no_nul(source: &str, entry_point: &str) -> Result<(), ContractError> {
    if source.contains('\0') {
        return Err(ContractError::ArtifactRejected {
            kind: "module",
            reason: "PTX source contains a NUL byte".to_string(),
        });
    }
    if entry_point.contains('\0') {
        return Err(ContractError::ArtifactRejected {
            kind: "function",
            reason: "entry point contains a NUL byte".to_string(),
        });
    }
    Ok(())
}

/// NVRTC に渡すオプションを compute capability から組み立てる。`compile_cuda_c` から呼ばれる。
/// 渡すのは `--gpu-architecture` の 1 つだけ。負の値は `BackendFailure`。
fn compile_options(capability: (i32, i32)) -> Result<CompileOptions, ContractError> {
    let (major, minor) = capability;
    if major < 0 || minor < 0 {
        return Err(ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail: format!("invalid compute capability {major}.{minor}"),
        });
    }
    Ok(CompileOptions {
        options: vec![format!("--gpu-architecture=compute_{major}{minor}")],
        ..CompileOptions::default()
    })
}

/// NVRTC の共有ライブラリが読み込めるかを返す。`compile_cuda_c` がコンパイルの前に呼ぶ。
fn nvrtc_library_present() -> bool {
    // SAFETY: `is_culib_present` は NVRTC の共有ライブラリの名前の候補を順に読み込み、1 つでも読めれば
    // その場で閉じて `true` を返す。ポインタを受けず、呼び出しの前に満たす不変条件は無い。
    // 読み込みが走らせる初期化子は、以後のコンパイルが読み込むものと同じライブラリのものだけ。
    // 読み込み先は OS の検索規則で決まるので、検索パスの内容をプロセスの環境が信頼している前提に立つ。
    unsafe { cudarc::nvrtc::sys::is_culib_present() }
}

/// device の作成で読んだ NVRTC の版の問合せの結果。`pipeline_cache_key` の `CudaC` のキーと、
/// `compile_with_nvrtc` の照らしが読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NvrtcVersion {
    /// 問合せが返した版。
    Known { major: i32, minor: i32 },
    /// NVRTC の共有ライブラリが読み込めなかった（問い合わせていない）。
    LibraryMissing,
    /// 問合せが失敗した。値は `nvrtcVersion` の結果コード。
    QueryFailed(cudarc::nvrtc::sys::nvrtcResult),
    /// 問合せの呼び出しが panic した。
    QueryPanicked,
}

/// `nvrtcVersion` を呼び、NVRTC の版（major・minor）を返す。
/// `read_nvrtc_version` が、NVRTC のライブラリが読めることを確かめた後にだけ呼ぶ。
fn query_nvrtc_version() -> Result<(i32, i32), cudarc::nvrtc::sys::nvrtcResult> {
    let mut major: std::ffi::c_int = 0;
    let mut minor: std::ffi::c_int = 0;
    // SAFETY: `nvrtcVersion` は `int` の書き込み先のポインタを 2 つ受け、成功のときだけそこへ版を書く。
    // 渡すのはこの関数の 2 つの局所変数への排他の参照から作った別々のポインタで、呼び出しの間だけ有効で、
    // ほかから読み書きされない。NVRTC のライブラリか関数が見つからないとき、cudarc の読み込みは関数を呼ばずに
    // panic する（未定義動作にはならない。`read_nvrtc_version` が受ける）。
    let code = unsafe { cudarc::nvrtc::sys::nvrtcVersion(&mut major, &mut minor) };
    match code {
        cudarc::nvrtc::sys::nvrtcResult::NVRTC_SUCCESS => Ok((major, minor)),
        failed => Err(failed),
    }
}

/// NVRTC の版の問合せの結果を作る。ライブラリが読めなければ問い合わせずに `LibraryMissing`、
/// 問合せの失敗は結果コード、問合せの panic は `QueryPanicked` にして、どれも device の作成を失敗させない。
/// 閉包で受けるので、単体試験からは NVRTC に触らず呼べる。`open_device` が呼ぶ。
fn read_nvrtc_version(
    present: bool,
    query: impl FnOnce() -> Result<(i32, i32), cudarc::nvrtc::sys::nvrtcResult>,
) -> NvrtcVersion {
    if !present {
        return NvrtcVersion::LibraryMissing;
    }
    match catch_unwind(AssertUnwindSafe(query)) {
        Ok(Ok((major, minor))) => NvrtcVersion::Known { major, minor },
        Ok(Err(code)) => NvrtcVersion::QueryFailed(code),
        Err(_) => NvrtcVersion::QueryPanicked,
    }
}

/// 保持した NVRTC の版の問合せの結果を、`CudaC` のコンパイルの前に照らす。`compile_with_nvrtc` から呼ばれる。
/// ライブラリが無いときは `Unsupported`、問合せの失敗は `op` が `nvrtcVersion` の `BackendFailure`。
fn nvrtc_version_gate(version: NvrtcVersion) -> Result<(i32, i32), ContractError> {
    match version {
        NvrtcVersion::Known { major, minor } => Ok((major, minor)),
        NvrtcVersion::LibraryMissing => Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BACKEND,
        }),
        NvrtcVersion::QueryFailed(code) => Err(ContractError::BackendFailure {
            op: "nvrtcVersion",
            backend: BACKEND,
            detail: format!("{code:?}"),
        }),
        NvrtcVersion::QueryPanicked => Err(ContractError::BackendFailure {
            op: "nvrtcVersion",
            backend: BACKEND,
            detail: "call panicked".into(),
        }),
    }
}

/// `pipeline_cache_key` のキーを組み立てる。device にも CUDA の API にも触らない。
///
/// `CudaC`・`CudaCWithOptions`・`Ptx` で `Some` を返し、ほかの入力は `None`。`CudaC` は `nvrtc` が `Known` でないとき、または
/// `compile_options` が失敗するときも `None`。`CudaCWithOptions` は `nvrtc` が `Known` でないとき、または `nvrtc_options` が
/// 失敗するとき（負の compute capability・空または NUL を含む置き場所）と、置き場所が 1 件でもあるとき（改行を含む置き場所も同じ）も `None`
/// （置き場所の先のヘッダの内容はキーに入らないため、ヘッダを更新しても同じキーのままになることを避ける）。`source_hash` はソースのバイト列の `sha256_u64`、`target` は `"cuda-ptx"`、
/// `specialization_hash` は `entry=<入口名>` の `sha256_u64`、`bounds_checked` は引数の値、`driver_version` は
/// `driver_version` の 10 進の文字列の `sha256_u64` の `Some`。`CudaC` は `compiler_id` が `"nvrtc"`、`compiler_version` が
/// `nvrtc <major>.<minor>` の `sha256_u64`、`options_hash` が `compile_options` の列を改行でつないだ文字列の `sha256_u64`。
/// `CudaCWithOptions` は `compiler_id`・`compiler_version` が `CudaC` と同じで、`options_hash` が `nvrtc_options` の列を
/// 改行でつないだ文字列の `sha256_u64`。
/// `Ptx` は `compiler_id` が `"cuda-driver-jit"`、`compiler_version` が `driver_version` の欄と同じ値、`options_hash` が
/// compute capability の `sm=<major>.<minor>` の `sha256_u64`。
fn cuda_cache_key(
    input: &PipelineInput<'_>,
    bounds_checked: bool,
    capability: (i32, i32),
    driver_version: i32,
    nvrtc: NvrtcVersion,
) -> Option<CacheKey> {
    let driver = sha256_u64(driver_version.to_string().as_bytes());
    let (source, entry_point, compiler_id, compiler_version, options) = match input {
        PipelineInput::CudaC {
            source,
            entry_point,
        } => {
            let NvrtcVersion::Known { major, minor } = nvrtc else {
                return None;
            };
            let options = compile_options(capability).ok()?.options.join("\n");
            (
                *source,
                *entry_point,
                "nvrtc",
                sha256_u64(format!("nvrtc {major}.{minor}").as_bytes()),
                options,
            )
        }
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options,
        } => {
            let NvrtcVersion::Known { major, minor } = nvrtc else {
                return None;
            };
            // 置き場所の先のヘッダの内容はキーに入らず、ヘッダを更新しても同じキーのままになる。置き場所を使う入力はキーを返さない。
            // 置き場所が空のときは、列に改行を含む要素が無いので、改行でつないでも列の境界は一意に決まる。
            if !options.include_paths.is_empty() {
                return None;
            }
            let options = nvrtc_options(capability, options).ok()?.join("\n");
            (
                *source,
                *entry_point,
                "nvrtc",
                sha256_u64(format!("nvrtc {major}.{minor}").as_bytes()),
                options,
            )
        }
        PipelineInput::Ptx {
            source,
            entry_point,
        } => {
            let (major, minor) = capability;
            (
                *source,
                *entry_point,
                "cuda-driver-jit",
                driver,
                format!("sm={major}.{minor}"),
            )
        }
        _ => return None,
    };
    Some(CacheKey {
        source_hash: sha256_u64(source.as_bytes()),
        compiler_id,
        compiler_version,
        target: "cuda-ptx",
        options_hash: sha256_u64(options.as_bytes()),
        bounds_checked,
        specialization_hash: sha256_u64(format!("entry={entry_point}").as_bytes()),
        driver_version: Some(driver),
    })
}

/// 成果物の読み込み系の失敗を写す。入力の成果物に原因があるときだけ `ArtifactRejected`、
/// それ以外（メモリ不足・device や context の異常・内部エラーなど）は `BackendFailure`。
fn artifact_failure(
    kind: &'static str,
    call: &'static str,
    caused_by_artifact: bool,
    detail: impl std::fmt::Debug,
) -> ContractError {
    if caused_by_artifact {
        ContractError::ArtifactRejected {
            kind,
            reason: format!("{call}: {detail:?}"),
        }
    } else {
        backend_failure(call, detail)
    }
}

/// ドライバのコードが入力の成果物に原因のあるものかを返す。`load_module` / `load_function` の失敗の分類に使う。
fn driver_error_is_artifact_cause(e: &DriverError) -> bool {
    use cudarc::driver::sys::CUresult;
    matches!(
        e.0,
        CUresult::CUDA_ERROR_INVALID_PTX
            | CUresult::CUDA_ERROR_INVALID_IMAGE
            | CUresult::CUDA_ERROR_NO_BINARY_FOR_GPU
            | CUresult::CUDA_ERROR_UNSUPPORTED_PTX_VERSION
            | CUresult::CUDA_ERROR_NOT_FOUND
    )
}

/// NVRTC のコードが入力のソースやオプションに原因のあるものかを返す。`nvrtc_failure` の分類に使う。
fn nvrtc_code_is_artifact_cause(code: cudarc::nvrtc::sys::nvrtcResult) -> bool {
    use cudarc::nvrtc::sys::nvrtcResult;
    matches!(
        code,
        nvrtcResult::NVRTC_ERROR_COMPILATION
            | nvrtcResult::NVRTC_ERROR_INVALID_PROGRAM
            | nvrtcResult::NVRTC_ERROR_INVALID_OPTION
            | nvrtcResult::NVRTC_ERROR_INVALID_INPUT
    )
}

/// NVRTC の失敗を、失敗した呼び出しの名前を付けて写す。`compile_cuda_c` から呼ばれる。
fn nvrtc_failure(e: CompileError) -> ContractError {
    let (call, code) = match &e {
        CompileError::CreationError(n) => ("nvrtcCreateProgram", n.0),
        CompileError::CompileError { nvrtc, .. } => ("nvrtcCompileProgram", nvrtc.0),
        CompileError::GetLogError(n) => ("nvrtcGetProgramLog", n.0),
        CompileError::GetPtxError(n) => ("nvrtcGetPTX", n.0),
        CompileError::DestroyError(n) => ("nvrtcDestroyProgram", n.0),
    };
    artifact_failure("cuda-c", call, nvrtc_code_is_artifact_cause(code), e)
}

/// パイプラインの生成でドライバや NVRTC を呼ぶ閉包の panic を `BackendFailure` に変える。
/// panic の payload は載せない。unwind するビルドで効く（`panic=abort` のビルドでは abort になる）。
fn guard_pipeline_panic<T>(
    f: impl FnOnce() -> Result<T, ContractError>,
) -> Result<T, ContractError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail: "driver call panicked".into(),
        })
    })
}

/// CUDA C のソースを、既定の capability の引数（`compile_options`）だけで `run_nvrtc` 経由で PTX にする。
/// ライブラリが無ければ `Unsupported`。`CudaDevice::compile_with_nvrtc` と `CudaDevice::try_probe_row` から呼ばれる。
fn compile_cuda_c(source: &str, capability: (i32, i32)) -> Result<Ptx, ContractError> {
    run_nvrtc(source, compile_options(capability)?)
}

/// 組み立て済みの引数の列（`--gpu-architecture` を含む）で CUDA C を PTX にする。`compile_with_nvrtc` から呼ばれる。
fn compile_cuda_c_with_options(source: &str, list: Vec<String>) -> Result<Ptx, ContractError> {
    run_nvrtc(source, options_only(list))
}

/// 引数の列だけを持つ `CompileOptions`。型つきの欄は既定のままにして、列の順をそのまま NVRTC に渡す。
fn options_only(list: Vec<String>) -> CompileOptions {
    CompileOptions {
        options: list,
        ..CompileOptions::default()
    }
}

/// PTX を作る `compile_ptx_with_opts` の呼び出し口。ライブラリが無ければ `Unsupported`。
fn run_nvrtc(source: &str, options: CompileOptions) -> Result<Ptx, ContractError> {
    if !nvrtc_library_present() {
        return Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BACKEND,
        });
    }
    guard_pipeline_panic(|| {
        cudarc::nvrtc::compile_ptx_with_opts(source, options).map_err(nvrtc_failure)
    })
}

/// `create_pipeline` の `Unsupported` の操作名を `compile_diagnostics` に直す。ほかの値はそのまま返す。
fn rename_unsupported_for_diagnostics(err: ContractError) -> ContractError {
    match err {
        ContractError::Unsupported {
            op: "create_pipeline",
            backend,
        } => ContractError::Unsupported {
            op: "compile_diagnostics",
            backend,
        },
        other => other,
    }
}

/// NVRTC の結果からコンパイルのログを取り出す。成功は `None`、`CompileError::CompileError` は
/// `nvrtc` のコードが入力に原因のあるもの（`nvrtc_code_is_artifact_cause`）ならログ（UTF-8 でないバイトは置き換える）、
/// メモリ不足・内部エラーなどの実行の障害とほかの失敗は `nvrtc_failure` の値の `Err`。
fn nvrtc_log_outcome(result: Result<Ptx, CompileError>) -> Result<Option<String>, ContractError> {
    match result {
        Ok(_) => Ok(None),
        Err(CompileError::CompileError { nvrtc, log, .. })
            if nvrtc_code_is_artifact_cause(nvrtc.0) =>
        {
            Ok(Some(log.to_string_lossy().into_owned()))
        }
        Err(e) => Err(nvrtc_failure(e)),
    }
}

/// コンパイルのログを取り出す NVRTC の呼び出し口。ライブラリが無ければ `Unsupported { op: "compile_diagnostics" }`、
/// 呼び出しの panic は `BackendFailure`。
fn run_nvrtc_log(source: &str, options: CompileOptions) -> Result<Option<String>, ContractError> {
    if !nvrtc_library_present() {
        return Err(ContractError::Unsupported {
            op: "compile_diagnostics",
            backend: BACKEND,
        });
    }
    guard_pipeline_panic(|| {
        nvrtc_log_outcome(cudarc::nvrtc::compile_ptx_with_opts(source, options))
    })
}

/// `CudaCWithOptions` の欄から `CudaCOptions` を組み直す。`module_input` と `diagnostics_for_input` が共用する。
fn cuda_c_options<'a>(
    include_paths: &'a [&'a str],
    fmad: bool,
    seed: Option<u64>,
) -> CudaCOptions<'a> {
    let mut options = CudaCOptions::new()
        .with_include_paths(include_paths)
        .with_fmad(fmad);
    if let Some(seed) = seed {
        options = options.with_seed(seed);
    }
    options
}

/// `compile_diagnostics` の本体。device に触れず、NVRTC の呼び出し口を `compile` で受ける。
/// 入力の分類、ソースと入口名の NUL、`slots` の重複、`CudaCWithOptions` の列の組み立ての順に照らし、
/// 通れば `compile` を 1 回だけ呼ぶ。`compile` が `None`（成功）なら空の一覧、`Some(ログ)` なら `diagnostics_from_log` の一覧。
/// `Ptx` の入力は `Unsupported { op: "compile_diagnostics" }`。
fn diagnostics_for_input(
    input: &PipelineInput<'_>,
    layout: &BindingLayout,
    capability: (i32, i32),
    compile: impl FnOnce(&str, Option<Vec<String>>) -> Result<Option<String>, ContractError>,
) -> Result<Vec<CompileDiagnostic>, ContractError> {
    let accepted = classify_pipeline_input(input).map_err(rename_unsupported_for_diagnostics)?;
    let (source, entry_point, options) = match accepted {
        AcceptedInput::CudaC {
            source,
            entry_point,
        } => (source, entry_point, None),
        AcceptedInput::CudaCWithOptions {
            source,
            entry_point,
            include_paths,
            fmad,
            seed,
        } => (source, entry_point, Some((include_paths, fmad, seed))),
        AcceptedInput::Ptx { .. } => {
            return Err(ContractError::Unsupported {
                op: "compile_diagnostics",
                backend: BACKEND,
            });
        }
    };
    if source.contains('\0') {
        return Err(ContractError::InvalidArgument(
            "CUDA C source must not contain a NUL byte".to_string(),
        ));
    }
    if entry_point.contains('\0') {
        return Err(ContractError::InvalidArgument(
            "entry point must not contain a NUL byte".to_string(),
        ));
    }
    check_unique_slots(&layout.slots)?;
    let list = match options {
        None => None,
        Some((include_paths, fmad, seed)) => Some(nvrtc_options(
            capability,
            &cuda_c_options(include_paths, fmad, seed),
        )?),
    };
    Ok(match compile(source, list)? {
        None => Vec::new(),
        Some(log) => nvrtc_diagnostics::diagnostics_from_log(&log),
    })
}

/// 受け付けた入力から、読み込む PTX と入口名を作る。`CudaC` はソースと入口名の NUL のバイトを照らしてから
/// `compile(source, None)` を 1 回呼ぶ。`CudaCWithOptions` は同じ NUL の照らしの後に `nvrtc_options` で列を作り、
/// `compile(source, Some(列))` を 1 回だけ呼ぶ（失敗は再試行せずそのまま返す）。`Ptx` はテキストと入口名の NUL のバイトを照らし、`compile` を呼ばずにテキストを
/// そのまま PTX にする。`ComputeOps::create_pipeline` が device の NVRTC の呼び出し口を `compile` に渡して呼ぶ。
fn module_input<'a>(
    accepted: AcceptedInput<'a>,
    capability: (i32, i32),
    compile: impl FnOnce(&str, Option<Vec<String>>) -> Result<Ptx, ContractError>,
) -> Result<(Ptx, &'a str), ContractError> {
    match accepted {
        AcceptedInput::CudaC {
            source,
            entry_point,
        } => {
            check_no_nul(source, entry_point)?;
            Ok((compile(source, None)?, entry_point))
        }
        AcceptedInput::CudaCWithOptions {
            source,
            entry_point,
            include_paths,
            fmad,
            seed,
        } => {
            check_no_nul(source, entry_point)?;
            let options = cuda_c_options(include_paths, fmad, seed);
            let list = nvrtc_options(capability, &options)?;
            Ok((compile(source, Some(list))?, entry_point))
        }
        AcceptedInput::Ptx {
            source,
            entry_point,
        } => {
            check_ptx_no_nul(source, entry_point)?;
            Ok((Ptx::from_src(source), entry_point))
        }
    }
}

/// 読み込む PTX のテキスト。NVRTC の出力は最初の NUL までを UTF-8 として読み、`from_src` のテキストはそのまま返す。
/// テキストにできないとき（UTF-8 でない・CUBIN など）は `None`。`create_pipeline_requiring` が読み込みの前に呼ぶ（TASK-530）。
fn ptx_text(ptx: &Ptx) -> Option<String> {
    match ptx.as_bytes() {
        Some(bytes) => {
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            std::str::from_utf8(&bytes[..end]).ok().map(str::to_owned)
        }
        None => catch_unwind(AssertUnwindSafe(|| ptx.to_src())).ok(),
    }
}

/// `ptx_text` の中に `entry_point` の宣言が無いと確定したときだけ `ArtifactRejected { kind: "function" }` を返す。
/// 宣言がある・判定できない・テキストが無いときは `Ok(())`（下位の API の判定に委ねる）。
fn reject_undeclared_entry(ptx_text: Option<&str>, entry_point: &str) -> Result<(), ContractError> {
    match ptx_text.map(|text| lookup_entry(text, entry_point)) {
        Some(EntryLookup::Absent) => Err(ContractError::ArtifactRejected {
            kind: "function",
            reason: format!("entry point {entry_point:?} is not declared in the PTX"),
        }),
        _ => Ok(()),
    }
}

/// モジュールの読み込み、入口名の判定、関数の取り出し、取り出した関数の照らし、の順に呼ぶ。
/// 失敗したらその値を返して後ろを呼ばない。`create_pipeline_requiring` から呼ばれる。
fn load_entry_in_order<M, F>(
    ptx_text: Option<&str>,
    entry_point: &str,
    load_module: impl FnOnce() -> Result<M, ContractError>,
    load_function: impl FnOnce(&M) -> Result<F, ContractError>,
    check_function: impl FnOnce(&F) -> Result<(), ContractError>,
) -> Result<(M, F), ContractError> {
    let module = load_module()?;
    reject_undeclared_entry(ptx_text, entry_point)?;
    let function = load_function(&module)?;
    check_function(&function)?;
    Ok((module, function))
}

/// 投入済みの表の 1 件の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupState {
    Pending,
    Completed,
    Failed,
}

/// event の完了を待たずに問い合わせる。問合せの失敗と panic は `Failed`。
///
/// 投入済みの表は event を `Arc` で持ち、再利用の一覧は値で持つので、どちらからも呼べる形にする。
/// device の `Drop` と `gpu_timing` が使う。ほかの device の操作は sticky error を見る `CudaDevice::classify_event` を使う。
fn event_state<E: std::borrow::Borrow<CudaEvent>>(event: &E) -> GroupState {
    let event: &CudaEvent = event.borrow();
    match catch_unwind(AssertUnwindSafe(|| event.try_is_complete())) {
        Ok(Ok(true)) => GroupState::Completed,
        Ok(Ok(false)) => GroupState::Pending,
        Ok(Err(_)) | Err(_) => GroupState::Failed,
    }
}

/// 1 回の投入の開始と終了の event。どちらも時刻つきで同じ stream に記録する。
///
/// 完了の判定は終了の event で行い（`Borrow<CudaEvent>`）、開始の event は表から外れるのと同時に手放す。
struct SubmissionSpan<E> {
    /// 積み込みの前に記録した event。
    #[cfg_attr(not(any(test, feature = "native-blocking-wait")), allow(dead_code))]
    start: Arc<E>,
    /// 積み込みの後に記録した event。
    end: Arc<E>,
}

impl<E> Clone for SubmissionSpan<E> {
    fn clone(&self) -> Self {
        Self {
            start: Arc::clone(&self.start),
            end: Arc::clone(&self.end),
        }
    }
}

impl std::borrow::Borrow<CudaEvent> for SubmissionSpan<CudaEvent> {
    fn borrow(&self) -> &CudaEvent {
        &self.end
    }
}

/// 開始・終了の event を記録して間に積み込みを挟み、組を返す。
///
/// 開始の記録が失敗したら `launch`・`end` を呼ばない。`launch` が失敗したら `end` を呼ばない。
fn bracket_launch<E>(
    start: impl FnOnce() -> Result<E, ContractError>,
    launch: impl FnOnce() -> Result<(), ContractError>,
    end: impl FnOnce() -> Result<E, ContractError>,
) -> Result<SubmissionSpan<E>, ContractError> {
    let start = Arc::new(start()?);
    launch()?;
    let end = Arc::new(end()?);
    Ok(SubmissionSpan { start, end })
}

/// 投入ごとの時刻の表の件数の上限。超えたら通し番号の最も小さいものから捨てる。
#[cfg(any(test, feature = "native-blocking-wait"))]
const TIMING_TABLE_MAX: usize = 1024;

/// 経過のミリ秒の組を、秒の組に直す。負・非有限の値と、終了が開始より前の組は `None`。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn span_seconds(start_ms: f32, end_ms: f32) -> Option<(f64, f64)> {
    let start = f64::from(start_ms) / 1000.0;
    let end = f64::from(end_ms) / 1000.0;
    (start.is_finite() && end.is_finite() && start >= 0.0 && end >= start).then_some((start, end))
}

/// 時刻を残すのは、期限なしの待ちが `Ok` を返したときだけ。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn records_timing(
    timeout: Option<std::time::Duration>,
    result: &Result<(), ContractError>,
) -> bool {
    timeout.is_none() && result.is_ok()
}

/// `gpu_timing` の返し。ロスト済みと別 device・世代違いの印は `Unavailable`、ほかは表の問合せ。
fn gpu_timing_of<G>(
    lost: bool,
    owner_ok: bool,
    subs: &Submissions<G>,
    sequence: u64,
    classify: impl Fn(&G) -> GroupState,
) -> GpuTiming {
    if lost || !owner_ok {
        return GpuTiming::Unavailable;
    }
    subs.timing_of(sequence, classify)
}

/// 投入済みの表。投入の通し番号は device ごとに 1 から払い出す。
///
/// `G` は 1 回の投入の完了を表す値で、本物では投入の開始・終了の event の組 `SubmissionSpan`、試験では偽の状態。
/// 回収されるまで保持する。
struct Submissions<G> {
    /// 次に払い出す通し番号。
    next_sequence: u64,
    /// この番号以下は回収済み（失敗の集合にあるものを除き完了）。
    watermark: u64,
    /// 通し番号から完了の値への表。
    pending: BTreeMap<u64, G>,
    /// 失敗として回収した通し番号。
    failed: BTreeSet<u64>,
    /// 終端を待つ登録済みの callback。通し番号と、登録した印の世代と組で持つ。
    callbacks: Vec<(u64, u64, CompletionCallback)>,
    /// 配達を待つ読み戻し。登録の順に持つ。
    readbacks: Vec<ReadbackWait>,
    /// 直近の `reclaim` で未完了のまま止まった先頭の番号。同じ錠の間はその判定を使い、再び問い合わせない。
    stalled: Option<u64>,
    /// `wait_blocking` の待ちが失敗した通し番号と、その呼び出しが返した値。
    wait_failures: BTreeMap<u64, ContractError>,
    /// 解決を含み、完了を観測した呼び出しの中でホストが解決先へ書き終えていない通し番号。完了を返さない。
    host_writes_due: BTreeSet<u64>,
    /// `wait_blocking` が残した投入ごとの GPU 側の開始・終了（秒）。件数は `TIMING_TABLE_MAX` まで。
    timings: BTreeMap<u64, (f64, f64)>,
}

/// `on_complete` に渡された callback。
type CompletionCallback = Box<dyn FnOnce(CompletionState) + Send>;

/// 配達待ちの読み戻しが、結果の領域か失敗を受け取る callback。
type ReadbackCallback = Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>;

/// 配達を待つ読み戻し 1 件。登録の時点のバッファの識別子・世代と device の世代、待つ投入の通し番号を持つ。
struct ReadbackWait {
    /// 読み戻すバッファの識別子。
    buffer_id: u64,
    /// 登録の時点のバッファの世代。
    buffer_generation: u64,
    /// 登録の時点の device の世代。
    device_generation: u64,
    /// 読み出しの開始位置（バイト）。
    src_offset: u64,
    /// 読み出す長さ（バイト）。
    byte_len: u64,
    /// 完了を待つ投入の通し番号。
    wait_sequence: u64,
    /// 登録の前に確保した結果の領域。
    out: Vec<u8>,
    /// 配達の値を受け取る callback。
    callback: ReadbackCallback,
}

/// 別の stream に転送を積み終え、完了を待っている読み戻し 1 件。
///
/// 完了は `event` の問合せで確かめ、待たない。バッファの印は完了の値を決めるまで残す。
/// フィールドは、固定領域の `Drop`（自分の転送の終わりを待つ）が stream と領域の写しの解放より先になる順に並べる。
struct InFlightRead {
    /// 転送の書き込み先。
    pinned: PinnedHostSlice<u8>,
    /// 転送の後に記録した完了の印。
    event: CudaEvent,
    /// 読み戻すバッファの識別子。印を外すときに使う。
    buffer_id: u64,
    /// 転送を積んだ時点の device の世代。
    judged: u64,
    /// 登録の前に確保した結果の領域。
    out: Vec<u8>,
    /// 配達の値を受け取る callback。
    callback: ReadbackCallback,
    /// 転送に使った stream。転送の間は生かす。
    _stream: Arc<CudaStream>,
    /// 読む元の領域の写し。転送の間は生かす。
    _slice: Arc<CudaSlice<u8>>,
}

/// 配達待ちの読み戻しの判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadbackJudgement {
    /// 待つ投入が完了した。
    Ready,
    /// 待つ投入が失敗した。
    Failed,
    /// 登録の世代が古い。
    Lost,
}

impl<G> Submissions<G> {
    /// 何も投入していない表。
    fn new() -> Self {
        Self {
            next_sequence: 1,
            watermark: 0,
            pending: BTreeMap::new(),
            failed: BTreeSet::new(),
            callbacks: Vec::new(),
            readbacks: Vec::new(),
            stalled: None,
            wait_failures: BTreeMap::new(),
            host_writes_due: BTreeSet::new(),
            timings: BTreeMap::new(),
        }
    }

    /// 通し番号の完了状態。呼ぶ前に `reclaim` しておく。
    ///
    /// `reclaim` が未完了で止まった先頭は、再び問い合わせずに `Pending` とする
    /// （問合せの再読みで表に残ったまま完了と判定されるのを防ぐ）。
    ///
    /// 表にあれば列の状態、失敗の集合にある番号と払い出していない番号（0 を含む）は `Lost`、
    /// 回収済みの他は `Complete`。
    /// `wait_blocking` の待ちが失敗した番号は、表にあっても `Lost`。
    fn state_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> CompletionState {
        if self.wait_failures.contains_key(&sequence) {
            return CompletionState::Lost;
        }
        if self.host_writes_due.contains(&sequence) {
            return CompletionState::Pending;
        }
        if let Some(group) = self.pending.get(&sequence) {
            if self.stalled == Some(sequence) {
                return CompletionState::Pending;
            }
            return match classify(group) {
                GroupState::Pending => CompletionState::Pending,
                GroupState::Completed => CompletionState::Complete,
                GroupState::Failed => CompletionState::Lost,
            };
        }
        if self.failed.contains(&sequence) || sequence == 0 || sequence >= self.next_sequence {
            CompletionState::Lost
        } else {
            CompletionState::Complete
        }
    }

    /// 回収してから通し番号の完了状態を返す。単体の試験が使う。
    #[cfg(test)]
    fn reclaim_and_state_of(
        &mut self,
        sequence: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> CompletionState {
        self.reclaim(&classify);
        self.state_of(sequence, classify)
    }

    /// 終端になった登録済みの callback を表から外して返す。呼ぶのは錠を放してから。
    ///
    /// 登録の世代が `current_generation` より小さいものは列の状態に関わらず `Lost`、大きいものは `Pending` で残す。
    fn take_ready(
        &mut self,
        current_generation: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> Vec<(CompletionCallback, CompletionState)> {
        let mut ready = Vec::new();
        for (sequence, generation, callback) in std::mem::take(&mut self.callbacks) {
            let state = match generation.cmp(&current_generation) {
                std::cmp::Ordering::Less => CompletionState::Lost,
                std::cmp::Ordering::Greater => CompletionState::Pending,
                std::cmp::Ordering::Equal => self.state_of(sequence, &classify),
            };
            match state {
                CompletionState::Pending => self.callbacks.push((sequence, generation, callback)),
                CompletionState::Complete => ready.push((callback, CompletionState::Complete)),
                CompletionState::Lost => ready.push((callback, CompletionState::Lost)),
            }
        }
        ready
    }

    /// 登録済みの callback を全て外して返す。device の破棄で `Lost` を通知するのに使う。
    fn take_all_callbacks(&mut self) -> Vec<CompletionCallback> {
        std::mem::take(&mut self.callbacks)
            .into_iter()
            .map(|(_, _, callback)| callback)
            .collect()
    }

    /// 登録の世代が `current_generation` より小さい callback を全部外し、`Lost` を付けて返す。呼ぶのは錠を放してから。
    fn take_stale(
        &mut self,
        current_generation: u64,
    ) -> Vec<(CompletionCallback, CompletionState)> {
        let mut stale = Vec::new();
        for (sequence, generation, callback) in std::mem::take(&mut self.callbacks) {
            if generation < current_generation {
                stale.push((callback, CompletionState::Lost));
            } else {
                self.callbacks.push((sequence, generation, callback));
            }
        }
        stale
    }

    /// 配達を待つ読み戻しを末尾に積む。
    fn register_readback(&mut self, wait: ReadbackWait) {
        self.readbacks.push(wait);
    }

    /// 配達の時点になった読み戻しを表から外し、判定を付けて返す。呼ぶのは錠を放してから。
    ///
    /// 登録の世代が `current_generation` より小さいものは列の状態に関わらず `Lost`、大きいものと未完了のものは残す。
    /// 同じ世代では、待つ投入が完了なら `Ready`、失敗なら `Failed`。
    fn take_due_readbacks(
        &mut self,
        current_generation: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> Vec<(ReadbackWait, ReadbackJudgement)> {
        let mut due = Vec::new();
        for wait in std::mem::take(&mut self.readbacks) {
            let judgement = match wait.device_generation.cmp(&current_generation) {
                std::cmp::Ordering::Less => Some(ReadbackJudgement::Lost),
                std::cmp::Ordering::Greater => None,
                std::cmp::Ordering::Equal => match self.state_of(wait.wait_sequence, &classify) {
                    CompletionState::Complete => Some(ReadbackJudgement::Ready),
                    CompletionState::Lost => Some(ReadbackJudgement::Failed),
                    CompletionState::Pending => None,
                },
            };
            match judgement {
                Some(judgement) => due.push((wait, judgement)),
                None => self.readbacks.push(wait),
            }
        }
        due
    }

    /// 登録の世代が `current_generation` より小さい読み戻しだけを外して返す。残りは順を保つ。
    fn take_stale_readbacks(&mut self, current_generation: u64) -> Vec<ReadbackWait> {
        let mut stale = Vec::new();
        for wait in std::mem::take(&mut self.readbacks) {
            if wait.device_generation < current_generation {
                stale.push(wait);
            } else {
                self.readbacks.push(wait);
            }
        }
        stale
    }

    /// 識別子と世代が一致する読み戻しだけを外して返す。残りは順を保つ。
    #[cfg_attr(not(test), allow(dead_code))]
    fn take_readbacks_of(&mut self, buffer_id: u64, buffer_generation: u64) -> Vec<ReadbackWait> {
        let mut taken = Vec::new();
        for wait in std::mem::take(&mut self.readbacks) {
            if wait.buffer_id == buffer_id && wait.buffer_generation == buffer_generation {
                taken.push(wait);
            } else {
                self.readbacks.push(wait);
            }
        }
        taken
    }

    /// 配達待ちの読み戻しを全て外して返す。
    fn take_all_readbacks(&mut self) -> Vec<ReadbackWait> {
        std::mem::take(&mut self.readbacks)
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

    /// 通し番号のバッファを、終わったものとして扱えないか。呼ぶ前に `reclaim` しておく。
    ///
    /// 投入済みの表に残る番号は真。回収が先頭で止まった後ろの番号は、完了していても真になる。
    /// 失敗として回収した番号と、`wait_blocking` の待ちが失敗した番号は、表から外れても真。
    fn is_unfinished(&self, sequence: u64) -> bool {
        self.pending.contains_key(&sequence)
            || self.failed.contains(&sequence)
            || self.wait_failures.contains_key(&sequence)
            || self.host_writes_due.contains(&sequence)
    }

    /// `wait_blocking` が待つ前に、通し番号から次の一歩を決める。呼ぶ前に `reclaim` しておく。表を変えない。
    ///
    /// 払い出していない番号（0 を含む）は `Unissued`、待ちが失敗した番号はその値、失敗の集合にある番号は
    /// `BackendFailure`、表にある番号と解決の書き込みが残る番号は `Wait`、回収済みの他は `Done`。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn wait_step(&self, sequence: u64) -> WaitStep {
        if sequence == 0 || sequence >= self.next_sequence {
            return WaitStep::Unissued {
                last: self.next_sequence.saturating_sub(1),
            };
        }
        if let Some(error) = self.wait_failures.get(&sequence) {
            return WaitStep::Failed(error.clone());
        }
        if self.failed.contains(&sequence) {
            return WaitStep::Failed(failed_wait_error());
        }
        // 解決の転送が残る番号も、終わるまでは待つ側に置く。
        if self.pending.contains_key(&sequence) || self.host_writes_due.contains(&sequence) {
            WaitStep::Wait
        } else {
            WaitStep::Done
        }
    }

    /// `wait_blocking` の待ちが失敗した番号に印を付ける。印を付けた番号には、最初に付けた値を持ち続ける。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn mark_wait_failure(&mut self, sequence: u64, error: ContractError) {
        self.wait_failures.entry(sequence).or_insert(error);
    }

    /// 通し番号の開始・終了（秒）を表に入れる。件数が上限を超えたら通し番号の最も小さいものから捨てる。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn record_timing(&mut self, sequence: u64, start: f64, end: f64) {
        self.timings.insert(sequence, (start, end));
        while self.timings.len() > TIMING_TABLE_MAX {
            self.timings.pop_first();
        }
    }

    /// 期限なしの待ちが `Ok` で終わった番号の時刻を残す。失敗した番号と、`span` が `None` の呼び出しは書かない。書いたら真。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn complete_wait(&mut self, sequence: u64, span: Option<(f64, f64)>) -> bool {
        if self.failed.contains(&sequence) || self.wait_failures.contains_key(&sequence) {
            return false;
        }
        let Some((start, end)) = span else {
            return false;
        };
        self.record_timing(sequence, start, end);
        true
    }

    /// `gpu_timing` の返し。表を変えず、回収もしない。
    ///
    /// 時刻があれば `Available`（回収の後も残る）。待ちが失敗した番号は `Unavailable`。解決の書き込みが残る番号は `Pending`。
    /// 表にある番号は `classify` の結果（未完了は `Pending`、完了は `Reclaimed`、失敗は `Unavailable`）。
    /// 失敗の集合にある番号と払い出していない番号（0 を含む）は `Unavailable`、回収済みの他は `Reclaimed`。
    fn timing_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> GpuTiming {
        if let Some(&(start_seconds, end_seconds)) = self.timings.get(&sequence) {
            return GpuTiming::Available {
                start_seconds,
                end_seconds,
            };
        }
        if self.wait_failures.contains_key(&sequence) {
            return GpuTiming::Unavailable;
        }
        if self.host_writes_due.contains(&sequence) {
            return GpuTiming::Pending;
        }
        if let Some(group) = self.pending.get(&sequence) {
            return match classify(group) {
                GroupState::Pending => GpuTiming::Pending,
                GroupState::Completed => GpuTiming::Reclaimed,
                GroupState::Failed => GpuTiming::Unavailable,
            };
        }
        if self.failed.contains(&sequence) {
            return GpuTiming::Unavailable;
        }
        if (1..=self.watermark).contains(&sequence) {
            GpuTiming::Reclaimed
        } else {
            GpuTiming::Unavailable
        }
    }

    /// 通し番号の昇順に、決着した先頭から表を外して watermark を進め、止まった先頭の番号を返す。
    ///
    /// 先頭が未完了なら後ろが完了していても回収しない。失敗は失敗の集合に移す。
    fn reclaim(&mut self, classify: impl Fn(&G) -> GroupState) -> Option<u64> {
        self.stalled = None;
        while let Some(entry) = self.pending.first_entry() {
            let sequence = *entry.key();
            match classify(entry.get()) {
                GroupState::Pending => {
                    self.stalled = Some(sequence);
                    return Some(sequence);
                }
                GroupState::Completed => {
                    entry.remove();
                }
                GroupState::Failed => {
                    entry.remove();
                    self.failed.insert(sequence);
                }
            }
            self.watermark = sequence;
        }
        None
    }
}

/// 解決の書き込みを 1 回進めた結果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteStep {
    /// 書き終えた（書くものが無い場合を含む）。
    Done,
    /// 転送が終わっていない。次の観測で続ける。
    Keep,
    /// 書けなかった。
    Failed,
}

/// 解決の書き込みの決着の 1 件。
enum HostWriteVerdict {
    /// 完了をまだ観測できていない。
    Keep,
    /// 書かずに外す（ロスト・失敗した投入）。
    Skip,
    /// 完了を観測した。書いてから外す。
    Write,
}

/// 書き込み待ちの通し番号を昇順に決着させる。呼ぶ前に `reclaim` しておく。
///
/// `write(通し番号, 書くか)` は解決先へ書き（書かないときは捕まえた値を捨てる）、`WriteStep` を返す。
/// `Done` は `host_writes_due` から外す。`Keep` は転送が終わっていないので `host_writes_due` に残す。
/// `Failed` は失敗の集合へ移す（書く場合は以後 `Lost`）。
/// ロスト済み・失敗した投入・完了の問合せが失敗した番号は書かずに外す（捨てる転送の終わりを確かめられなければ `Failed` として失敗の集合へ移す）。
/// 完了を観測した番号は書いてから決着させる。未完了と、回収が止まった先頭は残す。
fn settle_host_writes<G>(
    subs: &mut Submissions<G>,
    lost: bool,
    classify: impl Fn(&G) -> GroupState,
    mut write: impl FnMut(u64, bool) -> WriteStep,
) {
    let due: Vec<u64> = subs.host_writes_due.iter().copied().collect();
    for sequence in due {
        let abandoned =
            lost || subs.failed.contains(&sequence) || subs.wait_failures.contains_key(&sequence);
        let verdict = if abandoned {
            HostWriteVerdict::Skip
        } else {
            match subs.pending.get(&sequence) {
                None => HostWriteVerdict::Write,
                Some(_) if subs.stalled == Some(sequence) => HostWriteVerdict::Keep,
                Some(group) => match classify(group) {
                    GroupState::Completed => HostWriteVerdict::Write,
                    GroupState::Pending => HostWriteVerdict::Keep,
                    GroupState::Failed => HostWriteVerdict::Skip,
                },
            }
        };
        match verdict {
            HostWriteVerdict::Keep => {}
            HostWriteVerdict::Skip => {
                subs.host_writes_due.remove(&sequence);
                // 転送の終わりを確かめられなければ、番号を失敗の集合に残し、解決先の解放を保留し続ける。
                if write(sequence, false) == WriteStep::Failed {
                    subs.failed.insert(sequence);
                }
            }
            HostWriteVerdict::Write => match write(sequence, true) {
                WriteStep::Done => {
                    subs.host_writes_due.remove(&sequence);
                }
                WriteStep::Keep => {}
                WriteStep::Failed => {
                    subs.host_writes_due.remove(&sequence);
                    subs.pending.remove(&sequence);
                    subs.failed.insert(sequence);
                }
            },
        }
    }
}

/// 2 つの錠を「バッファの表 → 投入済みの表」の順に取り、`observe` で完了を観測してから返す。
fn lock_observed<A, B>(
    first: impl FnOnce() -> A,
    second: impl FnOnce() -> B,
    observe: impl FnOnce(&mut A, &mut B),
) -> (A, B) {
    let mut a = first();
    let mut b = second();
    observe(&mut a, &mut b);
    (a, b)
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

/// 失敗の集合にある番号に `wait_blocking` が返す値。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn failed_wait_error() -> ContractError {
    ContractError::BackendFailure {
        op: "wait_blocking",
        backend: BACKEND,
        detail: "the submission ended with an error".into(),
    }
}

/// 投入の記録の無い番号に `wait_blocking` が返す値。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn unissued_wait_error(requested: u64, last: u64) -> ContractError {
    ContractError::InvalidArgument(format!(
        "wait_blocking: sequence {requested} was not returned by submit on this device (last returned: {last})"
    ))
}

/// `wait_blocking` の待つ前の照らし。順は、ロスト済み（今の世代の `DeviceLost`）、別 device の印（`DeviceMismatch`）、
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

/// 期限つきの待ちで、event の完了を確かめ直す間に挟む時間の上限。
#[cfg(any(test, feature = "native-blocking-wait"))]
const WAIT_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_micros(200);

/// 期限つきの待ち。`probe` が `Pending` の間、`sleep` を挟んで確かめ直し、`elapsed` が `limit` に届いたら `Timeout`。
///
/// 1 回目の確かめは期限によらず行う。挟む時間は残りと `WAIT_POLL_INTERVAL` の短い方。
#[cfg(any(test, feature = "native-blocking-wait"))]
fn wait_until_limit(
    limit: std::time::Duration,
    mut probe: impl FnMut() -> CompletionState,
    mut elapsed: impl FnMut() -> std::time::Duration,
    mut sleep: impl FnMut(std::time::Duration),
) -> Result<CompletionState, ContractError> {
    loop {
        match probe() {
            CompletionState::Pending => {}
            done => return Ok(done),
        }
        let spent = elapsed();
        if spent >= limit {
            return Err(ContractError::Timeout);
        }
        sleep((limit - spent).min(WAIT_POLL_INTERVAL));
    }
}

/// コピー・クリアの offset と長さが守る倍数。
const BUFFER_TRANSFER_ALIGN: u64 = 4;

/// 記録したバッファ 1 本。識別子と払い出しの世代で指し、driver の型を持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordedBuffer {
    buffer_id: u64,
    generation: u64,
}

/// 記録先に積んだバッファのコピー・クリア 1 件。`copy_buffer_to_buffer`・`clear_buffer` が照らしの後に積む。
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
    /// `dispatch_ex` が照らしの後に積む dispatch 1 件（TASK-805）。
    Dispatch(DispatchRecord),
    /// `write_timestamp` が照らしの後に積む書き込み 1 件。投入で時刻つきの event を記録して枠に入れる。
    Timestamp {
        query_set: RecordedQuerySet,
        index: u32,
    },
    /// `resolve_query_set` が照らしの後に積む解決 1 件。長さ 0 は積まない。
    Resolve {
        query_set: RecordedQuerySet,
        first_query: u32,
        query_count: u32,
        dst: RecordedBuffer,
        dst_offset: u64,
    },
}

/// 記録した問合せの組。識別子と払い出しの世代で指し、event は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordedQuerySet {
    query_set_id: u64,
    generation: u64,
}

impl TransferRecord {
    /// この記録が触るバッファを並びの順に返す。投入の時の確かめと、最後に使った投入の更新に使う。
    fn buffers(&self) -> Vec<RecordedBuffer> {
        match self {
            TransferRecord::Copy { src, dst, .. } => vec![*src, *dst],
            TransferRecord::Clear { buffer, .. } => vec![*buffer],
            TransferRecord::Dispatch(dispatch) => dispatch
                .args
                .iter()
                .filter_map(|arg| match arg {
                    RecordedArg::Buffer { buffer, .. } => Some(*buffer),
                    RecordedArg::Constant { .. } => None,
                })
                .collect(),
            TransferRecord::Timestamp { .. } => Vec::new(),
            TransferRecord::Resolve { dst, .. } => vec![*dst],
        }
    }
}

/// 記録した dispatch の引数 1 件。カーネルの引数の並びの 1 つに当たり、driver の型を持たない。
#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedArg {
    /// 束縛のバッファ。ポインタは投入の時に表から解決し、`offset` を足す。
    Buffer {
        slot: u32,
        buffer: RecordedBuffer,
        offset: u64,
    },
    /// 定数。bytes は記録の時点の写し。
    Constant { slot: u32, bytes: Vec<u8> },
}

/// 記録した dispatch 1 件。引数は束縛と定数をあわせて slot の昇順に並べ、パイプラインは表の識別子で指す。
#[derive(Debug, Clone, PartialEq, Eq)]
struct DispatchRecord {
    pipeline: u64,
    args: Vec<RecordedArg>,
    grid: [u32; 3],
    block: [u32; 3],
    /// `ThreadgroupMemory` の各 `bytes` の合計（動的な共有メモリのバイト数）。
    shared_mem_bytes: u32,
}

/// `check_dispatch_record` に渡す束縛 1 件の事実。表の照らしを通った後の値。
#[derive(Debug, Clone, Copy)]
struct DispatchBufferArg {
    slot: u32,
    buffer: RecordedBuffer,
    offset: u64,
    /// 確保の長さ。`check_dispatch_extents` が `offset` と比べる。
    buffer_len: u64,
}

/// `dispatch_ex` の記録の時点の、slot・定数・共有メモリの照らし。device に触らない。
///
/// 照らす順は、slot（束縛・定数の順に slot ごとに重なり・配置に無い、その後で配置にあって渡されない）、定数の空、共有メモリの合計の
/// あふれ。最初に当たったものを
/// `dispatch_ex: ` を前置した `InvalidArgument` で返す。通れば、束縛と定数を slot の昇順に並べた記録を返す。
/// `offset` の範囲と定数の合計は `check_dispatch_extents` が照らす。
fn check_dispatch_record(
    pipeline: u64,
    layout_slots: &[u32],
    bindings: &[DispatchBufferArg],
    consts: &[(u32, &[u8])],
    dispatch_dims: [u32; 3],
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: &[u32],
) -> Result<DispatchRecord, ContractError> {
    let invalid = |msg: String| {
        Err(ContractError::InvalidArgument(format!(
            "dispatch_ex: {msg}"
        )))
    };
    let mut used = BTreeSet::new();
    for slot in bindings
        .iter()
        .map(|b| b.slot)
        .chain(consts.iter().map(|(slot, _)| *slot))
    {
        if !used.insert(slot) {
            return invalid(format!("duplicate slot in dispatch: {slot}"));
        }
        if !layout_slots.contains(&slot) {
            return invalid(format!("slot {slot} is not in the binding layout"));
        }
    }
    if let Some(slot) = layout_slots.iter().find(|slot| !used.contains(slot)) {
        return invalid(format!("slot {slot} of the binding layout is not provided"));
    }
    if let Some((slot, _)) = consts.iter().find(|(_, bytes)| bytes.is_empty()) {
        return invalid(format!("constant slot {slot} is empty"));
    }
    let Some(shared_mem_bytes) = threadgroup_memory
        .iter()
        .try_fold(0_u32, |total, bytes| total.checked_add(*bytes))
    else {
        return invalid("threadgroup memory total overflows".into());
    };
    let mut args: Vec<RecordedArg> = bindings
        .iter()
        .map(|b| RecordedArg::Buffer {
            slot: b.slot,
            buffer: b.buffer,
            offset: b.offset,
        })
        .chain(consts.iter().map(|(slot, bytes)| RecordedArg::Constant {
            slot: *slot,
            bytes: bytes.to_vec(),
        }))
        .collect();
    args.sort_by_key(|arg| match arg {
        RecordedArg::Buffer { slot, .. } | RecordedArg::Constant { slot, .. } => *slot,
    });
    Ok(DispatchRecord {
        pipeline,
        args,
        grid: dispatch_dims,
        block: threads_per_threadgroup,
        shared_mem_bytes,
    })
}

/// `dispatch_ex` の記録の時点の、`dispatch_dims` の照らし。device に触らない。
///
/// どれかの要素が 0 なら `dispatch_dims contains zero`、0 を含まずにどれかの要素が `max_dispatch_dims` の
/// 同じ軸の値を超えれば `dispatch_dims exceeds the limit` の `InvalidArgument` を返す（TASK-806）。
fn check_dispatch_dims(
    dispatch_dims: [u32; 3],
    max_dispatch_dims: [u32; 3],
) -> Result<(), ContractError> {
    if dispatch_dims.contains(&0) {
        return Err(ContractError::InvalidArgument(
            "dispatch_dims contains zero".into(),
        ));
    }
    if dispatch_dims
        .iter()
        .zip(max_dispatch_dims)
        .any(|(dim, max)| *dim > max)
    {
        return Err(ContractError::InvalidArgument(
            "dispatch_dims exceeds the limit".into(),
        ));
    }
    Ok(())
}

/// `max_immediate_size` が 32764 を返す compute capability の下限。
const LARGE_CONSTANTS_MIN_CAPABILITY: (i32, i32) = (7, 0);
/// `max_immediate_size` が 32764 を返す driver の版（`cuDriverGetVersion` の値）の下限。
const LARGE_CONSTANTS_MIN_DRIVER: i32 = 12010;

/// `dispatch_ex` の 1 回の呼び出しが渡す定数の `bytes` の長さの合計の上限。device に触らない（TASK-454）。
fn max_immediate_size(capability: (i32, i32), driver_version: i32) -> u64 {
    if capability >= LARGE_CONSTANTS_MIN_CAPABILITY && driver_version >= LARGE_CONSTANTS_MIN_DRIVER
    {
        32_764
    } else {
        4_096
    }
}

/// `dispatch_ex` の記録の時点の、束縛の `offset` と定数の合計の照らし。device に触らない（TASK-454）。
///
/// 照らす順は、`offset` が確保の長さを超える最初の束縛、定数の長さの合計のあふれ、合計の上限の超過。
/// 長さちょうどの `offset` と、上限ちょうどの合計は通る。
fn check_dispatch_extents(
    bindings: &[DispatchBufferArg],
    const_lens: &[u64],
    max_constant_bytes: u64,
) -> Result<(), ContractError> {
    let invalid = |msg: String| {
        Err(ContractError::InvalidArgument(format!(
            "dispatch_ex: {msg}"
        )))
    };
    if let Some(b) = bindings.iter().find(|b| b.offset > b.buffer_len) {
        return invalid(format!(
            "binding slot {} offset exceeds the buffer length",
            b.slot
        ));
    }
    let Some(total) = const_lens
        .iter()
        .try_fold(0_u64, |total, len| total.checked_add(*len))
    else {
        return invalid("constants total overflows".into());
    };
    if total > max_constant_bytes {
        return invalid(format!(
            "constants total {total} bytes exceeds the limit of {max_constant_bytes} bytes"
        ));
    }
    Ok(())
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

/// `dispatch_ex` の束縛のバッファの用途の照らし。device に触らない。
///
/// 確保のときの用途の記録に `STORAGE` が無ければ `InvalidArgument`（文言に `dispatch_ex` と足りない用途の名前を含む）。
/// 契約の束縛はすべて storage の束縛として扱う（TASK-1812 のポインタ）。
fn check_binding_usage(usage: BufferUsage) -> Result<(), ContractError> {
    check_transfer_usage("dispatch_ex", usage, UsageRole::StorageBinding)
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
/// 照らす順は、device（元 → 先）・世代と表と大きさ（元 → 先）・用途（元 → 先）・範囲（元 → 先）・整列・
/// 同じバッファの拒否・長さ 0。各行は両方のバッファに当ててから次の行へ進む。通って長さが 0 なら `Ok(None)`
/// （何も記録しない）。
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

/// 投入の時に stream へ積む 1 件。バッファは識別子で指し、範囲は表の長さで照らし直した `usize` の `[start, end)`。
#[derive(Debug, Clone, PartialEq, Eq)]
enum TransferJob {
    Copy {
        src: u64,
        src_range: (usize, usize),
        dst: u64,
        dst_range: (usize, usize),
    },
    Clear {
        buffer: u64,
        range: (usize, usize),
    },
    /// 照らしを通った dispatch 1 件。ポインタの解決は積む前に `prepare_launches` が全件まとめて行う。
    Dispatch(DispatchRecord),
    /// 照らしを通った書き込み 1 件。積む時に新しい時刻つきの event を記録して枠に入れる。
    Timestamp {
        query_set_id: u64,
        generation: u64,
        index: u32,
    },
    /// 照らしを通った解決 1 件。積む時に範囲の枠の event を捕まえて投入に持たせる。
    Resolve {
        query_set_id: u64,
        generation: u64,
        first_query: u32,
        query_count: u32,
        dst: u64,
        dst_offset: u64,
    },
}

impl TransferJob {
    /// この件が触るバッファの識別子を並びの順に返す。
    fn buffer_ids(&self) -> Vec<u64> {
        match self {
            TransferJob::Copy { src, dst, .. } => vec![*src, *dst],
            TransferJob::Clear { buffer, .. } => vec![*buffer],
            TransferJob::Dispatch(dispatch) => dispatch
                .args
                .iter()
                .filter_map(|arg| match arg {
                    RecordedArg::Buffer { buffer, .. } => Some(buffer.buffer_id),
                    RecordedArg::Constant { .. } => None,
                })
                .collect(),
            TransferJob::Timestamp { .. } => Vec::new(),
            TransferJob::Resolve { dst, .. } => vec![*dst],
        }
    }
}

/// 利用者のカーネルを走らせる門。単体の試験のビルドだけで開き、ほかのビルドでは dispatch の記録を含む投入を `Unsupported` で拒む。
const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);

/// dispatch の記録を含む記録先の列を、カーネルを走らせる門に照らす。門が閉じていれば `Unsupported`（`op` は `submit`）。
///
/// 解放済みの確かめと範囲の照らし（`plan_transfers`）の後に呼ぶ。コピー・クリアだけの列は門に関わらず通す。
fn check_dispatch_gate(jobs: &[TransferJob], enabled: bool) -> Result<(), ContractError> {
    if !enabled
        && jobs
            .iter()
            .any(|job| matches!(job, TransferJob::Dispatch(_)))
    {
        return Err(ContractError::Unsupported {
            op: "submit",
            backend: BACKEND,
        });
    }
    Ok(())
}

/// カーネルの仮引数の数と大きさを、記録した引数のバイト数と照らす。device に触らない。
///
/// `query(i)` は i 番目の仮引数の大きさを返し、仮引数が無ければ `None`。引数の数と同じ番号まで問い、数・大きさの
/// どちらかが食い違えば `submit: ` を前置した `InvalidArgument`。問う回数は引数の数 + 1 以下。
fn check_kernel_params(
    arg_lens: &[usize],
    mut query: impl FnMut(usize) -> Result<Option<usize>, ContractError>,
) -> Result<(), ContractError> {
    let invalid = |msg: String| Err(ContractError::InvalidArgument(format!("submit: {msg}")));
    for (index, len) in arg_lens.iter().enumerate() {
        match query(index)? {
            Some(size) if size == *len => {}
            Some(size) => {
                return invalid(format!(
                    "kernel parameter {index} takes {size} bytes but {len} were recorded"
                ));
            }
            None => {
                return invalid(format!(
                    "the kernel takes {index} parameters but {} were recorded",
                    arg_lens.len()
                ));
            }
        }
    }
    if query(arg_lens.len())?.is_some() {
        return invalid(format!(
            "the kernel takes more than the {} recorded parameters",
            arg_lens.len()
        ));
    }
    Ok(())
}

/// カーネルの仮引数 1 つの、仮引数の領域の中の位置（`offset`）と大きさ（`size`）。どちらもバイト数で、仮引数の型は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KernelParam {
    offset: usize,
    size: usize,
}

/// `function` の `index` 番目の仮引数の位置と大きさを driver に問う。仮引数が無ければ（`CUDA_ERROR_INVALID_VALUE`）`None`。
///
/// ほかの driver の失敗は `failure` が写した値（device の操作からは `CudaDevice::enter_lost_if_sticky` を先に通す）、
/// driver に関数が無いときの panic は `BackendFailure`（`op` は `cuFuncGetParamInfo`）。
fn kernel_param_info(
    function: &CudaFunction,
    index: usize,
    failure: impl FnOnce(cudarc::driver::sys::CUresult) -> ContractError,
) -> Result<Option<KernelParam>, ContractError> {
    guard_memory_panic("cuFuncGetParamInfo", || {
        let mut offset = 0_usize;
        let mut size = 0_usize;
        // SAFETY: `function` は読み込まれたモジュールの関数で、呼ぶ側がモジュールの `Arc` を持つ `CudaFunction` を借りている。
        // 2 つの出力のポインタは、この呼び出しの間生きるこの関数の局所の `usize` を指し、driver はそこへ書くだけで保持しない。
        let result = unsafe {
            cudarc::driver::sys::cuFuncGetParamInfo(
                function.cu_function(),
                index,
                &raw mut offset,
                &raw mut size,
            )
        };
        match result {
            cudarc::driver::sys::CUresult::CUDA_SUCCESS => Ok(Some(KernelParam { offset, size })),
            cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE => Ok(None),
            other => Err(failure(other)),
        }
    })
}

/// `function` の `index` 番目の仮引数の大きさを driver に問う。`kernel_param_info` の値から大きさだけを返す。
fn kernel_param_size(
    function: &CudaFunction,
    index: usize,
    failure: impl FnOnce(cudarc::driver::sys::CUresult) -> ContractError,
) -> Result<Option<usize>, ContractError> {
    Ok(kernel_param_info(function, index, failure)?.map(|param| param.size))
}

/// `kernel_param_info_gate` が照らす driver の版の下限（`cuDriverGetVersion` の値）。
const KERNEL_PARAM_INFO_MIN_DRIVER: i32 = 12040;

/// `collect_kernel_params` が問う番号の上限。番号 0 から、この番号を含めて問う。
/// CUDA Programming Guide が示すカーネルの仮引数の合計の大きさの上限は 32764 バイトで、仮引数は 1 つ 1 バイト以上なので数はこれを超えない。
const KERNEL_PARAM_QUERY_LIMIT: usize = 32764;

/// 保持した driver の版を、仮引数の情報の問合せの下限と照らす。下限より前の版は `Unsupported`（`op` は `kernel_params`）。
fn kernel_param_info_gate(driver_version: i32) -> Result<(), ContractError> {
    if driver_version < KERNEL_PARAM_INFO_MIN_DRIVER {
        return Err(ContractError::Unsupported {
            op: "kernel_params",
            backend: BACKEND,
        });
    }
    Ok(())
}

/// 仮引数の位置と大きさを番号 0 から順に問い、最初に `None` が返った番号より前の値の並びを返す。device に触らない。
///
/// `query(i)` は i 番目の仮引数の値を返し、仮引数が無ければ `None`。`query` の失敗は、その番号で止めてそのまま返す。
/// 番号 0 から `KERNEL_PARAM_QUERY_LIMIT` まで（上限の番号を含めて `KERNEL_PARAM_QUERY_LIMIT + 1` 回）を問うても
/// `None` が返らなければ `BackendFailure`（`op` は `cuFuncGetParamInfo`）。
fn collect_kernel_params(
    mut query: impl FnMut(usize) -> Result<Option<KernelParam>, ContractError>,
) -> Result<Vec<KernelParam>, ContractError> {
    let mut params = Vec::new();
    for index in 0..=KERNEL_PARAM_QUERY_LIMIT {
        let Some(param) = query(index)? else {
            return Ok(params);
        };
        params.push(param);
    }
    Err(ContractError::BackendFailure {
        op: "cuFuncGetParamInfo",
        backend: BACKEND,
        detail: format!("the kernel reports more than {KERNEL_PARAM_QUERY_LIMIT} parameters"),
    })
}

/// バッファの束縛が占めるカーネルの仮引数の大きさ（デバイスのポインタのバイト数）。`check_declared_params` が照らす。
const BUFFER_PARAM_BYTES: usize = std::mem::size_of::<cudarc::driver::sys::CUdeviceptr>();

/// `create_pipeline_checked` の C2 の照らしで、driver の版が下限より前のときの `Unsupported` に載せる `op`。
const C2_OP_CHECKED: &str = "create_pipeline_checked(C2)";

/// `create_pipeline_checked_with_requirements` の C2 の照らしで、driver の版が下限より前のときの `Unsupported` に載せる `op`。
const C2_OP_CHECKED_WITH_REQUIREMENTS: &str = "create_pipeline_checked_with_requirements(C2)";

/// C2 の照らしの前に、保持した driver の版を `kernel_param_info_gate` と同じ下限に照らす。
/// 下限より前の版は `Unsupported`（`op` は呼んだ入口の `op`）。
fn c2_gate(op: &'static str, driver_version: i32) -> Result<(), ContractError> {
    kernel_param_info_gate(driver_version).map_err(|_| ContractError::Unsupported {
        op,
        backend: BACKEND,
    })
}

/// 引数の宣言を `slot` の昇順に並べた位置を仮引数の番号として、カーネルの仮引数の数と大きさを照らす（C2）。device に触らない。
///
/// 数が違えば、先頭が `C2:` の `InvalidArgument`。各仮引数の大きさは、`BUFFER_PARAM_BYTES` と宣言から求めたバイト数
/// （`required_bytes`）のどちらかと等しければ通し、どちらとも違えば先頭が `C2:` の `InvalidArgument`。宣言の種類
/// （バッファか定数か）は照らさず、どの宣言にも 2 つの値を当てる。`slot` が同じ宣言は、渡された順を保って並べる。仮引数の位置（`offset`）と型は照らさない。
fn check_declared_params(
    declared: &[OperandSpec<'_>],
    params: &[KernelParam],
) -> Result<(), ContractError> {
    if declared.len() != params.len() {
        return Err(ContractError::InvalidArgument(format!(
            "C2: the kernel takes {} parameters but the declaration has {}",
            params.len(),
            declared.len()
        )));
    }
    let mut ordered: Vec<&OperandSpec<'_>> = declared.iter().collect();
    ordered.sort_by_key(|spec| spec.slot);
    for (index, (spec, param)) in ordered.into_iter().zip(params).enumerate() {
        let bytes = required_bytes(spec);
        if param.size == BUFFER_PARAM_BYTES
            || bytes.is_some_and(|n| u64::try_from(param.size) == Ok(n))
        {
            continue;
        }
        let declared_size = bytes.map_or_else(
            || "size (overflows u64)".to_string(),
            |n| format!("{n} bytes"),
        );
        return Err(ContractError::InvalidArgument(format!(
            "C2: slot {}: kernel parameter {index} takes {} bytes, which is neither the declared {declared_size} nor the {BUFFER_PARAM_BYTES} bytes of a buffer",
            spec.slot, param.size
        )));
    }
    Ok(())
}

/// 起動 1 件の引数 1 つ。`kernelParams` の各要素はこの値を指す。
enum LaunchArg<'a> {
    /// 束縛のポインタ。解決と `offset` の足し算を終えた値。
    Pointer(cudarc::driver::sys::CUdeviceptr),
    /// 定数。件の bytes を借りる。
    Bytes(&'a [u8]),
}

/// 投入の時に積む前に組み立てた起動 1 件。引数はカーネルの引数の並びの順。
struct PreparedLaunch<'a> {
    /// 関数。モジュールの参照を持つので、起動の間モジュールは読み込まれたまま。
    function: CudaFunction,
    args: Vec<LaunchArg<'a>>,
    grid: [u32; 3],
    block: [u32; 3],
    shared_mem_bytes: u32,
}

/// `[offset, offset + size)` がバッファの長さ `len` に収まるかをあふれなく照らし、`usize` の範囲に直す。
fn transfer_range(offset: u64, size: u64, len: u64) -> Result<(usize, usize), ContractError> {
    let exceeds =
        || ContractError::InvalidArgument("recorded transfer range exceeds the buffer".into());
    let end = offset
        .checked_add(size)
        .filter(|end| *end <= len)
        .ok_or_else(exceeds)?;
    let start = usize::try_from(offset).map_err(|_| exceeds())?;
    let end = usize::try_from(end).map_err(|_| exceeds())?;
    Ok((start, end))
}

/// 投入の時に、記録の列を stream に積む件の列へ組み立てる。device に触らない。
///
/// `lookup` は識別子から（払い出しの世代, 長さ）を引く。先に全記録の全バッファを並びの順に見て、表に無い・表の世代が
/// 記録の世代と違う・記録の世代が今の世代と違うものがあれば、範囲を見ずに `InvalidArgument`。通れば各記録の範囲を
/// 表の長さで照らし直す。dispatch の束縛の解放済みは、文に束縛の slot を載せる。dispatch の記録はそのまま件にする。
fn plan_transfers(
    records: &[TransferRecord],
    lookup: impl Fn(u64) -> Option<(u64, u64)>,
    current_generation: u64,
) -> Result<Vec<TransferJob>, ContractError> {
    let alive = |buffer: &RecordedBuffer| {
        buffer.generation == current_generation
            && lookup(buffer.buffer_id).map(|(generation, _)| generation) == Some(buffer.generation)
    };
    for record in records {
        if let TransferRecord::Dispatch(dispatch) = record {
            for arg in &dispatch.args {
                if let RecordedArg::Buffer { slot, buffer, .. } = arg
                    && !alive(buffer)
                {
                    return Err(ContractError::InvalidArgument(format!(
                        "a bound buffer was freed before submit (binding slot {slot})"
                    )));
                }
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
    records
        .iter()
        .map(|record| match record {
            TransferRecord::Copy {
                src,
                src_offset,
                dst,
                dst_offset,
                size,
            } => Ok(TransferJob::Copy {
                src: src.buffer_id,
                src_range: transfer_range(*src_offset, *size, length_of(src.buffer_id)?)?,
                dst: dst.buffer_id,
                dst_range: transfer_range(*dst_offset, *size, length_of(dst.buffer_id)?)?,
            }),
            TransferRecord::Clear {
                buffer,
                offset,
                size,
            } => Ok(TransferJob::Clear {
                buffer: buffer.buffer_id,
                range: transfer_range(*offset, *size, length_of(buffer.buffer_id)?)?,
            }),
            TransferRecord::Dispatch(dispatch) => Ok(TransferJob::Dispatch(dispatch.clone())),
            TransferRecord::Timestamp { query_set, index } => Ok(TransferJob::Timestamp {
                query_set_id: query_set.query_set_id,
                generation: query_set.generation,
                index: *index,
            }),
            TransferRecord::Resolve {
                query_set,
                first_query,
                query_count,
                dst,
                dst_offset,
            } => {
                let bytes = u64::from(*query_count)
                    .checked_mul(QUERY_SIZE)
                    .ok_or_else(|| {
                        ContractError::InvalidArgument(
                            "recorded transfer range exceeds the buffer".into(),
                        )
                    })?;
                transfer_range(*dst_offset, bytes, length_of(dst.buffer_id)?)?;
                Ok(TransferJob::Resolve {
                    query_set_id: query_set.query_set_id,
                    generation: query_set.generation,
                    first_query: *first_query,
                    query_count: *query_count,
                    dst: dst.buffer_id,
                    dst_offset: *dst_offset,
                })
            }
        })
        .collect()
}

/// 表から識別子の異なる 2 項目を同時に借りる。`shared` は共有、`unique` は排他。同じ識別子・どちらかが無ければ `None`。
fn pair_mut<T>(map: &mut BTreeMap<u64, T>, shared: u64, unique: u64) -> Option<(&T, &mut T)> {
    if shared == unique {
        return None;
    }
    let mut first = None;
    let mut second = None;
    for (id, value) in map.iter_mut() {
        if *id == shared {
            first = Some(&*value);
        } else if *id == unique {
            second = Some(value);
        }
    }
    Some((first?, second?))
}

/// 開いている記録先の識別子と、その記録先に積んだコピー・クリアの列。`CommandEncoder` の破棄の hook を兼ねる。
#[derive(Default)]
struct OpenEncoders {
    ids: Mutex<BTreeMap<u64, Vec<TransferRecord>>>,
}

impl OpenEncoders {
    /// 表の錠を取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, Vec<TransferRecord>>> {
        self.ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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

    /// 渡された識別子が全部開いていれば表から外し、各記録先の列を渡された順につないで返す。
    ///
    /// 1 つでも無い（0 を含む）・重複していれば `InvalidArgument` で、表は変えない。
    fn claim(&self, ids: &[u64]) -> Result<Vec<TransferRecord>, ContractError> {
        let mut open = self.lock();
        let mut seen = BTreeSet::new();
        for id in ids {
            if !open.contains_key(id) || !seen.insert(*id) {
                return Err(ContractError::InvalidArgument(
                    "encoder is not open on this device".into(),
                ));
            }
        }
        let mut records = Vec::new();
        for id in ids {
            if let Some(mut list) = open.remove(id) {
                records.append(&mut list);
            }
        }
        Ok(records)
    }
}

impl __BackendSharedEncoderCloser for OpenEncoders {
    /// 投入されずに破棄された記録先を集合から外す。無ければ何もしない。
    fn close(&self, id: u64) {
        self.lock().remove(&id);
    }
}

/// `download_blocking` が読み戻している間と、`download_async` が配達を待つ間のバッファの印。
/// バッファの識別子ごとに、窓の中の読み戻しの数を持つ。
///
/// device に触らない。`CudaDevice::read` と `download_async` が足し、`upload`・`submit`・`submit_many` が拒否の前に読む。
#[derive(Default)]
struct ReadbackMarks {
    counts: BTreeMap<u64, usize>,
}

impl ReadbackMarks {
    /// 識別子の読み戻しの数を 1 足す。
    fn enter(&mut self, id: u64) {
        *self.counts.entry(id).or_insert(0) += 1;
    }

    /// 識別子の読み戻しの数を 1 減らし、0 になったら項目を消す。印が無ければ何もしない。
    fn leave(&mut self, id: u64) {
        if let Some(count) = self.counts.get_mut(&id) {
            if *count <= 1 {
                self.counts.remove(&id);
            } else {
                *count -= 1;
            }
        }
    }

    /// 渡された識別子のうち、印のある最初のもの。無ければ `None`。
    fn first_marked(&self, ids: &[u64]) -> Option<u64> {
        ids.iter().copied().find(|id| self.counts.contains_key(id))
    }
}

/// 窓の間だけ `ReadbackMarks` に印を残す guard。`Drop` で外す。
///
/// `CudaDevice::read` は表の錠の中で作り、転送の後に外す。配達を待つ読み戻しの印は登録のときに足し、
/// 配達のときに `adopt` で包んで外す。
struct ReadbackMark<'a> {
    marks: &'a Mutex<ReadbackMarks>,
    id: u64,
}

impl<'a> ReadbackMark<'a> {
    /// 印の錠を短く取って `id` に印を足す。poison されていても中身を使う。
    fn new(marks: &'a Mutex<ReadbackMarks>, id: u64) -> Self {
        marks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .enter(id);
        Self { marks, id }
    }
}

impl<'a> ReadbackMark<'a> {
    /// 足し済みの印を 1 つ引き取る。印は足さず、`Drop` で外す。
    fn adopt(marks: &'a Mutex<ReadbackMarks>, id: u64) -> Self {
        Self { marks, id }
    }
}

impl Drop for ReadbackMark<'_> {
    /// 印の錠を短く取って印を外す。
    fn drop(&mut self) {
        self.marks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .leave(self.id);
    }
}

/// 印の持ち主の照合。別 device の印は `DeviceMismatch`、世代違いの印は `DeviceLost`（印の世代）を返す。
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

/// ロスト済みなら、渡した世代を載せた `DeviceLost` を返す。device に触らない。
///
/// `CudaDevice::check_not_lost` が device の状態と呼んだ時点の世代を渡して呼ぶ。
fn lost_result(lost: bool, generation: u64) -> Result<(), ContractError> {
    if lost {
        return Err(ContractError::DeviceLost { generation });
    }
    Ok(())
}

/// 空でない `wait` を、何も投入せずに `Unsupported` で拒む。
fn reject_wait(op: &'static str, wait: &[ImportedSemaphoreHandle]) -> Result<(), ContractError> {
    if wait.is_empty() {
        Ok(())
    } else {
        Err(ContractError::Unsupported {
            op,
            backend: BACKEND,
        })
    }
}

/// `submit_many` が記録先と device に触る前に通す検査。順は、`after` の各印、空の列、`wait`。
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

/// 再利用の一覧に入れられるバッファの件数の上限（ゼロ化を待つ側と使える側の合計）。
const POOL_MAX_ENTRIES: usize = 16;

/// 再利用の一覧に入れられるバッファの大きさの合計の上限（バイト。待つ側と使える側の合計）。
const POOL_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// 再利用の鍵。バッファの長さと、確保のときに受けた `BufferUsage::bits()`。
type PoolKey = (u64, u32);

/// ゼロ化を積み終えて完了を待っているバッファ 1 件。`ReusePool::retire` が作り、`settle` が見る。
struct Zeroing<B, E> {
    key: PoolKey,
    slot: u64,
    buffer: B,
    done: E,
}

/// 再利用の一覧。`CudaDevice::free` が入れ、`allocate` の入口（`settle_pool`）が完了を確かめて
/// 使える側へ移し、`allocate` が `take` で取り出す。
///
/// `B` はバッファ、`E` は完了の印。本物では `CudaSlice<u8>` と `CudaEvent`、試験では素の値。
struct ReusePool<B, E> {
    zeroing: Vec<Zeroing<B, E>>,
    ready: BTreeMap<PoolKey, Vec<(u64, B)>>,
    entries: usize,
    bytes: u64,
    last_put_slot: Option<u64>,
    reuse_count: u64,
    slot_match_count: u64,
}

impl<B, E> Default for ReusePool<B, E> {
    fn default() -> Self {
        Self {
            zeroing: Vec::new(),
            ready: BTreeMap::new(),
            entries: 0,
            bytes: 0,
            last_put_slot: None,
            reuse_count: 0,
            slot_match_count: 0,
        }
    }
}

impl<B, E> ReusePool<B, E> {
    /// 1 件足したときの件数と合計。あふれるか上限を超えるなら `None`。
    fn next_totals(&self, byte_len: u64) -> Option<(usize, u64)> {
        let entries = self.entries.checked_add(1)?;
        let bytes = self.bytes.checked_add(byte_len)?;
        (entries <= POOL_MAX_ENTRIES && bytes <= POOL_MAX_BYTES).then_some((entries, bytes))
    }

    /// 長さ `byte_len` のバッファを一覧に入れられるか。`free` がゼロ化を積む前に呼ぶ。
    fn would_accept(&self, byte_len: u64) -> bool {
        self.next_totals(byte_len).is_some()
    }

    /// ゼロ化を積んだバッファを待つ側に入れる。入れられなければ引数をそのまま返す。
    fn retire(&mut self, key: PoolKey, slot: u64, buffer: B, done: E) -> Option<(B, E)> {
        let Some((entries, bytes)) = self.next_totals(key.0) else {
            return Some((buffer, done));
        };
        self.entries = entries;
        self.bytes = bytes;
        self.last_put_slot = Some(slot);
        self.zeroing.push(Zeroing {
            key,
            slot,
            buffer,
            done,
        });
        None
    }

    /// 待つ側の完了を確かめる。`Ok(true)` は使える側へ移し、`Ok(false)` は待つ側に残す。
    /// `Err` は一覧から外し、そのバッファを返す（呼び出し側がロックの外で解放する）。
    fn settle<X>(&mut self, mut is_done: impl FnMut(&E) -> Result<bool, X>) -> Vec<B> {
        let mut dropped = Vec::new();
        for item in std::mem::take(&mut self.zeroing) {
            match is_done(&item.done) {
                Ok(true) => self
                    .ready
                    .entry(item.key)
                    .or_default()
                    .push((item.slot, item.buffer)),
                Ok(false) => self.zeroing.push(item),
                Err(_) => {
                    self.entries = self.entries.saturating_sub(1);
                    self.bytes = self.bytes.saturating_sub(item.key.0);
                    dropped.push(item.buffer);
                }
            }
        }
        dropped
    }

    /// 使える側から鍵の一致するバッファを後に入れたものから 1 件取り出す。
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
}

/// `free` の流れ。入れられない（`accepts` が偽）ならゼロ化を積まずに、ゼロ化が積めなければ
/// 一覧に入れずに、バッファを返す（呼び出し側が解放する）。入れたら `None`。
/// `zero` の panic は積めなかったのと同じに扱い、バッファを巻き戻しで落とさない。
fn retire_flow<B, E, X>(
    byte_len: u64,
    mut buffer: B,
    accepts: impl FnOnce(u64) -> bool,
    zero: impl FnOnce(&mut B) -> Result<E, X>,
    put: impl FnOnce(B, E) -> Option<(B, E)>,
) -> Option<B> {
    if !accepts(byte_len) {
        return Some(buffer);
    }
    let done = match catch_unwind(AssertUnwindSafe(|| zero(&mut buffer))) {
        Ok(Ok(done)) => done,
        Ok(Err(_)) => return Some(buffer),
        Err(payload) => {
            discard_panic(payload);
            return Some(buffer);
        }
    };
    let (buffer, done) = put(buffer, done)?;
    release_if(true, done);
    Some(buffer)
}

/// バッファの表の 1 件。`slot` は device の中で確保ごとに払い出す番号、`usage` は確保のときの用途。
struct BufferEntry {
    /// 確保した領域。読み戻しは `Arc` の写しを持って表の錠の外で転送し、写しが生きている間は解放も書き換えもされない。
    slice: Arc<CudaSlice<u8>>,
    slot: u64,
    usage: BufferUsage,
    /// 払い出したときの device の世代。
    generation: u64,
    /// コピー・クリア・dispatch の束縛で最後に使った、番号を持つ投入の通し番号。無ければ `None`。
    /// 一部を積んだ後に失敗した投入は番号を持たず、ここに残らない。
    last_submission: Option<u64>,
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

/// 読み戻しが写しを持っていない `slice` だけ可変で借りる。持っていれば `op` を前置した `InvalidArgument`。
///
/// 写しは表の錠の中でしか増えないので、錠を持つ呼び出しが一度通れば、その錠の間は借りられる。
fn unshared_slice<'a>(
    slice: &'a mut Arc<CudaSlice<u8>>,
    op: &'static str,
) -> Result<&'a mut CudaSlice<u8>, ContractError> {
    Arc::get_mut(slice)
        .ok_or_else(|| ContractError::InvalidArgument(format!("{op}: buffer is being read back")))
}

/// 表から外した項目の領域を値で取り出す。読み戻しが写しを持っていれば `None`（`Arc` を落とすだけで、最後の持ち主が解放する）。
fn owned_slice(slice: Arc<CudaSlice<u8>>) -> Option<CudaSlice<u8>> {
    Arc::try_unwrap(slice).ok()
}

/// コピーの書き込み先とクリアの対象のバッファを、読み戻しが写しを持っていないか積む前に全件確かめる。
///
/// 持っていれば何も積まずに `InvalidArgument`。呼ぶ側が表の錠を持つ間は写しが増えないので、通れば積む途中で借りに失敗しない。
fn check_writes_unshared(
    map: &BTreeMap<u64, BufferEntry>,
    jobs: &[TransferJob],
) -> Result<(), ContractError> {
    let written = jobs.iter().filter_map(|job| match job {
        TransferJob::Copy { dst, .. } => Some(*dst),
        TransferJob::Clear { buffer, .. } => Some(*buffer),
        _ => None,
    });
    for id in written {
        if map
            .get(&id)
            .is_some_and(|entry| held_by_reader(&entry.slice))
        {
            return Err(ContractError::InvalidArgument(
                "submit: buffer is being read back".into(),
            ));
        }
    }
    Ok(())
}

/// 読み戻しが領域の写しを持っているか。
fn held_by_reader(slice: &Arc<CudaSlice<u8>>) -> bool {
    Arc::strong_count(slice) > 1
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

/// device が持つバッファの表と再利用の一覧と解放の保留。ハンドルの id から `BufferEntry` を引く。
#[derive(Default)]
struct Buffers {
    next_id: u64,
    next_slot: u64,
    map: BTreeMap<u64, BufferEntry>,
    pool: ReusePool<CudaSlice<u8>, CudaEvent>,
    /// 表から外したが、最後に使った投入の完了を確かめられていないバッファ。破棄が手放しを遅らせた項目も積む。
    pending: PendingReleases<Held<BufferEntry>>,
    /// 解決先のバッファごとの、解決の投入の完了を確かめたかの台帳。
    resolves: ResolveLedger,
    /// 投入の通し番号ごとの、ホストが解決先へ書く値の元。完了を最初に観測した呼び出しの中で書いて外す。
    resolve_writes: BTreeMap<u64, Vec<query::ResolveWrite<CudaEvent>>>,
    /// 投入の通し番号ごとの、積んだが終わりを確かめていない解決の転送。写しは終わるまで持つ。
    resolve_inflight: BTreeMap<u64, ResolveInflight>,
    /// 終わりを確かめられないまま手放した解決の転送がある。立てたら下ろさない。
    /// 転送先のバッファを `Drop` で解放してよいかの判定に使う。
    unconfirmed_resolve_transfer: bool,
}

/// 手放しの行き先。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReleaseTo {
    /// ゼロ化して再利用の一覧へ回す（`free`）。
    Pool,
    /// ゼロ化せず、一覧にも入れずに手放す（破棄）。
    Native,
}

/// 手放しを遅らせる列の 1 件。表から外した項目と、手放しの行き先。
struct Held<E> {
    entry: E,
    to: ReleaseTo,
}

/// 手放しを遅らせた項目の次の一歩。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReleaseStep {
    /// 列に残す。
    Hold,
    /// ゼロ化して再利用の一覧へ回す。
    Retire,
    /// ゼロ化せずに手放す。
    Release,
}

/// 行き先・最後に使った投入の完了を確かめていないか・解決の転送が残るかから、次の一歩を決める純粋関数。
///
/// 一覧へ回す項目は投入の完了だけで決まる。ネイティブへ手放す項目は、解決の転送が残る間も列に残す。
fn release_step(to: ReleaseTo, unfinished: bool, transfer_left: bool) -> ReleaseStep {
    match to {
        ReleaseTo::Pool if unfinished => ReleaseStep::Hold,
        ReleaseTo::Pool => ReleaseStep::Retire,
        ReleaseTo::Native if unfinished || transfer_left => ReleaseStep::Hold,
        ReleaseTo::Native => ReleaseStep::Release,
    }
}

/// 積んだが終わりを確かめていない解決の転送、または確かめられなかった転送があるか。
fn transfer_left(buffers: &Buffers) -> bool {
    !buffers.resolve_inflight.is_empty() || buffers.unconfirmed_resolve_transfer
}

/// 専用の stream に積んだ解決の転送。`event` は積み終えた後に記録する。
struct ResolveInflight {
    stream: Arc<CudaStream>,
    event: Option<CudaEvent>,
    stagings: Vec<UploadStaging>,
}

/// 表から外したが、最後に使った投入の完了を確かめられていないバッファの列。バッファの表の錠の中に置く。
///
/// 項目は通し番号と一緒に積んだ順に持つ。ゼロ化も再利用の一覧への回しもこの部品は行わず、
/// 終わった項目を外して返す（続きは呼び出し側が錠の外で行う）。
struct PendingReleases<B> {
    items: Vec<(u64, B)>,
}

impl<B> Default for PendingReleases<B> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<B> PendingReleases<B> {
    /// 通し番号つきで末尾へ積む。
    fn push(&mut self, sequence: u64, item: B) {
        self.items.push((sequence, item));
    }

    /// `unfinished` が偽の通し番号の項目を積んだ順に外して返す。真の項目は相対の順を保って残す（先頭で止めない）。
    #[cfg(test)]
    fn take_finished(&mut self, unfinished: impl Fn(u64) -> bool) -> Vec<B> {
        self.take_ready(|sequence, _| !unfinished(sequence))
    }

    /// `ready` が真の項目を積んだ順に外して返す。偽の項目は相対の順を保って残す（先頭で止めない）。
    fn take_ready(&mut self, ready: impl Fn(u64, &B) -> bool) -> Vec<B> {
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for (sequence, item) in self.items.drain(..) {
            if ready(sequence, &item) {
                taken.push(item);
            } else {
                kept.push((sequence, item));
            }
        }
        self.items = kept;
        taken
    }

    /// 積んである件数。
    fn len(&self) -> usize {
        self.items.len()
    }
}

/// 表から外したバッファを、保留に入れるか解放へ回すかを決める。解放へ回すものを返し、保留に入れたら `None`。
///
/// 最後に使った投入が `Some(sequence)` で `unfinished(sequence)` が真のときだけ、保留に入れる。
fn hold_or_release<B>(
    item: B,
    last_submission: Option<u64>,
    unfinished: impl Fn(u64) -> bool,
    pending: &mut PendingReleases<B>,
) -> Option<B> {
    match last_submission {
        Some(sequence) if unfinished(sequence) => {
            pending.push(sequence, item);
            None
        }
        _ => Some(item),
    }
}

/// device が持つパイプラインの表。識別子は device ごとに 1 から払い出し、関数と配置の写しを引く。
#[derive(Default)]
struct Pipelines {
    next_id: u64,
    map: BTreeMap<u64, PipelineEntry>,
}

/// パイプラインの表の 1 件。`CudaFunction` はモジュールを保持しないので、モジュールを同じ値に持たせて
/// 関数より長く生かす（`CudaModule` の drop が `cuModuleUnload` を呼ぶ）。
/// フィールドは宣言順に drop されるので、関数、配置、モジュールの順で解放される。
struct PipelineEntry {
    _function: CudaFunction,
    _layout: BindingLayout,
    _module: Arc<CudaModule>,
}

/// `request_device` が返す device。`Device`・`Capabilities`・`MemoryOps`・`ComputeOps`・`CommandQueue` を実装する。
struct CudaDevice {
    id: u64,
    generation: AtomicU64,
    /// ロストの状態。sticky error と、feature `fault-injection` のビルドの模擬のロストが移す。
    lost: LostState,
    /// driver の呼び出しの結果の差し替え。試験のビルドだけにある。
    #[cfg(test)]
    injection: DriverInjection,
    /// 試験用の門の状態。
    #[cfg(feature = "fault-injection")]
    gate: GateState,
    ownership: DeviceOwnership,
    adapter_name: String,
    limits: LimitsTable,
    /// device の作成で 1 回読んだ物理 GPU の識別子。`physical_gpu_id` が返す。
    #[cfg(feature = "ext-interop")]
    physical_gpu_id: PhysicalGpuId,
    compute_capability: (i32, i32),
    /// device の作成で読んだ driver の版の値（`cuDriverGetVersion`）。`pipeline_cache_key` が読む。
    driver_version: i32,
    /// device の作成で読んだ NVRTC の版の問合せの結果。`pipeline_cache_key` と `compile_with_nvrtc` が読む。
    nvrtc_version: NvrtcVersion,
    /// `query`・`query_ex` が読む能力の判定の材料。`open_device` で 1 回だけ捕捉する。
    capabilities: CapabilitySnapshot,
    /// `open_device_with` で 1 回だけ試した probe の結果。`None` は probe を実施していない。`query`・`query_ex` が読む。
    probe: Option<CudaProbeSnapshot>,
    /// probe が 1 行を試した回数。試験のビルドだけで数える。
    #[cfg(test)]
    probe_compile_calls: AtomicU64,
    stream: Arc<CudaStream>,
    buffers: Mutex<Buffers>,
    /// 読み戻しの窓の間の印。表の錠を持つ `read` が足し、錠を取る前の `upload`・`submit`・`submit_many` が読む。
    readback: Mutex<ReadbackMarks>,
    /// 転送を積み終え、完了を待っている配達の読み戻し。錠は葉で、持ったまま別の錠を取らない。
    in_flight: Mutex<Vec<InFlightRead>>,
    /// 解放を保留しているバッファの数。バッファの表の錠の中で書き、回収の点は錠を取らずに 0 かを読む。
    held: std::sync::atomic::AtomicUsize,
    /// `allocate` が再利用の一覧から取り出せず、新しいバッファの確保へ進んだ回数。試験のビルドだけで数える。
    #[cfg(test)]
    native_allocation_calls: AtomicU64,
    pipelines: Mutex<Pipelines>,
    /// N・G のカーネルのパイプライン。(操作, 経路) ごとに初回の `native_pipeline` で作る。
    #[cfg(feature = "native-blocking-wait")]
    native_pipelines: Mutex<
        std::collections::HashMap<
            (
                fandhe_silicon_core::native_kernel::NativeKernelOp,
                fandhe_silicon_core::native_kernel::NativeKernelRoute,
            ),
            Arc<PipelineHandle>,
        >,
    >,
    /// テクスチャ（CUDA array）の表。バッファの表の錠と同時に持たない。
    textures: Mutex<texture::TextureTable>,
    /// device の作成で stream に記録し、同期した時刻つきの event。
    base_event: Arc<CudaEvent>,
    /// 問合せの組の表。錠は葉で、バッファの表と投入済みの表の錠の後に取り、持ったまま別の錠を取らない。
    query_sets: Mutex<query::QuerySetTable<CudaEvent>>,
    /// `compile_with_nvrtc` に入った回数。試験のビルドだけで数える。
    #[cfg(test)]
    nvrtc_calls: AtomicU64,
    /// `compile_with_nvrtc` が成功して返した PTX のテキストの SHA-256 を、返した順に積む。試験のビルドだけで持つ。
    #[cfg(test)]
    nvrtc_ptx_hashes: Mutex<Vec<[u8; 32]>>,
    /// `create_pipeline` が `bind_to_thread`・モジュールの読み込み・関数の取り出しを呼ぶ前に 1 ずつ足す回数。
    /// 試験のビルドだけで数える。
    #[cfg(test)]
    pipeline_driver_calls: AtomicU64,
    /// `release_slice` が GPU に返したバッファの数。試験のビルドだけで数える。
    #[cfg(test)]
    returned_buffers: AtomicU64,
    /// `release_slice` が GPU に返さずに手放したバッファの数。試験のビルドだけで数える。
    #[cfg(test)]
    leaked_buffers: AtomicU64,
    /// 真なら `release_slice` が、memory pool を持つ device でも持たない device の分岐を通る。試験のビルドだけにある。
    #[cfg(test)]
    release_as_without_pools: std::sync::atomic::AtomicBool,
    /// 値があれば、先の個数だけ転送を通した次の転送（`upload`・読み戻し）を積んだ後・最初の同期の前に、その失敗の記録を
    /// context に残す。試験のビルドだけにある。
    #[cfg(test)]
    transfer_record: Mutex<Option<(usize, cudarc::driver::sys::CUresult)>>,
    /// `confirm_transfer` の結果（終わりを確かめられたか）を、呼んだ順に積む。試験のビルドだけで持つ。
    #[cfg(test)]
    transfer_confirmations: Mutex<Vec<bool>>,
    open: Arc<OpenEncoders>,
    submissions: Mutex<Submissions<SubmissionSpan<CudaEvent>>>,
    /// 検証の報告の受け口の登録を置く部品。この背後実装は報告を出さない（TASK-607）。
    validation: ValidationReporter,
}

impl Drop for CudaDevice {
    /// stream を同期してから、登録済みの完了の callback を呼び、再利用の一覧・確保済みのバッファ・
    /// パイプライン・投入の表・問合せの組の表（枠が持つ event）を解放する。同期を確かめられないときは、それらと stream と基準の event を解放しない。
    /// ロストの通知は呼ばない。`Drop` から panic は外へ出さない。
    /// `fault-injection` のビルドでは、同期の前に門を全部開ける。
    fn drop(&mut self) {
        #[cfg(feature = "fault-injection")]
        self.gate.open_all();
        // 転送用の stream も同期できたときだけ、写しと解決先のバッファを解放する。
        let drained = {
            let mut buffers = std::mem::take(
                self.buffers
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            let drained = self.drain_resolve_inflight(&mut buffers);
            *self
                .buffers
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = buffers;
            drained
        };
        let synced = sync_confirmed(|| self.stream.synchronize()) && drained;
        let generation = self.current_generation();
        // `get_mut` は錠を取らない。callback は表から外した後に呼ぶ。
        let ready = teardown_ready(
            self.submissions
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            synced,
            generation,
            event_state,
        );
        if let Some(payload) = run_callbacks(ready) {
            discard_panic(payload);
        }
        let readbacks = self
            .submissions
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_all_readbacks();
        if let Some(payload) = self.fail_readbacks(readbacks) {
            discard_panic(payload);
        }
        if let Some(payload) = self.fail_in_flight() {
            discard_panic(payload);
        }
        let buffers = std::mem::take(
            self.buffers
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let pipelines = std::mem::take(
            self.pipelines
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let textures = std::mem::take(
            self.textures
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let submissions = std::mem::replace(
            self.submissions
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Submissions::new(),
        );
        let query_sets = std::mem::take(
            self.query_sets
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        // 同期を確かめられたときだけ、context を結び付けて配列を破棄する。そうでなければ破棄せずに手放す。
        let bound = synced
            && matches!(
                catch_unwind(AssertUnwindSafe(|| self.stream.context().bind_to_thread())),
                Ok(Ok(()))
            );
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| {
            texture::destroy_all(&texture::CudaArrayCalls, textures, bound);
        })) {
            discard_panic(payload);
        }
        if !synced {
            std::mem::forget(Arc::clone(&self.stream));
            std::mem::forget(Arc::clone(&self.base_event));
        }
        release_if(synced, (buffers, pipelines, submissions, query_sets));
    }
}

/// `sync` が `Ok` を返したときだけ `true`。`Err` と panic は `false`。
fn sync_confirmed<E>(sync: impl FnOnce() -> Result<(), E>) -> bool {
    matches!(catch_unwind(AssertUnwindSafe(sync)), Ok(Ok(())))
}

/// `synced` が真なら `held` を落とし、偽なら落とさずに手放す。落とす途中の panic は外へ出さない。
fn release_if<T>(synced: bool, held: T) {
    if synced {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(move || drop(held))) {
            discard_panic(payload);
        }
    } else {
        std::mem::forget(held);
    }
}

/// バッファを GPU に返すか、返さずに手放すかを決める。返したら `true`。`CudaDevice::release_slice` から呼ばれる。
///
/// `stream_ordered`（解放が stream の順に積まれる）なら、何も呼ばずに落とす。そうでなければ `take_record` で前の失敗の記録を
/// 取り出してから `sync` を 1 回呼び、`Ok` を返したときだけ落とす。失敗と panic では落とさない。
/// 記録が残っていると cudarc の同期は待たずに失敗を返すので、先に取り出す。panic は外へ出さない。
fn release_confirmed<B, E>(
    stream_ordered: bool,
    buffer: B,
    take_record: impl FnOnce() -> Result<(), E>,
    sync: impl FnOnce() -> Result<(), E>,
) -> bool {
    let confirmed = stream_ordered || confirmed_after_record(take_record, sync);
    release_if(confirmed, buffer);
    confirmed
}

/// `take_record` で前の失敗の記録を取り出してから `sync` を 1 回呼び、`Ok` を返したときだけ `true`。
/// `release_confirmed` と `CudaDevice::confirm_transfer` から呼ばれる。panic は外へ出さない。
fn confirmed_after_record<E>(
    take_record: impl FnOnce() -> Result<(), E>,
    sync: impl FnOnce() -> Result<(), E>,
) -> bool {
    let _ = sync_confirmed(take_record);
    sync_confirmed(sync)
}

/// host のメモリと device の間の転送を積んで待つ流れ。`CudaDevice` の `upload`・`read` から呼ばれる。
///
/// 待ち直さないのは、`enqueue` と `wait` がどちらも `Ok` を返したときだけ。それ以外（どちらかの `Err` と panic）は、
/// 転送が始まっていてまだ host のメモリに触りうるとみなし、戻る前に `confirm` を 1 回だけ呼ぶ。
/// 戻り値は、最初の結果（`confirm` の結果では変えない。panic は `op` の `BackendFailure`）と、終わりを確かめられたか。
fn transfer_flow(
    op: &'static str,
    enqueue: impl FnOnce() -> Result<(), ContractError>,
    wait: impl FnOnce() -> Result<(), ContractError>,
    confirm: impl FnOnce() -> bool,
) -> (Result<(), ContractError>, bool) {
    let result = guard_memory_panic(op, || {
        enqueue()?;
        wait()
    });
    let settled = result.is_ok() || confirm();
    (result, settled)
}

/// 転送が触る自前の host のメモリ `held` を、転送の結果に合わせて返すか片づける。`CudaDevice::read` と `upload_in_chunks` から呼ばれる。
/// 成功なら `held` を返す。失敗なら、終わりを確かめられていれば（`settled`）落とし、確かめられなければ落とさずに手放す。
fn finish_transfer<T>(
    (result, settled): (Result<(), ContractError>, bool),
    held: T,
) -> Result<T, ContractError> {
    match result {
        Ok(()) => Ok(held),
        Err(e) => {
            release_if(settled, held);
            Err(e)
        }
    }
}

/// `upload` が 1 回に写して送る最大のバイト数。増える host のメモリと、終わりを確かめられずに手放すメモリの上限でもある。
const UPLOAD_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// `upload` の入力の写しを持つ自前の host のメモリ。`CudaDevice::send_upload_chunk` はこの型だけを受け、呼ぶ側の借用を受けない。
struct UploadStaging(Vec<u8>);

impl UploadStaging {
    /// `len` バイトを写せる空の写しを作る。確保できなければ abort せず `AllocationFailed` で返す。
    fn with_capacity(len: usize) -> Result<Self, ContractError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|_| ContractError::AllocationFailed {
                requested_bytes: len as u64,
            })?;
        Ok(Self(bytes))
    }

    /// 中身を `chunk` の写しに替える。`chunk` が確保した長さ以下なら確保し直さない。
    fn fill(&mut self, chunk: &[u8]) {
        self.0.clear();
        self.0.extend_from_slice(chunk);
    }
}

/// `bytes` を `UPLOAD_CHUNK_BYTES` ごとに自前のメモリへ写し、`send(先頭からの位置, 写し)` で 1 つずつ送る。`CudaDevice::upload` から呼ばれる。
///
/// 写しは送る前に `reserve` で 1 回だけ確保し、前の転送の終わりを確かめてから次の分に使い回す。`send` に `bytes` は渡さない。
/// `send` が失敗したら残りを送らずにその失敗を返し、写しは `finish_transfer` が片づける。
fn upload_in_chunks<B>(
    bytes: &[u8],
    reserve: impl FnOnce(usize) -> Result<B, ContractError>,
    mut fill: impl FnMut(&mut B, &[u8]),
    mut send: impl FnMut(usize, &B) -> (Result<(), ContractError>, bool),
) -> Result<(), ContractError> {
    let mut staging = reserve(bytes.len().min(UPLOAD_CHUNK_BYTES))?;
    let mut sent = 0;
    for chunk in bytes.chunks(UPLOAD_CHUNK_BYTES) {
        fill(&mut staging, chunk);
        staging = finish_transfer(send(sent, &staging), staging)?;
        sent += chunk.len();
    }
    Ok(())
}

/// 破棄で呼ぶ登録済みの callback と値。同期を確かめたら回収して `take_ready` と同じ判定、
/// 判定が `Pending` のまま残ったものと、同期を確かめられないときは `Lost`。
/// どの callback も 1 回だけ返し、表は空になる。
fn teardown_ready<G>(
    subs: &mut Submissions<G>,
    synced: bool,
    generation: u64,
    classify: impl Fn(&G) -> GroupState,
) -> Vec<(CompletionCallback, CompletionState)> {
    let mut ready = Vec::new();
    // 破棄では解決先へ書かない。書き終えていない投入は完了として通知せず、失敗として扱って `Lost` にする。
    for sequence in std::mem::take(&mut subs.host_writes_due) {
        subs.pending.remove(&sequence);
        subs.failed.insert(sequence);
    }
    if synced {
        subs.reclaim(&classify);
        ready = subs.take_ready(generation, &classify);
    }
    ready.extend(
        subs.take_all_callbacks()
            .into_iter()
            .map(|callback| (callback, CompletionState::Lost)),
    );
    ready
}

/// 明示の破棄の順。`flush` → `sync` → `notify` → `release` を 1 回ずつ呼び、最初の panic の中身を返す。
/// `flush` の中身を優先し、そのとき `notify` の中身は捨てる。
fn destroy_in_order<D>(
    device: D,
    flush: impl FnOnce(&D) -> Option<Box<dyn std::any::Any + Send>>,
    sync: impl FnOnce(&D),
    notify: impl FnOnce(&D) -> Option<Box<dyn std::any::Any + Send>>,
    release: impl FnOnce(D),
) -> Option<Box<dyn std::any::Any + Send>> {
    let first = flush(&device);
    sync(&device);
    let notified = notify(&device);
    release(device);
    match first {
        Some(payload) => {
            if let Some(extra) = notified {
                discard_panic(extra);
            }
            Some(payload)
        }
        None => notified,
    }
}

/// 使わない panic の中身を捨てる。中身の `Drop` が panic しても、そこから巻き戻らない。
fn discard_panic(payload: Box<dyn std::any::Any + Send>) {
    if let Err(inner) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
        std::mem::forget(inner);
    }
}

/// 読み戻しが待つ投入の通し番号。直近の投入が未完了のときだけその番号を返し、無い・完了・失敗は `None`。
fn wait_target(
    last_submission: Option<u64>,
    state_of: impl Fn(u64) -> CompletionState,
) -> Option<u64> {
    let sequence = last_submission?;
    (state_of(sequence) == CompletionState::Pending).then_some(sequence)
}

/// 駆動が `judged` の世代で決めた値を、呼ぶ直前の世代 `current` で直す。世代が進んでいれば `Lost`、そうでなければ決めた値。
fn delivered_state(decided: CompletionState, judged: u64, current: u64) -> CompletionState {
    if current > judged {
        CompletionState::Lost
    } else {
        decided
    }
}

/// 表から外した callback を全部呼ぶ。1 つが panic しても残りを呼び切り、最初の panic の中身を返す。
///
/// 各 callback は呼ぶ前に表から外れているので、取りこぼしと二重呼び出しは起きない。錠を放してから呼ぶこと。
/// 呼ぶ側が通常経路では返った中身を `resume_unwind` で再送出し、`Drop` では捨てる。
/// 2 個目以降の panic の中身は `discard_panic` で捨てる。
fn run_callbacks<C: FnOnce(CompletionState)>(
    ready: Vec<(C, CompletionState)>,
) -> Option<Box<dyn std::any::Any + Send>> {
    let mut first_panic = None;
    for (callback, state) in ready {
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

/// 配達する読み戻しの callback を全部呼ぶ。panic の扱いは `run_callbacks` と同じ。
fn run_readbacks(
    ready: Vec<(ReadbackCallback, Result<Vec<u8>, ContractError>)>,
) -> Option<Box<dyn std::any::Any + Send>> {
    let mut first_panic = None;
    for (callback, value) in ready {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(value))) {
            if first_panic.is_none() {
                first_panic = Some(payload);
            } else {
                discard_panic(payload);
            }
        }
    }
    first_panic
}

/// 2 つの panic の中身のうち先のものを返し、両方あれば後のものを捨てる。
fn first_panic_of(
    first: Option<Box<dyn std::any::Any + Send>>,
    second: Option<Box<dyn std::any::Any + Send>>,
) -> Option<Box<dyn std::any::Any + Send>> {
    match (first, second) {
        (Some(payload), extra) => {
            if let Some(extra) = extra {
                discard_panic(extra);
            }
            Some(payload)
        }
        (None, second) => second,
    }
}

/// device の操作が戻る時に、未通知のロストを錠の外で配る印（TASK-194）。
///
/// 操作の先頭で作り、その操作の錠の guard より後に捨てる（宣言の逆順）。callback の panic は、ほかに panic で
/// 巻き戻している最中なら捨て、そうでなければ再送出する。
struct LostDelivery<'a>(&'a CudaDevice);

impl Drop for LostDelivery<'_> {
    fn drop(&mut self) {
        if let Some(payload) = self.0.deliver_lost() {
            if std::thread::panicking() {
                discard_panic(payload);
            } else {
                std::panic::resume_unwind(payload);
            }
        }
    }
}

impl CudaDevice {
    /// 今の世代。
    fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// この device の NVRTC の呼び出し口。試験のビルドでは入った回数を 1 足し、保持した NVRTC の版の問合せの結果を
    /// `nvrtc_version_gate` で照らしてから `compile_cuda_c` を呼ぶ。
    /// `options` が `None` なら device の capability だけの列、`Some` なら渡された列で NVRTC を呼ぶ。
    /// `create_pipeline` が CUDA C の入力のときだけ `module_input` を通して呼ぶ。
    fn compile_with_nvrtc(
        &self,
        source: &str,
        options: Option<Vec<String>>,
    ) -> Result<Ptx, ContractError> {
        #[cfg(test)]
        self.nvrtc_calls.fetch_add(1, Ordering::SeqCst);
        nvrtc_version_gate(self.nvrtc_version)?;
        let ptx = match options {
            None => compile_cuda_c(source, self.compute_capability)?,
            Some(list) => compile_cuda_c_with_options(source, list)?,
        };
        #[cfg(test)]
        self.nvrtc_ptx_hashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(fandhe_silicon_core::hash::sha256_bytes(
                ptx.to_src().as_bytes(),
            ));
        Ok(ptx)
    }

    /// コンパイルのログを取り出す NVRTC の呼び出し口。試験のビルドでは入った回数を 1 足し、保持した NVRTC の版を
    /// `nvrtc_version_gate` で照らしてから呼ぶ。`options` が `None` なら device の capability だけの列、`Some` なら渡された列。
    /// PTX は記録しない。`compile_diagnostics` が `diagnostics_for_input` を通して呼ぶ。
    fn compile_log_with_nvrtc(
        &self,
        source: &str,
        options: Option<Vec<String>>,
    ) -> Result<Option<String>, ContractError> {
        #[cfg(test)]
        self.nvrtc_calls.fetch_add(1, Ordering::SeqCst);
        nvrtc_version_gate(self.nvrtc_version).map_err(rename_unsupported_for_diagnostics)?;
        let options = match options {
            None => compile_options(self.compute_capability)?,
            Some(list) => options_only(list),
        };
        run_nvrtc_log(source, options)
    }

    /// probe の 1 行を試す。ソースを PTX にし、module を読み込み、入口の関数を取り出せれば真。
    /// module と function はその場で捨てる。`driver_result` を通さず、`compile_with_nvrtc` を呼ばない。
    fn try_probe_row(&self, row: &CudaProbeRow, capability: (i32, i32)) -> bool {
        #[cfg(test)]
        self.probe_compile_calls.fetch_add(1, Ordering::SeqCst);
        guard_pipeline_panic(|| {
            let ptx = compile_cuda_c(row.source, capability)?;
            let ctx = self.stream.context();
            ctx.bind_to_thread()
                .map_err(|e| backend_failure("bind_to_thread", e))?;
            let module = ctx
                .load_module(ptx)
                .map_err(|e| backend_failure("cuModuleLoadData", e))?;
            module
                .load_function(row.entry)
                .map_err(|e| backend_failure("cuModuleGetFunction", e))?;
            Ok(())
        })
        .is_ok()
    }

    /// 投入済みの表の錠を取る。poison されていても中身を使う。
    fn lock_submissions(&self) -> MutexGuard<'_, Submissions<SubmissionSpan<CudaEvent>>> {
        self.submissions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// ロスト済みか。sticky error を受けたか、feature `fault-injection` のビルドで模擬のロストを起こした後は真。
    fn is_lost(&self) -> bool {
        self.lost.is_lost()
    }

    /// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す。
    ///
    /// 世代はロストの照らしの後に読む。照らしの前に読んだ世代は、照らしが通ればロストの前の値である
    /// （模擬のロストは、ロストの状態の錠の中で世代を書いてから理由を置く）。
    fn check_not_lost(&self) -> Result<(), ContractError> {
        let lost = self.is_lost();
        lost_result(lost, self.current_generation())
    }

    /// CUDA の呼び出しの失敗を共通のエラー型へ写す 1 か所（TASK-194）。
    ///
    /// `code` が sticky error なら、ロストの状態の錠だけを取って device をロストへ移し（1 回目だけ世代を取り直して
    /// 通知を未通知として残す）、移した後の世代を載せた `DeviceLost` を返す。ロスト済みなら今の世代の `DeviceLost`。
    /// 世代の源が尽きていたら、状態を変えずに `BackendFailure`（`op` は受けた呼び出しの名前）。sticky error でなければ `None`。
    /// device の錠を持ったまま呼んでよい。通知は `LostDelivery` が錠の外で呼ぶ。
    fn enter_lost_if_sticky(
        &self,
        op: &'static str,
        code: cudarc::driver::sys::CUresult,
    ) -> Option<ContractError> {
        let reason = sticky_lost_reason(code)?;
        Some(
            match self.lost.mark(reason, &self.generation, &NEXT_GENERATION) {
                Ok(_) => ContractError::DeviceLost {
                    generation: self.current_generation(),
                },
                Err(GenerationExhausted) => ContractError::BackendFailure {
                    op,
                    backend: BACKEND,
                    detail: "device generation space is exhausted".into(),
                },
            },
        )
    }

    /// driver の呼び出しの結果を写す。失敗は `enter_lost_if_sticky` を先に通し、sticky error でなければ `other` の値。
    /// 試験のビルドでは、`op` の名前で仕込んだ差し替えがあれば結果を置き換える。
    fn driver_result<T>(
        &self,
        op: &'static str,
        result: Result<T, DriverError>,
        other: impl FnOnce(DriverError) -> ContractError,
    ) -> Result<T, ContractError> {
        #[cfg(test)]
        let result = self.injection.apply(op, result);
        result.map_err(|e| {
            self.enter_lost_if_sticky(op, e.0)
                .unwrap_or_else(|| other(e))
        })
    }

    /// 投入済みの表と再利用の一覧の event を、待たずに問い合わせる。問合せの失敗と panic は `Failed`。
    /// 失敗が sticky error なら `enter_lost_if_sticky` で device をロストへ移す。試験のビルドでは `cuEventQuery` の差し替えを当てる。
    fn classify_event<E: std::borrow::Borrow<CudaEvent>>(&self, event: &E) -> GroupState {
        let event: &CudaEvent = event.borrow();
        let queried = catch_unwind(AssertUnwindSafe(|| {
            let result = event.try_is_complete();
            #[cfg(test)]
            let result = self.injection.apply("cuEventQuery", result);
            result
        }));
        match queried {
            Ok(Ok(true)) => GroupState::Completed,
            Ok(Ok(false)) => GroupState::Pending,
            Ok(Err(e)) => {
                let _ = self.enter_lost_if_sticky("cuEventQuery", e.0);
                GroupState::Failed
            }
            Err(_) => GroupState::Failed,
        }
    }

    /// 未通知のロストがあれば、錠の外でロストの通知を 1 回呼び、世代の古い完了の callback を `Lost` で呼ぶ。
    /// device の錠を持たずに呼ぶ。最初の panic の中身を返す（残りは捨てる）。
    fn deliver_lost(&self) -> Option<Box<dyn std::any::Any + Send>> {
        let notice = self.lost.take_notice();
        if notice.is_none() && !self.is_lost() {
            return None;
        }
        let lost_panic = notice.and_then(|(reason, callback)| {
            callback.and_then(|callback| catch_unwind(AssertUnwindSafe(|| callback(reason))).err())
        });
        let generation = self.current_generation();
        let (stale, stale_readbacks) = {
            let mut subs = self.lock_submissions();
            (
                subs.take_stale(generation),
                subs.take_stale_readbacks(generation),
            )
        };
        let callback_panic = first_panic_of(lost_panic, run_callbacks(stale));
        let readback_panic = first_panic_of(callback_panic, self.fail_readbacks(stale_readbacks));
        first_panic_of(readback_panic, self.fail_stale_in_flight(generation))
    }

    /// 世代が古くなった、転送中の読み戻しを外し、印を外して `DeviceLost`（今の世代）で配達する。錠を持たずに呼ぶ。
    ///
    /// ロストの後は駆動の点が転送の問合せまで進まないので、ロストの通知の経路で回収する。
    fn fail_stale_in_flight(&self, generation: u64) -> Option<Box<dyn std::any::Any + Send>> {
        let stale = {
            let mut guard = self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (stale, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut *guard)
                .into_iter()
                .partition(|item| item.judged < generation);
            *guard = kept;
            stale
        };
        let ready = stale
            .into_iter()
            .map(|item| {
                let buffer_id = item.buffer_id;
                let InFlightRead { callback, .. } = item;
                drop(ReadbackMark::adopt(&self.readback, buffer_id));
                (callback, Err(ContractError::DeviceLost { generation }))
            })
            .collect();
        run_readbacks(ready)
    }

    /// 取り出した読み戻しを、印を外してから `DeviceLost`（今の世代）で全部配達する。錠を持たずに呼ぶ。
    ///
    /// 世代の古い読み戻しの配達と、破棄・`Drop` の終了で使う。最初の panic の中身を返す。
    fn fail_readbacks(&self, waits: Vec<ReadbackWait>) -> Option<Box<dyn std::any::Any + Send>> {
        let generation = self.current_generation();
        let ready = waits
            .into_iter()
            .map(|wait| {
                let ReadbackWait {
                    buffer_id,
                    out,
                    callback,
                    ..
                } = wait;
                drop(out);
                drop(ReadbackMark::adopt(&self.readback, buffer_id));
                (callback, Err(ContractError::DeviceLost { generation }))
            })
            .collect();
        run_readbacks(ready)
    }

    /// 戻る時に `deliver_lost` を呼ぶ印を作る。device の操作の先頭で、錠の guard より先に作る。
    fn lost_delivery(&self) -> LostDelivery<'_> {
        LostDelivery(self)
    }

    /// 投入済みの表にある通し番号の完了を待つ。錠を持たずに呼ぶ。`wait_blocking` から呼ばれる。
    ///
    /// `None` は `event` を同期し、失敗は `BackendFailure`（`op` は `event_synchronize`。sticky error は `DeviceLost`）で番号に印を付ける。
    /// `Some(limit)` は表の錠を確かめのたびに取り直して完了を確かめ、届かなければ `Timeout`（印は付けない）。
    /// 待った後の状態が `Lost` なら番号に返す値、`Pending` なら `BackendFailure`。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_issued(
        &self,
        sequence: u64,
        event: Option<Arc<CudaEvent>>,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        let state = match timeout {
            None => {
                if let Some(event) = event {
                    let synced = guard_memory_panic("event_synchronize", || {
                        self.driver_result("event_synchronize", event.synchronize(), |e| {
                            backend_failure("event_synchronize", e)
                        })
                    });
                    if let Err(error) = synced {
                        self.lock_submissions()
                            .mark_wait_failure(sequence, error.clone());
                        return Err(error);
                    }
                }
                // 計算の完了の後も、解決の転送が残る間は待つ。
                loop {
                    let (state, writing) = self.observed_state_with_writes(sequence);
                    if state == CompletionState::Pending && writing {
                        std::thread::sleep(WAIT_POLL_INTERVAL);
                    } else {
                        break state;
                    }
                }
            }
            Some(limit) => {
                let started = std::time::Instant::now();
                wait_until_limit(
                    limit,
                    || self.observed_state_of(sequence),
                    || started.elapsed(),
                    std::thread::sleep,
                )?
            }
        };
        match state {
            CompletionState::Complete => Ok(()),
            CompletionState::Lost => Err(match self.lock_submissions().wait_step(sequence) {
                WaitStep::Failed(error) => error,
                _ => failed_wait_error(),
            }),
            CompletionState::Pending => Err(ContractError::BackendFailure {
                op: "wait_blocking",
                backend: BACKEND,
                detail: "submission is still pending after the wait".into(),
            }),
        }
    }

    /// 完了を確かめた投入の開始・終了の時刻を、基準の event からの経過で読んで表に残す。錠は読む間持たない。
    ///
    /// 読めない値・外れた値は残さない（待ちの結果は変えない）。
    #[cfg(feature = "native-blocking-wait")]
    fn record_wait_timing(&self, sequence: u64, span: &SubmissionSpan<CudaEvent>) {
        let elapsed = |event: &CudaEvent| {
            self.driver_result(
                "event_elapsed",
                query::event_elapsed(&self.base_event, event),
                |e| backend_failure("event_elapsed", e),
            )
        };
        let (Ok(start), Ok(end)) = (elapsed(&span.start), elapsed(&span.end)) else {
            return;
        };
        self.lock_submissions()
            .complete_wait(sequence, span_seconds(start, end));
    }

    /// バッファの表 → 投入済みの表の順に錠を取り、完了を観測してから返す。
    fn lock_observed(
        &self,
    ) -> (
        MutexGuard<'_, Buffers>,
        MutexGuard<'_, Submissions<SubmissionSpan<CudaEvent>>>,
    ) {
        lock_observed(
            || self.lock(),
            || self.lock_submissions(),
            |buffers, subs| self.observe_completions(buffers, subs),
        )
    }

    /// 投入済みの表を回収し、完了した解決の投入の値を解決先へ書く。呼ぶ側が「バッファの表 → 投入済みの表」の順で錠を持つ。
    ///
    /// 書き込みの失敗はその投入を失敗として扱い（以後は `Lost`）、確かめた状態にしない。ロストの後は書かない。
    fn observe_completions(
        &self,
        buffers: &mut Buffers,
        subs: &mut Submissions<SubmissionSpan<CudaEvent>>,
    ) {
        subs.reclaim(|e| self.classify_event(e));
        if subs.host_writes_due.is_empty() {
            return;
        }
        let lost = self.is_lost();
        settle_host_writes(
            subs,
            lost,
            |e| self.classify_event(e),
            |sequence, write| self.write_resolves(buffers, sequence, write),
        );
    }

    /// 回収してから通し番号の完了状態と、解決の転送が残るかを返す。バッファの表の錠を先に取る。
    #[cfg(feature = "native-blocking-wait")]
    fn observed_state_with_writes(&self, sequence: u64) -> (CompletionState, bool) {
        let (_buffers, subs) = self.lock_observed();
        (
            subs.state_of(sequence, |e| self.classify_event(e)),
            subs.host_writes_due.contains(&sequence),
        )
    }

    /// 回収してから通し番号の完了状態を返す。バッファの表の錠を先に取る。
    fn observed_state_of(&self, sequence: u64) -> CompletionState {
        let (_buffers, subs) = self.lock_observed();
        subs.state_of(sequence, |e| self.classify_event(e))
    }

    /// 通し番号の投入が捕まえた解決を、記録の順に解決先へ書く。`write` が偽なら捕まえた値を捨てるだけ。
    ///
    /// 値は基準の event からの経過（ナノ秒）で、添字の順に連続する区間ごとに専用の stream へ積み、event を 1 つ記録する。
    /// 積んだ転送と写しは `resolve_inflight` に持ち、転送の完了は待たずに問い合わせる。終わるまでは `Keep`。
    /// 表に無い解決先（解放を遅らせている）と、書かれていない添字は書かず、失敗にしない。
    fn write_resolves(&self, buffers: &mut Buffers, sequence: u64, write: bool) -> WriteStep {
        if buffers.resolve_inflight.contains_key(&sequence) {
            return self.poll_resolve_inflight(buffers, sequence, write);
        }
        let Some(writes) = buffers.resolve_writes.remove(&sequence) else {
            return WriteStep::Done;
        };
        if !write {
            return WriteStep::Done;
        }
        let Ok(mut inflight) = self.new_resolve_inflight() else {
            return WriteStep::Failed;
        };
        if self
            .enqueue_resolves(buffers, &writes, &mut inflight)
            .is_err()
        {
            let _ = self.abandon_resolve_inflight(buffers, inflight);
            return WriteStep::Failed;
        }
        if inflight.stagings.is_empty() {
            return WriteStep::Done;
        }
        let recorded = guard_memory_panic("record_event", || {
            self.driver_result("record_event", inflight.stream.record_event(None), |e| {
                backend_failure("record_event", e)
            })
        });
        match recorded {
            Ok(event) => inflight.event = Some(event),
            Err(_) => {
                let _ = self.abandon_resolve_inflight(buffers, inflight);
                return WriteStep::Failed;
            }
        }
        buffers.resolve_inflight.insert(sequence, inflight);
        self.poll_resolve_inflight(buffers, sequence, true)
    }

    /// 解決の転送用の stream を作る。失敗と panic は `driver_result` を通し、sticky error ならロストへ移す。
    fn new_resolve_inflight(&self) -> Result<ResolveInflight, ContractError> {
        let stream = guard_memory_panic("new_stream", || {
            self.driver_result("new_stream", self.stream.context().new_stream(), |e| {
                backend_failure("new_stream", e)
            })
        })?;
        Ok(ResolveInflight {
            stream,
            event: None,
            stagings: Vec::new(),
        })
    }

    /// `writes` の値を転送用の stream へ積む。写しは `inflight` に持たせ、積んだ後に待たない。
    fn enqueue_resolves(
        &self,
        buffers: &mut Buffers,
        writes: &[query::ResolveWrite<CudaEvent>],
        inflight: &mut ResolveInflight,
    ) -> Result<(), ContractError> {
        for resolve in writes {
            let Some(entry) = buffers
                .map
                .get_mut(&resolve.dst)
                .filter(|entry| entry.generation == resolve.dst_generation)
            else {
                continue;
            };
            let values = query::resolve_values(&resolve.events, |event| {
                self.driver_result(
                    "event_elapsed",
                    query::event_elapsed(&self.base_event, event),
                    |e| backend_failure("event_elapsed", e),
                )
            })?;
            for (offset, bytes) in query::value_runs(resolve.dst_offset, &values) {
                let from = usize::try_from(offset)
                    .map_err(|_| ContractError::InvalidArgument("range exceeds usize".into()))?;
                if self.is_lost() {
                    return Err(ContractError::BackendFailure {
                        op: "memcpy_htod",
                        backend: BACKEND,
                        detail: "device is lost".into(),
                    });
                }
                let mut staging = UploadStaging::with_capacity(bytes.len())?;
                staging.fill(&bytes);
                inflight.stagings.push(staging);
                let staging = inflight.stagings.last().expect("pushed just above");
                let slice = unshared_slice(&mut entry.slice, "submit")?;
                self.enqueue_resolve_chunk(&inflight.stream, slice, from, staging)?;
            }
        }
        Ok(())
    }

    /// 転送中の解決の完了を問い合わせる。`write` が偽なら転送を待ち直して捨てる。完了までは `Keep`。
    fn poll_resolve_inflight(
        &self,
        buffers: &mut Buffers,
        sequence: u64,
        write: bool,
    ) -> WriteStep {
        let Some(inflight) = buffers.resolve_inflight.remove(&sequence) else {
            return WriteStep::Done;
        };
        if !write {
            return if self.abandon_resolve_inflight(buffers, inflight) {
                WriteStep::Done
            } else {
                WriteStep::Failed
            };
        }
        let state = inflight
            .event
            .as_ref()
            .map_or(GroupState::Failed, |event| self.classify_event(event));
        match state {
            GroupState::Completed => WriteStep::Done,
            GroupState::Pending => {
                buffers.resolve_inflight.insert(sequence, inflight);
                WriteStep::Keep
            }
            GroupState::Failed => {
                let _ = self.abandon_resolve_inflight(buffers, inflight);
                WriteStep::Failed
            }
        }
    }

    /// 終わりの分からない解決の転送を待ち直し、終わりを確かめられたかを返す。
    ///
    /// 確かめられなければ、転送がまだ触りうる写し・stream・event を落とさずに手放す。
    /// 呼び出し側は偽のとき、転送先のバッファを解放しない（番号を失敗の集合に残す・device の資源を手放す）。
    fn abandon_resolve_inflight(&self, buffers: &mut Buffers, inflight: ResolveInflight) -> bool {
        let confirmed = confirmed_after_record(
            || self.take_record("transfer_synchronize"),
            || self.synchronize_stream_observed(&inflight.stream, "transfer_synchronize"),
        );
        release_if(confirmed, inflight);
        if !confirmed {
            buffers.unconfirmed_resolve_transfer = true;
        }
        confirmed
    }

    /// 転送中の解決をすべて取り出して待ち直す。全部の終わりを確かめられたときだけ `true`。
    /// `CudaDevice::drop` から呼ばれる。
    fn drain_resolve_inflight(&self, buffers: &mut Buffers) -> bool {
        let mut all = true;
        for inflight in std::mem::take(&mut buffers.resolve_inflight).into_values() {
            // 1 件が失敗しても残りは待ち直す（短絡しない）。
            all &= self.abandon_resolve_inflight(buffers, inflight);
        }
        all && !buffers.unconfirmed_resolve_transfer
    }
    /// 識別子のバッファのうち、読み戻しの窓の中にあるものがあればその識別子を返す。印の錠だけを短く取る。
    fn readback_marked(&self, buffer_ids: &[u64]) -> Option<u64> {
        self.readback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .first_marked(buffer_ids)
    }

    /// 開いている記録先の記録を取り出さずに読んで、記録が触るバッファのうち読み戻しの窓の中にあるものを返す。
    ///
    /// 開いている記録先の表の錠を放してから印の錠を取る。入れ子にしない。
    fn readback_conflict(&self, encoder_ids: &[u64]) -> Option<u64> {
        let buffer_ids: Vec<u64> = {
            let open = self.open.lock();
            encoder_ids
                .iter()
                .filter_map(|id| open.get(id))
                .flatten()
                .flat_map(TransferRecord::buffers)
                .map(|buffer| buffer.buffer_id)
                .collect()
        };
        self.readback_marked(&buffer_ids)
    }

    /// 試験専用。バッファの読み戻しの窓の中の数。印の錠だけを取る。
    #[cfg_attr(
        not(all(feature = "native-blocking-wait", feature = "fault-injection")),
        allow(dead_code)
    )]
    #[cfg(test)]
    fn test_readback_marks(&self, handle: &BufferHandle) -> usize {
        self.readback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .counts
            .get(&handle.__backend_id())
            .copied()
            .unwrap_or(0)
    }

    /// 試験専用。投入に成功した回数の通算。
    #[cfg(test)]
    fn test_submitted_count(&self) -> u64 {
        self.lock_submissions().next_sequence - 1
    }

    /// 試験専用。開いている記録先の数。
    #[cfg(test)]
    fn test_open_encoder_count(&self) -> usize {
        self.open.lock().len()
    }

    /// 試験専用。`allocate` が新しいバッファの確保へ進んだ回数の通算。
    #[cfg(test)]
    fn test_native_allocation_calls(&self) -> u64 {
        self.native_allocation_calls.load(Ordering::SeqCst)
    }

    /// 試験専用。再利用の一覧から取り出された回数の通算。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    fn test_pool_reuse_count(&self) -> u64 {
        self.lock().pool.reuse_count
    }

    /// 試験専用。取り出した slot が直前に一覧へ入れた slot と一致した回数の通算。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    fn test_pool_slot_match_count(&self) -> u64 {
        self.lock().pool.slot_match_count
    }

    /// 試験専用。再利用の一覧の件数（待つ側と使える側の合計）。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    fn test_pool_len(&self) -> usize {
        self.lock().pool.entries
    }

    /// 試験専用。表にあるハンドルの slot。表に無いハンドルは `None`。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    fn test_slot_of(&self, handle: &BufferHandle) -> Option<u64> {
        self.lock()
            .map
            .get(&handle.__backend_id())
            .map(|entry| entry.slot)
    }

    /// 時刻つきの event を stream に記録する。`name` は故障の差し込みの名前で、失敗の `op` は `record_event`。
    fn record_timed_event(&self, name: &'static str) -> Result<CudaEvent, ContractError> {
        guard_memory_panic("record_event", || {
            self.driver_result(
                name,
                self.stream
                    .record_event(Some(cudarc::driver::sys::CUevent_flags::CU_EVENT_DEFAULT)),
                |e| backend_failure("record_event", e),
            )
        })
    }

    /// 記録先の列を stream に積んでから event を記録し、通し番号を払い出して印を返す。呼ぶ側がバッファの表と投入済みの表の錠を持つ。
    ///
    /// `jobs` を記録の順に積み、通れば各バッファの最後に使った投入をこの番号にする。積む途中と event の記録の失敗は
    /// `BackendFailure`（sticky error は `DeviceLost`）で、番号を消費せず最後に使った投入を変えない。完了は待たない。
    /// `fault-injection` のビルドで門を仕込んであれば、event の前に門を積む。積めなければ `BackendFailure`
    /// （`op` は `launch_host_function`。sticky error は `DeviceLost`）で仕込みを残す。門を積んだ後に event の記録が失敗したら、門は積んだまま残り `open_gate` で開く。
    fn issue_event(
        &self,
        subs: &mut Submissions<SubmissionSpan<CudaEvent>>,
        generation: u64,
        buffers: &mut Buffers,
        jobs: &[TransferJob],
    ) -> Result<SubmitToken, ContractError> {
        // 読み戻しの登録は表の錠の中で印を足すので、錠を持つここで照らせば取りこぼさない。
        let touched: Vec<u64> = jobs.iter().flat_map(TransferJob::buffer_ids).collect();
        if self.readback_marked(&touched).is_some() {
            return Err(ContractError::InvalidArgument(
                "submit: buffer is being read back".into(),
            ));
        }
        let map = &mut buffers.map;
        check_writes_unshared(map, jobs)?;
        let mut launches = self.prepare_launches(map, jobs)?;
        let mut staged = Vec::new();
        let mut resolves = Vec::new();
        let sequence = subs.issue(|| {
            #[cfg(feature = "fault-injection")]
            self.gate.attach_with(|latch| {
                guard_memory_panic("launch_host_function", || self.launch_gate(latch))
            })?;
            bracket_launch(
                || self.record_timed_event("record_start_event"),
                || self.launch_transfers(map, jobs, &mut launches, &mut staged, &mut resolves),
                || self.record_timed_event("record_event"),
            )
        })?;
        for id in jobs.iter().flat_map(TransferJob::buffer_ids) {
            if let Some(entry) = map.get_mut(&id) {
                entry.last_submission = Some(sequence);
            }
        }
        self.commit_timestamps(staged);
        if !resolves.is_empty() {
            for write in &resolves {
                buffers.resolves.register_resolve(write.dst, sequence);
            }
            buffers.resolve_writes.insert(sequence, resolves);
            subs.host_writes_due.insert(sequence);
        }
        Ok(SubmitToken::__backend_new(generation, sequence, self.id))
    }

    /// 記録の順に、コピー・クリアを stream へ積む。host は待たない。
    ///
    /// 範囲は件ごとに積む前に `try_slice`・`try_slice_mut` で切り、外れれば `InvalidArgument`。
    /// driver の失敗と panic は `BackendFailure`（`op` は `memcpy_dtod`・`memset_zeros`・`cuLaunchKernel`。driver の sticky error は `DeviceLost`）で、積んだ分は戻さない。
    /// dispatch の件は `launches` の先頭から順に 1 件ずつ取って起動する。
    /// 書き込みの件は時刻つきの event を記録して `staged` に積む（`BackendFailure` の `op` は `record_event`）。
    /// 解決の件は stream に何も積まず、範囲の枠の event を `resolves` に捕まえる。
    fn launch_transfers(
        &self,
        map: &mut BTreeMap<u64, BufferEntry>,
        jobs: &[TransferJob],
        launches: &mut std::vec::IntoIter<PreparedLaunch<'_>>,
        staged: &mut Vec<query::StagedTimestamp<CudaEvent>>,
        resolves: &mut Vec<query::ResolveWrite<CudaEvent>>,
    ) -> Result<(), ContractError> {
        let unknown = || ContractError::InvalidArgument("unknown buffer handle".into());
        for job in jobs {
            match *job {
                TransferJob::Copy {
                    src,
                    src_range,
                    dst,
                    dst_range,
                } => {
                    let (src_entry, dst_entry) = pair_mut(map, src, dst).ok_or_else(unknown)?;
                    let view = src_entry
                        .slice
                        .try_slice(src_range.0..src_range.1)
                        .ok_or_else(unknown)?;
                    let mut target = unshared_slice(&mut dst_entry.slice, "submit")?
                        .try_slice_mut(dst_range.0..dst_range.1)
                        .ok_or_else(unknown)?;
                    guard_memory_panic("memcpy_dtod", || {
                        self.driver_result(
                            "memcpy_dtod",
                            self.stream.memcpy_dtod(&view, &mut target),
                            |e| backend_failure("memcpy_dtod", e),
                        )
                    })?;
                }
                TransferJob::Clear { buffer, range } => {
                    let entry = map.get_mut(&buffer).ok_or_else(unknown)?;
                    let mut target = unshared_slice(&mut entry.slice, "submit")?
                        .try_slice_mut(range.0..range.1)
                        .ok_or_else(unknown)?;
                    guard_memory_panic("memset_zeros", || {
                        self.driver_result(
                            "memset_zeros",
                            self.stream.memset_zeros(&mut target),
                            |e| backend_failure("memset_zeros", e),
                        )
                    })?;
                }
                TransferJob::Dispatch(_) => {
                    let mut launch =
                        launches
                            .next()
                            .ok_or_else(|| ContractError::BackendFailure {
                                op: "cuLaunchKernel",
                                backend: BACKEND,
                                detail: "the dispatch has no prepared launch".into(),
                            })?;
                    guard_memory_panic("cuLaunchKernel", || self.launch_kernel(&mut launch))?;
                }
                TransferJob::Timestamp {
                    query_set_id,
                    generation,
                    index,
                } => {
                    let event = guard_memory_panic("record_event", || {
                        self.driver_result(
                            "record_event",
                            self.stream.record_event(Some(
                                cudarc::driver::sys::CUevent_flags::CU_EVENT_DEFAULT,
                            )),
                            |e| backend_failure("record_event", e),
                        )
                    })?;
                    staged.push(query::StagedTimestamp {
                        query_set_id,
                        generation,
                        index,
                        event: Arc::new(event),
                    });
                }
                TransferJob::Resolve {
                    query_set_id,
                    generation,
                    first_query,
                    query_count,
                    dst,
                    dst_offset,
                } => {
                    let dst_generation = map.get(&dst).map(|e| e.generation).ok_or_else(unknown)?;
                    resolves.push(query::ResolveWrite {
                        dst,
                        dst_generation,
                        dst_offset,
                        events: self.capture_resolve_events(
                            staged,
                            query_set_id,
                            generation,
                            first_query,
                            query_count,
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    /// 投入の時に、dispatch の全件について、パイプラインの関数を引いてカーネルの仮引数と照らし、束縛のポインタを解決する。
    ///
    /// コピー・クリア・カーネルを stream に積む前に呼ぶ。1 件でも引けない・食い違う・解決できなければ、コピー・クリア・カーネルを
    /// 何も積まずに `InvalidArgument` を返す（all-or-nothing）。先に全件の関数と仮引数を照らし（ポインタは 8 バイトの引数として数える）、
    /// その後で全件のポインタを解決する。ポインタと `offset` の和があふれる場合も `InvalidArgument`。`offset` は記録の時点に確保の長さ以下と照らしてある。ポインタの解決は cudarc の event の待ち・記録を stream に積むことがあり、その失敗は解決の後に `BackendFailure`
    /// （`op` は `device_ptr`。sticky error は `DeviceLost`）で返す。錠は呼ぶ側が持つ「バッファの表 → 投入済みの表」の後に、パイプラインの表を取る。
    fn prepare_launches<'a>(
        &self,
        map: &BTreeMap<u64, BufferEntry>,
        jobs: &'a [TransferJob],
    ) -> Result<std::vec::IntoIter<PreparedLaunch<'a>>, ContractError> {
        let dispatches: Vec<&DispatchRecord> = jobs
            .iter()
            .filter_map(|job| match job {
                TransferJob::Dispatch(dispatch) => Some(dispatch),
                _ => None,
            })
            .collect();
        if dispatches.is_empty() {
            return Ok(Vec::new().into_iter());
        }
        guard_memory_panic("bind_to_thread", || {
            self.driver_result(
                "bind_to_thread",
                self.stream.context().bind_to_thread(),
                |e| backend_failure("bind_to_thread", e),
            )
        })?;
        let functions = {
            let pipelines = self
                .pipelines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut functions = Vec::with_capacity(dispatches.len());
            for dispatch in &dispatches {
                let function = pipelines
                    .map
                    .get(&dispatch.pipeline)
                    .map(|entry| entry._function.clone())
                    .ok_or_else(|| {
                        ContractError::InvalidArgument("submit: unknown pipeline".into())
                    })?;
                let lens: Vec<usize> = dispatch
                    .args
                    .iter()
                    .map(|arg| match arg {
                        RecordedArg::Buffer { .. } => {
                            std::mem::size_of::<cudarc::driver::sys::CUdeviceptr>()
                        }
                        RecordedArg::Constant { bytes, .. } => bytes.len(),
                    })
                    .collect();
                let failure = |code| {
                    self.enter_lost_if_sticky("cuFuncGetParamInfo", code)
                        .unwrap_or_else(|| backend_failure("cuFuncGetParamInfo", code))
                };
                check_kernel_params(&lens, |index| {
                    // 試験のビルドでは、仕込んだ値を driver を呼ぶ前に失敗として返す。
                    #[cfg(test)]
                    if let Some(code) = self.injection.take("cuFuncGetParamInfo") {
                        return Err(failure(code));
                    }
                    kernel_param_size(&function, index, failure)
                })?;
                functions.push(function);
            }
            functions
        };
        let mut launches = Vec::with_capacity(dispatches.len());
        for (dispatch, function) in dispatches.into_iter().zip(functions) {
            let mut args = Vec::with_capacity(dispatch.args.len());
            for arg in &dispatch.args {
                match arg {
                    RecordedArg::Buffer {
                        slot,
                        buffer,
                        offset,
                    } => {
                        let entry = map.get(&buffer.buffer_id).ok_or_else(|| {
                            ContractError::InvalidArgument(format!(
                                "submit: bound buffer of slot {slot} is not resolvable"
                            ))
                        })?;
                        let base = guard_memory_panic("device_ptr", || {
                            let (base, _record) = entry.slice.device_ptr(&self.stream);
                            Ok(base)
                        })?;
                        let pointer = base.checked_add(*offset).ok_or_else(|| {
                            ContractError::InvalidArgument(format!(
                                "submit: pointer of slot {slot} plus offset overflows"
                            ))
                        })?;
                        args.push(LaunchArg::Pointer(pointer));
                    }
                    RecordedArg::Constant { bytes, .. } => args.push(LaunchArg::Bytes(bytes)),
                }
            }
            launches.push(PreparedLaunch {
                function,
                args,
                grid: dispatch.grid,
                block: dispatch.block,
                shared_mem_bytes: dispatch.shared_mem_bytes,
            });
        }
        self.driver_result("device_ptr", self.stream.context().check_err(), |e| {
            backend_failure("device_ptr", e)
        })?;
        Ok(launches.into_iter())
    }

    /// 組み立てた起動 1 件を stream に積む。host は待たない。driver の失敗は `BackendFailure`（`op` は `cuLaunchKernel`。sticky error は `DeviceLost`）。
    fn launch_kernel(&self, launch: &mut PreparedLaunch<'_>) -> Result<(), ContractError> {
        let mut params: Vec<*mut c_void> = launch
            .args
            .iter_mut()
            .map(|arg| match arg {
                LaunchArg::Pointer(pointer) => std::ptr::from_mut(pointer).cast::<c_void>(),
                LaunchArg::Bytes(bytes) => bytes.as_ptr().cast_mut().cast::<c_void>(),
            })
            .collect();
        let [gx, gy, gz] = launch.grid;
        let [bx, by, bz] = launch.block;
        // SAFETY: `function` は `PreparedLaunch` が持つ `CudaFunction` の clone で、そのモジュールの `Arc` を持つ。
        // パイプラインの表もモジュールの `Arc` を持ち、表から外すのは device の `Drop` が stream の同期を確かめた後だけ
        // （確かめられなければ解放しない）なので、積んだカーネルが走り終えるまで読み込みは外されない。context は `prepare_launches` でこのスレッドに結び、stream は `self` が持つ。
        // `params` の要素数は `args` と同じで、`prepare_launches` の `check_kernel_params` が、関数の仮引数の数と各仮引数の
        // 大きさが `args` の数と各要素のバイト数（ポインタは 8 バイト、定数は件の bytes の長さ）にちょうど等しいことを確かめた
        // （driver が host 側で読む範囲は各要素が指す値の中に収まる）。`args`・件の bytes・`params` はこの呼び出しが戻るまで生き、
        // driver は呼び出しの中で値を写して書かない（定数の要素は共有の借用から作ったポインタ）。束縛のポインタは同じ
        // `submit` の錠の中で解放済みでないと確かめたバッファの先頭に `offset` を足した値で、そのバッファは `issue_event` が
        // 最後に使った投入をこの投入にするので、この投入が終わるまで `free` は解放を保留する。後の件を積むのに失敗して
        // この投入が番号を持たずに終わるときは保留しないが、`free` の後のゼロ化は同じ stream に積み、表から外したバッファの解放は
        // `release_slice` が、同じ stream に積む（`free_async`）か、stream の同期の成功を確かめてから行い、確かめられなければ
        // 解放しない。device の `Drop` も同期の成功を確かめたときだけ解放する。だから積んだカーネルが走り終える前に解放は効かない。この device のバッファに触る命令は
        // device を作るときに作った stream 1 本だけに積むので、前後のコピー・クリア・読み戻しとの順は stream の順で決まる。`offset` は記録の時点に確保の長さ以下と照らした。
        // カーネルが束縛の先のどこに触れるかは照らさないので保証しない。その経路は `DISPATCH_EXECUTION_ENABLED` の門が単体の試験のビルドの外では閉じる。
        // ポインタの解決で cudarc が記録した event は起動より前の点を指すが、命令は stream 1 本だけに積むので順は崩れない。
        // 積む件は、記録の時点に `dispatch_ex` がパイプラインの印の要求の列をこの device の能力の問合せに当て直して通したものだけである。
        let launched = unsafe {
            cudarc::driver::result::launch_kernel(
                launch.function.cu_function(),
                (gx, gy, gz),
                (bx, by, bz),
                launch.shared_mem_bytes,
                self.stream.cu_stream(),
                &mut params,
            )
        };
        self.driver_result("cuLaunchKernel", launched, |e| {
            backend_failure("cuLaunchKernel", e)
        })
    }

    /// ハンドル 1 本について、記録の時点の照らしに渡す事実を表から引く。driver を呼ばない。
    fn transfer_operand(&self, buffers: &Buffers, handle: &BufferHandle) -> TransferOperand {
        let generation = handle.__backend_generation();
        let entry = buffers
            .map
            .get(&handle.__backend_id())
            .map(|entry| TransferEntry {
                buffer_id: handle.__backend_id(),
                generation,
                issued_matches: entry.generation == generation,
                size_matches: handle.size() == entry.slice.len() as u64,
                usage: entry.usage,
                allocation_len: entry.slice.len() as u64,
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

    /// 記録先がこの device の開いている集合に無ければ `InvalidArgument`。
    fn ensure_encoder_open(&self, encoder: &CommandEncoder) -> Result<(), ContractError> {
        if self.open.is_open(encoder.__backend_id()) {
            Ok(())
        } else {
            Err(ContractError::InvalidArgument(
                "encoder is not open on this device".into(),
            ))
        }
    }

    /// 記録の列を、表の（世代・長さ）と今の世代に照らして stream に積む件の列へ組み立てる。呼ぶ側がバッファの表の錠を持つ。
    /// 記録した問合せの組が破棄済み・世代違いなら `InvalidArgument`（組の表の錠は葉で、ここで短く取る）。
    fn plan(
        &self,
        map: &BTreeMap<u64, BufferEntry>,
        records: &[TransferRecord],
    ) -> Result<Vec<TransferJob>, ContractError> {
        let jobs = plan_transfers(
            records,
            |id| {
                map.get(&id)
                    .map(|entry| (entry.generation, entry.slice.len() as u64))
            },
            self.current_generation(),
        )?;
        self.check_recorded_query_sets(records)?;
        check_dispatch_gate(&jobs, DISPATCH_EXECUTION_ENABLED)?;
        Ok(jobs)
    }

    /// 手放しを遅らせたバッファのうち、手放せるものを手放す。
    ///
    /// 行き先が一覧の項目は、最後に使った投入の完了を確かめられたとき一覧へ回す。行き先がネイティブの項目は、
    /// 解決の転送が残らないときだけ `release_slice` に渡す。
    ///
    /// 保留が無ければ錠を取らずに戻る。錠は「バッファの表 → 投入済みの表」の順に取り、解放と一覧への回しは錠を放してから行う。
    fn release_finished(&self) {
        if self.held.load(Ordering::Acquire) == 0 {
            return;
        }
        let finished = catch_unwind(AssertUnwindSafe(|| {
            let (mut buffers, subs) = self.lock_observed();
            let left = transfer_left(&buffers);
            let finished = buffers.pending.take_ready(|sequence, item| {
                release_step(item.to, subs.is_unfinished(sequence), left) != ReleaseStep::Hold
                    && !held_by_reader(&item.entry.slice)
            });
            self.held.store(buffers.pending.len(), Ordering::Release);
            finished
        }))
        .unwrap_or_default();
        for item in finished {
            match item.to {
                ReleaseTo::Pool => self.retire_entry(item.entry),
                ReleaseTo::Native => {
                    if let Some(slice) = owned_slice(item.entry.slice) {
                        self.release_slice(slice);
                    }
                }
            }
        }
    }

    /// 表から外したバッファを、ゼロ化を積んで再利用の一覧へ回す。一覧に入れられなければ解放する。錠を持たずに呼ぶ。
    ///
    /// ゼロ化は stream に積むだけで host は待たない。解放は `release_slice` が行い、panic も外へ出さない。
    fn retire_entry(&self, entry: BufferEntry) {
        // 鍵は表の項目から決める。
        let BufferEntry {
            slice, slot, usage, ..
        } = entry;
        let Some(slice) = owned_slice(slice) else {
            return;
        };
        let byte_len = slice.len() as u64;
        let key = (byte_len, usage.bits());
        let rejected = catch_unwind(AssertUnwindSafe(|| {
            retire_flow(
                byte_len,
                slice,
                |len| self.lock().pool.would_accept(len),
                |slice| {
                    // 失敗は一覧へ回さず解放するだけだが、sticky error なら device をロストへ移す。
                    let observe = |op: &'static str| {
                        move |e: &DriverError| {
                            let _ = self.enter_lost_if_sticky(op, e.0);
                        }
                    };
                    let zeroed = self.stream.memset_zeros(slice);
                    #[cfg(test)]
                    let zeroed = self.injection.apply("memset_zeros", zeroed);
                    zeroed.inspect_err(observe("memset_zeros"))?;
                    let recorded = self.stream.record_event(None);
                    #[cfg(test)]
                    let recorded = self.injection.apply("record_event", recorded);
                    recorded.inspect_err(observe("record_event"))
                },
                |slice, done| self.lock().pool.retire(key, slot, slice, done),
            )
        }));
        if let Ok(Some(slice)) = rejected {
            self.release_slice(slice);
        }
    }

    /// バッファを明示に破棄する内部の入口。ゼロ化も再利用の一覧への回しもせず、ネイティブの資源として手放す。
    ///
    /// 検査は `free` と同じで、別 device の識別子・表に無い識別子・世代の違うハンドルは何もしない。
    /// 最後に使った投入の完了を確かめていない、または解決の転送が残るときは待たず、手放しを遅らせる列に積み、
    /// 既存の回収の点で手放す（TASK-350）。
    // 契約の口（`MemoryOps`）からは呼ばない。この module の試験だけが呼ぶ。
    #[allow(dead_code)]
    fn destroy_buffer(&self, buffer: BufferHandle) {
        let _deliver = self.lost_delivery();
        if buffer.__backend_device_id() != self.id {
            return;
        }
        let release = {
            let mut buffers = self.lock();
            let removed = remove_issued(
                &mut buffers.map,
                buffer.__backend_id(),
                buffer.__backend_generation(),
                |entry| entry.generation,
            );
            let Some(entry) = removed else {
                return;
            };
            buffers.resolves.release(buffer.__backend_id());
            let mut subs = self.lock_submissions();
            self.observe_completions(&mut buffers, &mut subs);
            let unfinished = entry
                .last_submission
                .is_some_and(|sequence| subs.is_unfinished(sequence));
            let left = transfer_left(&buffers);
            match release_step(ReleaseTo::Native, unfinished, left) {
                ReleaseStep::Hold => {
                    // 番号 0 は払い出さないので、投入が無いときは解決の転送が無くなった次の回収の点で手放される。
                    let sequence = entry.last_submission.unwrap_or(0);
                    buffers.pending.push(
                        sequence,
                        Held {
                            entry,
                            to: ReleaseTo::Native,
                        },
                    );
                    self.held.store(buffers.pending.len(), Ordering::Release);
                    None
                }
                ReleaseStep::Retire | ReleaseStep::Release => {
                    self.hold_while_read(&mut buffers, entry, ReleaseTo::Native)
                }
            }
        };
        if let Some(entry) = release
            && let Some(slice) = owned_slice(entry.slice)
        {
            self.release_slice(slice);
        }
    }

    /// 手放せる項目を、読み戻しが領域の写しを持っている間だけ保留の列へ回す。手放してよければそのまま返す。
    ///
    /// 保留の通し番号は最後に使った投入（無ければ 0。0 は払い出さないので完了済みと同じ扱い）。写しが外れた後の回収の点で手放す。
    /// 呼ぶ側がバッファの表の錠を持つ。
    fn hold_while_read(
        &self,
        buffers: &mut Buffers,
        entry: BufferEntry,
        to: ReleaseTo,
    ) -> Option<BufferEntry> {
        if !held_by_reader(&entry.slice) {
            return Some(entry);
        }
        let sequence = entry.last_submission.unwrap_or(0);
        buffers.pending.push(sequence, Held { entry, to });
        self.held.store(buffers.pending.len(), Ordering::Release);
        None
    }

    /// 表と一覧から外したバッファを GPU に返す。錠を持たずに呼ぶ。`retire_entry`・`settle_pool`・`allocate` と、
    /// 破棄の経路（`destroy_buffer`・`release_finished`）から呼ばれる。
    ///
    /// 一部を積んだ後に失敗した投入や、完了を確かめられないゼロ化が、まだこのバッファに触りうる。memory pool を持つ device では
    /// cudarc の `CudaSlice` の `Drop` が解放を同じ stream に積むので、同期せずに落とす。持たない device の `Drop` は、同期に
    /// 失敗しても解放へ進むので、先にここで同期の成功を確かめ、確かめられなければ落とさずに手放す。
    ///
    /// 取り出した記録と同期の失敗が sticky error なら device をロストへ移す。未通知のロストは呼ぶ側が配る。
    fn release_slice(&self, slice: CudaSlice<u8>) {
        let stream_ordered = self.stream.context().has_async_alloc();
        #[cfg(test)]
        let stream_ordered =
            stream_ordered && !self.release_as_without_pools.load(Ordering::SeqCst);
        let released = release_confirmed(
            stream_ordered,
            slice,
            || self.take_record("release_synchronize"),
            || self.synchronize_observed("release_synchronize"),
        );
        #[cfg(test)]
        if released {
            self.returned_buffers.fetch_add(1, Ordering::SeqCst);
        } else {
            self.leaked_buffers.fetch_add(1, Ordering::SeqCst);
        }
        #[cfg(not(test))]
        let _ = released;
    }

    /// 写し `staging` を `slice` の `from` からの範囲へ転送し、stream を同期する。`upload` から小分けごとに呼ばれる。
    /// 失敗または panic したら `confirm_transfer` で待ち直し、最初の失敗と、終わりを確かめられたかを返す。
    fn send_upload_chunk(
        &self,
        slice: &mut CudaSlice<u8>,
        from: usize,
        staging: &UploadStaging,
    ) -> (Result<(), ContractError>, bool) {
        let bytes = &staging.0;
        transfer_flow(
            "memcpy_htod",
            || {
                let copied = self
                    .stream
                    .memcpy_htod(bytes, &mut slice.slice_mut(from..from + bytes.len()));
                self.driver_result("memcpy_htod", copied, |e| backend_failure("memcpy_htod", e))
            },
            || {
                #[cfg(test)]
                self.leave_transfer_record();
                self.driver_result("memcpy_htod", self.stream.synchronize(), |e| {
                    backend_failure("memcpy_htod", e)
                })
            },
            || self.confirm_transfer(),
        )
    }

    /// 解決の値の写し `staging` を専用の `transfer_stream` で `slice` の `from` からの範囲へ積む。待たない。
    /// 写しは転送が終わるまで呼ぶ側が持つ。失敗と panic は `BackendFailure`（sticky error ならロスト）。
    fn enqueue_resolve_chunk(
        &self,
        transfer_stream: &Arc<CudaStream>,
        slice: &mut CudaSlice<u8>,
        from: usize,
        staging: &UploadStaging,
    ) -> Result<(), ContractError> {
        let bytes = &staging.0;
        guard_memory_panic("memcpy_htod", || {
            let copied =
                transfer_stream.memcpy_htod(bytes, &mut slice.slice_mut(from..from + bytes.len()));
            self.driver_result("memcpy_htod", copied, |e| backend_failure("memcpy_htod", e))
        })
    }

    /// `transfer_record` の個数が 0 なら、仕込みを外して失敗の記録を context に残す。0 でなければ個数を 1 つ減らす。
    #[cfg(test)]
    fn leave_transfer_record(&self) {
        let mut armed = self
            .transfer_record
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match *armed {
            Some((0, code)) => {
                *armed = None;
                self.stream
                    .context()
                    .record_err::<()>(Err(DriverError(code)));
            }
            Some((skip, code)) => *armed = Some((skip - 1, code)),
            None => {}
        }
    }

    /// context に残っている前の失敗の記録を取り出す。sticky error なら device をロストへ移す。
    fn take_record(&self, op: &'static str) -> Result<(), DriverError> {
        self.stream.context().check_err().inspect_err(|e| {
            let _ = self.enter_lost_if_sticky(op, e.0);
        })
    }

    /// device の stream を同期する。`synchronize_stream_observed` の `self.stream` 版。
    fn synchronize_observed(&self, op: &'static str) -> Result<(), DriverError> {
        self.synchronize_stream_observed(&self.stream, op)
    }

    /// `stream` を同期する。失敗が sticky error なら device をロストへ移す。試験のビルドでは `op` の名前の差し替えを当てる。
    ///
    /// 解決の転送用の stream など `self.stream` 以外にも、同じ名前の差し替えを同じ形で当てるために stream を引数に取る。
    fn synchronize_stream_observed(
        &self,
        stream: &CudaStream,
        op: &'static str,
    ) -> Result<(), DriverError> {
        let synced = stream.synchronize();
        #[cfg(test)]
        let synced = self.injection.apply(op, synced);
        synced.inspect_err(|e| {
            let _ = self.enter_lost_if_sticky(op, e.0);
        })
    }

    /// 終わりの分からない転送を待ち直す。確かめられたら `true`。`upload`・`read` から、最初の失敗の後に呼ばれる。
    ///
    /// cudarc の同期は、前の失敗の記録が残っていると待たずに失敗を返すので、記録を取り出してから stream を同期する。
    /// 取り出した記録と同期の失敗が sticky error なら device をロストへ移す。
    fn confirm_transfer(&self) -> bool {
        let confirmed = confirmed_after_record(
            || self.take_record("transfer_synchronize"),
            || self.synchronize_observed("transfer_synchronize"),
        );
        #[cfg(test)]
        self.transfer_confirmations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(confirmed);
        confirmed
    }

    /// 門を待つ host の関数を stream に積む。門の参照を 1 つ `Arc::into_raw` で渡し、取り戻さない。
    #[cfg(feature = "fault-injection")]
    fn launch_gate(&self, latch: &Arc<GateLatch>) -> Result<(), ContractError> {
        self.driver_result(
            "bind_to_thread",
            self.stream.context().bind_to_thread(),
            |e| backend_failure("launch_host_function", e),
        )?;
        let arg = Arc::into_raw(Arc::clone(latch)).cast_mut().cast::<c_void>();
        // SAFETY: stream は `self` が `Arc<CudaStream>` で持ち、ここでは破棄しない。context は直前でこのスレッドに結んだ。
        // `gate_host_fn` の署名は `launch_host_function` が受ける関数の型と同じで、CUDA の API を呼ばない。
        // `arg` は `Arc::into_raw` で作り、どこでも取り戻さないので、`gate_host_fn` が呼ばれる回数と、
        // 積めなかったときの driver の動きに依らず、指す先は有効なまま（`gate_host_fn` の `# Safety` を満たす）。
        let launched = unsafe {
            cudarc::driver::result::stream::launch_host_function(
                self.stream.cu_stream(),
                gate_host_fn,
                arg,
            )
        };
        self.driver_result("launch_host_function", launched, |e| {
            backend_failure("launch_host_function", e)
        })
    }

    /// 回収してから、終端になった登録済みの callback を錠の外で呼ぶ。
    ///
    /// callback が panic しても残りを呼び切り、最初の panic は呼び切った後に再送出する。
    fn drive_callbacks(&self) {
        if let Some(payload) = self.drive_callbacks_catching(false) {
            std::panic::resume_unwind(payload);
        }
    }

    /// `drive_callbacks` と同じ。転送を積んだ読み戻しは、完了を待ってから配達する。`wait_blocking` が使う。
    #[cfg(feature = "native-blocking-wait")]
    fn drive_callbacks_blocking(&self) {
        if let Some(payload) = self.drive_callbacks_catching(true) {
            std::panic::resume_unwind(payload);
        }
    }

    /// `drive_callbacks` の本体。最初の panic の中身を再送出せずに返す。
    ///
    /// 終端になった登録済みの callback に加え、待つ投入が終端になった読み戻しも配達する。読み戻しの転送は錠の外で行う。
    fn drive_callbacks_catching(&self, block: bool) -> Option<Box<dyn std::any::Any + Send>> {
        // ロストへ移した後の通知と古い世代の callback を、終端になった callback より先に呼ぶ（模擬のロストと同じ順）。
        let early_panic = self.deliver_lost();
        let (judged, ready, due) = {
            let (buffers, mut subs) = self.lock_observed();
            let judged = self.current_generation();
            let ready = subs.take_ready(judged, |e| self.classify_event(e));
            let due: Vec<DueReadback<'_>> = subs
                .take_due_readbacks(judged, |e| self.classify_event(e))
                .into_iter()
                .map(|(wait, judgement)| {
                    let mark = ReadbackMark::adopt(&self.readback, wait.buffer_id);
                    let source = match judgement {
                        ReadbackJudgement::Ready => readback_source(&buffers, &wait),
                        _ => Ok(None),
                    };
                    DueReadback {
                        wait,
                        judgement,
                        source,
                        mark,
                    }
                })
                .collect();
            (judged, ready, due)
        };
        // 回収と取り出しの中で移した場合も含めるため、錠を放した後にもう一度配る。
        let lost_panic = first_panic_of(early_panic, self.deliver_lost());
        // 呼ぶ直前に世代を読み直す。
        let ready = ready
            .into_iter()
            .map(|(callback, state)| {
                let deliver = move |decided| {
                    callback(delivered_state(decided, judged, self.current_generation()));
                };
                (deliver, state)
            })
            .collect();
        let callback_panic = first_panic_of(lost_panic, run_callbacks(ready));
        first_panic_of(callback_panic, self.deliver_readbacks(judged, due, block))
    }

    /// 取り出した読み戻しの値を決めて callback に渡す。錠を持たずに呼ぶ。
    ///
    /// 呼ぶ直前に世代を読み直し、`judged` より進んでいれば読まずに `DeviceLost`。印は値を決めた後に外す
    /// （領域の写しを先に落とす）。
    fn deliver_readbacks(
        &self,
        judged: u64,
        due: Vec<DueReadback<'_>>,
        block: bool,
    ) -> Option<Box<dyn std::any::Any + Send>> {
        let mut ready = Vec::with_capacity(due.len());
        for item in due {
            let DueReadback {
                wait,
                judgement,
                source,
                mark,
            } = item;
            let ReadbackWait { out, callback, .. } = wait;
            let current = self.current_generation();
            let value = if current > judged {
                Err(ContractError::DeviceLost {
                    generation: current,
                })
            } else {
                match judgement {
                    ReadbackJudgement::Ready => match source {
                        Ok(Some((slice, start, end))) => {
                            // 転送を積むだけで待たない。印は転送の完了を配達するまで残す。
                            match self.start_transfer(
                                slice,
                                start,
                                end,
                                out,
                                callback,
                                wait.buffer_id,
                                current,
                            ) {
                                Ok(()) => {
                                    std::mem::forget(mark);
                                    continue;
                                }
                                Err((e, returned)) => {
                                    drop(mark);
                                    ready.push((returned, Err(e)));
                                    continue;
                                }
                            }
                        }
                        Ok(None) => Ok(out),
                        Err(e) => Err(e),
                    },
                    ReadbackJudgement::Failed => Err(ContractError::BackendFailure {
                        op: "download_async",
                        backend: BACKEND,
                        detail: "the submission the read-back waited for failed".into(),
                    }),
                    ReadbackJudgement::Lost => Err(ContractError::DeviceLost {
                        generation: current,
                    }),
                }
            };
            drop(mark);
            ready.push((callback, value));
        }
        // 積んだ転送のうち完了したものを配る。`block` のときは完了を待つ。
        ready.extend(self.take_finished_transfers(block));
        // 転送の中でロストへ移した場合は、読み戻しの callback より先にロストの通知を配る。
        let lost_panic = self.deliver_lost();
        first_panic_of(lost_panic, run_readbacks(ready))
    }

    /// バッファの表のロックを取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, Buffers> {
        self.buffers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 再利用の一覧の待つ側の完了を確かめ、確かめられないバッファを `release_slice` に渡す。`allocate` の入口から呼ばれる。
    fn settle_pool(&self) {
        let dropped = catch_unwind(AssertUnwindSafe(|| {
            self.lock()
                .pool
                .settle(|event| match self.classify_event(event) {
                    GroupState::Completed => Ok(true),
                    GroupState::Pending => Ok(false),
                    GroupState::Failed => Err(()),
                })
        }))
        .unwrap_or_default();
        // ドライバへの解放はロックの外で呼ぶ。
        for slice in dropped {
            self.release_slice(slice);
        }
    }

    /// ハンドルの所属・表に記録した用途・範囲を順に検査して `[start, end)` を返す。`cudarc` の境界の panic に届く前に拒む。
    ///
    /// 用途は表の項目の記録で判定し、ハンドルの申告は使わない。
    fn range(
        &self,
        op: &'static str,
        role: UsageRole,
        table: &BTreeMap<u64, BufferEntry>,
        handle: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<(usize, usize), ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if handle.__backend_generation() != self.current_generation() {
            return Err(ContractError::InvalidArgument(
                "buffer handle generation does not match the device".into(),
            ));
        }
        let entry = table
            .get(&handle.__backend_id())
            .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?;
        access_range(op, role, entry.usage, entry.slice.len() as u64, offset, len)
    }

    /// 読み戻しの検査と結果の領域の確保。呼ぶ側がバッファの表の錠を持つ。
    ///
    /// 順は、範囲（別 device・世代・表・用途・範囲）、解決の待ち、結果の領域の確保（確保できなければ `AllocationFailed`）。
    /// 範囲が空でなければ、転送に使う領域の写しを返す。
    fn begin_read(
        &self,
        op: &'static str,
        buffers: &Buffers,
        src: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<ReadStart, ContractError> {
        let (start, end) = self.range(
            op,
            UsageRole::ReadbackSource,
            &buffers.map,
            src,
            offset,
            len,
        )?;
        buffers.resolves.check_host_access(src.__backend_id())?;
        // 確保できなければ abort せず `AllocationFailed` で返す。
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact(end - start)
            .map_err(|_| ContractError::AllocationFailed {
                requested_bytes: len,
            })?;
        out.resize(end - start, 0);
        let slice = if out.is_empty() {
            None
        } else {
            let entry = buffers
                .map
                .get(&src.__backend_id())
                .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?;
            Some(Arc::clone(&entry.slice))
        };
        Ok(ReadStart {
            start,
            end,
            out,
            slice,
        })
    }

    /// 領域の `[start, end)` を `out` へ写して stream を同期する。表の錠を持たずに呼ぶ。未通知のロストは呼ぶ側が配る。
    ///
    /// 転送を積む呼び出しか最初の同期が失敗または panic したら `confirm_transfer` で待ち直し、最初の失敗を返す。
    /// 待ち直しでも終わりを確かめられなければ、書き込み先を解放しない。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn transfer_into(
        &self,
        slice: &CudaSlice<u8>,
        start: usize,
        end: usize,
        out: Vec<u8>,
    ) -> Result<Vec<u8>, ContractError> {
        self.transfer_into_on(&self.stream, slice, start, end, out)
    }

    /// `transfer_into` と同じ流れを `stream` で行う。待つのは `stream` だけ。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn transfer_into_on(
        &self,
        stream: &Arc<CudaStream>,
        slice: &CudaSlice<u8>,
        start: usize,
        end: usize,
        mut out: Vec<u8>,
    ) -> Result<Vec<u8>, ContractError> {
        let on_device_stream = Arc::ptr_eq(stream, &self.stream);
        let copied = transfer_flow(
            "memcpy_dtoh",
            || {
                let copied = stream.memcpy_dtoh(&slice.slice(start..end), out.as_mut_slice());
                self.driver_result("memcpy_dtoh", copied, |e| backend_failure("memcpy_dtoh", e))
            },
            || {
                #[cfg(test)]
                self.leave_transfer_record();
                self.driver_result("synchronize", stream.synchronize(), |e| {
                    backend_failure("synchronize", e)
                })
            },
            || {
                if on_device_stream {
                    self.confirm_transfer()
                } else {
                    confirmed_after_record(
                        || self.take_record("transfer_synchronize"),
                        || self.synchronize_stream_observed(stream, "transfer_synchronize"),
                    )
                }
            },
        );
        finish_transfer(copied, out)
    }

    /// 領域の `[start, end)` を、device の stream とは別の stream の上で固定した host の領域へ積み、完了の印を記録する。待たない。
    ///
    /// 待つ投入の完了は確かめ済みで、そのバッファを触る後続の投入は印で拒まれているので、device の stream に
    /// 積まれた別のバッファの未完了の仕事を待たずに読める。stream・領域・転送・印のどれかが失敗したらその失敗を返す
    /// （積んだ転送がある場合、固定した領域の `Drop` がその終わりを待ってから解放する）。
    fn enqueue_transfer(
        &self,
        slice: &CudaSlice<u8>,
        start: usize,
        end: usize,
    ) -> Result<(PinnedHostSlice<u8>, CudaEvent, Arc<CudaStream>), ContractError> {
        guard_memory_panic("memcpy_dtoh", || {
            let stream =
                self.driver_result("new_stream", self.stream.context().new_stream(), |e| {
                    backend_failure("new_stream", e)
                })?;
            // SAFETY: `alloc_pinned_with_flags` の条件は「確保した領域が未初期化」だけ（flags は 0 で、型は `u8`）。
            // 未初期化のまま読む経路は無い。読む口は `collect_transfer` の `as_slice` だけで、これは領域の印の同期の後に
            // `[0, end - start)` を返し、呼ぶのは `classify_event` が転送の後に記録した完了の印の完了を返した後に限る。
            // `memcpy_dtoh` は長さ `end - start` の全部を書く。`memcpy_dtoh` か印の記録が失敗したら領域は読まずに失敗を返し、
            // 失敗・破棄・panic で `PinnedHostSlice` が落ちるときは、その `Drop` が領域の印を同期してからホストの領域を解放する
            // ので、積んだ転送の終わりより先に解放しない。
            let pinned = unsafe {
                self.stream
                    .context()
                    .alloc_pinned_with_flags::<u8>(end - start, 0)
            };
            let mut pinned = self.driver_result("alloc_pinned", pinned, |e| {
                backend_failure("alloc_pinned", e)
            })?;
            let copied = stream.memcpy_dtoh(&slice.slice(start..end), &mut pinned);
            self.driver_result("memcpy_dtoh", copied, |e| backend_failure("memcpy_dtoh", e))?;
            let event = self.driver_result("record_event", stream.record_event(None), |e| {
                backend_failure("record_event", e)
            })?;
            Ok((pinned, event, stream))
        })
    }

    /// 完了を確かめた固定の領域の中身を `out` へ写す。
    fn collect_transfer(
        &self,
        pinned: &mut PinnedHostSlice<u8>,
        mut out: Vec<u8>,
    ) -> Result<Vec<u8>, ContractError> {
        let copied = pinned.as_slice();
        let bytes =
            self.driver_result("memcpy_dtoh", copied, |e| backend_failure("memcpy_dtoh", e))?;
        out.copy_from_slice(bytes);
        Ok(out)
    }

    /// 転送を積んで戻る。完了は `take_finished_transfers` が問い合わせて配る。呼ぶ側が持つバッファの印は完了まで残す。
    ///
    /// 積めなければ、失敗と callback を返す。
    #[allow(clippy::too_many_arguments)]
    fn start_transfer(
        &self,
        slice: Arc<CudaSlice<u8>>,
        start: usize,
        end: usize,
        out: Vec<u8>,
        callback: ReadbackCallback,
        buffer_id: u64,
        judged: u64,
    ) -> Result<(), (ContractError, ReadbackCallback)> {
        match self.enqueue_transfer(&slice, start, end) {
            Ok((pinned, event, stream)) => {
                self.in_flight
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(InFlightRead {
                        pinned,
                        event,
                        buffer_id,
                        judged,
                        out,
                        callback,
                        _stream: stream,
                        _slice: slice,
                    });
                Ok(())
            }
            Err(e) => Err((e, callback)),
        }
    }

    /// 積んだ転送のうち、完了したもの・失敗したもの・世代の古いものを外して値を決める。錠を持たずに呼ぶ。
    ///
    /// 印は値を決めた後に外す。`block` のときは完了していないものも完了を待つ。
    fn take_finished_transfers(
        &self,
        block: bool,
    ) -> Vec<(ReadbackCallback, Result<Vec<u8>, ContractError>)> {
        let items = std::mem::take(
            &mut *self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let mut ready = Vec::new();
        let mut kept = Vec::new();
        for mut item in items {
            let current = self.current_generation();
            // 値を決める途中の panic は、この読み戻しの失敗として配達する（残りの読み戻しと印を落とさない）。
            let decide = |item: &mut InFlightRead| {
                if current > item.judged {
                    Some(Err(ContractError::DeviceLost {
                        generation: current,
                    }))
                } else {
                    // 完了を待つ同期の失敗・panic は、この読み戻しの失敗として配達する。
                    let sync_failure = if block {
                        match catch_unwind(AssertUnwindSafe(|| item.event.synchronize())) {
                            Ok(result) => self
                                .driver_result("synchronize", result, |e| {
                                    backend_failure("synchronize", e)
                                })
                                .err(),
                            Err(_) => Some(ContractError::BackendFailure {
                                op: "download_async",
                                backend: BACKEND,
                                detail: "the read-back synchronize panicked".into(),
                            }),
                        }
                    } else {
                        None
                    };
                    if let Some(e) = sync_failure {
                        Some(Err(e))
                    } else {
                        match self.classify_event(&item.event) {
                            GroupState::Pending => None,
                            GroupState::Completed => {
                                let out = std::mem::take(&mut item.out);
                                Some(self.collect_transfer(&mut item.pinned, out))
                            }
                            GroupState::Failed => Some(Err(ContractError::BackendFailure {
                                op: "download_async",
                                backend: BACKEND,
                                detail: "the read-back transfer failed".into(),
                            })),
                        }
                    }
                }
            };
            let decided = match catch_unwind(AssertUnwindSafe(|| decide(&mut item))) {
                Ok(decided) => decided,
                Err(payload) => {
                    discard_panic(payload);
                    Some(Err(ContractError::BackendFailure {
                        op: "download_async",
                        backend: BACKEND,
                        detail: "deciding the read-back result panicked".into(),
                    }))
                }
            };
            match decided {
                None => kept.push(item),
                Some(value) => {
                    let buffer_id = item.buffer_id;
                    let InFlightRead { callback, .. } = item;
                    drop(ReadbackMark::adopt(&self.readback, buffer_id));
                    ready.push((callback, value));
                }
            }
        }
        if !kept.is_empty() {
            self.in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(kept);
        }
        ready
    }

    /// 積んだ転送を全部外し、印を外して `DeviceLost`（今の世代）で配達する。破棄・`Drop` の終了で使う。
    fn fail_in_flight(&self) -> Option<Box<dyn std::any::Any + Send>> {
        let items = std::mem::take(
            &mut *self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let generation = self.current_generation();
        let ready = items
            .into_iter()
            .map(|item| {
                let buffer_id = item.buffer_id;
                let InFlightRead { callback, .. } = item;
                drop(ReadbackMark::adopt(&self.readback, buffer_id));
                (callback, Err(ContractError::DeviceLost { generation }))
            })
            .collect();
        run_readbacks(ready)
    }

    /// 検査を終えた読み戻しの転送を別の stream に積んで戻る。待たない。
    ///
    /// - 積めたら `None`（callback は駆動の点が完了を問い合わせて配る。印は配達まで残す）。
    /// - 領域が無い（範囲が空）・積めなかったら、その値を返す（印は外す）。callback は `callback` に残し、呼ぶ側が 1 回だけ呼ぶ。
    ///
    /// `judged` は `begin_async_read` がロストの照らしの前に読んだ世代。ここで読み直さないので、照らしの後に
    /// ロストへ移っていれば、積んだ転送は `judged` より新しい世代で古いものとして回収される。
    fn start_immediate_read(
        &self,
        started: ReadStart,
        mark: ReadbackMark<'_>,
        callback: &mut Option<ReadbackCallback>,
        judged: u64,
    ) -> Option<Result<Vec<u8>, ContractError>> {
        let ReadStart {
            start,
            end,
            out,
            slice,
        } = started;
        // 空の範囲は転送を積まない。callback は取り出さずに残し、空の成功を呼ぶ側が配る。
        let has_callback = callback.is_some();
        let Some((slice, cb)) = claim_transfer(slice, callback) else {
            drop(mark);
            return has_callback.then_some(Ok(out));
        };
        let buffer_id = mark.id;
        match self.start_transfer(slice, start, end, out, cb, buffer_id, judged) {
            Ok(()) => {
                std::mem::forget(mark);
                None
            }
            Err((e, returned)) => {
                *callback = Some(returned);
                drop(mark);
                Some(Err(e))
            }
        }
    }

    /// バッファの範囲を host へ読む。同期まで同じ関数の中で終える。未通知のロストは呼ぶ側が配る。
    ///
    /// 検査と読み戻しの印は表の錠の中で済ませ、錠を放してから転送と同期を行う。領域の写しは印より先に落とす。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn read(
        &self,
        op: &'static str,
        src: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        self.check_not_lost()?;
        let (started, mark) = {
            let buffers = self.lock();
            let started = self.begin_read(op, &buffers, src, offset, len)?;
            (
                started,
                ReadbackMark::new(&self.readback, src.__backend_id()),
            )
        };
        self.finish_read(started, mark)
    }

    /// 検査を終えた読み戻しの転送を行い、領域の写しを落としてから印を外す。表の錠を持たずに呼ぶ。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn finish_read(
        &self,
        started: ReadStart,
        mark: ReadbackMark<'_>,
    ) -> Result<Vec<u8>, ContractError> {
        let ReadStart {
            start,
            end,
            out,
            slice,
        } = started;
        let result = match &slice {
            Some(slice) => self.transfer_into(slice, start, end, out),
            None => Ok(out),
        };
        drop(slice);
        drop(mark);
        result
    }

    /// `download_async` の呼び出しの時点の検査。その場で読むなら読む元と印を、待つなら登録して `Registered` を返す。
    ///
    /// 検査・待つ投入の判定・登録は、バッファの表 → 投入済みの表の錠の中で 1 回に行う。登録するときは印を 1 つ足す。
    /// 待つ投入が無い・完了・失敗で終端のときは、登録せずにその場で読む。
    fn begin_async_read(
        &self,
        src: &BufferHandle,
        offset: u64,
        len: u64,
        callback: &mut Option<ReadbackCallback>,
    ) -> Result<AsyncStart<'_>, ContractError> {
        // 世代はロストの照らしの前に読み、照らしが通れば登録にその値を使う。
        let generation = self.current_generation();
        self.check_not_lost()?;
        let (buffers, mut subs) = self.lock_observed();
        let started = self.begin_read("download_async", &buffers, src, offset, len)?;
        let id = src.__backend_id();
        let last = buffers.map.get(&id).and_then(|entry| entry.last_submission);
        let target = wait_target(last, |sequence| {
            subs.state_of(sequence, |e| self.classify_event(e))
        });
        match (target, callback.take()) {
            (Some(wait_sequence), Some(callback)) => {
                let ReadStart { out, slice, .. } = started;
                drop(slice);
                self.readback
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .enter(id);
                subs.register_readback(ReadbackWait {
                    buffer_id: id,
                    buffer_generation: src.__backend_generation(),
                    device_generation: generation,
                    src_offset: offset,
                    byte_len: len,
                    wait_sequence,
                    out,
                    callback,
                });
                Ok(AsyncStart::Registered)
            }
            (_, taken) => {
                *callback = taken;
                let mark = ReadbackMark::new(&self.readback, id);
                Ok(AsyncStart::Now {
                    started,
                    mark,
                    generation,
                })
            }
        }
    }
}

/// 転送を積む前に、領域と callback を一緒に取り出す。領域が無い（範囲が空）ときは callback に触れない。
///
/// 空の範囲の読み戻しは、callback を残したまま空の成功を 1 回だけ配達する。
fn claim_transfer<S, C>(slice: Option<S>, callback: &mut Option<C>) -> Option<(S, C)> {
    let slice = slice?;
    let cb = callback.take()?;
    Some((slice, cb))
}

/// `begin_async_read` の結果。
enum AsyncStart<'a> {
    /// 配達を待つ読み戻しとして登録した。callback は呼ばない。
    Registered,
    /// 待つ投入が無いので、その場で読む。
    Now {
        started: ReadStart,
        mark: ReadbackMark<'a>,
        /// ロストの照らしの前に読んだ世代。転送を積むときの `judged` に使う。
        generation: u64,
    },
}

/// 配達で読む元。領域の写しと `[start, end)`。
type ReadSource = (Arc<CudaSlice<u8>>, usize, usize);

/// 配達の時点になった読み戻し 1 件。判定・読む元・印を持つ。
struct DueReadback<'a> {
    wait: ReadbackWait,
    judgement: ReadbackJudgement,
    /// `Ready` のときの読む元（領域の写しと範囲）。範囲が空なら `None`。照らしに外れたら拒否の値。
    source: Result<Option<ReadSource>, ContractError>,
    mark: ReadbackMark<'a>,
}

/// 配達の時点で、登録した読み戻しの読む元を表から引き直す。呼ぶ側がバッファの表の錠を持つ。
///
/// 表に無い・世代が違うバッファと、範囲・用途・解決の待ちの照らしに外れる場合は `InvalidArgument` などの拒否の値。
fn readback_source(
    buffers: &Buffers,
    wait: &ReadbackWait,
) -> Result<Option<ReadSource>, ContractError> {
    let entry = buffers
        .map
        .get(&wait.buffer_id)
        .filter(|entry| entry.generation == wait.buffer_generation)
        .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?;
    let (start, end) = access_range(
        "download_async",
        UsageRole::ReadbackSource,
        entry.usage,
        entry.slice.len() as u64,
        wait.src_offset,
        wait.byte_len,
    )?;
    buffers.resolves.check_host_access(wait.buffer_id)?;
    Ok((end > start).then(|| (Arc::clone(&entry.slice), start, end)))
}

/// `begin_read` の結果。結果の領域と、範囲が空でないときの領域の写し。
struct ReadStart {
    start: usize,
    end: usize,
    out: Vec<u8>,
    slice: Option<Arc<CudaSlice<u8>>>,
}

impl Capabilities for CudaDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        cuda_query_level(&self.capabilities, self.probe.as_ref(), feature)
    }

    fn limits(&self) -> &LimitsTable {
        &self.limits
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        cuda_capability_with_probe(&self.capabilities, self.probe.as_ref(), feature)
    }
}

impl Device for CudaDevice {
    fn backend(&self) -> BackendKind {
        BACKEND
    }
    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }
    fn generation(&self) -> u64 {
        self.current_generation()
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
    /// `create_pipeline` を持つ `ComputeOps` の実装（この型自身）を返す（TASK-166 のポインタ）。
    fn compute(&self) -> Option<&dyn ComputeOps> {
        Some(self)
    }
    /// N・G のカーネルを走らせる口（この型自身）を返す（TASK-952）。
    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        Some(self)
    }
    /// テクスチャの作成と破棄の口（この型自身）を返す。
    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        Some(self)
    }
    /// 問合せの組の操作（この型自身）を返す。プロファイルによらない。
    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        Some(self)
    }
    /// 実行時の判定なしに、この device の相互運用の操作を返す。
    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn ExternalInterop> {
        Some(self)
    }
    /// device の作成で 1 回読んだ識別子を返す。`driver_uuid` は `None`。
    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<PhysicalGpuId> {
        Some(self.physical_gpu_id)
    }
    /// 実行時の判定なしに、この device の故障の差し込みの口を返す。
    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
        Some(self)
    }
    /// 登録済みの完了の callback を待たずに `Lost` で呼び切り、stream を同期し、`fault-injection` のビルドでは
    /// ロストの通知を `Destroyed` で 1 回呼んでから解放する。最初の panic は解放の後に再送出する。
    /// `fault-injection` のビルドでは、同期の前に門を全部開ける。
    fn destroy(self: Box<Self>) {
        let flush = |d: &Self| {
            let (callbacks, readbacks) = {
                let mut subs = d.lock_submissions();
                (subs.take_all_callbacks(), subs.take_all_readbacks())
            };
            let first = run_callbacks(
                callbacks
                    .into_iter()
                    .map(|callback| (callback, CompletionState::Lost))
                    .collect(),
            );
            let second = first_panic_of(first, d.fail_readbacks(readbacks));
            first_panic_of(second, d.fail_in_flight())
        };
        let sync = |d: &Self| {
            #[cfg(feature = "fault-injection")]
            d.gate.open_all();
            let _ = sync_confirmed(|| d.stream.synchronize());
        };
        #[cfg(feature = "fault-injection")]
        let notify = |d: &Self| {
            d.lost
                .lose_catching(DeviceLostReason::Destroyed, &d.generation, &NEXT_GENERATION)
                .ok()
                .and_then(|(_, panic)| panic)
        };
        #[cfg(not(feature = "fault-injection"))]
        let notify = |_: &Self| None;
        if let Some(payload) = destroy_in_order(*self, flush, sync, notify, drop) {
            std::panic::resume_unwind(payload);
        }
    }
}

/// 相互運用の操作。必須の 4 操作は `Unsupported { op, backend: Cuda }`（`op` は呼んだ操作の名前）を返す。
#[cfg(feature = "ext-interop")]
impl ExternalInterop for CudaDevice {
    fn export_memory(&self, _buffer: &BufferHandle) -> Result<ExternalMemoryHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "export_memory",
            backend: BACKEND,
        })
    }
    fn import_memory(
        &self,
        _external: ExternalMemoryHandle,
        _byte_len: u64,
        _usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "import_memory",
            backend: BACKEND,
        })
    }
    fn export_semaphore(
        &self,
        _token: SubmitToken,
    ) -> Result<ExternalSemaphoreHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "export_semaphore",
            backend: BACKEND,
        })
    }
    fn import_semaphore(
        &self,
        _external: ExternalSemaphoreHandle,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        Err(ContractError::Unsupported {
            op: "import_semaphore",
            backend: BACKEND,
        })
    }
    /// ハンドルの種類、fd の有無の順に照らし、最初に当たったものを `InvalidArgument` で返す（下位の API を呼ばない）。
    /// 照らしを通ったハンドルも取り込まず、`Unsupported { op: "import_semaphore_timeline", backend: Cuda }` を返す。
    #[cfg(unix)]
    fn import_semaphore_timeline(
        &self,
        mut external: ExternalSemaphoreHandle,
        _wait_value: u64,
    ) -> Result<ImportedSemaphoreHandle, ContractError> {
        self.check_not_lost()?;
        let _fd = take_timeline_fd(&mut external)?;
        Err(ContractError::Unsupported {
            op: "import_semaphore_timeline",
            backend: BACKEND,
        })
    }
}

/// `import_semaphore_timeline` が受けたハンドルの種類と fd を照らし、通れば fd を取り出して返す。
/// binary のハンドルは fd を取り出さずに、fd の無いハンドルはそのまま `InvalidArgument` を返す。
#[cfg(all(feature = "ext-interop", unix))]
fn take_timeline_fd(
    external: &mut ExternalSemaphoreHandle,
) -> Result<std::os::fd::OwnedFd, ContractError> {
    if !external.__backend_timeline() {
        return Err(ContractError::InvalidArgument(
            "import_semaphore_timeline requires a timeline semaphore handle".into(),
        ));
    }
    external.__backend_take_fd().ok_or_else(|| {
        ContractError::InvalidArgument(
            "import_semaphore_timeline requires a handle that carries an fd".into(),
        )
    })
}

/// 模擬のロストと試験用の門を持つ故障の差し込みの口。実際の故障ではない。
///
/// `simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま
/// （`UnsupportedExtensionDefault`）。ロストの後の操作の拒否はここでは持たない。
#[cfg(feature = "fault-injection")]
impl FaultHooks for CudaDevice {
    /// 1 回目は理由を記録し、世代を取り直し、登録されたコールバックを錠の外で 1 回呼び、その後に登録の世代が古い
    /// 完了の callback を表から外して `Lost` で 1 回ずつ呼ぶ。2 回目以降は何もせず `Ok`。
    /// 世代の源が尽きていたら、状態を変えずに `BackendFailure` を返す。
    fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
        self.lost
            .mark(reason, &self.generation, &NEXT_GENERATION)
            .map_err(|_| ContractError::BackendFailure {
                op: "simulate_device_lost",
                backend: BACKEND,
                detail: "device generation space is exhausted".into(),
            })?;
        // 通知と古い世代の完了の callback は `deliver_lost` が錠の外で呼ぶ（sticky error の経路と同じ）。
        // ロスト通知が panic していても、古い世代の完了の callback は先に `Lost` で呼び切る。
        if let Some(payload) = self.deliver_lost() {
            std::panic::resume_unwind(payload);
        }
        Ok(())
    }

    /// 次に成功する投入の event の前に積む門を仕込む。仕込み済みなら何もしない。常に `Ok`。
    fn arm_gate(&self) -> Result<(), ContractError> {
        self.gate.arm();
        Ok(())
    }

    /// 仕込んだ門と積んだ門を全部開ける。何度呼んでもよい。常に `Ok`。
    fn open_gate(&self) -> Result<(), ContractError> {
        self.gate.open_all();
        Ok(())
    }
}

/// ロストの通知先の登録。登録済みなら上書きし、ロストの後の登録は保持するだけで呼ばない。
#[cfg(feature = "fault-injection")]
impl DeviceLostNotify for CudaDevice {
    fn set_lost_callback(&self, callback: LostCallback) {
        self.lost.set_callback(callback);
    }
}

/// 検証の報告の受け口の登録を受け付けて保持し、登録済みなら置き換える。
/// この背後実装は報告を出さないので、登録した関数は呼ばれない（TASK-607）。
impl ValidationIntake for CudaDevice {
    fn set_validation_callback(&self, callback: ValidationCallback) {
        self.validation.set_callback(callback);
    }
}

impl MemoryOps for CudaDevice {
    /// バッファの範囲を別のバッファへコピーする命令を、記録の時点に照らしてから記録先に積む。
    ///
    /// 開いていない記録先・別の device・世代・表・大きさ・用途・範囲・整列・同じバッファは `InvalidArgument`
    /// （別の device は `DeviceMismatch`）で、記録先を変えない。長さ 0 は何も記録せず `Ok(())`。stream へ積むのは投入の時（TASK-624）。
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
    /// 照らしと拒否の扱いは `copy_buffer_to_buffer` と同じで、用途は `UPLOAD` を要る。stream へ積むのは投入の時（TASK-624）。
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

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        let _deliver = self.lost_delivery();
        // 世代はロストの照らしの前に読み、照らしが通ればハンドルと表の項目にその値を使う。
        let generation = self.current_generation();
        self.check_not_lost()?;
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "allocation length must not be zero".into(),
            ));
        }
        validate_allocation_size(byte_len, self.limits.max_buffer_bytes)?;
        let len = usize::try_from(byte_len)
            .map_err(|_| ContractError::InvalidArgument("length exceeds usize".into()))?;
        self.release_finished();
        self.drive_callbacks();
        self.settle_pool();
        self.check_not_lost()?;
        // id は確保の前に払い出す。尽きたときに device のメモリを確保しない。
        // 一覧からの取り出しは id の払い出しの後に行い、id が尽きたときに一覧のバッファを減らさない。
        let key = (byte_len, usage.bits());
        let (id, reused) = {
            let mut buffers = self.lock();
            buffers.next_id =
                buffers
                    .next_id
                    .checked_add(1)
                    .ok_or(ContractError::AllocationFailed {
                        requested_bytes: byte_len,
                    })?;
            (buffers.next_id, buffers.pool.take(key))
        };
        let (slice, slot) =
            match reused {
                Some((slot, slice)) => (slice, slot),
                None => {
                    #[cfg(test)]
                    self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);
                    let slice = guard_memory_panic("alloc_zeros", || {
                        self.driver_result("alloc_zeros", self.stream.alloc_zeros::<u8>(len), |e| {
                            allocation_failure("alloc_zeros", byte_len, e)
                        })
                    })?;
                    // 失敗と panic では、積んだ 0 埋めがまだ触りうる。
                    let synced = guard_memory_panic("alloc_zeros", || {
                        self.driver_result("synchronize", self.stream.synchronize(), |e| {
                            allocation_failure("synchronize", byte_len, e)
                        })
                    });
                    if let Err(e) = synced {
                        self.release_slice(slice);
                        return Err(e);
                    }
                    let mut buffers = self.lock();
                    buffers.next_slot = buffers.next_slot.checked_add(1).ok_or(
                        ContractError::AllocationFailed {
                            requested_bytes: byte_len,
                        },
                    )?;
                    (slice, buffers.next_slot)
                }
            };
        self.lock().map.insert(
            id,
            BufferEntry {
                slice: Arc::new(slice),
                slot,
                usage,
                generation,
                last_submission: None,
            },
        );
        Ok(BufferHandle::__backend_new(
            generation, id, self.id, byte_len, usage,
        ))
    }

    /// `bytes` を `UPLOAD_CHUNK_BYTES` ごとに自前のメモリへ写し、転送を積んで stream を同期することをくり返してから戻る。
    ///
    /// 下位の API に渡すのは写しだけなので、失敗して戻った後に転送が続いていても、呼ぶ側の `bytes` は読まれない。
    /// 転送を積む呼び出しか最初の同期が失敗または panic したら、`confirm_transfer` で待ち直し、残りを送らずに最初の失敗を返す。
    /// 待ち直しが成功しても `Ok` にしない。待ち直しも失敗したときは、写しを解放しない。
    ///
    /// 写しを確保できなければ、何も送らずに `AllocationFailed`。転送が失敗したときの宛先の範囲の中身は決まらない
    /// （前の分だけ書けていることがある）。バッファの表の錠は、全部を送り終えるまで持つ。
    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        self.check_not_lost()?;
        if dst.__backend_device_id() == self.id
            && dst.__backend_generation() == self.current_generation()
            && self.readback_marked(&[dst.__backend_id()]).is_some()
        {
            return Err(ContractError::InvalidArgument(
                "upload: buffer is being read back".into(),
            ));
        }
        let mut buffers = self.lock();
        // 読み戻しの登録は表の錠の中で印を足すので、錠を持つここでも照らす。
        if dst.__backend_device_id() == self.id
            && dst.__backend_generation() == self.current_generation()
            && self.readback_marked(&[dst.__backend_id()]).is_some()
        {
            return Err(ContractError::InvalidArgument(
                "upload: buffer is being read back".into(),
            ));
        }
        let (start, _end) = self.range(
            "upload",
            UsageRole::UploadDestination,
            &buffers.map,
            dst,
            dst_offset,
            bytes.len() as u64,
        )?;
        buffers.resolves.check_host_access(dst.__backend_id())?;
        if bytes.is_empty() {
            return Ok(());
        }
        let slice = unshared_slice(
            &mut buffers
                .map
                .get_mut(&dst.__backend_id())
                .ok_or_else(|| ContractError::InvalidArgument("unknown buffer handle".into()))?
                .slice,
            "upload",
        )?;
        upload_in_chunks(
            bytes,
            UploadStaging::with_capacity,
            UploadStaging::fill,
            // 範囲は上で照らしたので、和はあふれず、確保の長さを超えない。
            |sent, staging| self.send_upload_chunk(slice, start + sent, staging),
        )
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        let _deliver = self.lost_delivery();
        self.read("download_blocking", src, src_offset, byte_len)
    }

    /// 呼び出しは待たずに戻る。
    ///
    /// ロスト済み・検査に外れる・結果の領域を確保できない場合と、待つ投入が無い（最後に使った投入が無い・完了・失敗で終端）場合は、
    /// この呼び出しの中で callback を 1 回呼ぶ。最後に使った投入が未完了なら登録して戻り、`submit`・`submit_many`・`poll`・
    /// `poll_ex`・`on_complete`・`allocate`・`wait_blocking`（feature `native-blocking-wait` の下）のどれかの中で、
    /// 投入の終端が分かった時に別の stream へ転送を積み、完了が分かった呼び出し（`wait_blocking` は完了を待つ）を行ったスレッドで呼ぶ。
    /// 転送の完了を待つ間も、呼び出しは待たずに戻る。待つ間、そのバッファを使う `upload`・`submit`・`submit_many` は
    /// `InvalidArgument` で拒まれ、ほかの読み戻しは拒まれない。callback は錠を持たずに呼ぶ。
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        let mut callback = Some(callback);
        let result = match self.begin_async_read(src, src_offset, byte_len, &mut callback) {
            Ok(AsyncStart::Registered) => None,
            Ok(AsyncStart::Now {
                started,
                mark,
                generation,
            }) => self.start_immediate_read(started, mark, &mut callback, generation),
            Err(e) => Some(Err(e)),
        };
        // ロストの通知と古い世代の完了の callback が panic しても、コールバックに結果を渡してから最初の panic を再送出する。
        let lost_panic = self.deliver_lost();
        let own_panic = result.zip(callback).and_then(|(result, callback)| {
            catch_unwind(AssertUnwindSafe(|| callback(result))).err()
        });
        if let Some(payload) = first_panic_of(lost_panic, own_panic) {
            std::panic::resume_unwind(payload);
        }
    }

    /// 表から外したバッファを、再利用の一覧へ回すか、解放を保留する。
    ///
    /// コピー・クリア・dispatch の束縛で最後に使った投入の完了を確かめられていなければ、stream に何も積まずに保留して戻る。
    /// 保留したバッファは `submit`・`submit_many`・`poll`・`allocate`・`wait_blocking`（feature `native-blocking-wait` の下）の中で、
    /// 完了を確かめた後に一覧へ回る。確かめられなかった投入のバッファは device の破棄まで保留のまま（TASK-624・TASK-606）。
    /// 一部を積んだ後に失敗した投入は番号を持たないので、保留の判定に入らない。一覧に入れられないバッファの解放は `release_slice` が守る。
    fn free(&self, buffer: BufferHandle) {
        let _deliver = self.lost_delivery();
        if buffer.__backend_device_id() != self.id {
            return;
        }
        let release = {
            let mut buffers = self.lock();
            let removed = remove_issued(
                &mut buffers.map,
                buffer.__backend_id(),
                buffer.__backend_generation(),
                |entry| entry.generation,
            );
            let Some(entry) = removed else {
                return;
            };
            buffers.resolves.release(buffer.__backend_id());
            let released = match entry.last_submission {
                // 番号を持つ投入が使っていないバッファは、投入済みの表に触らない。
                None => Some(entry),
                Some(sequence) => {
                    let mut subs = self.lock_submissions();
                    self.observe_completions(&mut buffers, &mut subs);
                    let released = hold_or_release(
                        Held {
                            entry,
                            to: ReleaseTo::Pool,
                        },
                        Some(sequence),
                        |sequence| subs.is_unfinished(sequence),
                        &mut buffers.pending,
                    );
                    self.held.store(buffers.pending.len(), Ordering::Release);
                    released.map(|held| held.entry)
                }
            };
            released.and_then(|entry| self.hold_while_read(&mut buffers, entry, ReleaseTo::Pool))
        };
        if let Some(entry) = release {
            self.retire_entry(entry);
        }
    }

    /// 解放を保留しているバッファの数を返す。
    ///
    /// 数えるのは `free` と破棄が手放しを遅らせたバッファの合計で、再利用の一覧で 0 にし終えるのを待つバッファは数えない。
    /// 読むだけで回収はしない（TASK-345）。
    fn pending_release_count(&self) -> Option<u64> {
        Some(u64::try_from(self.held.load(Ordering::Acquire)).unwrap_or(u64::MAX))
    }
}

impl ComputeOps for CudaDevice {
    /// 入力の分類、`slots` の重複、NUL のバイトの順に照らし、最初に当たったものを返す。
    /// 通った `CudaC` は NVRTC で PTX にし、モジュールの読み込みと関数の取得を経て、
    /// 関数と配置の写しを device のパイプラインの表に登録してハンドルを返す。
    /// NVRTC のライブラリが無ければ `Unsupported`。
    /// 通った `Ptx` はテキストをそのまま読み込み、NVRTC の呼び出し口を通らない。
    /// feature `fault-injection` のビルドで模擬のロストの後は、入力を照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す。
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.create_pipeline_requiring(input, layout, &[], None)
    }

    /// CUDA C をコンパイルして診断の一覧を返す。パイプラインは作らない。
    ///
    /// - 順: ロスト、入力の分類、ソースと入口名の NUL、slot の重複、`CudaCWithOptions` の列、NVRTC
    /// - 戻り値: NVRTC のコンパイルの失敗は `Error` を含む一覧、成功は空の一覧
    /// - エラー: `Ptx`・`Wgsl` は `Unsupported`、`Msl` 系・`SpirV`・`Dxil` は `ArtifactRejected`、NUL・slot の重複は
    ///   `InvalidArgument`。NVRTC のコンパイルの失敗以外の失敗は `create_pipeline` と同じ値
    fn compile_diagnostics(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        let _deliver = self.lost_delivery();
        self.check_not_lost()?;
        diagnostics_for_input(
            &input,
            layout,
            self.compute_capability,
            |source, options| self.compile_log_with_nvrtc(source, options),
        )
    }

    /// 照らす順は、ロスト、宣言の誤り、入力の分類、`slots` の重複、能力、NUL のバイトと NVRTC。
    /// 通れば、宣言をまとめた要求の列を印に持たせる。不足は最初の 1 件の `CapabilityInsufficient` で、
    /// 下位の API を呼ばずに返す（TASK-178）。
    fn create_pipeline_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        self.create_pipeline_requiring(input, layout, requirements, None)
    }

    /// 宣言を `validate_declared_operands`（C1・C3）で照らし、通れば `create_pipeline` と同じ照らしを行う。
    /// NVRTC を呼ぶ前に、保持した driver の版が仮引数の情報の問合せの下限より前なら `Unsupported`
    /// （`op` は `create_pipeline_checked(C2)`）。関数の取得の後に、仮引数の数と大きさを宣言と照らし（C2。
    /// `check_declared_params`）、食い違えば先頭が `C2:` の `InvalidArgument` を返して表に何も足さない。
    fn create_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        validate_declared_operands(declared, layout)?;
        self.create_pipeline_requiring(input, layout, &[], Some((C2_OP_CHECKED, declared)))
    }

    /// 宣言を `validate_declared_operands`（C1・C3）で照らし、通れば `create_pipeline_with_requirements` と同じ照らしを行う。
    /// driver の版と C2 の照らしは `create_pipeline_checked` と同じで、版の `Unsupported` の `op` は
    /// `create_pipeline_checked_with_requirements(C2)`。
    fn create_pipeline_checked_with_requirements(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        validate_declared_operands(declared, layout)?;
        self.create_pipeline_requiring(
            input,
            layout,
            requirements,
            Some((C2_OP_CHECKED_WITH_REQUIREMENTS, declared)),
        )
    }

    /// `CudaC`・`CudaCWithOptions`・`Ptx` でキーを返し、ほかの入力は `None`。device の作成で保持した compute capability と版の値を
    /// `cuda_cache_key` に渡す。パイプラインは作らない。
    /// NVRTC の版を保持していない device の `CudaC`・`CudaCWithOptions` は `None` で、同じ device の `CudaC` の `create_pipeline` も失敗を返す。
    /// `CudaCWithOptions` は置き場所（`include_paths`）が 1 件でもあるときも `None`（ヘッダの内容がキーに入らないため）。
    fn pipeline_cache_key(
        &self,
        input: &PipelineInput<'_>,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        cuda_cache_key(
            input,
            bounds_checked,
            self.compute_capability,
            self.driver_version,
            self.nvrtc_version,
        )
    }
}

impl CudaDevice {
    /// `create_pipeline`・`create_pipeline_with_requirements`・`create_pipeline_checked`・
    /// `create_pipeline_checked_with_requirements` の共通の本体。`requirements` が空なら能力を問い合わせない。
    /// `c2` が `Some((op, declared))` なら、能力の後・NVRTC の前に `c2_gate`、関数の取得の後・表への登録の前に
    /// `check_declared_params` を照らす。モジュールの読み込みの後、関数の取り出しの前に入口名を判定し、
    /// 宣言に無いと確定したら `kind: "function"` で拒む（`load_entry_in_order`）。
    fn create_pipeline_requiring(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
        c2: Option<(&'static str, &[OperandSpec<'_>])>,
    ) -> Result<PipelineHandle, ContractError> {
        let _deliver = self.lost_delivery();
        self.check_not_lost()?;
        let (accepted, merged) = accept_pipeline_request(self, &input, layout, requirements)?;
        if let Some((op, _)) = c2 {
            c2_gate(op, self.driver_version)?;
        }
        let (ptx, entry_point) =
            module_input(accepted, self.compute_capability, |source, options| {
                self.compile_with_nvrtc(source, options)
            })?;
        let text = ptx_text(&ptx);
        let ctx = self.stream.context();
        let (module, function) = load_entry_in_order(
            text.as_deref(),
            entry_point,
            || {
                guard_pipeline_panic(|| {
                    #[cfg(test)]
                    self.pipeline_driver_calls.fetch_add(1, Ordering::SeqCst);
                    self.driver_result("bind_to_thread", ctx.bind_to_thread(), |e| {
                        backend_failure("bind_to_thread", e)
                    })?;
                    #[cfg(test)]
                    self.pipeline_driver_calls.fetch_add(1, Ordering::SeqCst);
                    self.driver_result("cuModuleLoadData", ctx.load_module(ptx), |e| {
                        artifact_failure(
                            "module",
                            "cuModuleLoadData",
                            driver_error_is_artifact_cause(&e),
                            e,
                        )
                    })
                })
            },
            |module| {
                guard_pipeline_panic(|| {
                    #[cfg(test)]
                    self.pipeline_driver_calls.fetch_add(1, Ordering::SeqCst);
                    let loaded = module.load_function(entry_point);
                    self.driver_result("cuModuleGetFunction", loaded, |e| {
                        artifact_failure(
                            "function",
                            "cuModuleGetFunction",
                            driver_error_is_artifact_cause(&e),
                            e,
                        )
                    })
                })
            },
            |function| match c2 {
                Some((_, declared)) => {
                    check_declared_params(declared, &self.kernel_params(function)?)
                }
                None => Ok(()),
            },
        )?;
        let mut pipelines = self
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = pipelines
            .next_id
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op: "create_pipeline",
                backend: BACKEND,
                detail: "pipeline id space is exhausted".into(),
            })?;
        pipelines.next_id = id;
        pipelines.map.insert(
            id,
            PipelineEntry {
                _function: function,
                _layout: layout.clone(),
                _module: module,
            },
        );
        Ok(PipelineHandle::__backend_new_with_requirements(
            id, self.id, merged,
        ))
    }

    /// `function` の仮引数の位置と大きさを、番号の順に並べて返す。
    ///
    /// 保持した driver の版を `kernel_param_info_gate` に照らし、device の context を `bind_to_thread` で今のスレッドに
    /// 結んだ後に、仮引数の並びを `collect_kernel_params` と `kernel_param_info` で組み立てて返す。
    /// `create_pipeline_checked` の C2 の照らしから呼ばれる。
    fn kernel_params(&self, function: &CudaFunction) -> Result<Vec<KernelParam>, ContractError> {
        kernel_param_info_gate(self.driver_version)?;
        guard_memory_panic("bind_to_thread", || {
            self.driver_result(
                "bind_to_thread",
                self.stream.context().bind_to_thread(),
                |e| backend_failure("bind_to_thread", e),
            )
        })?;
        let failure = |code| {
            self.enter_lost_if_sticky("cuFuncGetParamInfo", code)
                .unwrap_or_else(|| backend_failure("cuFuncGetParamInfo", code))
        };
        collect_kernel_params(|index| kernel_param_info(function, index, failure))
    }
}

impl CommandQueue for CudaDevice {
    /// 記録先の識別子を払い出し、この device の開いている集合に入れる。何も投入しない。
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
    /// 最初に投入済みの表を回収する。空でない `wait` は `Unsupported`、記録先がこの device の
    /// 開いている集合に無ければ `InvalidArgument` で、どちらも何も投入しない。記録したコピー・クリアのバッファが
    /// 解放済みなら `InvalidArgument` で、何も積まず番号を消費しない。通れば記録の順に stream へ積んでから event を 1 つ記録する。
    fn submit(
        &self,
        mut commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let _deliver = self.lost_delivery();
        if !self.is_lost()
            && reject_wait("submit(wait)", wait).is_ok()
            && self.readback_conflict(&[commands.__backend_id()]).is_some()
        {
            return Err(ContractError::InvalidArgument(
                "submit: buffer is being read back".into(),
            ));
        }
        let result = {
            let (mut buffers, mut subs) = self.lock_observed();
            let generation = self.current_generation();
            self.check_not_lost()
                .and_then(|()| reject_wait("submit(wait)", wait))
                .and_then(|()| self.open.claim(&[commands.__backend_id()]))
                .and_then(|records| self.plan(&buffers.map, &records))
                .and_then(|jobs| {
                    query::check_submission_resolves(&jobs, &buffers.resolves)?;
                    Ok(jobs)
                })
                .and_then(|jobs| {
                    commands.__backend_disarm_closer();
                    self.issue_event(&mut subs, generation, &mut buffers, &jobs)
                })
        };
        self.release_finished();
        self.drive_callbacks();
        self.check_not_lost().and(result)
    }
    /// 複数の記録先を 1 回で投入し、印を 1 つ返す。
    ///
    /// 最初に投入済みの表を回収する。検査の順は、`after` の各印（別 device は `DeviceMismatch`、
    /// 世代違いは `DeviceLost`）、空の列（`InvalidArgument`）、`wait`（`Unsupported`）、全記録先の所属
    /// （`InvalidArgument`）、記録したコピー・クリアのバッファの解放済みの確かめ（`InvalidArgument`）。検査に当たると何も投入しない。
    /// 1 つの stream に順に積むので、`after` は照合だけで追加の待ちは入れない。通れば、渡した記録先の順に各記録先の記録を積んでから
    /// event を 1 つ記録し、錠を放してから終端になった登録済みの callback を呼ぶ（`submit` と同じ）。
    fn submit_many(
        &self,
        mut commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let _deliver = self.lost_delivery();
        if !self.is_lost()
            && precheck_submit_many(
                commands.len(),
                after,
                wait,
                self.id,
                self.current_generation(),
            )
            .is_ok()
        {
            let ids: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
            if self.readback_conflict(&ids).is_some() {
                return Err(ContractError::InvalidArgument(
                    "submit_many: buffer is being read back".into(),
                ));
            }
        }
        let result = {
            let (mut buffers, mut subs) = self.lock_observed();
            let generation = self.current_generation();
            self.check_not_lost()
                .and_then(|()| {
                    precheck_submit_many(commands.len(), after, wait, self.id, generation)
                })
                .and_then(|()| {
                    let ids: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
                    self.open.claim(&ids)
                })
                .and_then(|records| self.plan(&buffers.map, &records))
                .and_then(|jobs| {
                    query::check_submission_resolves(&jobs, &buffers.resolves)?;
                    Ok(jobs)
                })
                .and_then(|jobs| {
                    for command in &mut commands {
                        command.__backend_disarm_closer();
                    }
                    self.issue_event(&mut subs, generation, &mut buffers, &jobs)
                })
        };
        self.release_finished();
        self.drive_callbacks();
        self.check_not_lost().and(result)
    }
    /// 完了の問合せ。待たない。
    ///
    /// 別 device・世代違いの印、払い出していない番号、失敗した列は `Lost`。
    /// 回収のあとで、終端になった登録済みの callback を錠の外で呼ぶ。
    fn poll(&self, token: SubmitToken) -> CompletionState {
        let _deliver = self.lost_delivery();
        self.release_finished();
        if self.is_lost() {
            return CompletionState::Lost;
        }
        if check_token_owner(&token, self.id, self.current_generation()).is_err() {
            return CompletionState::Lost;
        }
        let state = self.observed_state_of(token.sequence);
        self.drive_callbacks();
        if self.is_lost() {
            return CompletionState::Lost;
        }
        self.lock().resolves.observe_poll(token.sequence, state);
        state
    }
    /// 終端の状態で `callback` をちょうど 1 回呼ぶ。待たない。
    ///
    /// 終端ならこの呼び出しの中で呼ぶ。未完了なら登録して戻り、`submit`・`submit_many`・`poll`・`poll_ex`・`on_complete`・`allocate`・
    /// `wait_blocking`（feature `native-blocking-wait` の下）のどれかの中で終端と分かった時に、その呼び出しを行ったスレッドで呼ぶ。
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        let _deliver = self.lost_delivery();
        if check_token_owner(&token, self.id, self.current_generation()).is_err() {
            callback(CompletionState::Lost);
            return;
        }
        let terminal = {
            let (_buffers, mut subs) = self.lock_observed();
            // 世代は表の錠の中で読み直す。
            if token.generation != self.current_generation() {
                Some((callback, CompletionState::Lost))
            } else {
                let state = subs.state_of(token.sequence, |e| self.classify_event(e));
                match delivered_state(state, token.generation, self.current_generation()) {
                    CompletionState::Pending => {
                        subs.callbacks
                            .push((token.sequence, token.generation, callback));
                        None
                    }
                    CompletionState::Complete => Some((callback, CompletionState::Complete)),
                    CompletionState::Lost => Some((callback, CompletionState::Lost)),
                }
            }
        };
        let lost_panic = self.deliver_lost();
        let own_panic = first_panic_of(
            lost_panic,
            terminal.and_then(|(callback, state)| run_callbacks(vec![(callback, state)])),
        );
        let drive_panic = self.drive_callbacks_catching(false);
        if let Some(payload) = own_panic {
            if let Some(extra) = drive_panic {
                discard_panic(extra);
            }
            std::panic::resume_unwind(payload);
        }
        if let Some(payload) = drive_panic {
            std::panic::resume_unwind(payload);
        }
    }
    /// 投入の GPU 側の開始・終了の時刻（秒）。錠は投入済みの表だけで、回収・callback の駆動・ロストへの移しはしない。
    ///
    /// 時刻を残すのは `wait_blocking(token, None)` が `Ok` を返したときだけで、期限つきの待ち・`poll`・`poll_ex`・回収・
    /// `on_complete` は残さない。表の上限は 1,024 件で、超えたら通し番号の最も小さいものから捨てる。秒は基準の event からの経過で、
    /// 背後実装どうしの絶対値は比べない。返す値:
    ///
    /// - `Available`: 表に時刻がある（回収の後も残る）
    /// - `Pending`: 投入済みで未完了、または解決の書き込みが残る
    /// - `Reclaimed`: 完了して回収された、時刻を残さずに完了した、または表から捨てられた投入
    /// - `Unavailable`: 失敗した投入、ロスト済み、別 device・世代違いの印、払い出していない番号（0 を含む）
    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        gpu_timing_of(
            self.is_lost(),
            check_token_owner(&token, self.id, self.current_generation()).is_ok(),
            &self.lock_submissions(),
            token.sequence,
            event_state,
        )
    }

    /// 投入の完了まで呼び出し元のスレッドで待つ。待つ間は錠を持たない。
    ///
    /// 最初に `poll` と同じく解放を保留したバッファを回す。照らす順は、ロスト済み（`DeviceLost`）、別 device の印（`DeviceMismatch`）、世代違いの印（`DeviceLost`）、
    /// 投入の記録の無い番号（0 を含む。`InvalidArgument`。`timeout` によらず待たない）、
    /// 失敗した投入（`BackendFailure`）、回収済み（`Ok(())`）、待つ、の順。`None` は event を同期し、`Some` は期限まで
    /// 完了を確かめ直して届かなければ `Timeout`。失敗した投入・回収済み・待った後は、戻る前に解放を保留した
    /// バッファを回し、終端になった登録済みの callback を錠の外で呼ぶ。
    /// 積んだ読み戻しの転送は、`None` のときだけ完了を待って配り、`Some` のときは待たずに完了したものだけを配る。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        let _deliver = self.lost_delivery();
        // 冒頭の回収で表から外れる前に、時刻を読む組を控える（自分の device の token だけ）。
        let span = if timeout.is_none() && token.__backend_device_id() == self.id {
            self.lock_submissions()
                .pending
                .get(&token.sequence)
                .cloned()
        } else {
            None
        };
        self.release_finished();
        check_wait_token(self.is_lost(), &token, self.id, self.current_generation())?;
        let (step, event) = {
            let (_buffers, subs) = self.lock_observed();
            let step = subs.wait_step(token.sequence);
            let event = match step {
                WaitStep::Wait => subs
                    .pending
                    .get(&token.sequence)
                    .map(|s| Arc::clone(&s.end)),
                _ => None,
            };
            (step, event)
        };
        self.check_not_lost()?;
        let result = match step {
            WaitStep::Unissued { last } => {
                return Err(unissued_wait_error(token.sequence, last));
            }
            WaitStep::Failed(error) => Err(error),
            WaitStep::Done => Ok(()),
            WaitStep::Wait => self.wait_issued(token.sequence, event, timeout),
        };
        if let (true, Some(span)) = (records_timing(timeout, &result), &span) {
            self.record_wait_timing(token.sequence, span);
        }
        self.release_finished();
        // 期限なしのときだけ読み戻しの転送の完了を待つ。期限付きは転送を待たず、完了したものだけを配る。
        if timeout.is_none() {
            self.drive_callbacks_blocking();
        } else {
            self.drive_callbacks();
        }
        let outcome = self.check_not_lost().and(result);
        self.lock()
            .resolves
            .observe_completion_result(token.sequence, &outcome);
        outcome
    }
    /// dispatch 1 件を、記録の時点に照らしてから記録先に積む。stream へ積むのは投入の時。
    ///
    /// 照らす順は、記録先（開いていなければ `InvalidArgument`）、パイプライン（別の device は `DeviceMismatch`、
    /// 表に無ければ `InvalidArgument`）、束縛の各バッファ（`copy_buffer_to_buffer` と同じ device・世代・表・大きさ）、
    /// 全部の束縛の照らしの後に並びの順で束縛の用途（確保のときの用途の記録に `STORAGE` が無ければ `InvalidArgument`）、
    /// `dispatch_dims`（`check_dispatch_dims`。0 と `limits().max_dispatch_dims` の超過）、
    /// `offset` と定数の合計（`check_dispatch_extents`）、slot・定数・共有メモリ（`check_dispatch_record`）、最後にパイプラインの印が持つ能力の要求の当て直し
    /// （この device の能力の問合せに当て、最初の不足 1 件を `CapabilityInsufficient` で返す）。拒否は記録先を変えない。定数の bytes は記録の時点に写す。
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
        self.ensure_encoder_open(encoder)?;
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let layout_slots = {
            let pipelines = self
                .pipelines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            pipelines
                .map
                .get(&pipeline.__backend_id())
                .map(|entry| entry._layout.slots.clone())
                .ok_or_else(|| {
                    ContractError::InvalidArgument("dispatch_ex: unknown pipeline".into())
                })?
        };
        let mut usages = Vec::with_capacity(bindings.len());
        let buffer_args = {
            let buffers = self.lock();
            bindings
                .iter()
                .map(|binding| {
                    check_transfer_operand(self.transfer_operand(&buffers, binding.buffer))
                        .inspect(|entry| usages.push(entry.usage))
                        .map(|entry| DispatchBufferArg {
                            slot: binding.slot,
                            buffer: RecordedBuffer {
                                buffer_id: entry.buffer_id,
                                generation: entry.generation,
                            },
                            offset: binding.offset,
                            buffer_len: entry.allocation_len,
                        })
                        .map_err(|e| match e {
                            ContractError::InvalidArgument(msg) => {
                                ContractError::InvalidArgument(format!("dispatch_ex: {msg}"))
                            }
                            other => other,
                        })
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        for usage in usages {
            check_binding_usage(usage)?;
        }
        check_dispatch_dims(dispatch_dims, self.limits.max_dispatch_dims)?;
        let const_lens: Vec<u64> = consts.iter().map(|c| c.bytes.len() as u64).collect();
        check_dispatch_extents(
            &buffer_args,
            &const_lens,
            max_immediate_size(self.compute_capability, self.driver_version),
        )?;
        let const_args: Vec<(u32, &[u8])> = consts.iter().map(|c| (c.slot, c.bytes)).collect();
        let memory: Vec<u32> = threadgroup_memory.iter().map(|m| m.bytes).collect();
        let record = check_dispatch_record(
            pipeline.__backend_id(),
            &layout_slots,
            &buffer_args,
            &const_args,
            dispatch_dims,
            threads_per_threadgroup,
            &memory,
        )?;
        check_requirements(self, pipeline.__backend_requirements())?;
        self.record_transfer(encoder, Ok(Some(TransferRecord::Dispatch(record))))
    }
    /// `limits()` の `max_buffer_bytes` と同じ値を返す。
    fn max_buffer_bytes(&self) -> u64 {
        self.limits.max_buffer_bytes
    }
}

/// N・G のカーネルを走らせる口の、device に触らない部品（TASK-952）。
///
/// 入口名・起動の値・params の配置・検査の順を持つ。`CudaDevice` の `NativeKernelOps::run` が使う。
#[cfg(feature = "native-blocking-wait")]
mod native_run {
    use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::BufferHandle;
    use fandhe_silicon_core::native_kernel::{
        NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
    };

    /// N・G の 8 入口を持つ CUDA C のソース。
    pub(super) const NATIVE_KERNELS_CU: &str = include_str!("backend_cuda/native_kernels.cu");
    /// 1 block の thread 数。CUDA C の `FANDHE_NATIVE_BLOCK` と同じ。
    pub(super) const NATIVE_THREADS_PER_BLOCK: u32 = 256;
    /// params 定数のバイト数。
    pub(super) const NATIVE_PARAMS_BYTES: usize = 32;

    /// 経路に合う入口名。`Native` と `GpuEmulated` の 4 操作ずつ。ほかは `None`。
    pub(super) fn kernel_entry(
        op: NativeKernelOp,
        route: NativeKernelRoute,
    ) -> Option<&'static str> {
        match (route, op) {
            (NativeKernelRoute::Native, NativeKernelOp::F16Fma) => Some("fandhe_native_f16_fma_n"),
            (NativeKernelRoute::Native, NativeKernelOp::SubgroupSumU32) => {
                Some("fandhe_native_subgroup_sum_u32_n")
            }
            (NativeKernelRoute::Native, NativeKernelOp::SubgroupSumF32) => {
                Some("fandhe_native_subgroup_sum_f32_n")
            }
            (NativeKernelRoute::Native, NativeKernelOp::AtomicAdd) => {
                Some("fandhe_native_atomic_add_f32_n")
            }
            (NativeKernelRoute::GpuEmulated, NativeKernelOp::F16Fma) => {
                Some("fandhe_native_f16_fma_g")
            }
            (NativeKernelRoute::GpuEmulated, NativeKernelOp::SubgroupSumU32) => {
                Some("fandhe_native_subgroup_sum_u32_g")
            }
            (NativeKernelRoute::GpuEmulated, NativeKernelOp::SubgroupSumF32) => {
                Some("fandhe_native_subgroup_sum_f32_g")
            }
            (NativeKernelRoute::GpuEmulated, NativeKernelOp::AtomicAdd) => {
                Some("fandhe_native_atomic_add_f32_g")
            }
            _ => None,
        }
    }

    /// 能力の段階が S2〜S6 なら走らせられる。
    pub(super) fn level_runs(level: CapabilityLevel) -> bool {
        matches!(
            level,
            CapabilityLevel::S2
                | CapabilityLevel::S3
                | CapabilityLevel::S4
                | CapabilityLevel::S5
                | CapabilityLevel::S6
        )
    }

    /// 要求が束ねるバッファ。
    pub(super) struct NativeOperands<'a> {
        pub(super) inputs: &'a [&'a BufferHandle],
        pub(super) output: &'a BufferHandle,
        pub(super) marker: &'a BufferHandle,
    }

    /// 検査の順は、ロスト、値、別の device のバッファ、走らせられない経路。device に触らず、投入しない。
    ///
    /// `Native` は能力の段階が走らせられるときだけ通り、`GpuEmulated` は能力の問合せを見ずに通る。ほかの経路は `Unsupported`。
    pub(super) fn precheck_native_run(
        lost: Result<(), ContractError>,
        request: &NativeKernelRequest,
        operands: &NativeOperands<'_>,
        device_id: u64,
        max_buffer_bytes: u64,
        level_of: impl Fn(FeatureId) -> CapabilityLevel,
    ) -> Result<(), ContractError> {
        lost?;
        request.check_operands(
            operands.inputs,
            operands.output,
            operands.marker,
            max_buffer_bytes,
        )?;
        // atomic の加算は `m` 個の出力へ `i % m` で足すため、`m` が無い・0 の要求は device へ渡さない。
        if request.op == NativeKernelOp::AtomicAdd && request.m.unwrap_or(0) == 0 {
            return Err(ContractError::InvalidArgument(
                "atomic add requires m > 0".into(),
            ));
        }
        let foreign = operands
            .inputs
            .iter()
            .copied()
            .chain([operands.output, operands.marker])
            .any(|b| b.__backend_device_id() != device_id);
        if foreign {
            return Err(ContractError::DeviceMismatch);
        }
        match request.route {
            NativeKernelRoute::Native if level_runs(level_of(request.op.feature())) => Ok(()),
            NativeKernelRoute::GpuEmulated => Ok(()),
            _ => Err(ContractError::Unsupported {
                op: request.op.name(),
                backend: BackendKind::Cuda,
            }),
        }
    }

    /// 1 回の dispatch の値。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct NativeDispatch {
        /// atomic の加算の段。0 が出力の 0 化、1 が加算。ほかの操作は 0。
        pub(super) phase: u32,
        /// この dispatch の先頭の block の、段の中での番号。
        pub(super) base_group: u64,
        /// block の数。
        pub(super) blocks: u32,
    }

    /// 要求を、`max_blocks` 個以下の block ごとの dispatch に分ける。
    ///
    /// 段の順に並び、`base_group` は段の中で 0 から隙間なく進む。atomic の加算は phase 0（`m` 要素）の後に phase 1（`n` 要素）。
    pub(super) fn native_launch_plan(
        request: &NativeKernelRequest,
        max_blocks: u32,
    ) -> Result<Vec<NativeDispatch>, ContractError> {
        let block = u64::from(NATIVE_THREADS_PER_BLOCK);
        let max = u64::from(max_blocks.max(1));
        let mut stages: Vec<(u32, u64)> = Vec::new();
        match request.op {
            NativeKernelOp::AtomicAdd => {
                stages.push((0, request.output_len()?.div_ceil(block)));
                stages.push((1, request.n.div_ceil(block)));
            }
            _ => stages.push((0, request.n.div_ceil(block))),
        }
        let mut plan = Vec::new();
        for (phase, total) in stages {
            let mut base = 0u64;
            while base < total {
                let blocks = u32::try_from((total - base).min(max))
                    .map_err(|_| ContractError::InvalidArgument("block count overflows".into()))?;
                plan.push(NativeDispatch {
                    phase,
                    base_group: base,
                    blocks,
                });
                base += u64::from(blocks);
            }
        }
        Ok(plan)
    }

    /// CUDA C の `Params` と同じ配置（n・m・base_group は u64、phase は u32、残りは 0）のバイト列。
    pub(super) fn native_params_bytes(
        n: u64,
        m: u64,
        base_group: u64,
        phase: u32,
    ) -> [u8; NATIVE_PARAMS_BYTES] {
        let mut out = [0u8; NATIVE_PARAMS_BYTES];
        out[0..8].copy_from_slice(&n.to_le_bytes());
        out[8..16].copy_from_slice(&m.to_le_bytes());
        out[16..24].copy_from_slice(&base_group.to_le_bytes());
        out[24..28].copy_from_slice(&phase.to_le_bytes());
        out
    }
}

#[cfg(feature = "native-blocking-wait")]
impl CudaDevice {
    /// (操作, 経路) のパイプラインを返す。無ければ作って device の表に置く。作成の失敗はそのまま返す。
    fn native_pipeline(
        &self,
        op: fandhe_silicon_core::native_kernel::NativeKernelOp,
        route: fandhe_silicon_core::native_kernel::NativeKernelRoute,
    ) -> Result<Arc<PipelineHandle>, ContractError> {
        use self::native_run::{NATIVE_KERNELS_CU, kernel_entry};

        let key = (op, route);
        if let Some(found) = self
            .native_pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
        {
            return Ok(Arc::clone(found));
        }
        let unsupported = || ContractError::Unsupported {
            op: op.name(),
            backend: BACKEND,
        };
        let entry_point = kernel_entry(op, route).ok_or_else(unsupported)?;
        let last = u32::try_from(op.input_count()).map_err(|_| unsupported())? + 2;
        let handle = Arc::new(ComputeOps::create_pipeline(
            self,
            PipelineInput::CudaC {
                source: NATIVE_KERNELS_CU,
                entry_point,
            },
            &BindingLayout::new((0..=last).collect()),
        )?);
        self.native_pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, Arc::clone(&handle));
        Ok(handle)
    }
}

/// N・G のカーネルを投入し、完了を待って戻る。
///
/// 照らす順は `precheck_native_run`。経路 `GpuEmulated` は能力の問合せを見ずに投入する。
/// 製品のビルドでは投入の門で `Unsupported { op: "submit" }` になる。
#[cfg(feature = "native-blocking-wait")]
impl fandhe_silicon_core::native_kernel::NativeKernelOps for CudaDevice {
    fn run(
        &self,
        request: &fandhe_silicon_core::native_kernel::NativeKernelRequest,
        inputs: &[&BufferHandle],
        output: &BufferHandle,
        marker: &BufferHandle,
    ) -> Result<(), ContractError> {
        use self::native_run::{
            NATIVE_THREADS_PER_BLOCK, NativeOperands, native_launch_plan, native_params_bytes,
            precheck_native_run,
        };

        precheck_native_run(
            self.check_not_lost(),
            request,
            &NativeOperands {
                inputs,
                output,
                marker,
            },
            self.id,
            self.limits.max_buffer_bytes,
            |f| Capabilities::query_ex(self, f).level,
        )?;
        let pipeline = self.native_pipeline(request.op, request.route)?;
        let plan = native_launch_plan(request, self.limits.max_dispatch_dims[0])?;
        let const_slot = u32::try_from(inputs.len() + 2)
            .map_err(|_| ContractError::InvalidArgument("too many inputs".into()))?;
        let out_slot = const_slot - 2;
        let mut bindings: Vec<Binding<'_>> = inputs
            .iter()
            .enumerate()
            .map(|(i, b)| Binding::new(i as u32, b, 0))
            .collect();
        bindings.push(Binding::new(out_slot, output, 0));
        bindings.push(Binding::new(out_slot + 1, marker, 0));
        let mut encoder = CommandQueue::create_encoder(self);
        for d in &plan {
            let params =
                native_params_bytes(request.n, request.m.unwrap_or(0), d.base_group, d.phase);
            let consts = [ConstantBinding::new(const_slot, &params)];
            CommandQueue::dispatch_ex(
                self,
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                [d.blocks, 1, 1],
                [NATIVE_THREADS_PER_BLOCK, 1, 1],
                &[],
            )?;
        }
        let token = CommandQueue::submit(self, encoder, &[])?;
        CommandQueue::wait_blocking(self, token, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_MESH_SHADER;

    #[test]
    fn access_range_checks_the_usage_before_the_range() {
        // 用途が足りず範囲も外れる入力は、用途の拒否になる。
        let err = access_range(
            "upload",
            UsageRole::UploadDestination,
            BufferUsage::DOWNLOAD,
            16,
            17,
            1,
        )
        .unwrap_err();
        match err {
            ContractError::InvalidArgument(msg) => {
                assert!(msg.starts_with("upload: "), "{msg}");
                assert!(msg.contains("UPLOAD"), "{msg}");
            }
            other => panic!("unexpected: {other:?}"),
        }
        // 空の用途は、長さ 0 の読み戻しでも拒む。
        assert!(matches!(
            access_range(
                "download_blocking",
                UsageRole::ReadbackSource,
                BufferUsage::empty(),
                16,
                0,
                0
            ),
            Err(ContractError::InvalidArgument(_))
        ));
        // 過申告の用途で範囲内なら通る。
        let all = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        assert!(matches!(
            access_range("upload", UsageRole::UploadDestination, all, 16, 4, 8),
            Ok((4, 12))
        ));
        // 用途が足りていて u64 があふれる入力は拒む。
        assert!(matches!(
            access_range(
                "download_blocking",
                UsageRole::ReadbackSource,
                BufferUsage::DOWNLOAD,
                16,
                u64::MAX,
                1
            ),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    /// 共通の型の用途の 13 値。1 ビットずつ試すための一覧。
    const ALL_USAGES: [BufferUsage; 13] = [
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

    /// 用途に `STORAGE` が無い束縛は、操作名と足りない用途の名前を含む `InvalidArgument` で拒む。
    #[test]
    fn binding_usage_without_storage_is_rejected_with_the_operation_and_usage_names() {
        assert_eq!(ALL_USAGES[0], BufferUsage::STORAGE);
        let mut cases = vec![
            BufferUsage::empty(),
            BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::UNIFORM,
        ];
        cases.extend_from_slice(&ALL_USAGES[1..]);
        for usage in cases {
            match check_binding_usage(usage) {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert!(msg.starts_with("dispatch_ex: "), "{msg}");
                    assert!(msg.contains("STORAGE"), "{msg}");
                }
                other => panic!("unexpected result for {usage:?}: {other:?}"),
            }
        }
    }

    /// 用途に `STORAGE` を含む束縛は通る。
    #[test]
    fn binding_usage_with_storage_passes() {
        for usage in [
            BufferUsage::STORAGE,
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            BufferUsage::STORAGE | BufferUsage::UNIFORM,
            all_usages_union(),
        ] {
            assert!(check_binding_usage(usage).is_ok(), "{usage:?}");
        }
    }

    /// 13 値の全部分集合で、通るのは `STORAGE` を含むときだけ。
    #[test]
    fn binding_usage_passes_exactly_for_subsets_containing_storage() {
        for mask in 0u32..(1 << 13) {
            let usage = ALL_USAGES
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .fold(BufferUsage::empty(), |acc, (_, u)| acc | *u);
            let result = check_binding_usage(usage);
            if mask & 1 != 0 {
                assert!(result.is_ok(), "mask {mask:#x}");
            } else {
                assert!(
                    matches!(result, Err(ContractError::InvalidArgument(_))),
                    "mask {mask:#x}"
                );
            }
        }
    }

    /// 要る 1 ビットだけで通り、それ以外の 12 値の 1 ビットだけと空は用途の拒否になる。
    #[test]
    fn access_range_accepts_the_required_bit_and_rejects_every_other_single_bit() {
        let all = all_usages_union();
        assert_eq!(all.bits().count_ones(), 13);
        for (op, role, required, name) in ACCESS_OPS {
            assert!(matches!(
                access_range(op, role, required, 16, 0, 16),
                Ok((0, 16))
            ));
            assert!(matches!(
                access_range(op, role, all, 16, 0, 16),
                Ok((0, 16))
            ));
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
            assert_eq!(rejected, 12);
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
                    access_range(op, role, required, 16, offset, len).unwrap(),
                    expected,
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

    /// 用途が足りないときは範囲が外れていても用途の拒否が返る。
    #[test]
    fn access_range_reports_the_usage_rejection_before_the_range() {
        for (op, role, required, name) in ACCESS_OPS {
            for (offset, len) in [(17u64, 1u64), (u64::MAX, 1)] {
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

    /// 同じ引数でも、判定は表に記録した用途だけで替わる。
    #[test]
    fn access_range_decides_by_the_recorded_usage_only() {
        let up = UsageRole::UploadDestination;
        let down = UsageRole::ReadbackSource;
        assert_usage_rejection(
            access_range("upload", up, BufferUsage::STORAGE, 16, 4, 8),
            "upload",
            "UPLOAD",
        );
        assert!(matches!(
            access_range(
                "upload",
                up,
                BufferUsage::STORAGE | BufferUsage::UPLOAD,
                16,
                4,
                8
            ),
            Ok((4, 12))
        ));
        assert_usage_rejection(
            access_range("download_blocking", down, BufferUsage::UPLOAD, 16, 4, 8),
            "download_blocking",
            "DOWNLOAD",
        );
        assert!(matches!(
            access_range(
                "download_blocking",
                down,
                BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                16,
                4,
                8
            ),
            Ok((4, 12))
        ));
    }

    fn snapshot(cc: (i32, i32), map: Option<bool>) -> CapabilitySnapshot {
        CapabilitySnapshot {
            compute_capability: cc,
            can_map_host_memory: map,
        }
    }

    const THRESHOLD_ROWS: [FeatureId; 5] = [
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        FEATURE_SHADER_F16,
        FEATURE_SUBGROUP,
        FEATURE_SUBGROUP_BARRIER,
        FEATURE_SHADER_FLOAT32_ATOMIC,
    ];

    /// 閾値の 5 行は、下限以上の compute capability で `S2`、未満で `Unsupported` になる（DEV-85）。
    #[test]
    fn threshold_rows_follow_the_compute_capability() {
        for f in THRESHOLD_ROWS {
            assert_eq!(
                cuda_capability_of(&snapshot((7, 5), Some(true)), f),
                runtime_decided(true)
            );
            assert_eq!(
                cuda_capability_of(&snapshot((9, 0), Some(true)), f),
                runtime_decided(true)
            );
            assert_eq!(
                cuda_capability_of(&snapshot((7, 4), Some(true)), f),
                runtime_decided(false)
            );
        }
    }

    /// 規則の下限を下回る compute capability では `Unsupported` になる。
    #[test]
    fn a_rule_below_its_threshold_is_not_supported() {
        let rule = CudaRule::MinComputeCapability { major: 8, minor: 0 };
        assert_eq!(
            evaluate(&rule, &snapshot((7, 5), None)),
            runtime_decided(false)
        );
        assert_eq!(
            evaluate(&rule, &snapshot((8, 0), None)),
            runtime_decided(true)
        );
    }

    /// ホストメモリのマップの行は属性に従い、読み取りに失敗していれば `S0` になる（DEV-85）。
    #[test]
    fn mappable_follows_the_attribute_and_is_s0_when_unread() {
        let f = FEATURE_MAPPABLE_PRIMARY_BUFFERS;
        assert_eq!(
            cuda_capability_of(&snapshot((9, 0), Some(true)), f),
            runtime_decided(true)
        );
        assert_eq!(
            cuda_capability_of(&snapshot((9, 0), Some(false)), f),
            runtime_decided(false)
        );
        let failed = can_map_host_memory_of(|| Err::<i32, _>("injected"));
        let q = cuda_capability_of(&snapshot((9, 0), failed), f);
        assert_eq!(q.level, CapabilityLevel::S0);
        assert_eq!(q.unsupported_reason, None);
        assert_eq!(q.evidence, None);
        assert_eq!(
            cuda_capability_of(&snapshot((7, 4), None), f),
            runtime_decided(false)
        );
        assert_eq!(can_map_host_memory_of(|| Ok::<_, &str>(1)), Some(true));
        assert_eq!(can_map_host_memory_of(|| Ok::<_, &str>(0)), Some(false));
        assert_eq!(can_map_host_memory_of(|| Ok::<_, &str>(2)), None);
    }

    /// どの鍵・compute capability・属性の組でも、`S3` 以上は返らない（DEV-89）。
    #[test]
    fn no_key_returns_s3_or_above() {
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
                for map in [None, Some(false), Some(true)] {
                    let q = cuda_capability_of(&snapshot(cc, map), key);
                    assert!(matches!(
                        q.level,
                        CapabilityLevel::S0
                            | CapabilityLevel::S1
                            | CapabilityLevel::S2
                            | CapabilityLevel::Unsupported
                    ));
                }
            }
        }
    }

    /// 表に行の無い鍵は、core の `UNLISTED_FEATURE_QUERY` と等しい値を返す。
    #[test]
    fn keys_without_a_row_are_unlisted() {
        for &key in fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS {
            if fandhe_silicon_core::capability_table::find_row(&CUDA_FEATURE_TABLE, key).is_none() {
                assert_eq!(
                    cuda_capability_of(&snapshot((9, 0), Some(true)), key),
                    fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY
                );
            }
        }
    }

    /// 鍵の一覧の外の ID は、どの能力の値でも core の `UNLISTED_FEATURE_QUERY` と等しい値を返す。
    #[test]
    fn ids_outside_the_key_list_are_unlisted() {
        for id in [
            FeatureId("feature:shader_f16"),
            FeatureId("feature:SHADER_F16 "),
            FeatureId("feature:SUBGRUOP"),
            FeatureId("feature:not-a-feature"),
            FeatureId(""),
        ] {
            assert!(
                !fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS.contains(&id),
                "{id:?}"
            );
            for cc in [(5, 3), (7, 4), (7, 5), (9, 0)] {
                for map in [None, Some(false), Some(true)] {
                    assert_eq!(
                        cuda_capability_of(&snapshot(cc, map), id),
                        fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                        "{id:?}"
                    );
                }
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
            check_table_keys(&CUDA_FEATURE_TABLE, FEATURE_QUERY_KEYS),
            Ok(())
        );
        for cc in [(5, 3), (7, 4), (7, 5), (9, 0)] {
            for map in [None, Some(false), Some(true)] {
                let s = snapshot(cc, map);
                assert_eq!(
                    check_table_queries(&CUDA_FEATURE_TABLE, FEATURE_QUERY_KEYS, |rule| {
                        evaluate(rule, &s)
                    }),
                    Ok(())
                );
            }
        }
    }

    /// 完了を確かめられたものだけが、鍵の一致する確保に取り出される。
    #[test]
    fn pool_takes_only_settled_buffers_with_the_same_key() {
        let mut pool = ReusePool::<Vec<u8>, bool>::default();
        assert!(pool.retire((8, 3), 1, vec![0; 8], true).is_none());
        assert!(pool.take((8, 3)).is_none());
        assert!(pool.settle(|done| Ok::<bool, ()>(*done)).is_empty());
        assert!(pool.take((8, 4)).is_none());
        assert!(pool.take((16, 3)).is_none());
        assert_eq!(pool.reuse_count, 0);
        let (slot, buffer) = pool.take((8, 3)).expect("settled buffer");
        assert_eq!((slot, buffer.len()), (1, 8));
        assert_eq!((pool.reuse_count, pool.slot_match_count), (1, 1));
        assert_eq!((pool.entries, pool.bytes), (0, 0));
        assert!(pool.take((8, 3)).is_none());
        // 直前に入れた slot でないものは slot の一致に数えない。
        assert!(pool.retire((8, 3), 2, vec![0; 8], true).is_none());
        assert!(pool.retire((8, 3), 3, vec![0; 8], true).is_none());
        pool.settle(|done| Ok::<bool, ()>(*done));
        assert_eq!(pool.take((8, 3)).map(|(slot, _)| slot), Some(3));
        assert_eq!(pool.take((8, 3)).map(|(slot, _)| slot), Some(2));
        assert_eq!((pool.reuse_count, pool.slot_match_count), (3, 2));
    }

    /// 完了を確かめられないバッファは一覧から外れて返り、件数と合計から引かれる。
    #[test]
    fn pool_drops_buffers_whose_zeroing_cannot_be_confirmed() {
        let mut pool = ReusePool::<u8, u8>::default();
        assert!(pool.retire((4, 1), 1, 10, 0).is_none());
        assert!(pool.retire((4, 1), 2, 11, 1).is_none());
        assert!(pool.retire((4, 1), 3, 12, 2).is_none());
        let dropped = pool.settle(|done| match *done {
            0 => Err("lost"),
            1 => Ok(false),
            _ => Ok(true),
        });
        assert_eq!(dropped, vec![10]);
        assert_eq!((pool.entries, pool.bytes), (2, 8));
        assert_eq!(pool.take((4, 1)).map(|(_, buffer)| buffer), Some(12));
        assert!(pool.take((4, 1)).is_none());
        let dropped = pool.settle(|done| {
            if *done == 1 {
                Ok::<bool, ()>(true)
            } else {
                Ok(false)
            }
        });
        assert!(dropped.is_empty());
        assert_eq!(pool.take((4, 1)).map(|(_, buffer)| buffer), Some(11));
    }

    /// 待つ側の分も件数と合計に数え、上限を超えるものは入れずに返す。
    #[test]
    fn pool_counts_zeroing_entries_toward_the_limits() {
        let mut pool = ReusePool::<u8, ()>::default();
        for i in 0..POOL_MAX_ENTRIES as u64 {
            assert!(pool.would_accept(1));
            assert!(pool.retire((1, 0), i, 0, ()).is_none());
        }
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 99, 7, ()), Some((7, ())));
        assert_eq!(pool.entries, POOL_MAX_ENTRIES);

        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.would_accept(POOL_MAX_BYTES));
        assert!(!pool.would_accept(POOL_MAX_BYTES + 1));
        assert!(!pool.would_accept(u64::MAX));
        assert!(pool.retire((POOL_MAX_BYTES, 0), 1, 0, ()).is_none());
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 2, 5, ()), Some((5, ())));
    }

    /// 入れられないときはゼロ化を積まず、ゼロ化の失敗では一覧に入れず、バッファを返す。
    #[test]
    fn retire_flow_skips_zeroing_when_rejected_and_keeps_failed_buffers_out() {
        let rejected = retire_flow(
            4,
            1u8,
            |_| false,
            |_| -> Result<u8, ()> { panic!("zero must not run") },
            |_, _| panic!("put must not run"),
        );
        assert_eq!(rejected, Some(1));
        let failed = retire_flow(
            4,
            2u8,
            |_| true,
            |_| Err::<u8, _>("zero failed"),
            |_, _| panic!("put must not run"),
        );
        assert_eq!(failed, Some(2));
        let accepted = retire_flow(4, 3u8, |_| true, |_| Ok::<u8, ()>(9), |_, _| None);
        assert_eq!(accepted, None);
        let refused = retire_flow(4, 4u8, |_| true, |_| Ok::<u8, ()>(9), |b, e| Some((b, e)));
        assert_eq!(refused, Some(4));
    }

    /// 一覧の観測できる状態。件数・合計・待つ側の数・使える側の鍵ごとの slot の並び・直前の slot・2 つの回数。
    type PoolState = (
        usize,
        u64,
        usize,
        Vec<(PoolKey, Vec<u64>)>,
        Option<u64>,
        u64,
        u64,
    );

    fn pool_state<B, E>(pool: &ReusePool<B, E>) -> PoolState {
        (
            pool.entries,
            pool.bytes,
            pool.zeroing.len(),
            pool.ready
                .iter()
                .map(|(key, list)| (*key, list.iter().map(|(slot, _)| *slot).collect()))
                .collect(),
            pool.last_put_slot,
            pool.reuse_count,
            pool.slot_match_count,
        )
    }

    /// 件数の上限は待つ側だけ・使える側だけ・両方の混在のどれでもちょうどで効く。
    #[test]
    fn pool_entry_limit_is_exact_on_the_zeroing_side_the_ready_side_and_both() {
        let max = POOL_MAX_ENTRIES as u64;
        // 待つ側だけ。
        let mut pool = ReusePool::<u8, ()>::default();
        for i in 0..max - 1 {
            assert!(pool.retire((1, 0), i, 0, ()).is_none());
        }
        assert!(pool.would_accept(1));
        assert!(pool.retire((1, 0), max - 1, 0, ()).is_none());
        assert!(!pool.would_accept(1));
        let before = pool_state(&pool);
        assert_eq!(pool.retire((1, 0), 99, 7, ()), Some((7, ())));
        assert_eq!(pool_state(&pool), before);

        // 使える側だけ。
        let mut pool = ReusePool::<u8, ()>::default();
        for i in 0..max {
            assert!(pool.retire((1, 0), i, 0, ()).is_none());
        }
        assert!(pool.settle(|_| Ok::<bool, ()>(true)).is_empty());
        assert_eq!((pool.zeroing.len(), pool.entries), (0, POOL_MAX_ENTRIES));
        let before = pool_state(&pool);
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 99, 7, ()), Some((7, ())));
        assert_eq!(pool_state(&pool), before);
        assert!(pool.take((1, 0)).is_some());
        assert!(pool.retire((1, 0), 100, 0, ()).is_none());
        assert_eq!(pool.retire((1, 0), 101, 8, ()), Some((8, ())));

        // 混在。
        let mut pool = ReusePool::<u8, u8>::default();
        for i in 0..max / 2 {
            assert!(pool.retire((1, 0), i, 0, 1).is_none());
        }
        assert!(pool.settle(|_| Ok::<bool, ()>(true)).is_empty());
        for i in max / 2..max - 1 {
            assert!(pool.retire((1, 0), i, 0, 2).is_none());
        }
        assert!(pool.retire((1, 0), max - 1, 5, 3).is_none());
        assert_eq!((pool.zeroing.len(), pool.ready.len()), (8, 1));
        let before = pool_state(&pool);
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 99, 7, 4), Some((7, 4)));
        assert_eq!(pool_state(&pool), before);
        let dropped = pool.settle(|done| if *done == 3 { Err(()) } else { Ok(false) });
        assert_eq!(dropped, vec![5]);
        assert!(pool.retire((1, 0), 100, 0, 4).is_none());
        assert_eq!(pool.retire((1, 0), 101, 9, 4), Some((9, 4)));
    }

    /// 大きさの合計の上限は合計がちょうどのときまで入り、あふれる足し算は一覧を変えずに拒む。
    #[test]
    fn pool_byte_limit_is_exact_and_an_overflowing_sum_leaves_the_pool_unchanged() {
        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.retire((POOL_MAX_BYTES - 1, 0), 1, 0, ()).is_none());
        assert!(pool.would_accept(1));
        assert!(pool.retire((1, 0), 2, 0, ()).is_none());
        assert_eq!((pool.entries, pool.bytes), (2, POOL_MAX_BYTES));
        let before = pool_state(&pool);
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 3, 5, ()), Some((5, ())));
        assert_eq!(pool_state(&pool), before);

        let half = POOL_MAX_BYTES / 2;
        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.retire((half, 0), 1, 0, ()).is_none());
        pool.settle(|_| Ok::<bool, ()>(true));
        assert!(pool.retire((half, 1), 2, 0, ()).is_none());
        let before = pool_state(&pool);
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 3, 6, ()), Some((6, ())));
        assert_eq!(pool_state(&pool), before);

        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.retire((1, 0), 1, 0, ()).is_none());
        let before = pool_state(&pool);
        assert!(!pool.would_accept(u64::MAX));
        assert_eq!(pool.retire((u64::MAX, 0), 2, 4, ()), Some((4, ())));
        assert_eq!(pool_state(&pool), before);

        pool.entries = usize::MAX;
        let before = pool_state(&pool);
        assert!(!pool.would_accept(1));
        assert_eq!(pool.retire((1, 0), 3, 3, ()), Some((3, ())));
        assert_eq!(pool_state(&pool), before);
    }

    /// 取り出しは長さと用途のビットの両方が一致するときだけ。外れた問い合わせは何も変えない。
    #[test]
    fn pool_take_matches_only_when_both_length_and_usage_bits_are_equal() {
        let bits = BufferUsage::STORAGE.bits();
        let other = (BufferUsage::STORAGE | BufferUsage::UPLOAD).bits();
        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.retire((8, bits), 1, 3, ()).is_none());
        pool.settle(|_| Ok::<bool, ()>(true));
        let before = pool_state(&pool);
        assert!(pool.take((16, bits)).is_none());
        assert!(pool.take((8, other)).is_none());
        assert!(pool.take((16, other)).is_none());
        assert_eq!(pool_state(&pool), before);
        assert_eq!(pool.take((8, bits)), Some((1, 3)));
        assert_eq!((pool.entries, pool.bytes, pool.reuse_count), (0, 0, 1));
    }

    /// 完了の問い合わせの 3 値の扱い。未完了は残り、使える側のものは再び問い合わせない。
    #[test]
    fn pool_settle_keeps_pending_moves_them_later_and_subtracts_only_failed_entries() {
        let calls = std::cell::Cell::new(0u32);
        let mut pool = ReusePool::<u32, u8>::default();
        for (slot, len) in [(1, 4u8), (2, 8), (3, 16)] {
            assert!(
                pool.retire((u64::from(len), 0), slot, u32::from(len), len)
                    .is_none()
            );
        }
        let dropped = pool.settle(|done| {
            calls.set(calls.get() + 1);
            if *done == 8 { Err(()) } else { Ok(false) }
        });
        assert_eq!((dropped, calls.get()), (vec![8], 3));
        assert_eq!((pool.entries, pool.bytes, pool.zeroing.len()), (2, 20, 2));
        assert!(pool.ready.is_empty());
        assert!(pool.take((4, 0)).is_none());

        let before = pool_state(&pool);
        assert!(pool.settle(|_| Ok::<bool, ()>(false)).is_empty());
        assert_eq!(pool_state(&pool), before);

        assert!(pool.settle(|_| Ok::<bool, ()>(true)).is_empty());
        assert_eq!((pool.entries, pool.bytes, pool.zeroing.len()), (2, 20, 0));

        // 使える側のものは閉包に渡らない。
        assert!(pool.retire((32, 0), 4, 32, 32).is_none());
        calls.set(0);
        assert!(
            pool.settle(|_| {
                calls.set(calls.get() + 1);
                Ok::<bool, ()>(false)
            })
            .is_empty()
        );
        assert_eq!((calls.get(), pool.entries, pool.bytes), (1, 3, 52));
        assert_eq!(pool.take((4, 0)).map(|(_, b)| b), Some(4));
        assert_eq!(pool.take((16, 0)).map(|(_, b)| b), Some(16));
        assert_eq!((pool.entries, pool.bytes), (1, 32));

        let mut empty = ReusePool::<u8, u8>::default();
        assert!(
            empty
                .settle(|_| -> Result<bool, ()> { panic!("no item to ask") })
                .is_empty()
        );
    }

    /// slot の一致は、直前に入れた slot を取り出したときだけ数える。拒まれた入れ方は直前の slot を動かさない。
    #[test]
    fn pool_counts_a_slot_match_only_for_the_most_recently_put_slot() {
        let key = (8, 0);
        let mut pool = ReusePool::<u8, ()>::default();
        for slot in 1..=3 {
            assert!(pool.retire(key, slot, 0, ()).is_none());
        }
        pool.settle(|_| Ok::<bool, ()>(true));
        let slots: Vec<u64> = (0..3)
            .filter_map(|_| pool.take(key).map(|(s, _)| s))
            .collect();
        assert_eq!(slots, vec![3, 2, 1]);
        assert_eq!((pool.reuse_count, pool.slot_match_count), (3, 1));

        let mut pool = ReusePool::<u8, u8>::default();
        assert!(pool.retire(key, 1, 0, 1).is_none());
        pool.settle(|_| Ok::<bool, ()>(true));
        assert!(pool.retire(key, 2, 0, 2).is_none());
        assert_eq!(pool.take(key).map(|(s, _)| s), Some(1));
        assert_eq!((pool.reuse_count, pool.slot_match_count), (1, 0));

        let mut pool = ReusePool::<u8, ()>::default();
        assert!(pool.retire((8, 0), 1, 0, ()).is_none());
        assert!(pool.retire((16, 0), 2, 0, ()).is_none());
        pool.settle(|_| Ok::<bool, ()>(true));
        assert_eq!(pool.take((8, 0)).map(|(s, _)| s), Some(1));
        assert_eq!(pool.slot_match_count, 0);
        assert_eq!(pool.take((16, 0)).map(|(s, _)| s), Some(2));
        assert_eq!(pool.slot_match_count, 1);

        let mut pool = ReusePool::<u8, ()>::default();
        for slot in 0..POOL_MAX_ENTRIES as u64 {
            assert!(pool.retire((1, 0), slot, 0, ()).is_none());
        }
        assert_eq!(pool.retire((1, 0), 99, 1, ()), Some((1, ())));
        assert_eq!(pool.last_put_slot, Some(POOL_MAX_ENTRIES as u64 - 1));
        pool.settle(|_| Ok::<bool, ()>(true));
        assert_eq!(
            pool.take((1, 0)).map(|(s, _)| s),
            Some(POOL_MAX_ENTRIES as u64 - 1)
        );
        assert_eq!((pool.reuse_count, pool.slot_match_count), (1, 1));
    }

    /// 空の一覧・別の鍵・待つ側にしか無い鍵の取り出しは `None` で、何も数えず何も作らない。
    #[test]
    fn pool_take_on_an_empty_pool_or_another_key_returns_none_without_counting() {
        let mut pool = ReusePool::<u8, ()>::default();
        let empty = pool_state(&pool);
        assert!(pool.take((8, 0)).is_none());
        assert_eq!(pool_state(&pool), empty);

        assert!(pool.retire((8, 0), 1, 0, ()).is_none());
        let waiting = pool_state(&pool);
        assert!(pool.take((8, 0)).is_none());
        assert_eq!(pool_state(&pool), waiting);

        pool.settle(|_| Ok::<bool, ()>(true));
        let ready = pool_state(&pool);
        assert!(pool.take((16, 0)).is_none());
        assert_eq!(pool_state(&pool), ready);

        assert!(pool.take((8, 0)).is_some());
        assert!(pool.ready.is_empty());
        assert!(pool.take((8, 0)).is_none());
        assert_eq!((pool.reuse_count, pool.entries, pool.bytes), (1, 0, 0));
    }

    /// ゼロ化の途中の panic は外へ出ず、バッファは落ちずにそのまま返り、一覧に入れる手続きは呼ばれない。
    #[test]
    fn retire_flow_returns_the_buffer_when_zeroing_panics() {
        let buffer = Arc::new(());
        let watch = Arc::clone(&buffer);
        let returned = retire_flow(
            4,
            buffer,
            |_| true,
            |_| -> Result<u8, ()> { panic!("zeroing panics") },
            |_, _| unreachable!("the buffer must not enter the pool"),
        );
        assert_eq!(Arc::strong_count(&watch), 2);
        assert!(returned.is_some_and(|b| Arc::ptr_eq(&b, &watch)));
    }

    /// 流れの関数の呼び分け。受け入れないと `zero`・`put` を呼ばず、`zero` の失敗では `put` を呼ばない。
    #[test]
    fn retire_flow_calls_zero_and_put_only_when_allowed_and_returns_what_put_returns() {
        use std::cell::RefCell;
        let log = RefCell::new(Vec::<String>::new());
        let rejected = retire_flow(
            12,
            vec![1u8],
            |n| {
                log.borrow_mut().push(format!("accepts {n}"));
                false
            },
            |_| -> Result<u8, &str> { panic!("zero must not run") },
            |_, _| panic!("put must not run"),
        );
        assert_eq!(rejected, Some(vec![1]));
        assert_eq!(*log.borrow(), vec!["accepts 12".to_string()]);

        log.borrow_mut().clear();
        let failed = retire_flow(
            5,
            vec![1u8],
            |n| {
                log.borrow_mut().push(format!("accepts {n}"));
                true
            },
            |b| {
                b.push(2);
                log.borrow_mut().push("zero".into());
                Err::<u8, _>("zero failed")
            },
            |_, _| panic!("put must not run"),
        );
        assert_eq!(failed, Some(vec![1, 2]));
        assert_eq!(*log.borrow(), vec!["accepts 5".to_string(), "zero".into()]);

        log.borrow_mut().clear();
        let returned = retire_flow(
            5,
            vec![1u8],
            |_| true,
            |b| {
                b.push(2);
                Ok::<u8, &str>(7)
            },
            |b, e| {
                log.borrow_mut().push(format!("put {b:?} {e}"));
                Some((b, e))
            },
        );
        assert_eq!(returned, Some(vec![1, 2]));
        assert_eq!(*log.borrow(), vec!["put [1, 2] 7".to_string()]);
        let kept = retire_flow(5, vec![1u8], |_| true, |_| Ok::<u8, &str>(7), |_, _| None);
        assert_eq!(kept, None);

        let pool = RefCell::new(ReusePool::<Vec<u8>, u8>::default());
        for _ in 0..POOL_MAX_ENTRIES {
            let r = retire_flow(
                1,
                vec![0u8],
                |n| pool.borrow().would_accept(n),
                |_| Ok::<u8, &str>(0),
                |b, e| pool.borrow_mut().retire((1, 0), 1, b, e),
            );
            assert_eq!(r, None);
        }
        let before = pool_state(&pool.borrow());
        let full = retire_flow(
            1,
            vec![9u8],
            |n| pool.borrow().would_accept(n),
            |_| -> Result<u8, &str> { panic!("zero must not run") },
            |b, e| pool.borrow_mut().retire((1, 0), 2, b, e),
        );
        assert_eq!(full, Some(vec![9]));
        assert_eq!(pool_state(&pool.borrow()), before);
    }

    /// 最初の通し番号は 1 で、失敗した払い出しは番号を消費しない（CMD-87）。
    #[test]
    fn the_first_sequence_is_one_and_a_failed_issue_does_not_consume_a_number() {
        let mut t = Submissions::<GroupState>::new();
        assert!(
            t.issue(|| Err(ContractError::InvalidArgument("x".into())))
                .is_err()
        );
        assert_eq!(t.issue(|| Ok(GroupState::Pending)).ok(), Some(1));
        assert_eq!(t.issue(|| Ok(GroupState::Pending)).ok(), Some(2));
    }

    #[test]
    fn an_exhausted_sequence_does_not_call_make() {
        let mut t = Submissions::<GroupState>::new();
        t.next_sequence = u64::MAX;
        let mut called = false;
        let r = t.issue(|| {
            called = true;
            Ok(GroupState::Pending)
        });
        assert!(matches!(r, Err(ContractError::BackendFailure { .. })));
        assert!(!called);
    }

    #[test]
    fn reclaim_stops_at_a_pending_head_and_moves_failures_aside() {
        let mut t = Submissions::<GroupState>::new();
        for g in [
            GroupState::Completed,
            GroupState::Failed,
            GroupState::Pending,
            GroupState::Completed,
        ] {
            let _ = t.issue(|| Ok(g));
        }
        assert_eq!(t.reclaim(|g| *g), Some(3));
        assert_eq!(t.watermark, 2);
        assert!(t.failed.contains(&2));
        assert_eq!(t.pending.len(), 2);
    }

    #[test]
    fn states_cover_pending_complete_failed_reclaimed_and_unissued() {
        let mut t = Submissions::<GroupState>::new();
        for g in [
            GroupState::Completed,
            GroupState::Failed,
            GroupState::Pending,
        ] {
            let _ = t.issue(|| Ok(g));
        }
        let state = |t: &mut Submissions<GroupState>, n| t.reclaim_and_state_of(n, |g| *g);
        assert_eq!(state(&mut t, 1), CompletionState::Complete);
        assert_eq!(state(&mut t, 2), CompletionState::Lost);
        assert_eq!(state(&mut t, 3), CompletionState::Pending);
        assert_eq!(state(&mut t, 0), CompletionState::Lost);
        assert_eq!(state(&mut t, 4), CompletionState::Lost);
        assert_eq!(
            t.reclaim_and_state_of(3, |_| GroupState::Completed),
            CompletionState::Complete
        );
        assert!(t.pending.is_empty());
    }

    #[test]
    fn the_owner_check_rejects_foreign_and_stale_tokens() {
        let foreign = SubmitToken::__backend_new(1, 1, 99);
        let stale = SubmitToken::__backend_new(2, 1, 7);
        let own = SubmitToken::__backend_new(1, 1, 7);
        assert!(matches!(
            check_token_owner(&foreign, 7, 1),
            Err(ContractError::DeviceMismatch)
        ));
        assert!(matches!(
            check_token_owner(&stale, 7, 1),
            Err(ContractError::DeviceLost { generation: 2 })
        ));
        assert!(check_token_owner(&own, 7, 1).is_ok());
    }

    #[test]
    fn run_callbacks_calls_every_callback_once_despite_a_panic_and_returns_the_first() {
        use std::sync::atomic::AtomicUsize;
        let calls = Arc::new(AtomicUsize::new(0));
        let mut ready: Vec<(CompletionCallback, CompletionState)> = Vec::new();
        for i in 0..4 {
            let calls = Arc::clone(&calls);
            ready.push((
                Box::new(move |_| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if i == 1 || i == 2 {
                        std::panic::panic_any(i);
                    }
                }),
                CompletionState::Complete,
            ));
        }
        let first = run_callbacks(ready).expect("panic is returned");
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(*first.downcast::<i32>().unwrap(), 1);
    }

    #[test]
    fn discard_panic_does_not_unwind_even_if_the_payload_drop_panics() {
        struct PanicOnDrop;
        impl Drop for PanicOnDrop {
            fn drop(&mut self) {
                std::panic::panic_any(0_u8);
            }
        }
        discard_panic(Box::new(PanicOnDrop));
    }

    #[test]
    fn take_ready_keeps_pending_callbacks_and_releases_terminal_ones() {
        let mut t = Submissions::<GroupState>::new();
        for g in [GroupState::Completed, GroupState::Pending] {
            let _ = t.issue(|| Ok(g));
        }
        t.callbacks.push((1, 1, Box::new(|_| {})));
        t.callbacks.push((2, 1, Box::new(|_| {})));
        let ready = t.take_ready(1, |g| *g);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].1, CompletionState::Complete);
        assert_eq!(t.callbacks.len(), 1);
    }

    #[test]
    fn a_stalled_head_stays_pending_even_if_the_group_reads_complete_afterwards() {
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Completed));
        let _ = t.issue(|| Ok(GroupState::Completed));
        t.callbacks.push((2, 1, Box::new(|_| {})));
        // 回収の時点では 1 件目が未完了だったと見なす。
        let calls = std::cell::Cell::new(0);
        let first = t.reclaim(|_| {
            calls.set(calls.get() + 1);
            GroupState::Pending
        });
        assert_eq!(first, Some(1));
        // 再読みでは完了と答えるが、止まった先頭は Pending のまま配信もされない。
        assert_eq!(t.state_of(1, |g| *g), CompletionState::Pending);
        t.callbacks.push((1, 1, Box::new(|_| {})));
        let ready = t.take_ready(1, |g| *g);
        assert_eq!(ready.len(), 1);
        assert_eq!(t.callbacks.len(), 1);
        assert_eq!(t.callbacks[0].0, 1);
        assert!(t.pending.contains_key(&1));
    }

    #[test]
    fn take_all_callbacks_returns_every_registered_callback_once() {
        let mut t = Submissions::<GroupState>::new();
        t.callbacks.push((1, 1, Box::new(|_| {})));
        t.callbacks.push((2, 1, Box::new(|_| {})));
        assert_eq!(t.take_all_callbacks().len(), 2);
        assert!(t.callbacks.is_empty());
        assert!(t.take_all_callbacks().is_empty());
    }

    /// 払い出しの世代が違う項目と表に無い識別子は外さず、一致した項目だけを 1 回外す。
    #[test]
    fn remove_issued_matches_the_issue_generation_not_the_current_one() {
        let mut map: BTreeMap<u64, (u64, &str)> = BTreeMap::new();
        map.insert(1, (1, "a"));
        map.insert(2, (2, "b"));
        assert!(remove_issued(&mut map, 1, 2, |e| e.0).is_none());
        assert!(remove_issued(&mut map, 3, 1, |e| e.0).is_none());
        assert_eq!(map.len(), 2);
        assert_eq!(remove_issued(&mut map, 1, 1, |e| e.0), Some((1, "a")));
        assert!(remove_issued(&mut map, 1, 1, |e| e.0).is_none());
        assert_eq!(map.len(), 1);
        assert!(map.contains_key(&2));
    }

    /// 領域が無い（空の範囲）とき、`claim_transfer` は callback を取り出さずに残す。
    #[test]
    fn claim_transfer_keeps_the_callback_when_there_is_no_slice() {
        let mut callback = Some("cb");
        assert!(claim_transfer(None::<u8>, &mut callback).is_none());
        assert_eq!(callback, Some("cb"));
    }

    /// 領域と callback がそろえば、両方を取り出して callback を空にする。
    #[test]
    fn claim_transfer_takes_both_when_present() {
        let mut callback = Some("cb");
        assert_eq!(claim_transfer(Some(7u8), &mut callback), Some((7, "cb")));
        assert!(callback.is_none());
        let mut none: Option<&str> = None;
        assert!(claim_transfer(Some(7u8), &mut none).is_none());
    }

    /// 空の表と偽の識別子は何も外さず、別の項目を巻き込まない。
    #[test]
    fn remove_issued_ignores_forged_ids_and_an_empty_table() {
        let mut map: BTreeMap<u64, (u64, &str)> = BTreeMap::new();
        assert!(remove_issued(&mut map, 0, 0, |e| e.0).is_none());
        assert!(remove_issued(&mut map, u64::MAX, u64::MAX, |e| e.0).is_none());
        map.insert(1, (1, "a"));
        assert!(remove_issued(&mut map, u64::MAX, 1, |e| e.0).is_none());
        assert!(remove_issued(&mut map, u64::MAX, u64::MAX, |e| e.0).is_none());
        assert_eq!(map.len(), 1);
    }

    /// 登録の世代が小さければ列の状態に関わらず `Lost`、大きければ表に残す。
    #[test]
    fn take_ready_answers_lost_for_an_older_generation_and_keeps_a_newer_one() {
        let mut t = Submissions::<GroupState>::new();
        for _ in 0..3 {
            let _ = t.issue(|| Ok(GroupState::Completed));
        }
        t.callbacks.push((1, 1, Box::new(|_| {})));
        t.callbacks.push((2, 2, Box::new(|_| {})));
        t.callbacks.push((3, 3, Box::new(|_| {})));
        let ready = t.take_ready(2, |g| *g);
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].1, CompletionState::Lost);
        assert_eq!(ready[1].1, CompletionState::Complete);
        assert_eq!(t.callbacks.len(), 1);
        assert_eq!(t.callbacks[0].0, 3);
        assert_eq!(t.callbacks[0].1, 3);
    }

    /// 駆動が決めた後に世代が進んでいれば、呼ぶ値は `Lost` になる。
    #[test]
    fn a_complete_judged_before_the_generation_moved_is_delivered_as_lost() {
        assert_eq!(
            delivered_state(CompletionState::Complete, 1, 1),
            CompletionState::Complete
        );
        assert_eq!(
            delivered_state(CompletionState::Complete, 1, 2),
            CompletionState::Lost
        );
        assert_eq!(
            delivered_state(CompletionState::Lost, 1, 1),
            CompletionState::Lost
        );
    }

    /// 登録の世代が古いものだけを `Lost` で外し、新しいものは表に残す。
    #[test]
    fn take_stale_returns_older_registrations_as_lost_once() {
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Pending));
        t.callbacks.push((1, 1, Box::new(|_| {})));
        t.callbacks.push((1, 2, Box::new(|_| {})));
        let stale = t.take_stale(2);
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].1, CompletionState::Lost);
        assert_eq!(t.callbacks.len(), 1);
        assert_eq!(t.callbacks[0].1, 2);
        assert!(t.take_stale(2).is_empty());
        assert_eq!(t.callbacks.len(), 1);
    }

    #[test]
    fn claim_rejects_unknown_zero_and_duplicate_ids_without_changing_the_set() {
        let open = OpenEncoders::default();
        open.open(0);
        open.open(5);
        open.open(6);
        for ids in [&[0_u64][..], &[7], &[5, 5], &[5, 7]] {
            assert!(matches!(
                open.claim(ids),
                Err(ContractError::InvalidArgument(_))
            ));
            assert_eq!(open.lock().len(), 2);
        }
        assert!(open.claim(&[5, 6]).is_ok());
        assert!(open.lock().is_empty());
    }

    #[test]
    fn close_removes_an_open_id_and_ignores_unknown_ones() {
        let open = OpenEncoders::default();
        open.open(9);
        open.close(1);
        assert_eq!(open.lock().len(), 1);
        open.close(9);
        assert!(open.lock().is_empty());
    }

    #[test]
    fn a_nonempty_wait_is_unsupported() {
        assert!(reject_wait("submit(wait)", &[]).is_ok());
        assert!(matches!(
            reject_wait("submit(wait)", &[ImportedSemaphoreHandle::__backend_new(1)]),
            Err(ContractError::Unsupported {
                op: "submit(wait)",
                ..
            })
        ));
    }

    /// CMD-67。
    #[test]
    fn submit_many_checks_after_then_empty_then_wait() {
        let foreign = SubmitToken::__backend_new(1, 1, 99);
        let stale = SubmitToken::__backend_new(2, 1, 7);
        let wait = [ImportedSemaphoreHandle::__backend_new(1)];
        assert!(matches!(
            precheck_submit_many(0, &[foreign], &wait, 7, 1),
            Err(ContractError::DeviceMismatch)
        ));
        assert!(matches!(
            precheck_submit_many(0, &[stale], &wait, 7, 1),
            Err(ContractError::DeviceLost { generation: 2 })
        ));
        assert!(matches!(
            precheck_submit_many(0, &[], &wait, 7, 1),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            precheck_submit_many(1, &[], &wait, 7, 1),
            Err(ContractError::Unsupported { .. })
        ));
        let own = SubmitToken::__backend_new(1, 1, 7);
        assert!(precheck_submit_many(1, &[own], &[], 7, 1).is_ok());
    }

    /// ドライバのライブラリが読めない環境では、`request` は panic せず `DeviceUnavailable` を返す
    /// （DEV-213）。読める環境では device に触らず戻る。
    #[test]
    fn absent_library_is_device_unavailable_without_panicking() {
        if driver_library_present() {
            println!("not-run: CUDA driver library is present");
            return;
        }
        let r = CudaDeviceProvider::request(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        });
        assert!(matches!(r, Err(ContractError::DeviceUnavailable(_))));
    }

    #[test]
    fn a_panic_in_the_guard_is_device_unavailable() {
        let r: Result<(), _> = guard_driver_panic("call", || panic!("boom"));
        assert!(matches!(r, Err(ContractError::DeviceUnavailable(_))));
    }

    #[test]
    fn a_panic_in_the_memory_guard_is_backend_failure() {
        let r: Result<(), _> = guard_memory_panic("op", || panic!("boom"));
        match r {
            Err(ContractError::BackendFailure { op, backend, .. }) => {
                assert_eq!(op, "op");
                assert_eq!(backend, BACKEND);
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn grid_dims_come_from_attributes_and_reject_failures() {
        let ok = read_grid_dims(|a| Ok::<_, &str>([2_147_483_647, 65_535, 65_534][a]));
        assert_eq!(ok.ok(), Some([2_147_483_647, 65_535, 65_534]));
        assert!(matches!(
            read_grid_dims(|a| if a == 1 { Err("x") } else { Ok(1) }),
            Err(ContractError::DeviceUnavailable(_))
        ));
        assert!(matches!(
            read_grid_dims(|_| Ok::<_, &str>(-1)),
            Err(ContractError::DeviceUnavailable(_))
        ));
    }

    #[test]
    fn attribute_failures_are_device_unavailable() {
        let ok_name = || Ok::<_, &str>("GPU".to_string());
        let ok_cap = || Ok::<_, &str>((12, 1));
        let ok_mem = || Ok::<_, &str>(1024_usize);
        let a = read_attributes(ok_name, ok_cap, ok_mem).ok().unwrap();
        assert_eq!(a.adapter_name, "GPU (cuda compute_capability=12.1)");
        assert!(matches!(
            read_attributes(|| Err("x"), ok_cap, ok_mem),
            Err(ContractError::DeviceUnavailable(_))
        ));
        assert!(matches!(
            read_attributes(ok_name, || Err("x"), ok_mem),
            Err(ContractError::DeviceUnavailable(_))
        ));
        assert!(matches!(
            read_attributes(ok_name, ok_cap, || Err("x")),
            Err(ContractError::DeviceUnavailable(_))
        ));
    }

    /// compute capability は `read_attributes` が読んだ値のまま持つ。
    #[test]
    fn attributes_keep_the_compute_capability() {
        let a = read_attributes(
            || Ok::<_, &str>("GPU".to_string()),
            || Ok((12, 1)),
            || Ok(1024_usize),
        )
        .ok()
        .unwrap();
        assert_eq!(a.compute_capability, (12, 1));
    }

    /// 試験の既定の材料で `CudaC` の入力のキーを組み立てる。
    fn cuda_c_key(
        source: &str,
        entry_point: &str,
        capability: (i32, i32),
        driver: i32,
        nvrtc: NvrtcVersion,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        cuda_cache_key(
            &PipelineInput::CudaC {
                source,
                entry_point,
            },
            bounds_checked,
            capability,
            driver,
            nvrtc,
        )
    }

    const NVRTC_13_0: NvrtcVersion = NvrtcVersion::Known {
        major: 13,
        minor: 0,
    };

    // 書式に依る欄の期待の値。材料の文字列の sha256 の先頭 8 バイトを big endian で読んだ値（`sha256_u64(b"abc")` が
    // `0xba7816bf8f01cfea` になるのと同じ読み方）。
    /// `nvrtc 13.0` の `sha256_u64`。
    const H_NVRTC_13_0: u64 = 0x8aa4_85cf_552d_1fb3;
    /// `nvrtc 12.9` の `sha256_u64`。
    const H_NVRTC_12_9: u64 = 0x93a6_e2c7_45fa_e0a0;
    /// `--gpu-architecture=compute_121` の `sha256_u64`。
    const H_ARCH_121: u64 = 0x12c5_c9a2_e350_3360;
    /// `--gpu-architecture=compute_86` の `sha256_u64`。
    const H_ARCH_86: u64 = 0x52c4_6bef_c1cd_c865;
    /// `entry=main` の `sha256_u64`。
    const H_ENTRY_MAIN: u64 = 0x5bb3_1b14_4fdf_8012;
    /// `13000` の `sha256_u64`。
    const H_DRIVER_13000: u64 = 0xd45f_504d_eb6b_2fe7;
    /// `12090` の `sha256_u64`。
    const H_DRIVER_12090: u64 = 0x9847_4cc2_74cf_7e4c;
    /// `sm=12.1` の `sha256_u64`。
    const H_SM_12_1: u64 = 0xfaea_47be_4eaf_bd79;
    /// `sm=8.6` の `sha256_u64`。
    const H_SM_8_6: u64 = 0x7413_99f0_3797_d035;
    /// `src` の `sha256_u64`。
    const H_SRC: u64 = 0x25a6_6342_63c1_b1f6;
    /// `ptx` の `sha256_u64`。
    const H_PTX: u64 = 0xd965_7e50_116f_295e;
    /// `--gpu-architecture=compute_121`・`--fmad=false`・`--frandom-seed=42` を
    /// 改行でつないだ文字列の `sha256_u64`。
    const H_OPTIONS_CUSTOM: u64 = 0x75d4_305d_cc28_226e;

    /// 試験の既定の材料で `CudaCWithOptions` の入力のキーを組み立てる。
    fn with_options_key(
        options: CudaCOptions<'_>,
        capability: (i32, i32),
        nvrtc: NvrtcVersion,
    ) -> Option<CacheKey> {
        cuda_cache_key(
            &PipelineInput::CudaCWithOptions {
                source: "src",
                entry_point: "main",
                options,
            },
            false,
            capability,
            13000,
            nvrtc,
        )
    }

    // ART-40
    /// `CudaC` のキーの各フィールドが、保持した材料の `sha256_u64` の値（16 進の定数）になる。
    #[test]
    fn cuda_c_key_is_built_from_the_held_materials() {
        let k = cuda_c_key("src", "main", (12, 1), 13000, NVRTC_13_0, true).unwrap();
        assert_eq!(
            k,
            CacheKey {
                source_hash: H_SRC,
                compiler_id: "nvrtc",
                compiler_version: H_NVRTC_13_0,
                target: "cuda-ptx",
                options_hash: H_ARCH_121,
                bounds_checked: true,
                specialization_hash: H_ENTRY_MAIN,
                driver_version: Some(H_DRIVER_13000),
            }
        );
    }

    // ART-40
    /// `Ptx` のキーは NVRTC の版に依らず、`compiler_version` が `driver_version` の欄と同じ値で、`options_hash` が
    /// `sm=<major>.<minor>` の値。
    #[test]
    fn ptx_key_is_built_from_the_held_materials() {
        let ptx = PipelineInput::Ptx {
            source: "ptx",
            entry_point: "main",
        };
        let k = cuda_cache_key(&ptx, false, (12, 1), 13000, NVRTC_13_0).unwrap();
        assert_eq!(
            k,
            CacheKey {
                source_hash: H_PTX,
                compiler_id: "cuda-driver-jit",
                compiler_version: H_DRIVER_13000,
                target: "cuda-ptx",
                options_hash: H_SM_12_1,
                bounds_checked: false,
                specialization_hash: H_ENTRY_MAIN,
                driver_version: Some(H_DRIVER_13000),
            }
        );
        for nvrtc in [
            NvrtcVersion::LibraryMissing,
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR),
            NvrtcVersion::QueryPanicked,
        ] {
            assert_eq!(cuda_cache_key(&ptx, false, (12, 1), 13000, nvrtc), Some(k));
        }
    }

    // ART-40
    // ART-41
    /// 材料を 1 つずつ変えると、対応するフィールドだけが変わる。NVRTC のオプションが変わると `options_hash` が変わる。
    #[test]
    fn changing_one_material_changes_only_its_field() {
        let base = cuda_c_key("src", "main", (12, 1), 13000, NVRTC_13_0, false).unwrap();
        let source = cuda_c_key("src2", "main", (12, 1), 13000, NVRTC_13_0, false).unwrap();
        assert_eq!(
            CacheKey {
                source_hash: base.source_hash,
                ..source
            },
            base
        );
        assert_ne!(source.source_hash, base.source_hash);
        let entry = cuda_c_key("src", "other", (12, 1), 13000, NVRTC_13_0, false).unwrap();
        assert_eq!(
            CacheKey {
                specialization_hash: base.specialization_hash,
                ..entry
            },
            base
        );
        assert_ne!(entry.specialization_hash, base.specialization_hash);
        let arch = cuda_c_key("src", "main", (8, 6), 13000, NVRTC_13_0, false).unwrap();
        assert_eq!(
            CacheKey {
                options_hash: base.options_hash,
                ..arch
            },
            base
        );
        assert_eq!(arch.options_hash, H_ARCH_86);
        let nvrtc = cuda_c_key(
            "src",
            "main",
            (12, 1),
            13000,
            NvrtcVersion::Known {
                major: 12,
                minor: 9,
            },
            false,
        )
        .unwrap();
        assert_eq!(
            CacheKey {
                compiler_version: base.compiler_version,
                ..nvrtc
            },
            base
        );
        assert_eq!(nvrtc.compiler_version, H_NVRTC_12_9);
        let driver = cuda_c_key("src", "main", (12, 1), 12090, NVRTC_13_0, false).unwrap();
        assert_eq!(
            CacheKey {
                driver_version: base.driver_version,
                ..driver
            },
            base
        );
        assert_eq!(driver.driver_version, Some(H_DRIVER_12090));
        let checked = cuda_c_key("src", "main", (12, 1), 13000, NVRTC_13_0, true).unwrap();
        assert_eq!(
            CacheKey {
                bounds_checked: false,
                ..checked
            },
            base
        );
    }

    // ART-40
    /// `Ptx` の材料を 1 つずつ変える。ソース・入口名・compute capability・`bounds_checked` は対応するフィールドだけが変わり、
    /// driver の版は `compiler_version` と `driver_version` の 2 つの欄が共に変わる。
    #[test]
    fn ptx_changing_one_material_changes_only_its_field() {
        let ptx = |source, entry_point, capability, driver, bounds_checked| {
            cuda_cache_key(
                &PipelineInput::Ptx {
                    source,
                    entry_point,
                },
                bounds_checked,
                capability,
                driver,
                NVRTC_13_0,
            )
            .unwrap()
        };
        let base = ptx("ptx", "main", (12, 1), 13000, false);
        let source = ptx("ptx2", "main", (12, 1), 13000, false);
        assert_eq!(
            CacheKey {
                source_hash: base.source_hash,
                ..source
            },
            base
        );
        assert_ne!(source.source_hash, base.source_hash);
        let entry = ptx("ptx", "other", (12, 1), 13000, false);
        assert_eq!(
            CacheKey {
                specialization_hash: base.specialization_hash,
                ..entry
            },
            base
        );
        assert_ne!(entry.specialization_hash, base.specialization_hash);
        let driver = ptx("ptx", "main", (12, 1), 12090, false);
        assert_eq!(
            CacheKey {
                compiler_version: base.compiler_version,
                driver_version: base.driver_version,
                ..driver
            },
            base
        );
        assert_eq!(driver.compiler_version, H_DRIVER_12090);
        assert_eq!(driver.driver_version, Some(H_DRIVER_12090));
        let checked = ptx("ptx", "main", (12, 1), 13000, true);
        assert_eq!(
            CacheKey {
                bounds_checked: false,
                ..checked
            },
            base
        );
        let capability = ptx("ptx", "main", (8, 6), 13000, false);
        assert_eq!(
            CacheKey {
                options_hash: base.options_hash,
                ..capability
            },
            base
        );
        assert_eq!(capability.options_hash, H_SM_8_6);
        let negative = ptx("ptx", "main", (-1, 0), 13000, false);
        assert_eq!(
            CacheKey {
                options_hash: base.options_hash,
                ..negative
            },
            base
        );
        assert_ne!(negative.options_hash, base.options_hash);
    }

    // ART-40
    /// NVRTC の版を保持していないとき・オプションが作れないときの `CudaC` と、`CudaC`・`Ptx` の外の入力は `None`。
    #[test]
    fn keys_are_none_without_the_materials_or_for_other_inputs() {
        for nvrtc in [
            NvrtcVersion::LibraryMissing,
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR),
            NvrtcVersion::QueryPanicked,
        ] {
            assert_eq!(
                cuda_c_key("src", "main", (12, 1), 13000, nvrtc, false),
                None
            );
        }
        assert_eq!(
            cuda_c_key("src", "main", (-1, 0), 13000, NVRTC_13_0, false),
            None
        );
        let words = [0x0723_0203_u32];
        let bytes = [0_u8];
        for input in [
            PipelineInput::Msl {
                source: "s",
                entry_point: "main",
            },
            PipelineInput::SpirV {
                words: &words,
                entry_point: "main",
            },
            PipelineInput::Dxil {
                bytes: &bytes,
                entry_point: "main",
            },
            PipelineInput::Wgsl {
                source: "s",
                entry_point: "main",
            },
        ] {
            assert_eq!(
                cuda_cache_key(&input, false, (12, 1), 13000, NVRTC_13_0),
                None
            );
        }
    }

    // ART-40
    /// 既定の指定の `CudaCWithOptions` は `CudaC` とキーが等しい。
    #[test]
    fn cuda_c_with_default_options_has_the_cuda_c_key() {
        for capability in [(12, 1), (8, 6)] {
            for nvrtc in [
                NVRTC_13_0,
                NvrtcVersion::Known {
                    major: 12,
                    minor: 9,
                },
            ] {
                for bounds_checked in [true, false] {
                    for driver in [13000, 12090] {
                        let expected =
                            cuda_c_key("src", "main", capability, driver, nvrtc, bounds_checked);
                        assert!(expected.is_some());
                        for options in [
                            CudaCOptions::new(),
                            CudaCOptions::default(),
                            CudaCOptions::new().with_include_paths(&[]).with_fmad(true),
                        ] {
                            let key = cuda_cache_key(
                                &PipelineInput::CudaCWithOptions {
                                    source: "src",
                                    entry_point: "main",
                                    options,
                                },
                                bounds_checked,
                                capability,
                                driver,
                                nvrtc,
                            );
                            assert_eq!(key, expected);
                        }
                    }
                }
            }
        }
    }

    // ART-40
    /// `CudaCWithOptions` のキーの `options_hash` は、オプションの列を改行でつないだ文字列の `sha256_u64`（16 進の定数）になる。
    #[test]
    fn cuda_c_with_options_key_is_built_from_the_options_list() {
        let options = CudaCOptions::new().with_fmad(false).with_seed(42);
        assert_eq!(
            with_options_key(options, (12, 1), NVRTC_13_0),
            Some(CacheKey {
                source_hash: H_SRC,
                compiler_id: "nvrtc",
                compiler_version: H_NVRTC_13_0,
                target: "cuda-ptx",
                options_hash: H_OPTIONS_CUSTOM,
                bounds_checked: false,
                specialization_hash: H_ENTRY_MAIN,
                driver_version: Some(H_DRIVER_13000),
            })
        );
    }

    // ART-40
    /// fmad・seed のどちらか 1 つを変えると、`options_hash` だけが変わる。
    #[test]
    fn changing_one_option_changes_only_the_options_hash() {
        let key = |fmad: bool, seed: Option<u64>| {
            let mut options = CudaCOptions::new().with_fmad(fmad);
            if let Some(seed) = seed {
                options = options.with_seed(seed);
            }
            with_options_key(options, (12, 1), NVRTC_13_0).unwrap()
        };
        let base = key(true, Some(1));
        for v in [key(false, Some(1)), key(true, None), key(true, Some(2))] {
            assert_ne!(v.options_hash, base.options_hash);
            assert_eq!(
                CacheKey {
                    options_hash: base.options_hash,
                    ..v
                },
                base
            );
        }
        let default = cuda_c_key("src", "main", (12, 1), 13000, NVRTC_13_0, false).unwrap();
        for v in [key(false, None), key(true, Some(0))] {
            assert_ne!(v.options_hash, default.options_hash);
        }
    }

    // ART-40
    /// 置き場所が 1 件でもあるときは `None`（並びを入れ替えても同じ。ヘッダの内容がキーに入らないため）。
    #[test]
    fn include_paths_give_no_key() {
        for paths in [&["/a"][..], &["/a", "/b"][..], &["/b", "/a"][..]] {
            assert_eq!(
                with_options_key(
                    CudaCOptions::new().with_include_paths(paths),
                    (12, 1),
                    NVRTC_13_0
                ),
                None
            );
        }
    }

    // ART-40
    /// NVRTC の版を保持していないとき・capability が負のとき・置き場所が空・NUL を含む・改行を含む・1 件でもあるときの `CudaCWithOptions` は `None`。
    #[test]
    fn cuda_c_with_options_key_is_none_without_the_materials() {
        for nvrtc in [
            NvrtcVersion::LibraryMissing,
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR),
            NvrtcVersion::QueryPanicked,
        ] {
            assert_eq!(with_options_key(CudaCOptions::new(), (12, 1), nvrtc), None);
        }
        assert_eq!(
            with_options_key(CudaCOptions::new(), (-1, 0), NVRTC_13_0),
            None
        );
        for paths in [
            &[""][..],
            &["ok", ""][..],
            &["a\0b"][..],
            &["a\nb"][..],
            &["a", "b\n--fmad=false"][..],
            &["/a"][..],
        ] {
            assert_eq!(
                with_options_key(
                    CudaCOptions::new().with_include_paths(paths),
                    (12, 1),
                    NVRTC_13_0
                ),
                None
            );
        }
    }

    /// 保持した NVRTC の版の問合せの結果の照らし: ライブラリが無ければ `Unsupported`、失敗は `op` が `nvrtcVersion` の `BackendFailure`。
    #[test]
    fn nvrtc_version_gate_maps_the_held_result() {
        assert_eq!(nvrtc_version_gate(NVRTC_13_0), Ok((13, 0)));
        assert_eq!(
            nvrtc_version_gate(NvrtcVersion::LibraryMissing),
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            })
        );
        assert_eq!(
            nvrtc_version_gate(NvrtcVersion::QueryFailed(
                cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR
            )),
            Err(ContractError::BackendFailure {
                op: "nvrtcVersion",
                backend: BACKEND,
                detail: "NVRTC_ERROR_INTERNAL_ERROR".into(),
            })
        );
        assert!(matches!(
            nvrtc_version_gate(NvrtcVersion::QueryPanicked),
            Err(ContractError::BackendFailure {
                op: "nvrtcVersion",
                ..
            })
        ));
    }

    /// NVRTC の版の読み取り: ライブラリが無ければ問い合わせず、失敗と panic は保持する値に写す。
    #[test]
    fn read_nvrtc_version_keeps_failures_without_failing() {
        let called = std::cell::Cell::new(false);
        assert_eq!(
            read_nvrtc_version(false, || {
                called.set(true);
                Ok((13, 0))
            }),
            NvrtcVersion::LibraryMissing
        );
        assert!(!called.get());
        assert_eq!(read_nvrtc_version(true, || Ok((13, 0))), NVRTC_13_0);
        assert_eq!(
            read_nvrtc_version(true, || Err(
                cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR
            )),
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR)
        );
        assert_eq!(
            read_nvrtc_version(true, || panic!("injected")),
            NvrtcVersion::QueryPanicked
        );
    }

    /// driver の版の問合せの失敗と panic は、関数の名前を載せた `DeviceUnavailable`。
    #[test]
    fn driver_version_failure_is_device_unavailable() {
        assert_eq!(read_driver_version(|| Ok::<_, &str>(13000)), Ok(13000));
        match read_driver_version(|| Err::<i32, _>("CUDA_ERROR_UNKNOWN")) {
            Err(ContractError::DeviceUnavailable(msg)) => {
                assert!(msg.starts_with("cuDriverGetVersion: "), "{msg}");
                assert!(msg.contains("CUDA_ERROR_UNKNOWN"), "{msg}");
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert_eq!(
            read_driver_version(|| -> Result<i32, &str> { panic!("injected") }),
            Err(ContractError::DeviceUnavailable(
                "cuDriverGetVersion: driver call panicked".into()
            ))
        );
    }

    /// NVRTC に渡すオプションは `--gpu-architecture` の 1 つだけ（COMP-22）。
    #[test]
    fn compile_options_are_only_the_gpu_architecture() {
        let o = compile_options((12, 1)).ok().unwrap();
        assert_eq!(
            o,
            CompileOptions {
                options: vec!["--gpu-architecture=compute_121".into()],
                ..CompileOptions::default()
            }
        );
        let o = compile_options((8, 6)).ok().unwrap();
        assert_eq!(o.options, vec!["--gpu-architecture=compute_86".to_string()]);
        assert!(matches!(
            compile_options((-1, 0)),
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                ..
            })
        ));
    }

    /// NVRTC のライブラリが読めない環境では、panic せず `Unsupported` を返す。
    /// 読める環境では device に触らず戻る。
    #[test]
    fn absent_nvrtc_library_is_unsupported_without_panicking() {
        if nvrtc_library_present() {
            println!("not-run: NVRTC library is present");
            return;
        }
        let r = compile_cuda_c("extern \"C\" __global__ void k() {}", (8, 6));
        assert!(matches!(
            r,
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Cuda
            })
        ));
    }

    #[test]
    fn nvrtc_failures_map_to_artifact_rejected_or_backend_failure() {
        use cudarc::nvrtc::result::NvrtcError;
        use cudarc::nvrtc::sys::nvrtcResult;
        let compile = CompileError::CompileError {
            nvrtc: NvrtcError(nvrtcResult::NVRTC_ERROR_COMPILATION),
            options: vec![],
            log: std::ffi::CString::new("log").unwrap(),
        };
        assert!(matches!(
            nvrtc_failure(compile),
            ContractError::ArtifactRejected { kind: "cuda-c", .. }
        ));
        for code in [
            nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY,
            nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR,
            nvrtcResult::NVRTC_ERROR_PROGRAM_CREATION_FAILURE,
        ] {
            assert!(matches!(
                nvrtc_failure(CompileError::CreationError(NvrtcError(code))),
                ContractError::BackendFailure {
                    op: "nvrtcCreateProgram",
                    ..
                }
            ));
        }
        for code in [
            nvrtcResult::NVRTC_ERROR_INVALID_PROGRAM,
            nvrtcResult::NVRTC_ERROR_INVALID_OPTION,
            nvrtcResult::NVRTC_ERROR_INVALID_INPUT,
        ] {
            assert!(matches!(
                nvrtc_failure(CompileError::GetPtxError(NvrtcError(code))),
                ContractError::ArtifactRejected { kind: "cuda-c", .. }
            ));
        }
        assert!(matches!(
            artifact_failure("module", "cuModuleLoadData", true, "x"),
            ContractError::ArtifactRejected { kind: "module", .. }
        ));
        assert!(matches!(
            artifact_failure("module", "cuModuleLoadData", false, "x"),
            ContractError::BackendFailure {
                op: "cuModuleLoadData",
                ..
            }
        ));
    }

    /// ドライバのコードは、成果物が原因のものだけ `ArtifactRejected` の側に分類される。
    #[test]
    fn driver_codes_are_classified_by_artifact_cause() {
        use cudarc::driver::sys::CUresult;
        for code in [
            CUresult::CUDA_ERROR_INVALID_PTX,
            CUresult::CUDA_ERROR_INVALID_IMAGE,
            CUresult::CUDA_ERROR_NO_BINARY_FOR_GPU,
            CUresult::CUDA_ERROR_UNSUPPORTED_PTX_VERSION,
            CUresult::CUDA_ERROR_NOT_FOUND,
        ] {
            assert!(driver_error_is_artifact_cause(&DriverError(code)));
        }
        for code in [
            CUresult::CUDA_ERROR_OUT_OF_MEMORY,
            CUresult::CUDA_ERROR_INVALID_CONTEXT,
            CUresult::CUDA_ERROR_ILLEGAL_ADDRESS,
            CUresult::CUDA_ERROR_LAUNCH_FAILED,
        ] {
            assert!(!driver_error_is_artifact_cause(&DriverError(code)));
        }
    }

    #[test]
    fn a_panic_in_the_pipeline_guard_is_backend_failure() {
        let r: Result<(), _> = guard_pipeline_panic(|| panic!("boom"));
        assert!(matches!(
            r,
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                ..
            })
        ));
    }

    /// 入力の分類: `CudaC`・`Ptx` が通り、ほかは `Unsupported` か `ArtifactRejected` になる。
    #[test]
    fn cuda_c_and_ptx_are_accepted_and_other_inputs_are_classified() {
        use fandhe_silicon_core::execution::{MslFloatFunctions, MslMathMode};
        assert_eq!(
            classify_pipeline_input(&PipelineInput::CudaC {
                source: "s",
                entry_point: "e",
            }),
            Ok(AcceptedInput::CudaC {
                source: "s",
                entry_point: "e",
            })
        );
        assert_eq!(
            classify_pipeline_input(&PipelineInput::Ptx {
                source: "p",
                entry_point: "e",
            }),
            Ok(AcceptedInput::Ptx {
                source: "p",
                entry_point: "e",
            })
        );
        assert!(matches!(
            classify_pipeline_input(&PipelineInput::Wgsl {
                source: "w",
                entry_point: "e",
            }),
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Cuda
            })
        ));
        for input in [
            PipelineInput::Msl {
                source: "m",
                entry_point: "e",
            },
            PipelineInput::SpirV {
                words: &[],
                entry_point: "e",
            },
            PipelineInput::Dxil {
                bytes: &[],
                entry_point: "e",
            },
            PipelineInput::MslSpecialized {
                source: "m",
                entry_point: "e",
                function_constants: &[],
            },
            PipelineInput::MslWithOptions {
                source: "m",
                entry_point: "e",
                math_mode: MslMathMode::Fast,
            },
            PipelineInput::MslSpecializedWithOptions {
                source: "m",
                entry_point: "e",
                function_constants: &[],
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Precise,
            },
        ] {
            assert!(matches!(
                classify_pipeline_input(&input),
                Err(ContractError::ArtifactRejected {
                    kind: "unsupported-input",
                    ..
                })
            ));
        }
        // 理由文は variant 名と受け付ける入力だけを含む。
        let Err(ContractError::ArtifactRejected { reason, .. }) =
            classify_pipeline_input(&PipelineInput::Msl {
                source: "m",
                entry_point: "e",
            })
        else {
            panic!("Msl must be rejected");
        };
        assert_eq!(
            reason,
            "pipeline input Msl is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx"
        );
        let Err(ContractError::ArtifactRejected { reason, .. }) =
            classify_pipeline_input(&PipelineInput::MslSpecializedWithOptions {
                source: "m",
                entry_point: "e",
                function_constants: &[],
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Precise,
            })
        else {
            panic!("MslSpecializedWithOptions must be rejected");
        };
        assert_eq!(
            reason,
            "pipeline input MslSpecializedWithOptions is Metal-only and is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx"
        );
    }

    /// `slots` の重複は `InvalidArgument`（BIND-3）。
    #[test]
    fn duplicate_slots_are_invalid_argument() {
        assert!(check_unique_slots(&[]).is_ok());
        assert!(check_unique_slots(&[0, 1, 4]).is_ok());
        assert!(matches!(
            check_unique_slots(&[0, 1, 0]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn nul_bytes_are_rejected_before_compilation() {
        assert!(check_no_nul("a", "b").is_ok());
        assert!(matches!(
            check_no_nul("a\0", "b"),
            Err(ContractError::ArtifactRejected { kind: "cuda-c", .. })
        ));
        assert!(matches!(
            check_no_nul("a", "b\0"),
            Err(ContractError::ArtifactRejected {
                kind: "function",
                ..
            })
        ));
    }

    #[cfg(feature = "ext-interop")]
    #[test]
    fn uuid_bytes_keep_every_bit() {
        let bytes: [u8; 16] =
            std::array::from_fn(|i| (i as u8).wrapping_mul(17).wrapping_add(0x80));
        let raw = bytes.map(|b| std::ffi::c_char::from_ne_bytes([b]));
        assert_eq!(uuid_bytes(raw), bytes);
    }

    #[cfg(feature = "ext-interop")]
    #[test]
    fn uuid_read_maps_to_an_id_without_driver_uuid_or_to_device_unavailable() {
        let ok =
            read_physical_gpu_id(|| Ok::<_, &str>([std::ffi::c_char::from_ne_bytes([0xff]); 16]))
                .expect("uuid read succeeds");
        assert_eq!(ok.device_uuid, [0xff; 16]);
        assert!(ok.driver_uuid.is_none());
        assert!(matches!(
            read_physical_gpu_id(|| Err::<[std::ffi::c_char; 16], _>("injected")),
            Err(ContractError::DeviceUnavailable(_))
        ));
    }

    /// 試験の中だけの能力の問合せ。`query` の回数を数え、値は CUDA の表から引く。
    struct CountingCaps {
        snap: CapabilitySnapshot,
        queries: std::cell::Cell<usize>,
    }

    impl CountingCaps {
        fn new(cc: (i32, i32), map: Option<bool>) -> Self {
            Self {
                snap: snapshot(cc, map),
                queries: std::cell::Cell::new(0),
            }
        }
    }

    impl Capabilities for CountingCaps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.queries.set(self.queries.get() + 1);
            cuda_capability_of(&self.snap, feature).level
        }

        fn limits(&self) -> &LimitsTable {
            static LIMITS: LimitsTable = LimitsTable {
                max_buffer_bytes: 1,
                max_dispatch_dims: [1, 1, 1],
                max_texture_size: 0,
            };
            &LIMITS
        }

        fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
            cuda_capability_of(&self.snap, feature)
        }
    }

    fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    fn cuda_c() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: "",
            entry_point: "k",
        }
    }

    fn msl() -> PipelineInput<'static> {
        PipelineInput::Msl {
            source: "",
            entry_point: "k",
        }
    }

    /// 受け付けは、宣言の誤り、入力の分類、`slots` の重複、能力の順に照らし、問合せは能力の段でだけ呼ぶ。
    #[test]
    fn pipeline_request_checks_declarations_input_slots_then_capability() {
        let short = req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1);
        let dup = BindingLayout::new(vec![3, 3]);
        let uniq = BindingLayout::new(vec![0, 1]);

        let caps = CountingCaps::new((9, 0), Some(true));
        let bad = req(FEATURE_SHADER_F16, CapabilityLevel::S0);
        assert_eq!(
            accept_pipeline_request(&caps, &msl(), &dup, &[bad, short]).err(),
            Some(ContractError::InvalidArgument(format!(
                "declared requirement level must be S1 to S6: feature={}",
                FEATURE_SHADER_F16.0
            )))
        );
        assert_eq!(caps.queries.get(), 0);

        assert!(matches!(
            accept_pipeline_request(&caps, &msl(), &uniq, &[short]),
            Err(ContractError::ArtifactRejected { .. })
        ));
        assert!(matches!(
            accept_pipeline_request(&caps, &msl(), &dup, &[short]),
            Err(ContractError::ArtifactRejected { .. })
        ));
        assert_eq!(
            accept_pipeline_request(&caps, &cuda_c(), &dup, &[short]).err(),
            Some(ContractError::InvalidArgument(
                "duplicate slot in binding layout: 3".to_string()
            ))
        );
        assert_eq!(caps.queries.get(), 0);
        assert_eq!(
            accept_pipeline_request(&caps, &cuda_c(), &uniq, &[short]).err(),
            Some(ContractError::CapabilityInsufficient {
                feature: FEATURE_EXPERIMENTAL_MESH_SHADER,
                required: CapabilityLevel::S1,
                actual: CapabilityLevel::Unsupported,
            })
        );
        assert_eq!(caps.queries.get(), 1);

        let before = caps.queries.get();
        let (_, merged) = accept_pipeline_request(&caps, &cuda_c(), &uniq, &[]).expect("empty");
        assert!(merged.is_empty());
        assert_eq!(caps.queries.get(), before);
    }

    /// 資料を根拠にする `FEATURE_IMMEDIATES` の行は、7.5 以上で `S1` の要求を満たし、`S2` の要求には実際の段階 `S1` の不足になる（TASK-146）。
    #[test]
    fn pipeline_request_accepts_s1_but_not_s2_from_the_vendor_table() {
        let uniq = BindingLayout::new(vec![0]);
        let shortage = |cc: (i32, i32), required: CapabilityLevel| {
            let caps = CountingCaps::new(cc, Some(true));
            accept_pipeline_request(
                &caps,
                &cuda_c(),
                &uniq,
                &[req(FEATURE_IMMEDIATES, required)],
            )
            .err()
        };
        let insufficient = |required, actual| {
            Some(ContractError::CapabilityInsufficient {
                feature: FEATURE_IMMEDIATES,
                required,
                actual,
            })
        };
        assert_eq!(shortage((7, 5), CapabilityLevel::S1), None);
        assert_eq!(
            shortage((7, 5), CapabilityLevel::S2),
            insufficient(CapabilityLevel::S2, CapabilityLevel::S1)
        );
        assert_eq!(
            shortage((7, 4), CapabilityLevel::S1),
            insufficient(CapabilityLevel::S1, CapabilityLevel::Unsupported)
        );
    }

    /// 不足は CUDA の表の値で名指しされ、最初の 1 件だけで止まり、通ればまとめた列を返す。
    #[test]
    fn pipeline_request_names_the_cuda_table_values() {
        let uniq = BindingLayout::new(vec![0]);
        let shortage = |cc: (i32, i32), map: Option<bool>, r: Requirement| {
            let caps = CountingCaps::new(cc, map);
            let e = accept_pipeline_request(&caps, &cuda_c(), &uniq, &[r]).err();
            (e, caps.queries.get())
        };
        let insufficient = |feature, required, actual| {
            Some(ContractError::CapabilityInsufficient {
                feature,
                required,
                actual,
            })
        };

        assert_eq!(
            shortage(
                (7, 4),
                Some(true),
                req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S2)
            )
            .0,
            insufficient(
                FEATURE_SHADER_FLOAT32_ATOMIC,
                CapabilityLevel::S2,
                CapabilityLevel::Unsupported
            )
        );
        assert_eq!(
            shortage(
                (12, 1),
                Some(true),
                req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S3)
            )
            .0,
            insufficient(
                FEATURE_SHADER_FLOAT32_ATOMIC,
                CapabilityLevel::S3,
                CapabilityLevel::S2
            )
        );
        assert_eq!(
            shortage(
                (9, 0),
                None,
                req(FEATURE_MAPPABLE_PRIMARY_BUFFERS, CapabilityLevel::S2)
            )
            .0,
            insufficient(
                FEATURE_MAPPABLE_PRIMARY_BUFFERS,
                CapabilityLevel::S2,
                CapabilityLevel::S0
            )
        );
        assert_eq!(
            shortage(
                (9, 0),
                Some(true),
                req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1)
            )
            .0,
            insufficient(
                FEATURE_EXPERIMENTAL_MESH_SHADER,
                CapabilityLevel::S1,
                CapabilityLevel::Unsupported
            )
        );

        let caps = CountingCaps::new((9, 0), Some(true));
        let first = req(FEATURE_SHADER_F16, CapabilityLevel::S2);
        let second = req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1);
        let third = req(FEATURE_SUBGROUP, CapabilityLevel::S2);
        assert_eq!(
            accept_pipeline_request(&caps, &cuda_c(), &uniq, &[first, second, third]).err(),
            Some(ContractError::CapabilityInsufficient {
                feature: FEATURE_EXPERIMENTAL_MESH_SHADER,
                required: CapabilityLevel::S1,
                actual: CapabilityLevel::Unsupported,
            })
        );
        assert_eq!(caps.queries.get(), 2);

        let caps = CountingCaps::new((9, 0), Some(true));
        let low = req(FEATURE_SHADER_F16, CapabilityLevel::S1);
        let high = req(FEATURE_SHADER_F16, CapabilityLevel::S2);
        let (_, merged) =
            accept_pipeline_request(&caps, &cuda_c(), &uniq, &[low, high]).expect("accepted");
        assert_eq!(merged, vec![high]);
    }

    #[test]
    fn readback_marks_count_nested_readers_and_clear_on_drop() {
        let marks = Mutex::new(ReadbackMarks::default());
        let first = ReadbackMark::new(&marks, 7);
        let second = ReadbackMark::new(&marks, 7);
        assert_eq!(marks.lock().unwrap().counts.get(&7), Some(&2));
        drop(first);
        assert_eq!(marks.lock().unwrap().counts.get(&7), Some(&1));
        drop(second);
        assert!(marks.lock().unwrap().counts.is_empty());
        // 印の無い識別子を外しても何も起きない。
        marks.lock().unwrap().leave(7);
        assert!(marks.lock().unwrap().counts.is_empty());
    }

    #[test]
    fn readback_marks_report_only_marked_ids() {
        let marks = Mutex::new(ReadbackMarks::default());
        assert_eq!(marks.lock().unwrap().first_marked(&[1, 2, 3]), None);
        let _mark = ReadbackMark::new(&marks, 2);
        assert_eq!(marks.lock().unwrap().first_marked(&[1, 2, 3]), Some(2));
        assert_eq!(marks.lock().unwrap().first_marked(&[1, 3]), None);
        assert_eq!(marks.lock().unwrap().first_marked(&[]), None);
    }
}
/// probe の登録の表と `S3` を返す規則の、device に触れない試験。
#[cfg(test)]
mod probe_rule_tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;

    fn snapshot(cc: (i32, i32), map: Option<bool>) -> CapabilitySnapshot {
        CapabilitySnapshot {
            compute_capability: cc,
            can_map_host_memory: map,
        }
    }

    const COMPUTE_CAPABILITIES: [(i32, i32); 5] = [(1, 0), (7, 4), (7, 5), (9, 0), (12, 1)];

    fn probe_keys() -> Vec<FeatureId> {
        CUDA_PROBE_TABLE.iter().map(|r| r.feature).collect()
    }

    fn all_passed() -> CudaProbeSnapshot {
        CudaProbeSnapshot::from_passed([true; CUDA_PROBE_TABLE.len()])
    }

    fn none_passed() -> CudaProbeSnapshot {
        CudaProbeSnapshot::from_passed([false; CUDA_PROBE_TABLE.len()])
    }

    /// device の問合せの本体が probe の規則に従い、保った値を読むだけであること。
    #[test]
    fn device_query_bodies_follow_the_probe_rule() {
        let none = CudaProbeSnapshot::from_passed([false; CUDA_PROBE_TABLE.len()]);
        let all = CudaProbeSnapshot::from_passed([true; CUDA_PROBE_TABLE.len()]);
        let probes = [None, Some(&none), Some(&all)];
        let mut keys = FEATURE_QUERY_KEYS.to_vec();
        keys.push(fandhe_silicon_core::capability::API_DEVICE_CREATE_TEXTURE);
        for cc in COMPUTE_CAPABILITIES {
            let snap = snapshot(cc, Some(true));
            for probe in probes {
                for &key in &keys {
                    let full = cuda_capability_with_probe(&snap, probe, key);
                    assert_eq!(cuda_query_level(&snap, probe, key), full.level);
                }
            }
        }
        let snap = snapshot((9, 0), Some(true));
        for key in probe_keys() {
            assert_eq!(
                cuda_query_level(&snap, Some(&all), key),
                CapabilityLevel::S3
            );
            assert_eq!(
                cuda_capability_with_probe(&snap, Some(&all), key),
                CUDA_PROBE_PASSED_QUERY
            );
            assert_eq!(cuda_query_level(&snap, None, key), CapabilityLevel::S2);
        }
    }

    /// 登録の表は 3 行で、鍵は重ならず、鍵の一覧にあり、能力の表で `MinComputeCapability` の行を持つ。
    #[test]
    fn the_probe_table_has_three_distinct_listed_keys_with_threshold_rows() {
        let keys = probe_keys();
        assert_eq!(
            keys,
            vec![
                FEATURE_SHADER_FLOAT32_ATOMIC,
                FEATURE_SUBGROUP,
                FEATURE_SUBGROUP_BARRIER
            ]
        );
        let distinct: BTreeSet<&str> = keys.iter().map(|k| k.0).collect();
        assert_eq!(distinct.len(), keys.len());
        for key in keys {
            assert!(FEATURE_QUERY_KEYS.contains(&key), "{key:?}");
            let row = fandhe_silicon_core::capability_table::find_row(&CUDA_FEATURE_TABLE, key)
                .expect("row in the capability table");
            assert!(
                matches!(row.rule, CudaRule::MinComputeCapability { .. }),
                "{key:?}"
            );
        }
    }

    /// ソースは入口名・`extern "C"`・`__global__` を持ち、`#include` を持たず、その機能の構文を使う。
    #[test]
    fn the_probe_sources_name_their_entry_and_use_the_feature_syntax() {
        let syntax: [&[&str]; 3] = [
            &["atomicAdd"],
            &["__shfl_sync", "__ballot_sync"],
            &["__syncwarp"],
        ];
        let mut entries = BTreeSet::new();
        for (row, needles) in CUDA_PROBE_TABLE.iter().zip(syntax) {
            assert!(row.source.contains(row.entry), "{}", row.entry);
            assert!(row.source.contains("extern \"C\""), "{}", row.entry);
            assert!(row.source.contains("__global__"), "{}", row.entry);
            assert!(!row.source.contains("#include"), "{}", row.entry);
            for needle in needles {
                assert!(row.source.contains(needle), "{} {needle}", row.entry);
            }
            assert!(entries.insert(row.entry), "{}", row.entry);
        }
    }

    /// compute capability・probe の 3 通り・登録の 3 鍵の組で、重ねた値が期待の表のとおりになる。
    #[test]
    fn the_rule_returns_s3_only_for_a_passed_row_on_an_s2_base() {
        let probes: [(&str, Option<CudaProbeSnapshot>); 3] = [
            ("none", None),
            ("failed", Some(none_passed())),
            ("passed", Some(all_passed())),
        ];
        for cc in COMPUTE_CAPABILITIES {
            let snap = snapshot(cc, Some(true));
            let supported = cc >= MIN_COMPUTE_CAPABILITY;
            for (name, probe) in &probes {
                for key in probe_keys() {
                    let got = cuda_capability_with_probe(&snap, probe.as_ref(), key);
                    let expected = if !supported {
                        runtime_decided(false)
                    } else if *name == "passed" {
                        CUDA_PROBE_PASSED_QUERY
                    } else {
                        runtime_decided(true)
                    };
                    assert_eq!(got, expected, "{cc:?} {name} {key:?}");
                }
            }
        }
    }

    /// 1 行だけ通らなかった結果では、その鍵だけが `S2`・`RuntimeApi` のままで、ほかの 2 鍵は `S3`。
    #[test]
    fn a_single_failed_row_keeps_only_its_key_at_s2() {
        let snap = snapshot((9, 0), Some(true));
        let keys = probe_keys();
        for failed in 0..keys.len() {
            let mut passed = [true; CUDA_PROBE_TABLE.len()];
            passed[failed] = false;
            let probe = CudaProbeSnapshot::from_passed(passed);
            for (i, &key) in keys.iter().enumerate() {
                let got = cuda_capability_with_probe(&snap, Some(&probe), key);
                let expected = if i == failed {
                    runtime_decided(true)
                } else {
                    CUDA_PROBE_PASSED_QUERY
                };
                assert_eq!(got, expected, "{failed} {key:?}");
            }
        }
    }

    /// 登録の無い鍵は、全行が通っていても `cuda_capability_of` の値のまま。
    #[test]
    fn unregistered_keys_keep_the_table_value() {
        let probe = all_passed();
        let registered = probe_keys();
        for cc in COMPUTE_CAPABILITIES {
            for map in [None, Some(false), Some(true)] {
                let snap = snapshot(cc, map);
                for &key in FEATURE_QUERY_KEYS {
                    if registered.contains(&key) {
                        continue;
                    }
                    assert!(!probe.passed(key), "{key:?}");
                    assert_eq!(
                        cuda_capability_with_probe(&snap, Some(&probe), key),
                        cuda_capability_of(&snap, key),
                        "{cc:?} {map:?} {key:?}"
                    );
                }
            }
        }
    }

    /// 表の戻りが `S2` でない値は、通った行でも上書きしない。
    #[test]
    fn the_rule_does_not_override_a_non_s2_base() {
        let probe = all_passed();
        for base in [
            CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
            CapabilityQuery {
                level: CapabilityLevel::S1,
                unsupported_reason: None,
                evidence: Some(CapabilityEvidence::StaticVendorTable),
            },
            runtime_decided(false),
        ] {
            assert_eq!(cuda_probe_apply(base, Some(&probe), FEATURE_SUBGROUP), base);
        }
    }

    /// 重ねた値は core の共通の規則を通る。
    #[cfg(feature = "test-support")]
    #[test]
    fn the_probed_values_pass_the_common_rules() {
        use fandhe_silicon_core::capability_rule::check_query;

        for cc in COMPUTE_CAPABILITIES {
            let snap = snapshot(cc, Some(true));
            for probe in [None, Some(none_passed()), Some(all_passed())] {
                for &key in FEATURE_QUERY_KEYS {
                    let q = cuda_capability_with_probe(&snap, probe.as_ref(), key);
                    assert_eq!(check_query(key, q), Ok(()), "{cc:?} {key:?}");
                }
            }
        }
    }

    /// NVRTC の版の照らしが通らないときは、行を試さずに `None`。
    #[test]
    fn capture_does_not_probe_without_a_usable_nvrtc() {
        let snap = snapshot((9, 0), Some(true));
        for nvrtc in [
            NvrtcVersion::LibraryMissing,
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR),
            NvrtcVersion::QueryPanicked,
        ] {
            let mut calls = 0;
            let got = capture_cuda_probe(&snap, nvrtc, |_, _| {
                calls += 1;
                true
            });
            assert_eq!(got, None, "{nvrtc:?}");
            assert_eq!(calls, 0, "{nvrtc:?}");
        }
    }

    /// 表の戻りが `S2` の device では、行を表の順に 1 回ずつ試し、結果を行ごとに入れる。
    #[test]
    fn capture_tries_each_row_in_table_order_on_an_s2_device() {
        let nvrtc = NvrtcVersion::Known {
            major: 12,
            minor: 0,
        };
        let snap = snapshot((7, 5), Some(true));
        let mut seen = Vec::new();
        let got = capture_cuda_probe(&snap, nvrtc, |row, cc| {
            seen.push((row.feature, cc));
            true
        });
        assert_eq!(got, Some(all_passed()));
        let expected: Vec<_> = probe_keys().into_iter().map(|k| (k, (7, 5))).collect();
        assert_eq!(seen, expected);

        for (failed, failed_row) in CUDA_PROBE_TABLE.iter().enumerate() {
            let got = capture_cuda_probe(&snap, nvrtc, |row, _| row.feature != failed_row.feature)
                .expect("probe ran");
            for (i, row) in CUDA_PROBE_TABLE.iter().enumerate() {
                assert_eq!(got.passed(row.feature), i != failed, "{failed} {i}");
            }
        }
    }

    /// 表の戻りが `S2` でない device では、行を試さず、全行が通らなかったことになる。
    #[test]
    fn capture_skips_every_row_below_the_compute_capability_threshold() {
        let nvrtc = NvrtcVersion::Known {
            major: 12,
            minor: 0,
        };
        let snap = snapshot((7, 4), Some(true));
        let mut calls = 0;
        let got = capture_cuda_probe(&snap, nvrtc, |_, _| {
            calls += 1;
            true
        });
        assert_eq!(got, Some(none_passed()));
        assert_eq!(calls, 0);
    }
}
/// request の中の probe の値と呼び出しの数を、CUDA の device で確かめる試験。device の無い環境では流さない。
#[cfg(test)]
mod probe_device_tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;
    use std::time::Instant;

    /// 入口を 1 つ持つ小さなカーネル。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

    /// probe が通らないときの 3 機能の値。
    const RUNTIME_API_S2: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn device() -> CudaDevice {
        open_device(request()).expect("CUDA device")
    }

    fn device_without_probe(version: NvrtcVersion) -> CudaDevice {
        open_device_with(request(), || version).expect("CUDA device")
    }

    fn probe_keys() -> Vec<FeatureId> {
        CUDA_PROBE_TABLE.iter().map(|r| r.feature).collect()
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    /// NVRTC の版の照らしが通らない device では probe を試さず、3 機能が表の値のままである。
    // DEV-91
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_device_without_a_usable_nvrtc_keeps_the_probe_keys_at_s2() {
        let versions = [
            NvrtcVersion::LibraryMissing,
            NvrtcVersion::QueryFailed(cudarc::nvrtc::sys::nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR),
            NvrtcVersion::QueryPanicked,
        ];
        for version in versions {
            let d = device_without_probe(version);
            assert!(d.compute_capability >= (7, 5));
            assert_eq!(d.probe, None, "{version:?}");
            for key in probe_keys() {
                assert_eq!(d.query_ex(key), RUNTIME_API_S2, "{version:?} {key:?}");
                assert_eq!(d.query(key), CapabilityLevel::S2, "{version:?} {key:?}");
            }
            assert_eq!(d.probe_compile_calls.load(Ordering::SeqCst), 0);
        }
    }

    /// 1 行だけ通らない結果では、その鍵だけが表の値のままで、ほかの 2 鍵は `S3` である。
    // DEV-91
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_single_failed_probe_row_keeps_only_its_key_at_s2() {
        let mut d = device_without_probe(NvrtcVersion::LibraryMissing);
        assert!(d.compute_capability >= (7, 5));
        for failed in 0..CUDA_PROBE_TABLE.len() {
            let mut passed = [true; CUDA_PROBE_TABLE.len()];
            passed[failed] = false;
            d.probe = Some(CudaProbeSnapshot::from_passed(passed));
            for (i, row) in CUDA_PROBE_TABLE.iter().enumerate() {
                let (query, level) = if i == failed {
                    (RUNTIME_API_S2, CapabilityLevel::S2)
                } else {
                    (CUDA_PROBE_PASSED_QUERY, CapabilityLevel::S3)
                };
                assert_eq!(d.query_ex(row.feature), query, "{failed} {i}");
                assert_eq!(d.query(row.feature), level, "{failed} {i}");
            }
        }
    }

    /// request は表の行ごとに 1 回ずつ試し、`query`・`query_ex` は試し直さない。
    // DEV-91
    #[test]
    #[ignore = "requires a CUDA device"]
    fn request_probes_each_row_once_and_queries_do_not_probe_again() {
        let d = device();
        let counts = |d: &CudaDevice| {
            (
                d.probe_compile_calls.load(Ordering::SeqCst),
                d.nvrtc_calls.load(Ordering::SeqCst),
                d.pipeline_driver_calls.load(Ordering::SeqCst),
            )
        };
        assert_eq!(counts(&d), (3, 0, 0));
        for _ in 0..3 {
            for &key in FEATURE_QUERY_KEYS {
                let _ = d.query(key);
                let _ = d.query_ex(key);
            }
        }
        assert_eq!(counts(&d), (3, 0, 0));
    }

    /// probe は `create_pipeline` の NVRTC の呼び出しの数え方を変えない。
    // DEV-91
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_probe_leaves_the_create_pipeline_counts_alone() {
        let d = device();
        d.create_pipeline(
            PipelineInput::CudaC {
                source: COUNT,
                entry_point: "count",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("create_pipeline");
        assert_eq!(d.nvrtc_calls.load(Ordering::SeqCst), 1);
        assert_eq!(d.probe_compile_calls.load(Ordering::SeqCst), 3);
        assert_eq!(table_len(&d), 1);
    }

    /// request の経過時間と 3 機能の値を 1 行ずつ出す。しきい値は置かない。
    // DEV-91
    #[test]
    #[ignore = "requires a CUDA device"]
    fn request_time_and_probe_key_values_are_printed() {
        let start = Instant::now();
        let d = device();
        let elapsed = start.elapsed();
        println!(
            "request: elapsed_ms={} probe_compile_calls={}",
            elapsed.as_millis(),
            d.probe_compile_calls.load(Ordering::SeqCst)
        );
        for key in probe_keys() {
            let q = d.query_ex(key);
            println!(
                "query: feature={} level={:?} reason={:?} evidence={:?}",
                key.0, q.level, q.unsupported_reason, q.evidence
            );
        }
    }
}
/// CUDA の device に触る試験。device の無い環境では流さない。
#[cfg(test)]
mod device_tests {
    use super::*;

    /// 要素に 1 を足す小さなカーネル。
    const ADD_ONE: &str = "extern \"C\" __global__ void add_one(float* out, const float* inp, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] + 1.0f; } }";

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn add_one(entry_point: &str) -> PipelineInput<'_> {
        PipelineInput::CudaC {
            source: ADD_ONE,
            entry_point,
        }
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    /// ロスト通知が panic しても、登録済みの完了 callback は全部 `Lost` で呼ばれ、panic は呼び出し側へ届く。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_panicking_lost_callback_still_delivers_lost_to_completion_callbacks() {
        let d = device();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let generation = d.current_generation();
        {
            let mut table = d.lock_submissions();
            for sequence in 1..=2_u64 {
                let seen = Arc::clone(&seen);
                table.callbacks.push((
                    sequence,
                    generation,
                    Box::new(move |state| seen.lock().unwrap().push(state)),
                ));
            }
        }
        d.set_lost_callback(Box::new(|_| panic!("lost callback panic")));

        let caught = catch_unwind(AssertUnwindSafe(|| {
            d.simulate_device_lost(DeviceLostReason::Unknown)
        }));
        assert!(caught.is_err());
        assert_eq!(
            *seen.lock().unwrap(),
            vec![CompletionState::Lost, CompletionState::Lost]
        );
        assert!(d.simulate_device_lost(DeviceLostReason::Destroyed).is_ok());
    }

    /// CUDA C のカーネルから、この device のパイプラインが作られる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_c_kernel_creates_a_pipeline_of_this_device() {
        let d = device();
        let p = d
            .create_pipeline(add_one("add_one"), &BindingLayout::new(vec![0, 1, 2]))
            .expect("pipeline");
        assert_eq!(p.__backend_device_id(), d.id);
    }

    /// 同じ device で 2 回作ると、識別子が異なる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn two_pipelines_on_one_device_get_distinct_ids() {
        let d = device();
        let layout = BindingLayout::new(vec![0, 1, 2]);
        let a = d.create_pipeline(add_one("add_one"), &layout).expect("a");
        let b = d.create_pipeline(add_one("add_one"), &layout).expect("b");
        assert_ne!(a.__backend_id(), b.__backend_id());
    }

    /// `slots` がカーネルの引数と合わなくても作られる（COMP-25）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn slots_that_differ_from_the_kernel_arguments_still_create_a_pipeline() {
        let d = device();
        assert!(
            d.create_pipeline(add_one("add_one"), &BindingLayout::new(vec![]))
                .is_ok()
        );
        assert!(
            d.create_pipeline(add_one("add_one"), &BindingLayout::new(vec![0, 1, 2, 3, 9]))
                .is_ok()
        );
    }

    /// 表は渡した `layout` の写しを持つ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_pipeline_table_keeps_a_copy_of_the_layout() {
        let d = device();
        let h = d
            .create_pipeline(add_one("add_one"), &BindingLayout::new(vec![4, 5]))
            .expect("pipeline");
        let pipelines = d
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = pipelines.map.get(&h.__backend_id()).expect("entry");
        assert_eq!(entry._layout, BindingLayout::new(vec![4, 5]));
    }

    /// 重複した `slots` は `InvalidArgument` で、表の件数は増えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn duplicate_slots_are_invalid_argument_and_add_no_pipeline() {
        let d = device();
        d.create_pipeline(add_one("add_one"), &BindingLayout::new(vec![0]))
            .expect("pipeline");
        let before = table_len(&d);
        let r = d.create_pipeline(add_one("add_one"), &BindingLayout::new(vec![0, 0]));
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
        assert_eq!(table_len(&d), before);
    }

    /// コンパイルできないソースは `ArtifactRejected { kind: "cuda-c" }`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn uncompilable_source_is_artifact_rejected_cuda_c() {
        let d = device();
        let r = d.create_pipeline(
            PipelineInput::CudaC {
                source: "this is not CUDA C",
                entry_point: "k",
            },
            &BindingLayout::new(vec![0]),
        );
        assert!(matches!(
            r,
            Err(ContractError::ArtifactRejected { kind: "cuda-c", .. })
        ));
    }

    /// 無い入口名は `ArtifactRejected { kind: "function" }`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn missing_entry_point_is_artifact_rejected_function() {
        let d = device();
        let r = d.create_pipeline(add_one("absent"), &BindingLayout::new(vec![0]));
        assert!(matches!(
            r,
            Err(ContractError::ArtifactRejected {
                kind: "function",
                ..
            })
        ));
    }

    /// WGSL は `Unsupported`、MSL は `ArtifactRejected { kind: "unsupported-input" }`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn wgsl_is_unsupported_and_msl_is_unsupported_input() {
        let d = device();
        let layout = BindingLayout::new(vec![0]);
        let wgsl = d.create_pipeline(
            PipelineInput::Wgsl {
                source: "@compute @workgroup_size(1) fn k() {}",
                entry_point: "k",
            },
            &layout,
        );
        assert!(matches!(
            wgsl,
            Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Cuda,
                ..
            })
        ));
        let msl = d.create_pipeline(
            PipelineInput::Msl {
                source: "kernel void k() {}",
                entry_point: "k",
            },
            &layout,
        );
        assert!(matches!(
            msl,
            Err(ContractError::ArtifactRejected {
                kind: "unsupported-input",
                ..
            })
        ));
    }

    /// device は読み取った compute capability を持つ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn compute_capability_is_read_from_the_device() {
        let d = device();
        assert_ne!(d.compute_capability, (0, 0));
        println!(
            "compute_capability={}.{}",
            d.compute_capability.0, d.compute_capability.1
        );
    }

    /// 記録先を作って捨てても、開いている数は戻り、投入は 0 回のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dropping_an_encoder_closes_it_and_submits_nothing() {
        let d = device();
        let encoder = d.create_encoder();
        assert_eq!(d.test_open_encoder_count(), 1);
        drop(encoder);
        assert_eq!(d.test_open_encoder_count(), 0);
        assert_eq!(d.test_submitted_count(), 0);
    }

    /// 拒まれた投入は、投入の回数も開いている記録先の数も変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn rejected_submissions_do_not_change_the_submitted_count() {
        let d = device();
        let other = device();
        assert!(matches!(
            d.submit(other.create_encoder(), &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            d.submit(
                d.create_encoder(),
                &[ImportedSemaphoreHandle::__backend_new(1)]
            ),
            Err(ContractError::Unsupported { .. })
        ));
        assert_eq!(d.test_submitted_count(), 0);
        assert_eq!(d.test_open_encoder_count(), 0);
        assert_eq!(other.test_open_encoder_count(), 0);
    }

    /// 模擬のロストを device で起こす試験（TASK-2934）。
    #[cfg(feature = "fault-injection")]
    mod lost {
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};

        /// 理由ごとに、コールバックは 1 回だけ呼ばれ、世代は 1 回だけ進む。2 回目のロストは何も変えない。
        #[test]
        #[ignore = "requires a CUDA device"]
        fn each_reason_reaches_the_callback_once_and_the_generation_moves_once() {
            for reason in [
                DeviceLostReason::Destroyed,
                DeviceLostReason::Unknown,
                DeviceLostReason::ValidationError("v".into()),
            ] {
                let d = device();
                let seen = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(r)));
                let before = d.generation();
                inject(d.fault_hooks(), HookFault::DeviceLost(reason.clone())).expect("first loss");
                let after = d.generation();
                assert!(after > before);
                assert!(d.lost.is_lost());
                assert_eq!(*seen.lock().unwrap(), vec![reason]);

                inject(
                    d.fault_hooks(),
                    HookFault::DeviceLost(DeviceLostReason::Unknown),
                )
                .expect("second loss");
                assert_eq!(d.generation(), after);
                assert_eq!(seen.lock().unwrap().len(), 1);
            }
        }

        /// ロストの前のハンドルは使えないが、`free` で表から 1 回だけ外れ、写しの `free` は何も変えない。
        #[test]
        #[ignore = "requires a CUDA device"]
        fn a_handle_from_before_the_loss_can_still_be_freed_once() {
            let d = device();
            let h = d.allocate(64, BufferUsage::UPLOAD).expect("allocate");
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            assert_eq!(
                d.upload(&h, 0, &[1]),
                Err(ContractError::DeviceLost {
                    generation: d.generation()
                })
            );
            assert_eq!(d.lock().map.len(), 1);

            let again = BufferHandle::__backend_new(
                h.__backend_generation(),
                h.__backend_id(),
                h.__backend_device_id(),
                64,
                BufferUsage::empty(),
            );
            d.free(h);
            assert_eq!(d.lock().map.len(), 0);
            d.free(again);
            assert_eq!(d.lock().map.len(), 0);
        }

        /// ロストの前の印は、`poll` で `Lost` になり、`on_complete` は `Lost` を 1 回渡す。
        #[test]
        #[ignore = "requires a CUDA device"]
        fn a_token_from_before_the_loss_polls_and_completes_as_lost() {
            let d = device();
            let token = d.submit(d.create_encoder(), &[]).expect("submit");
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            assert_eq!(d.poll(token), CompletionState::Lost);
            let seen = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&seen);
            d.on_complete(token, Box::new(move |s| sink.lock().unwrap().push(s)));
            assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Lost]);
        }
    }
}

/// CUDA の device に触る、バッファの再利用とゼロ化の試験。device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod pool_device_tests {
    use super::*;

    /// 読み書きの両方を許す用途。確保の用途に `UPLOAD` と `DOWNLOAD` が要る試験で使う。
    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 全バイトを読み、0 以外のバイトの数を返す。
    fn nonzero_bytes(d: &CudaDevice, h: &BufferHandle, len: u64) -> usize {
        d.download_blocking(h, 0, len)
            .expect("download")
            .iter()
            .filter(|b| **b != 0)
            .count()
    }

    /// 新しい device の確保は、直後に全バイトが 0 で読める（MEM-2）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_fresh_allocation_reads_back_all_zero() {
        let d = device();
        for len in [1u64, 4096, 4097, 65_536, 1024 * 1024] {
            let h = d.allocate(len, rw()).expect("allocate");
            assert_eq!(nonzero_bytes(&d, &h, len), 0, "len={len}");
        }
        assert_eq!(d.test_pool_reuse_count(), 0);
    }

    /// 確保・upload・download_blocking の往復で同じ列が読める（MEM-1）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn allocate_upload_and_download_blocking_round_trip() {
        let d = device();
        let max = d.limits().max_buffer_bytes;
        for len in [1u64, 4097, 1024 * 1024, 16 * 1024 * 1024] {
            if len > max {
                println!("not-run: len={len} exceeds max_buffer_bytes={max}");
                continue;
            }
            let h = d.allocate(len, rw()).expect("allocate");
            let src: Vec<u8> = (0..len)
                .map(|i| u8::try_from(i % 251).unwrap_or(0) + 1)
                .collect();
            d.upload(&h, 0, &src).expect("upload");
            assert_eq!(d.download_blocking(&h, 0, len).expect("download"), src);
        }
    }

    /// 1,000 回の upload・free・allocate のくり返しで、確保した内容は毎回全バイト 0（MEM-17）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn reused_buffers_never_expose_previous_contents_over_1000_rounds() {
        let d = device();
        let len = 4097u64;
        let mut h = d.allocate(len, rw()).expect("allocate");
        for round in 0..1000u32 {
            let fill = u8::try_from(round % 255).unwrap_or(0) + 1;
            d.upload(&h, 0, &vec![fill; 4097]).expect("upload");
            d.free(h);
            h = d.allocate(len, rw()).expect("allocate");
            assert_eq!(nonzero_bytes(&d, &h, len), 0, "round={round}");
        }
        let n = d.test_pool_reuse_count();
        let m = d.test_pool_slot_match_count();
        println!("pool_reuse_count={n} pool_slot_match_count={m}");
        assert!(n >= 1);
    }

    /// 用途が違う確保は再利用せず、同じ用途の確保だけが同じ slot を取り出す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_different_usage_is_not_reused() {
        let d = device();
        let len = 4096u64;
        let a = d.allocate(len, rw()).expect("allocate");
        let slot_a = d.test_slot_of(&a).expect("slot");
        d.free(a);
        d.stream.synchronize().expect("synchronize");
        let reused_before = d.test_pool_reuse_count();
        let b = d
            .allocate(len, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
            .expect("allocate");
        assert_eq!(d.test_pool_reuse_count(), reused_before);
        assert_eq!(b.usage(), BufferUsage::UPLOAD | BufferUsage::DOWNLOAD);
        assert_eq!(nonzero_bytes(&d, &b, len), 0);
        let again = d.allocate(len, rw()).expect("allocate");
        assert_eq!(d.test_pool_reuse_count(), reused_before + 1);
        assert_eq!(d.test_slot_of(&again), Some(slot_a));
    }

    /// 解放済みハンドルの写しは、再利用されたバッファに当たらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_freed_handle_does_not_alias_the_reused_buffer() {
        let d = device();
        let h = d.allocate(64, rw()).expect("allocate");
        let stale =
            BufferHandle::__backend_new(d.current_generation(), h.__backend_id(), d.id, 64, rw());
        let slot = d.test_slot_of(&h).expect("slot");
        d.free(h);
        d.stream.synchronize().expect("synchronize");
        let fresh = d.allocate(64, rw()).expect("allocate");
        assert_eq!(d.test_slot_of(&fresh), Some(slot));
        assert_ne!(fresh.__backend_id(), stale.__backend_id());
        assert_eq!(d.test_pool_reuse_count(), 1);
        assert!(matches!(
            d.upload(&stale, 0, &[1u8]),
            Err(ContractError::InvalidArgument(_))
        ));
        let len_before = d.test_pool_len();
        d.free(stale);
        assert_eq!(d.test_pool_len(), len_before);
        assert_eq!(d.test_pool_len(), 0);
    }

    /// 一覧の件数は上限までで、長さが違う確保は一覧から取り出さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_pool_is_bounded_and_matches_only_the_same_length() {
        let d = device();
        let handles: Vec<BufferHandle> = (0..POOL_MAX_ENTRIES + 4)
            .map(|_| d.allocate(32, rw()).expect("allocate"))
            .collect();
        for h in handles {
            d.free(h);
        }
        assert_eq!(d.test_pool_len(), POOL_MAX_ENTRIES);
        let other = d.allocate(33, rw()).expect("allocate");
        assert_eq!(d.test_pool_reuse_count(), 0);
        assert_eq!(d.test_pool_len(), POOL_MAX_ENTRIES);
        d.free(other);
    }
}

/// CUDA の device に触る、`allocate` の上限の試験（TASK-341）。device の無い環境では流さない。
///
/// 上限を 1 MiB に下げた具体型の device で、上限を 1 バイト超える確保が `InvalidArgument` で拒まれて新しい確保へ進まないことと、
/// 拒んだ device で上限ちょうどの確保が通ることを照らす。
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
    fn device_with_small_limit() -> CudaDevice {
        let mut d = open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device");
        assert!(
            d.limits.max_buffer_bytes >= SMALL_LIMIT,
            "the captured max_buffer_bytes ({}) is below the lowered limit",
            d.limits.max_buffer_bytes
        );
        d.limits.max_buffer_bytes = SMALL_LIMIT;
        d
    }

    /// 上限を超える確保の拒否の値（共通の `validate_allocation_size` の文言）。
    fn over_the_limit(byte_len: u64) -> Option<ContractError> {
        Some(ContractError::InvalidArgument(format!(
            "allocation size ({byte_len}) exceeds max_buffer_bytes ({SMALL_LIMIT})"
        )))
    }

    /// (バッファの表の件数, 再利用の一覧の件数, 解放の保留の件数)。
    fn tables(d: &CudaDevice) -> (usize, usize, usize) {
        let buffers = d.lock();
        (
            buffers.map.len(),
            buffers.pool.entries,
            buffers.pending.len(),
        )
    }

    /// 上限を 1 バイト超える確保は `InvalidArgument` で、新しい確保へ進んだ回数は 0。表と 2 つの一覧は 0 件のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn one_byte_over_the_limit_is_rejected_without_the_native_call() {
        let d = device_with_small_limit();
        assert_eq!(d.limits().max_buffer_bytes, SMALL_LIMIT);
        assert_eq!(d.max_buffer_bytes(), SMALL_LIMIT);
        let over = SMALL_LIMIT + 1;
        assert_eq!(d.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(d.test_native_allocation_calls(), 0);
        assert_eq!(tables(&d), (0, 0, 0));
    }

    /// 上限を 1 バイト超える確保を 2 回拒んだ device でも、上限ちょうどの確保は通り、新しい確保へ進んだ回数は 1 になる。
    /// ハンドルの大きさは上限と同じ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
        let d = device_with_small_limit();
        let over = SMALL_LIMIT + 1;
        assert_eq!(d.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(d.allocate(over, rw()).err(), over_the_limit(over));
        assert_eq!(d.test_native_allocation_calls(), 0);
        let h = d.allocate(SMALL_LIMIT, rw()).expect("allocate");
        assert_eq!(h.size(), SMALL_LIMIT);
        assert_eq!(d.test_native_allocation_calls(), 1);
        assert_eq!(tables(&d), (1, 0, 0));
        d.free(h);
    }
}

/// CUDA の device に触る、模擬の OOM の後の継続の試験（TASK-341）。device の無い環境では流さない。
///
/// 故障の差し込みのデコレータを具体型の device に 2 つかぶせ、筋書き `AllocationFails` のデコレータ越しの 3 回目の
/// `allocate` を失敗させる（このデコレータは内側の device を呼ばずに `AllocationFailed` を返す）。失敗した呼び出しで
/// 再利用の件数と新しい確保へ進んだ回数が変わらないことと、同じ device で `allocate`・`submit` が通ることを照らす。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod oom_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
    use std::time::Duration;

    const LEN: u64 = 16;
    /// `wait_blocking` の上限。
    const WAIT_LIMIT: Duration = Duration::from_secs(5);

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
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
        decorator: &FaultInjecting<&CudaDevice>,
    ) -> Result<BufferHandle, ContractError> {
        decorator.allocate_with(LEN, |d, byte_len| d.allocate(byte_len, rw()))
    }

    /// (解放の保留の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 新しい確保へ進んだ回数)。
    ///
    /// 錠は解放の保留の件数を読む文の中だけで持つ（`test_pool_reuse_count`・`test_pool_len` も同じ錠を取る）。
    fn counts(d: &CudaDevice) -> (usize, u64, usize, u64) {
        let pending = d.lock().pending.len();
        (
            pending,
            d.test_pool_reuse_count(),
            d.test_pool_len(),
            d.test_native_allocation_calls(),
        )
    }

    /// 3 回目の `allocate` を差し込みで失敗させると `AllocationFailed { requested_bytes: 16 }` で、再利用の件数と
    /// 新しい確保へ進んだ回数は変わらない。同じ device で `allocate`・`submit` は通り、写した先が元の並びと一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_third_allocation_fails_and_the_device_keeps_working() {
        let d = device();
        let pass = FaultInjecting::new(&d, FaultScript::PassThrough);
        let oom = FaultInjecting::new(&d, FaultScript::AllocationFails);
        let first = allocate_through(&pass).expect("first allocate");
        assert_eq!(counts(&d), (0, 0, 0, 1));
        d.free(first);
        // 一覧の待つ側のゼロ化を終わらせ、次の確保が必ず一覧から取り出すようにする。
        d.stream.synchronize().expect("synchronize");
        assert_eq!(counts(&d), (0, 0, 1, 1));
        let src = allocate_through(&pass).expect("second allocate");
        let before = counts(&d);
        assert_eq!(before, (0, 1, 0, 1));
        assert_eq!(
            allocate_through(&oom).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: LEN
            })
        );
        assert_eq!(counts(&d), before);
        let dst = allocate_through(&pass).expect("allocate after the failure");
        assert_eq!(dst.size(), LEN);
        assert_eq!(counts(&d), (0, 1, 0, 2));
        d.upload(&src, 0, &ramp()).expect("upload");
        let token = pass
            .submit_with(|d| {
                let mut encoder = d.create_encoder();
                d.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN)?;
                d.submit(encoder, &[])
            })
            .expect("submit");
        assert_eq!(d.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
        assert_eq!(d.poll(token), CompletionState::Complete);
        assert_eq!(d.download_blocking(&dst, 0, LEN).expect("download"), ramp());
        assert_eq!(pass.submit_call_count(), 1);
        assert_eq!(oom.submit_call_count(), 0);
        d.free(src);
        d.free(dst);
    }
}

/// CUDA の device に触る、upload・download_blocking・download_async の用途と範囲の試験。device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod transfer_device_tests {
    use super::*;

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 読み書きの両方を許す用途。
    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 0 でない値が並ぶ長さ `len` の列。
    fn pattern(len: u64) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from(i % 251).unwrap_or(0) + 1)
            .collect()
    }

    /// 任意の位置から書いた内容が、全体の読み戻しの該当の範囲に現れる（MEM-4）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn upload_at_offsets_reads_back_through_download_blocking() {
        let d = device();
        let max = d.limits().max_buffer_bytes;
        let mib = 1024 * 1024u64;
        for (len, offset, write_len) in [
            (1u64, 0u64, 1u64),
            (4097, 0, 300),
            (4097, 5, 300),
            (4097, 3797, 300),
            (mib, 0, 4096),
            (mib, 4099, 4096),
        ] {
            if len > max {
                println!("not-run: len={len} exceeds max_buffer_bytes={max}");
                continue;
            }
            let h = d.allocate(len, rw()).expect("allocate");
            let src = pattern(write_len);
            d.upload(&h, offset, &src).expect("upload");
            let mut expected = vec![0u8; usize::try_from(len).expect("len")];
            let start = usize::try_from(offset).expect("offset");
            expected[start..start + src.len()].copy_from_slice(&src);
            assert_eq!(
                d.download_blocking(&h, 0, len).expect("download"),
                expected,
                "len={len} offset={offset}"
            );
            d.free(h);
        }
    }

    /// 読み戻しの長さは `byte_len` に等しく、中身は書いた内容の該当の範囲（MEM-5）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn download_blocking_returns_byte_len_bytes_of_the_written_contents() {
        let d = device();
        let h = d.allocate(4097, rw()).expect("allocate");
        let src = pattern(4097);
        d.upload(&h, 0, &src).expect("upload");
        for (offset, byte_len) in [(0u64, 0u64), (0, 1), (5, 7), (0, 4097)] {
            let got = d.download_blocking(&h, offset, byte_len).expect("download");
            let start = usize::try_from(offset).expect("offset");
            let end = start + usize::try_from(byte_len).expect("byte_len");
            assert_eq!(got.len(), end - start);
            assert_eq!(got, src[start..end], "offset={offset} byte_len={byte_len}");
        }
        d.free(h);
    }

    /// 終端を越える・あふれる upload は拒まれ、内容は変わらない（MEM-70）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn upload_past_the_end_or_overflowing_is_rejected_and_leaves_the_contents_unchanged() {
        let d = device();
        let h = d.allocate(16, rw()).expect("allocate");
        d.upload(&h, 0, &[0x11; 16]).expect("upload");
        d.upload(&h, 8, &[0x22; 8]).expect("upload to the end");
        let mut expected = vec![0x11u8; 8];
        expected.extend_from_slice(&[0x22; 8]);
        for (offset, data) in [
            (8u64, vec![0x33u8; 9]),
            (17, vec![]),
            (u64::MAX, vec![0x33; 1]),
            (u64::MAX - 7, vec![0x33; 16]),
        ] {
            assert!(
                matches!(
                    d.upload(&h, offset, &data),
                    Err(ContractError::InvalidArgument(_))
                ),
                "offset={offset} len={}",
                data.len()
            );
        }
        assert_eq!(d.download_blocking(&h, 0, 16).expect("download"), expected);
        d.free(h);
    }

    /// 終端を越える読み戻しは拒まれ、範囲内の窓は書いた内容と一致する（MEM-73）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn download_blocking_past_the_end_is_rejected_and_in_range_windows_match() {
        let d = device();
        let h = d.allocate(4097, rw()).expect("allocate");
        let src = pattern(4097);
        d.upload(&h, 0, &src).expect("upload");
        for (offset, byte_len) in [(4090u64, 8u64), (0, 4098), (4098, 0)] {
            assert!(
                matches!(
                    d.download_blocking(&h, offset, byte_len),
                    Err(ContractError::InvalidArgument(_))
                ),
                "offset={offset} byte_len={byte_len}"
            );
        }
        for (offset, byte_len) in [(0u64, 4097u64), (1, 4096), (4096, 1), (2048, 0)] {
            let start = usize::try_from(offset).expect("offset");
            let end = start + usize::try_from(byte_len).expect("byte_len");
            assert_eq!(
                d.download_blocking(&h, offset, byte_len).expect("download"),
                src[start..end],
                "offset={offset} byte_len={byte_len}"
            );
        }
        d.free(h);
    }

    /// `offset + len` が `u64` であふれる入力は、upload も download_blocking も拒む（MEM-76）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn overflowing_offset_plus_len_is_rejected_by_upload_and_download_blocking() {
        let d = device();
        let h = d.allocate(16, rw()).expect("allocate");
        let src = pattern(16);
        d.upload(&h, 0, &src).expect("upload");
        for (offset, data) in [(u64::MAX, vec![0x44u8; 1]), (u64::MAX - 7, vec![0x44; 16])] {
            assert!(matches!(
                d.upload(&h, offset, &data),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        for (offset, byte_len) in [(u64::MAX, 1u64), (1, u64::MAX), (u64::MAX - 7, 16)] {
            assert!(matches!(
                d.download_blocking(&h, offset, byte_len),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        assert_eq!(d.download_blocking(&h, 0, 16).expect("download"), src);
        d.free(h);
    }

    /// 用途が足りない upload と読み戻しは拒まれ、内容は変わらない（MEM-109）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn missing_usage_is_rejected_and_leaves_the_contents_unchanged() {
        let d = device();
        let download_only = d
            .allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
            .expect("allocate");
        assert!(matches!(
            d.upload(&download_only, 0, &[0x55]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            d.upload(&download_only, 0, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            d.download_blocking(&download_only, 0, 16)
                .expect("download"),
            vec![0u8; 16]
        );
        d.free(download_only);

        let upload_only = d
            .allocate(16, BufferUsage::STORAGE | BufferUsage::UPLOAD)
            .expect("allocate");
        d.upload(&upload_only, 0, &[0x55; 16]).expect("upload");
        for byte_len in [1u64, 0] {
            assert!(matches!(
                d.download_blocking(&upload_only, 0, byte_len),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        d.free(upload_only);

        let none = d.allocate(16, BufferUsage::empty()).expect("allocate");
        assert!(matches!(
            d.upload(&none, 0, &[0x55]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            d.download_blocking(&none, 0, 1),
            Err(ContractError::InvalidArgument(_))
        ));
        d.free(none);
    }

    /// 用途の判定は表に記録した値で行い、ハンドルの申告が多くても通らない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_recorded_usage_decides_even_if_the_handle_claims_more() {
        let d = device();
        let h = d.allocate(16, BufferUsage::STORAGE).expect("allocate");
        let claimed =
            BufferHandle::__backend_new(d.current_generation(), h.__backend_id(), d.id, 16, rw());
        for handle in [&claimed, &h] {
            assert!(matches!(
                d.upload(handle, 0, &[1u8]),
                Err(ContractError::InvalidArgument(_))
            ));
            assert!(matches!(
                d.download_blocking(handle, 0, 1),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        d.free(h);
    }

    /// `DOWNLOAD` の無い確保への download_async は、コールバックを 1 回だけ `InvalidArgument` で呼ぶ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn download_async_without_download_usage_calls_back_once_with_invalid_argument() {
        let d = device();
        let h = d
            .allocate(16, BufferUsage::STORAGE | BufferUsage::UPLOAD)
            .expect("allocate");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        d.download_async(
            &h,
            0,
            16,
            Box::new(move |r| {
                sink.lock()
                    .unwrap()
                    .push(matches!(r, Err(ContractError::InvalidArgument(_))));
            }),
        );
        assert_eq!(*seen.lock().unwrap(), vec![true]);
        d.free(h);
    }

    /// 待つ投入が無く範囲が空の download_async は、callback を 1 回だけ空の成功で呼び、印を残さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn download_async_with_an_empty_range_calls_back_once_with_empty_bytes() {
        let d = device();
        let h = d
            .allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
            .expect("allocate");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        d.download_async(&h, 0, 0, Box::new(move |r| sink.lock().unwrap().push(r)));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(matches!(&seen[0], Ok(bytes) if bytes.is_empty()));
        assert!(
            d.readback
                .lock()
                .unwrap()
                .first_marked(&[h.__backend_id()])
                .is_none()
        );
        d.free(h);
    }
}

/// CUDA の device に触る、`download_blocking` の待ちの間の `upload`・投入の拒否の試験（TASK-342）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod readback_wait_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `inp[threadIdx.x]` を `out[threadIdx.x]` に写す。
    const COPY: &str = "extern \"C\" __global__ void copy_words(unsigned int* out, const unsigned int* inp) { out[threadIdx.x] = inp[threadIdx.x]; }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn pipeline(d: &CudaDevice) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source: COPY,
                entry_point: "copy_words",
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .expect("pipeline")
    }

    fn words(d: &CudaDevice, values: &[u32]) -> BufferHandle {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let h = d.allocate(bytes.len() as u64, usage()).expect("allocate");
        d.upload(&h, 0, &bytes).expect("upload");
        h
    }

    fn bytes_of(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    /// `out` に `inp` を写す dispatch を `encoder` に記録する。
    fn record_copy(
        d: &CudaDevice,
        encoder: &mut CommandEncoder,
        p: &PipelineHandle,
        out: &BufferHandle,
        inp: &BufferHandle,
    ) {
        d.dispatch_ex(
            encoder,
            p,
            &[Binding::new(0, out, 0), Binding::new(1, inp, 0)],
            &[],
            [1, 1, 1],
            [4, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
    }

    // MEM-123
    /// `download_blocking` の待ちの間、そのバッファへの `upload` と、そのバッファを記録した記録先の `submit`・`submit_many` は
    /// `InvalidArgument` で拒まれ、投入の回数は変わらず、拒否は読み戻しの待ちを待たずに返る。読み戻しが終わると印は 0 で、
    /// 内容は dispatch の値のまま、`upload` は通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn uploads_and_submits_using_a_buffer_under_download_blocking_are_rejected_and_change_nothing()
    {
        within(|| {
            let d = device();
            let p = pipeline(&d);
            let x = words(&d, &[0; 4]);
            let z = words(&d, &[5, 6, 7, 8]);
            let y = words(&d, &[9; 4]);
            let mut clear_submit = d.create_encoder();
            d.clear_buffer(&mut clear_submit, &x, 0, 16).expect("clear");
            let mut clear_many = d.create_encoder();
            d.clear_buffer(&mut clear_many, &x, 0, 16).expect("clear");
            let mut copy_into = d.create_encoder();
            d.copy_buffer_to_buffer(&mut copy_into, &y, 0, &x, 0, 16)
                .expect("copy");
            let mut fill = d.create_encoder();
            record_copy(&d, &mut fill, &p, &x, &z);
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(fill, &[]).expect("submit");
            d.free(z);
            assert_eq!(d.pending_release_count(), Some(1));
            let submitted = d.test_submitted_count();
            std::thread::scope(|s| {
                let reader = s.spawn(|| d.download_blocking(&x, 0, 16));
                while d.test_readback_marks(&x) != 1 {
                    assert!(!reader.is_finished(), "the read ended before the window");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the window was reached too late"
                );
                assert!(matches!(
                    d.upload(&x, 0, &[0; 16]),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert!(matches!(
                    d.submit(clear_submit, &[]),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert!(matches!(
                    d.submit(copy_into, &[]),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert!(matches!(
                    d.submit_many(vec![clear_many], &[], &[]),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert!(!reader.is_finished());
                assert_eq!(d.test_readback_marks(&x), 1);
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the rejections returned too late"
                );
                assert_eq!(d.test_submitted_count(), submitted);
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(reader.join().expect("reader"), Ok(bytes_of(&[5, 6, 7, 8])));
            });
            assert_eq!(d.test_readback_marks(&x), 0);
            assert_eq!(d.download_blocking(&x, 0, 16), Ok(bytes_of(&[5, 6, 7, 8])));
            assert_eq!(d.upload(&x, 0, &[0; 16]), Ok(()));
            assert_eq!(d.wait_blocking(token, None), Ok(()));
            assert_eq!(d.pending_release_count(), Some(0));
            d.free(x);
            d.free(y);
        });
    }

    // MEM-123
    /// `download_blocking` の待ちの間に、同じバッファへの別の `download_blocking` と `download_async` は拒まれない。
    /// `download_blocking` は門を開けるまで戻らず、`download_async` は登録して戻り、門を開けても `wait_blocking` の中で
    /// 1 回だけ同じ値を受け取る。印は配達の後に 0 になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn other_read_backs_of_a_buffer_under_download_blocking_are_not_rejected() {
        within(|| {
            let d = device();
            let p = pipeline(&d);
            let x = words(&d, &[0; 4]);
            let z = words(&d, &[5, 6, 7, 8]);
            let mut fill = d.create_encoder();
            record_copy(&d, &mut fill, &p, &x, &z);
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(fill, &[]).expect("submit");
            let (sender, receiver) = mpsc::channel();
            std::thread::scope(|s| {
                let reader = s.spawn(|| d.download_blocking(&x, 0, 16));
                while d.test_readback_marks(&x) != 1 {
                    assert!(!reader.is_finished(), "the read ended before the window");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the window was reached too late"
                );
                let (dr, xr) = (&d, &x);
                let (called, calls) = mpsc::channel();
                let second_called = called.clone();
                let second = s.spawn(move || {
                    let _ = second_called.send(());
                    dr.download_blocking(xr, 0, 16)
                });
                let sink = sender.clone();
                let third = s.spawn(move || {
                    let _ = called.send(());
                    dr.download_async(
                        xr,
                        0,
                        16,
                        Box::new(move |r| {
                            let _ = sink.send(r);
                        }),
                    );
                });
                for _ in 0..2 {
                    calls
                        .recv_timeout(LIMIT)
                        .expect("the added read was called");
                }
                // 拒む実装なら、この間に呼び出しが戻る。
                std::thread::sleep(Duration::from_millis(20));
                assert!(!reader.is_finished());
                assert!(!second.is_finished(), "the second read returned early");
                third.join().expect("third");
                assert!(
                    receiver.try_recv().is_err(),
                    "the registered read was called before the gate opened"
                );
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the added reads were called too late"
                );
                assert_eq!(d.open_gate(), Ok(()));
                let expected = Ok(bytes_of(&[5, 6, 7, 8]));
                assert_eq!(reader.join().expect("reader"), expected);
                assert_eq!(second.join().expect("second"), expected);
            });
            assert!(
                receiver.try_recv().is_err(),
                "the registered read was called outside the driving points"
            );
            assert_eq!(d.wait_blocking(token, None), Ok(()));
            assert_eq!(
                receiver.recv_timeout(LIMIT).expect("async result"),
                Ok(bytes_of(&[5, 6, 7, 8]))
            );
            assert!(receiver.try_recv().is_err(), "the read was called twice");
            assert_eq!(d.test_readback_marks(&x), 0);
            d.free(x);
            d.free(z);
        });
    }

    // MEM-123
    /// `download_blocking` の最中に `free` したバッファは保留に回り、読み戻しは解放前の内容を返す。読み戻しが終わった後の回収で保留が 0 になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn freeing_a_buffer_under_download_blocking_holds_it_until_the_read_ends() {
        within(|| {
            let d = device();
            let p = pipeline(&d);
            let w = words(&d, &[1, 2, 3, 4]);
            let x = words(&d, &[0; 4]);
            let z = words(&d, &[5, 6, 7, 8]);
            let mut fill = d.create_encoder();
            record_copy(&d, &mut fill, &p, &x, &z);
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(fill, &[]).expect("submit");
            // 読み手のスレッドが借りる別名。`free` には元のハンドルを渡す。
            let alias = BufferHandle::__backend_new(
                w.__backend_generation(),
                w.__backend_id(),
                w.__backend_device_id(),
                w.size(),
                w.usage(),
            );
            std::thread::scope(|s| {
                let reader = s.spawn(|| d.download_blocking(&alias, 0, 16));
                while d.test_readback_marks(&w) != 1 {
                    assert!(!reader.is_finished(), "the read ended before the window");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the window was reached too late"
                );
                d.free(w);
                assert_eq!(d.pending_release_count(), Some(1));
                assert!(!reader.is_finished());
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(reader.join().expect("reader"), Ok(bytes_of(&[1, 2, 3, 4])));
            });
            assert_eq!(d.wait_blocking(token, None), Ok(()));
            d.poll(token);
            assert_eq!(d.pending_release_count(), Some(0));
            d.free(x);
            d.free(z);
        });
    }

    // MEM-123
    /// `download_blocking` の最中でも、`poll`・ほかのバッファの `free`・記録先の作成と記録・ほかのバッファの `download_async` は、
    /// 読み戻しの終わりを待たずに戻る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn other_operations_do_not_wait_for_a_download_blocking_in_progress() {
        within(|| {
            let d = device();
            let p = pipeline(&d);
            let x = words(&d, &[0; 4]);
            let z = words(&d, &[5, 6, 7, 8]);
            let other = words(&d, &[9; 4]);
            let spare = words(&d, &[1; 4]);
            let mut fill = d.create_encoder();
            record_copy(&d, &mut fill, &p, &x, &z);
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(fill, &[]).expect("submit");
            let (sender, receiver) = mpsc::channel();
            std::thread::scope(|s| {
                let reader = s.spawn(|| d.download_blocking(&x, 0, 16));
                while d.test_readback_marks(&x) != 1 {
                    assert!(!reader.is_finished(), "the read ended before the window");
                    std::thread::sleep(Duration::from_millis(1));
                }
                let _ = d.poll(token);
                d.free(spare);
                let mut encoder = d.create_encoder();
                d.clear_buffer(&mut encoder, &other, 0, 16).expect("clear");
                // `z` を最後に使った投入が門で止まっているので、登録して戻る。
                d.download_async(
                    &z,
                    0,
                    16,
                    Box::new(move |r| {
                        let _ = sender.send(r);
                    }),
                );
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the operations waited for the read"
                );
                assert!(!reader.is_finished());
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(reader.join().expect("reader"), Ok(bytes_of(&[5, 6, 7, 8])));
            });
            assert_eq!(d.wait_blocking(token, None), Ok(()));
            assert_eq!(
                receiver.recv_timeout(LIMIT).expect("async result"),
                Ok(bytes_of(&[5, 6, 7, 8]))
            );
            d.free(x);
            d.free(z);
            d.free(other);
        });
    }
}

#[cfg(all(test, feature = "fault-injection"))]
mod lost_state_tests {
    //! 模擬のロストの状態 `LostState` の固定（device に触らない。TASK-2934）。
    use super::*;

    type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn recorder(seen: &Seen) -> LostCallback {
        let seen = Arc::clone(seen);
        Box::new(move |reason| seen.lock().unwrap().push(reason))
    }

    fn all_reasons() -> [DeviceLostReason; 4] {
        [
            DeviceLostReason::Destroyed,
            DeviceLostReason::Unknown,
            DeviceLostReason::ValidationError("v".into()),
            DeviceLostReason::Unrecoverable("u".into()),
        ]
    }

    #[test]
    fn the_callback_runs_once_and_a_second_lose_is_ignored() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(5));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        assert!(!state.is_lost());

        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(true)
        );
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(false)
        );
        assert!(state.is_lost());
        assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Unknown]);
    }

    #[test]
    fn every_reason_is_passed_through_unchanged() {
        for reason in all_reasons() {
            let state = LostState::default();
            let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
            let seen = Seen::default();
            state.set_callback(recorder(&seen));
            state.lose(reason.clone(), &generation, &source).unwrap();
            assert_eq!(*seen.lock().unwrap(), [reason]);
        }
    }

    #[test]
    fn the_generation_is_taken_once() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(7));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert_eq!(generation.load(Ordering::Relaxed), 7);
        assert_eq!(source.load(Ordering::Relaxed), 8);
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(generation.load(Ordering::Relaxed), 7);
        assert_eq!(source.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn an_exhausted_source_leaves_the_state_unchanged() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(u64::MAX));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Err(GenerationExhausted)
        );
        assert!(!state.is_lost());
        assert_eq!(generation.load(Ordering::Relaxed), 1);
        assert_eq!(source.load(Ordering::Relaxed), u64::MAX);
        assert!(seen.lock().unwrap().is_empty());

        // 源が戻れば、保持されたままのコールバックでロストできる。
        source.store(3, Ordering::Relaxed);
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Destroyed]);
        assert_eq!(generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_callback_registered_after_the_loss_is_kept_but_not_called() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert!(seen.lock().unwrap().is_empty());
        assert!(state.lock().callback.is_some());
    }

    /// 通知先が panic しても、理由と世代は記録済みで、`lose_catching` は中身を返し、2 回目は何もしない。
    #[test]
    fn a_panicking_callback_is_returned_after_the_loss_is_recorded() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(5));
        state.set_callback(Box::new(|_| panic!("lost callback panic")));

        let (first, panic) = state
            .lose_catching(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert!(first);
        assert!(panic.is_some());
        assert!(state.is_lost());
        assert_eq!(generation.load(Ordering::Acquire), 5);
        let (again, panic) = state
            .lose_catching(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert!(!again);
        assert!(panic.is_none());
    }

    #[test]
    fn a_loss_without_a_callback_then_a_registration_never_calls_it() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert!(seen.lock().unwrap().is_empty());
    }

    /// 捨てられるときに、同じ状態の `set_callback` と `lose` を呼ぶ値。
    struct ReentrantDrop {
        state: Arc<LostState>,
        generation: Arc<AtomicU64>,
        source: Arc<AtomicU64>,
        done: Arc<Mutex<bool>>,
    }

    impl Drop for ReentrantDrop {
        fn drop(&mut self) {
            self.state.set_callback(Box::new(|_| {}));
            let _ = self
                .state
                .lose(DeviceLostReason::Unknown, &self.generation, &self.source);
            *self.done.lock().unwrap() = true;
        }
    }

    #[test]
    fn dropping_an_overwritten_callback_may_reenter_without_deadlock() {
        let state = Arc::new(LostState::default());
        let generation = Arc::new(AtomicU64::new(1));
        let source = Arc::new(AtomicU64::new(2));
        let done = Arc::new(Mutex::new(false));
        let guard = ReentrantDrop {
            state: Arc::clone(&state),
            generation: Arc::clone(&generation),
            source: Arc::clone(&source),
            done: Arc::clone(&done),
        };
        state.set_callback(Box::new(move |_| {
            let _keep = &guard;
        }));
        // 上書きで古いコールバックが捨てられ、その `Drop` が再入する。錠を握ったままなら詰まる。
        state.set_callback(Box::new(|_| {}));
        assert!(*done.lock().unwrap());
        assert!(state.is_lost());
    }

    #[test]
    fn concurrent_loses_call_the_callback_once_and_advance_the_source_once() {
        const THREADS: usize = 8;
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(10));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        let barrier = std::sync::Barrier::new(THREADS);
        std::thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    barrier.wait();
                    state
                        .lose(DeviceLostReason::Unknown, &generation, &source)
                        .unwrap();
                });
            }
        });
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert_eq!(source.load(Ordering::Relaxed), 11);
        assert_eq!(generation.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn a_later_registration_replaces_the_earlier_one() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        let (first, second) = (Seen::default(), Seen::default());
        state.set_callback(recorder(&first));
        state.set_callback(recorder(&second));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert!(first.lock().unwrap().is_empty());
        assert_eq!(second.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_callback_runs_outside_the_lock() {
        let state = Arc::new(LostState::default());
        let (generation, source) = (Arc::new(AtomicU64::new(1)), Arc::new(AtomicU64::new(2)));
        let reentered = Arc::new(Mutex::new(None));
        {
            let (state2, generation2, source2, reentered) = (
                Arc::clone(&state),
                Arc::clone(&generation),
                Arc::clone(&source),
                Arc::clone(&reentered),
            );
            state.set_callback(Box::new(move |_| {
                // 錠を持ったまま呼ばれていれば、ここで詰まる。
                state2.set_callback(Box::new(|_| {}));
                let again = state2.lose(DeviceLostReason::Unknown, &generation2, &source2);
                *reentered.lock().unwrap() = Some((state2.is_lost(), again));
            }));
        }
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(*reentered.lock().unwrap(), Some((true, Ok(false))));
    }

    #[test]
    fn a_poisoned_lock_does_not_panic() {
        let state = Arc::new(LostState::default());
        let poisoner = Arc::clone(&state);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.inner.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}
/// 検証の報告の受け口の登録の試験（device に触らない。TASK-607 のポインタ）。
#[cfg(test)]
mod validation_intake_tests {
    use super::*;

    #[test]
    fn the_cuda_device_takes_a_validation_callback() {
        fn takes<T: ValidationIntake + Send + Sync>() {}
        takes::<CudaDevice>();
    }
}
/// 破棄の部品の試験（device に触らない。TASK-191 のポインタ）。
#[cfg(test)]
mod teardown_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// 落とされた回数を数える値。
    struct Counted(Arc<AtomicUsize>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// 落とすと panic する値。
    struct PanicOnDrop;

    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("drop panics");
        }
    }

    /// 同期を確かめられたときだけ落とす。失敗と panic では落とさず、panic は外へ出ない。
    #[test]
    fn release_if_drops_only_after_a_confirmed_sync() {
        let count = Arc::new(AtomicUsize::new(0));
        release_if(
            sync_confirmed(|| Ok::<(), ()>(())),
            Counted(Arc::clone(&count)),
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        release_if(
            sync_confirmed(|| Err::<(), ()>(())),
            Counted(Arc::clone(&count)),
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        release_if(
            sync_confirmed(|| -> Result<(), ()> { panic!("sync panics") }),
            Counted(Arc::clone(&count)),
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    /// `release_confirmed` と `confirmed_after_record` に渡す stream の代わり。前の失敗の記録が残っていれば、同期は待たずに記録を取り出して失敗を返す。
    #[derive(Default)]
    struct FakeStream {
        record: std::cell::Cell<bool>,
        waits: std::cell::Cell<usize>,
    }

    impl FakeStream {
        fn take_record(&self) -> Result<(), ()> {
            if self.record.replace(false) {
                Err(())
            } else {
                Ok(())
            }
        }

        fn synchronize(&self) -> Result<(), ()> {
            self.take_record()?;
            self.waits.set(self.waits.get() + 1);
            Ok(())
        }
    }

    /// 解放が stream の順に積まれない device では、同期の成功を確かめたときだけバッファを落とす。
    /// 前の失敗の記録が残っていても、記録を取り出してから待つので落とす。同期の失敗と panic では落とさず、panic は外へ出ない。
    #[test]
    fn release_confirmed_drops_the_buffer_only_after_a_successful_wait() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let count = || dropped.load(Ordering::SeqCst);
        let buffer = || Counted(Arc::clone(&dropped));
        for record in [false, true] {
            let stream = FakeStream::default();
            stream.record.set(record);
            let before = count();
            assert!(release_confirmed(
                false,
                buffer(),
                || stream.take_record(),
                || {
                    assert_eq!(count(), before, "dropped before the wait");
                    stream.synchronize()
                },
            ));
            assert_eq!((stream.waits.get(), count()), (1, before + 1));
        }
        let before = count();
        assert!(!release_confirmed(false, buffer(), || Ok(()), || Err(())));
        // 取り出しの後に足された記録でも、同期は失敗して落とさない。
        let stream = FakeStream::default();
        assert!(!release_confirmed(
            false,
            buffer(),
            || {
                let taken = stream.take_record();
                stream.record.set(true);
                taken
            },
            || stream.synchronize(),
        ));
        assert_eq!(stream.waits.get(), 0);
        assert!(!release_confirmed(
            false,
            buffer(),
            || Ok(()),
            || -> Result<(), ()> { panic!("sync panics") },
        ));
        assert_eq!(count(), before);
        // 記録の取り出しの panic だけでは、同期の成功を確かめられるので落とす。
        assert!(release_confirmed(
            false,
            buffer(),
            || -> Result<(), ()> { panic!("take_record panics") },
            || Ok(()),
        ));
        assert_eq!(count(), before + 1);
    }

    /// 解放が stream の順に積まれる device では、記録の取り出しも同期も呼ばずに落とす。
    #[test]
    fn release_confirmed_drops_without_waiting_when_the_release_is_stream_ordered() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let stream = FakeStream::default();
        stream.record.set(true);
        assert!(release_confirmed(
            true,
            Counted(Arc::clone(&dropped)),
            || stream.take_record(),
            || stream.synchronize(),
        ));
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        assert_eq!((stream.record.get(), stream.waits.get()), (true, 0));
        assert!(release_confirmed(
            true,
            PanicOnDrop,
            || stream.take_record(),
            || stream.synchronize()
        ));
    }

    /// 転送を積めて最初の同期が成功したときだけ、待ち直さずに終わりを確かめたことにする。
    #[test]
    fn transfer_flow_does_not_confirm_when_the_transfer_and_its_wait_succeed() {
        let waits = std::cell::Cell::new(0);
        let done = transfer_flow(
            "op",
            || Ok(()),
            || {
                waits.set(waits.get() + 1);
                Ok(())
            },
            || unreachable!("confirmed a settled transfer"),
        );
        assert_eq!((done, waits.get()), ((Ok(()), true), 1));
    }

    /// 転送を積む呼び出しの失敗・最初の同期の失敗・どちらかの panic では、1 回だけ待ち直す。
    /// 返す値は最初の結果のままで、終わりを確かめられたかは待ち直しの結果だけで決まる。
    #[test]
    fn transfer_flow_confirms_once_after_any_failure_and_keeps_the_first_result() {
        let failure = |op| backend_failure(op, "first");
        let panicked = || ContractError::BackendFailure {
            op: "op",
            backend: BACKEND,
            detail: "driver call panicked".into(),
        };
        let run = |step: &str, confirmed: bool| {
            let calls = std::cell::RefCell::new(Vec::new());
            let outcome = |name: &'static str| {
                calls.borrow_mut().push(name);
                match step.strip_prefix(name) {
                    Some(" fails") => Err(failure(name)),
                    Some(" panics") => panic!("{step}"),
                    _ => Ok(()),
                }
            };
            let got = transfer_flow(
                "op",
                || outcome("enqueue"),
                || outcome("wait"),
                || {
                    calls.borrow_mut().push("confirm");
                    confirmed
                },
            );
            (got, calls.into_inner())
        };
        for confirmed in [true, false] {
            for (step, first, calls) in [
                (
                    "enqueue fails",
                    failure("enqueue"),
                    vec!["enqueue", "confirm"],
                ),
                ("enqueue panics", panicked(), vec!["enqueue", "confirm"]),
                (
                    "wait fails",
                    failure("wait"),
                    vec!["enqueue", "wait", "confirm"],
                ),
                (
                    "wait panics",
                    panicked(),
                    vec!["enqueue", "wait", "confirm"],
                ),
            ] {
                assert_eq!(
                    run(step, confirmed),
                    ((Err(first), confirmed), calls),
                    "{step}"
                );
            }
        }
    }

    /// 待ち直しは、残っている記録を取り出してから待つ。同期の失敗と panic では確かめたことにしない。
    #[test]
    fn confirmed_after_record_takes_the_record_before_the_wait() {
        for record in [false, true] {
            let stream = FakeStream::default();
            stream.record.set(record);
            assert!(confirmed_after_record(
                || stream.take_record(),
                || stream.synchronize()
            ));
            assert_eq!((stream.record.get(), stream.waits.get()), (false, 1));
        }
        assert!(!confirmed_after_record(|| Ok(()), || Err(())));
        assert!(!confirmed_after_record(
            || Ok::<(), ()>(()),
            || panic!("sync panics")
        ));
    }

    /// 転送が触る自前のメモリは、成功なら返し、失敗なら返さない。終わりを確かめられた失敗でだけ落とす。
    #[test]
    fn finish_transfer_drops_the_held_memory_only_when_the_transfer_is_settled() {
        let dropped = Arc::new(AtomicUsize::new(0));
        let held = || Counted(Arc::clone(&dropped));
        let failure = || backend_failure("synchronize", "first");
        let kept = finish_transfer((Ok(()), true), held());
        assert!(kept.is_ok());
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
        drop(kept);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        for (settled, count) in [(false, 1), (true, 2)] {
            let failed = finish_transfer((Err(failure()), settled), held()).map(|_| ());
            assert_eq!(failed, Err(failure()));
            assert_eq!(dropped.load(Ordering::SeqCst), count);
        }
    }

    /// `len` バイトの、小分けの境目をまたいでもくり返しに見えない列。
    fn chunk_pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    /// 境目の長さのどれでも、送った列を位置の順につなぐと入力と同じ。1 つは上限以下で、確保は 1 回だけ、確保し直しも無い。
    /// 送る関数に渡るのは写しで、入力の範囲を指さない。
    #[test]
    fn upload_in_chunks_sends_copies_that_add_up_to_the_input() {
        const CHUNK: usize = UPLOAD_CHUNK_BYTES;
        for (len, sizes) in [
            (1, vec![1]),
            (CHUNK - 1, vec![CHUNK - 1]),
            (CHUNK, vec![CHUNK]),
            (CHUNK + 1, vec![CHUNK, 1]),
            (2 * CHUNK + 5, vec![CHUNK, CHUNK, 5]),
        ] {
            let bytes = chunk_pattern(len);
            let reserved = std::cell::Cell::new(None);
            let mut received = Vec::new();
            let mut sent = Vec::new();
            let mut address = None;
            let result = upload_in_chunks(
                &bytes,
                |n| {
                    assert_eq!(reserved.replace(Some(n)), None, "reserved twice");
                    UploadStaging::with_capacity(n)
                },
                UploadStaging::fill,
                |at, UploadStaging(staging)| {
                    assert_eq!(at, received.len());
                    assert!(!bytes.as_ptr_range().contains(&staging.as_ptr()));
                    assert_eq!(*address.get_or_insert(staging.as_ptr()), staging.as_ptr());
                    received.extend_from_slice(staging);
                    sent.push(staging.len());
                    (Ok(()), true)
                },
            );
            assert_eq!(result, Ok(()), "len={len}");
            assert_eq!(reserved.get(), Some(len.min(CHUNK)), "len={len}");
            assert_eq!(sent, sizes, "len={len}");
            assert!(received == bytes, "len={len}");
        }
    }

    /// 途中の転送が失敗したら、残りを送らずにその失敗を返す。写しは、終わりを確かめられたときだけ落とす。
    #[test]
    fn upload_in_chunks_stops_at_the_first_failure_and_keeps_an_unsettled_copy() {
        let bytes = vec![7; 2 * UPLOAD_CHUNK_BYTES + 1];
        for failing in 0..3 {
            for settled in [true, false] {
                let dropped = Arc::new(AtomicUsize::new(0));
                let mut sends = 0;
                let result = upload_in_chunks(
                    &bytes,
                    |_| Ok(Counted(Arc::clone(&dropped))),
                    |_, _| {},
                    |_, _| {
                        assert_eq!(dropped.load(Ordering::SeqCst), 0);
                        sends += 1;
                        if sends == failing + 1 {
                            (Err(backend_failure("memcpy_htod", "first")), settled)
                        } else {
                            (Ok(()), true)
                        }
                    },
                );
                assert_eq!(result, Err(backend_failure("memcpy_htod", "first")));
                assert_eq!(sends, failing + 1);
                assert_eq!(dropped.load(Ordering::SeqCst), usize::from(settled));
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let done = upload_in_chunks(
            &bytes,
            |_| Ok(Counted(Arc::clone(&dropped))),
            |_, _| {},
            |_, _| (Ok(()), true),
        );
        assert_eq!((done, dropped.load(Ordering::SeqCst)), (Ok(()), 1));
    }

    /// 写しを確保できなければ、abort せずに `AllocationFailed` を返し、1 つも送らない。
    #[test]
    fn upload_in_chunks_sends_nothing_when_the_copy_cannot_be_allocated() {
        let failed = ContractError::AllocationFailed {
            requested_bytes: usize::MAX as u64,
        };
        let reserve = || UploadStaging::with_capacity(usize::MAX);
        assert_eq!(reserve().map(|_| ()), Err(failed.clone()));
        let result = upload_in_chunks(
            &[1, 2, 3],
            |_| reserve(),
            UploadStaging::fill,
            |_, _| unreachable!("sent without a copy"),
        );
        assert_eq!(result, Err(failed));
    }

    /// 落とす途中の panic は外へ出ない。
    #[test]
    fn release_if_does_not_unwind_when_a_drop_panics() {
        release_if(true, PanicOnDrop);
    }

    /// 同期を確かめたら `take_ready` と同じ判定で値を決め、表は空になる。
    #[test]
    fn teardown_ready_judges_like_poll_after_a_confirmed_sync() {
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Completed));
        let _ = t.issue(|| Ok(GroupState::Failed));
        let _ = t.issue(|| Ok(GroupState::Pending));
        for sequence in 1..=3 {
            t.callbacks.push((sequence, 1, Box::new(|_| {})));
        }
        let ready = teardown_ready(&mut t, true, 1, |g| *g);
        let states: Vec<CompletionState> = ready.iter().map(|(_, s)| *s).collect();
        assert_eq!(
            states,
            [
                CompletionState::Complete,
                CompletionState::Lost,
                CompletionState::Lost
            ]
        );
        assert!(t.callbacks.is_empty());
    }

    /// 同期を確かめられなければ、完了していた投入の callback にも `Lost` を渡す。
    #[test]
    fn teardown_ready_delivers_lost_without_a_confirmed_sync() {
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Completed));
        t.callbacks.push((1, 1, Box::new(|_| {})));
        let ready = teardown_ready(&mut t, false, 1, |g| *g);
        let states: Vec<CompletionState> = ready.iter().map(|(_, s)| *s).collect();
        assert_eq!(states, [CompletionState::Lost]);
        assert!(t.callbacks.is_empty());
    }

    /// 明示の破棄の 4 つの段は、この順で 1 回ずつ呼ばれる。
    #[test]
    fn destroy_steps_run_in_order() {
        use std::cell::RefCell;
        let log = RefCell::new(Vec::new());
        let out = destroy_in_order(
            (),
            |_| {
                log.borrow_mut().push("flush");
                None
            },
            |_| log.borrow_mut().push("sync"),
            |_| {
                log.borrow_mut().push("notify");
                None
            },
            |_| log.borrow_mut().push("release"),
        );
        assert!(out.is_none());
        assert_eq!(*log.borrow(), ["flush", "sync", "notify", "release"]);
    }

    /// 2 つの段が panic の中身を返すと、解放まで終えてから最初の段のものを返す。
    #[test]
    fn destroy_steps_return_the_first_panic_after_release() {
        use std::cell::RefCell;
        let log = RefCell::new(Vec::new());
        let out = destroy_in_order(
            (),
            |_| {
                log.borrow_mut().push("flush");
                Some(Box::new("flush") as Box<dyn std::any::Any + Send>)
            },
            |_| log.borrow_mut().push("sync"),
            |_| {
                log.borrow_mut().push("notify");
                Some(Box::new("notify") as Box<dyn std::any::Any + Send>)
            },
            |_| log.borrow_mut().push("release"),
        );
        assert_eq!(log.borrow().last(), Some(&"release"));
        let payload = out.expect("a panic payload");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"flush"));
    }

    /// 完了の callback の段に panic が無ければ、通知の段のものを返す。
    #[test]
    fn destroy_steps_return_the_notify_panic_when_flush_has_none() {
        let out = destroy_in_order(
            (),
            |_| None,
            |_| {},
            |_| Some(Box::new("notify") as Box<dyn std::any::Any + Send>),
            |_| {},
        );
        let payload = out.expect("a panic payload");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"notify"));
    }
}

/// CUDA の device に触る、破棄の試験（TASK-191 のポインタ）。device の無い環境では流さない。
#[cfg(test)]
mod teardown_device_tests {
    use super::*;

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 3 本を確保して書き込み、1 本を `free` し、空の記録先を投入した device と印を返す。
    fn prepared() -> (CudaDevice, SubmitToken) {
        let d = device();
        let handles: Vec<BufferHandle> = (0..3)
            .map(|_| {
                let h = d
                    .allocate(4097, BufferUsage::STORAGE | BufferUsage::UPLOAD)
                    .expect("allocate");
                d.upload(&h, 0, &[7u8; 4097]).expect("upload");
                h
            })
            .collect();
        let mut handles = handles.into_iter();
        if let Some(h) = handles.next() {
            d.free(h);
        }
        let token = d.submit(d.create_encoder(), &[]).expect("submit");
        (d, token)
    }

    // DEV-150
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dropping_right_after_submit_records_no_driver_error() {
        let (d, _token) = prepared();
        let ctx = Arc::clone(d.stream.context());
        drop(d);
        assert!(ctx.check_err().is_ok());
    }

    // DEV-150
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dropping_right_after_on_complete_calls_it_once() {
        let (d, token) = prepared();
        let ctx = Arc::clone(d.stream.context());
        let seen: Arc<Mutex<Vec<CompletionState>>> = Arc::default();
        let sink = Arc::clone(&seen);
        d.on_complete(token, Box::new(move |s| sink.lock().unwrap().push(s)));
        drop(d);
        assert_eq!(*seen.lock().unwrap(), vec![CompletionState::Complete]);
        assert!(ctx.check_err().is_ok());
    }

    // DEV-151
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_right_after_submit_records_no_driver_error() {
        let (d, _token) = prepared();
        let ctx = Arc::clone(d.stream.context());
        (Box::new(d) as Box<dyn Device>).destroy();
        assert!(ctx.check_err().is_ok());
    }

    // DEV-151
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_right_after_on_complete_calls_it_once() {
        let (d, token) = prepared();
        let ctx = Arc::clone(d.stream.context());
        let seen: Arc<Mutex<Vec<CompletionState>>> = Arc::default();
        let sink = Arc::clone(&seen);
        d.on_complete(token, Box::new(move |s| sink.lock().unwrap().push(s)));
        (Box::new(d) as Box<dyn Device>).destroy();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(!matches!(seen[0], CompletionState::Pending));
        assert!(ctx.check_err().is_ok());
    }

    #[cfg(feature = "fault-injection")]
    mod lost_notify {
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};

        type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

        fn register(d: &CudaDevice) -> Seen {
            let seen = Seen::default();
            let sink = Arc::clone(&seen);
            d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(r)));
            seen
        }

        #[test]
        #[ignore = "requires a CUDA device"]
        fn destroy_notifies_destroyed_once() {
            let d = device();
            let seen = register(&d);
            (Box::new(d) as Box<dyn Device>).destroy();
            assert_eq!(*seen.lock().unwrap(), vec![DeviceLostReason::Destroyed]);
        }

        #[test]
        #[ignore = "requires a CUDA device"]
        fn destroy_after_a_simulated_loss_does_not_notify_again() {
            let d = device();
            let seen = register(&d);
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            (Box::new(d) as Box<dyn Device>).destroy();
            assert_eq!(*seen.lock().unwrap(), vec![DeviceLostReason::Unknown]);
        }

        #[test]
        #[ignore = "requires a CUDA device"]
        fn drop_does_not_notify() {
            let d = device();
            let seen = register(&d);
            drop(d);
            assert!(seen.lock().unwrap().is_empty());
        }
    }
}

/// CUDA の device に触る、宣言を照らしてから作る口の試験（TASK-457 のポインタ）。device の無い環境では流さない。
#[cfg(test)]
mod checked_pipeline_device_tests {
    use super::*;
    use fandhe_silicon_core::execution::{DType, OperandSpec};

    /// 要素に 1 を足す小さなカーネル。
    const ADD_ONE: &str = "extern \"C\" __global__ void add_one(float* out, const float* inp, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] + 1.0f; } }";

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn add_one() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: ADD_ONE,
            entry_point: "add_one",
        }
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    fn spec<'a>(slot: u32, dtype: DType, shape: &'a [u64], stride: &'a [i64]) -> OperandSpec<'a> {
        OperandSpec {
            slot,
            dtype,
            shape,
            stride,
            alignment: 4,
        }
    }

    // BIND-60
    /// 件数が違う宣言は `C1` で返り、パイプラインの表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn declared_count_mismatch_is_rejected_and_adds_no_pipeline() {
        let d = device();
        let before = table_len(&d);
        let declared = [spec(0, DType::F32, &[4], &[1])];
        let r = d.create_pipeline_checked(add_one(), &BindingLayout::new(vec![0, 1, 2]), &declared);
        assert!(matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")));
        assert_eq!(table_len(&d), before);
    }

    // BIND-60
    /// 次元数が違う宣言は `C3` で返り、パイプラインの表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dimension_mismatch_is_rejected_and_adds_no_pipeline() {
        let d = device();
        let before = table_len(&d);
        let declared = [
            spec(0, DType::F32, &[4, 4], &[1]),
            spec(1, DType::F32, &[4], &[1]),
            spec(2, DType::U32, &[1], &[1]),
        ];
        let r = d.create_pipeline_checked(add_one(), &BindingLayout::new(vec![0, 1, 2]), &declared);
        assert!(matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C3")));
        assert_eq!(table_len(&d), before);
    }

    // BIND-60
    /// 照らしは入力の分類より先に走る。`Wgsl` の入力でも先頭が `C1` で返る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn rejection_comes_before_the_input_is_classified() {
        let d = device();
        let before = table_len(&d);
        let declared = [spec(0, DType::F32, &[4], &[1])];
        let input = PipelineInput::Wgsl {
            source: "",
            entry_point: "k",
        };
        let r = d.create_pipeline_checked(input, &BindingLayout::new(vec![0, 1]), &declared);
        assert!(matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")));
        assert_eq!(table_len(&d), before);
    }

    // BIND-15
    /// 照らしを通る宣言は、この device のパイプラインを 1 つ作って表に足す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn matching_declaration_creates_a_pipeline_of_this_device() {
        let d = device();
        let before = table_len(&d);
        let declared = [
            spec(0, DType::F32, &[4], &[1]),
            spec(1, DType::F32, &[4], &[1]),
            spec(2, DType::U32, &[1], &[1]),
        ];
        let h = d
            .create_pipeline_checked(add_one(), &BindingLayout::new(vec![0, 1, 2]), &declared)
            .expect("pipeline");
        assert_eq!(h.__backend_device_id(), d.id);
        assert_eq!(table_len(&d), before + 1);
    }

    /// `within` の上限。
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    /// `ADD_ONE` を `compile_cuda_c` で PTX のテキストにする。device の NVRTC の呼び出し口を通らない。
    fn add_one_ptx(d: &CudaDevice) -> String {
        compile_cuda_c(ADD_ONE, d.compute_capability)
            .expect("NVRTC")
            .to_src()
    }

    // BIND-15
    /// 照らしを通る宣言と `Ptx` の入力は、この device のパイプラインを 1 つ作って表に足す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn matching_declaration_with_ptx_input_creates_a_pipeline_of_this_device() {
        within(|| {
            let d = device();
            let text = add_one_ptx(&d);
            assert!(text.contains(".entry add_one"));
            let before = table_len(&d);
            let declared = [
                spec(0, DType::F32, &[4], &[1]),
                spec(1, DType::F32, &[4], &[1]),
                spec(2, DType::U32, &[1], &[1]),
            ];
            let input = PipelineInput::Ptx {
                source: &text,
                entry_point: "add_one",
            };
            let h = d
                .create_pipeline_checked(input, &BindingLayout::new(vec![0, 1, 2]), &declared)
                .expect("pipeline");
            assert_eq!(h.__backend_device_id(), d.id);
            assert_eq!(table_len(&d), before + 1);
        });
    }

    // COMP-93
    /// 要求つきの入口でも、件数が違う宣言は `C1` で返り、パイプラインの表に何も足さない（TASK-812）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn with_requirements_declared_count_mismatch_is_rejected_and_adds_no_pipeline() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let declared = [spec(0, DType::F32, &[4], &[1])];
            let before = table_len(&d);
            let r = d.create_pipeline_checked_with_requirements(add_one(), &layout, &declared, &[]);
            assert!(matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1")));
            assert_eq!(
                r.map(|_| ()),
                validate_declared_operands(&declared, &layout)
            );
            assert_eq!(table_len(&d), before);
        });
    }

    // COMP-93
    /// 要求つきの入口でも、次元数が違う宣言は `C3` で返り、パイプラインの表に何も足さない（TASK-812）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn with_requirements_dimension_mismatch_is_rejected_and_adds_no_pipeline() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let declared = [
                spec(0, DType::F32, &[4, 4], &[1]),
                spec(1, DType::F32, &[4], &[1]),
                spec(2, DType::U32, &[1], &[1]),
            ];
            let before = table_len(&d);
            let r = d.create_pipeline_checked_with_requirements(add_one(), &layout, &declared, &[]);
            assert!(matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C3")));
            assert_eq!(
                r.map(|_| ()),
                validate_declared_operands(&declared, &layout)
            );
            assert_eq!(table_len(&d), before);
        });
    }

    // COMP-93
    /// 要求つきの入口でも、合う宣言と空の要求はこの device のパイプラインを 1 つ作って表に足す（TASK-812）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn with_requirements_matching_declaration_creates_a_pipeline_of_this_device() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let declared = [
                spec(0, DType::F32, &[4], &[1]),
                spec(1, DType::F32, &[4], &[1]),
                spec(2, DType::U32, &[1], &[1]),
            ];
            let before = table_len(&d);
            let h = d
                .create_pipeline_checked_with_requirements(add_one(), &layout, &declared, &[])
                .expect("pipeline");
            assert_eq!(h.__backend_device_id(), d.id);
            assert_eq!(table_len(&d), before + 1);
        });
    }
}

/// CUDA の device に触る、`on_complete` と検証の報告の受け口の試験（TASK-607 のポインタ）。
#[cfg(test)]
mod on_complete_device_tests {
    use super::*;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    /// callback が受けた状態と、呼ばれたスレッドの記録。
    struct Recorded {
        states: Arc<Mutex<Vec<CompletionState>>>,
        threads: Arc<Mutex<Vec<ThreadId>>>,
    }

    impl Recorded {
        fn states(&self) -> Vec<CompletionState> {
            self.states.lock().unwrap().clone()
        }

        fn threads(&self) -> Vec<ThreadId> {
            self.threads.lock().unwrap().clone()
        }
    }

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// 空の記録先を投入して印を返す。
    fn submit_empty(d: &CudaDevice) -> SubmitToken {
        d.submit(d.create_encoder(), &[]).expect("submit")
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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
    fn recorder() -> (Recorded, Box<dyn FnOnce(CompletionState) + Send>) {
        let states = Arc::new(Mutex::new(Vec::new()));
        let threads = Arc::new(Mutex::new(Vec::new()));
        let (s, t) = (Arc::clone(&states), Arc::clone(&threads));
        let callback = Box::new(move |state| {
            s.lock().unwrap().push(state);
            t.lock().unwrap().push(std::thread::current().id());
        });
        (Recorded { states, threads }, callback)
    }

    /// 登録の表の件数。
    fn registered(d: &CudaDevice) -> usize {
        d.lock_submissions().callbacks.len()
    }

    // CMD-33
    /// 回収済みの印は、登録の呼び出しの中で `Complete` を 1 回渡し、登録しない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_reclaimed_token_calls_back_complete_once_inside_the_call() {
        let d = device();
        let t = submit_empty(&d);
        poll_until_complete(&d, &t);
        let (rec, cb) = recorder();
        d.on_complete(copy_of(&t), cb);
        assert_eq!(rec.states(), vec![CompletionState::Complete]);
        assert_eq!(rec.threads(), vec![std::thread::current().id()]);
        assert_eq!(registered(&d), 0);
        d.poll(copy_of(&t));
        d.poll(copy_of(&t));
        assert_eq!(rec.states().len(), 1);
    }

    // CMD-33
    /// 別 device の印は、登録の呼び出しの中で `Lost` を 1 回渡し、登録しない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_foreign_token_calls_back_lost_once_without_registering() {
        let a = device();
        let b = device();
        let ta = submit_empty(&a);
        let before = b.test_submitted_count();
        let (rec, cb) = recorder();
        b.on_complete(copy_of(&ta), cb);
        assert_eq!(rec.states(), vec![CompletionState::Lost]);
        assert_eq!(registered(&b), 0);
        assert_eq!(b.test_submitted_count(), before);
        let tb = submit_empty(&b);
        poll_until_complete(&b, &tb);
        assert_eq!(rec.states().len(), 1);
        poll_until_complete(&a, &ta);
    }

    // CMD-33
    /// 払い出していない番号の印は、登録の呼び出しの中で `Lost` を 1 回渡し、登録しない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_unissued_sequence_calls_back_lost_once_without_registering() {
        let d = device();
        let t = submit_empty(&d);
        let unissued =
            SubmitToken::__backend_new(t.generation, t.sequence + 1, t.__backend_device_id());
        let (rec, cb) = recorder();
        d.on_complete(unissued, cb);
        assert_eq!(rec.states(), vec![CompletionState::Lost]);
        assert_eq!(registered(&d), 0);
        let t2 = submit_empty(&d);
        poll_until_complete(&d, &t2);
        assert_eq!(rec.states().len(), 1);
        poll_until_complete(&d, &t);
    }

    // CMD-32
    /// 投入した印の callback は `Complete` をちょうど 1 回受け、`Pending` を受けない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_submitted_token_calls_back_complete_exactly_once_and_never_pending() {
        let d = device();
        let t1 = submit_empty(&d);
        let (rec1, cb1) = recorder();
        d.on_complete(copy_of(&t1), cb1);
        poll_until_complete(&d, &t1);
        d.poll(copy_of(&t1));
        let t2 = submit_empty(&d);
        let (_rec2, cb2) = recorder();
        d.on_complete(copy_of(&t2), cb2);
        poll_until_complete(&d, &t2);
        assert_eq!(rec1.states(), vec![CompletionState::Complete]);
        assert_eq!(rec1.threads(), vec![std::thread::current().id()]);
        assert_eq!(registered(&d), 0);
    }

    // CMD-85
    /// 通常の操作では、登録した検証の報告の関数は呼ばれない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_validation_callback_is_not_called_by_normal_operations() {
        let d = device();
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
            let h = d.allocate(16, usage).expect("allocate");
            d.upload(&h, 0, &[0u8; 16]).expect("upload");
            let t = submit_empty(&d);
            poll_until_complete(&d, &t);
            let (_rec, cb) = recorder();
            d.on_complete(copy_of(&t), cb);
            d.free(h);
            for c in &counts {
                assert_eq!(c.load(Ordering::SeqCst), 0);
            }
            assert_eq!(d.validation.delivered_count(), 0);
            assert_eq!(d.validation.undelivered_count(), 0);
        }
    }
}

/// 門の部品（`GateLatch`・`GateState`）の device に触らない試験（TASK-345）。
#[cfg(all(test, feature = "fault-injection"))]
mod gate_tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// 積む手段の代わり。呼ばれた回数を数え、渡された門を写す。
    fn recording<'a>(
        calls: &'a Cell<u32>,
        seen: &'a RefCell<Vec<Arc<GateLatch>>>,
    ) -> impl FnOnce(&Arc<GateLatch>) -> Result<(), ()> + 'a {
        move |latch| {
            calls.set(calls.get() + 1);
            seen.borrow_mut().push(Arc::clone(latch));
            Ok(())
        }
    }

    #[test]
    fn attaching_without_an_armed_gate_launches_nothing() {
        let state = GateState::default();
        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        assert_eq!(calls.get(), 0);
        assert_eq!(state.issued_len(), 0);
    }

    #[test]
    fn arming_twice_launches_one_gate_for_the_next_submission_only() {
        let state = GateState::default();
        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        state.arm();
        state.arm();
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        assert_eq!(calls.get(), 1);
        assert!(!state.is_armed());
        assert_eq!(state.issued_len(), 1);
        assert!(!seen.borrow()[0].is_open());
    }

    #[test]
    fn opening_before_the_submission_clears_the_armed_gate() {
        let state = GateState::default();
        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        state.arm();
        state.open_all();
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        assert_eq!(calls.get(), 0);
        assert!(!state.is_armed());
    }

    #[test]
    fn a_failed_launch_keeps_the_armed_gate() {
        let state = GateState::default();
        let failed: RefCell<Vec<Arc<GateLatch>>> = RefCell::new(Vec::new());
        state.arm();
        let result = state.attach_with(|latch| {
            failed.borrow_mut().push(Arc::clone(latch));
            Err("launch failed")
        });
        assert_eq!(result, Err("launch failed"));
        assert!(state.is_armed());
        assert_eq!(state.issued_len(), 0);

        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        let retried: Result<(), &str> = state.attach_with(|latch| {
            calls.set(calls.get() + 1);
            seen.borrow_mut().push(Arc::clone(latch));
            Ok(())
        });
        assert_eq!(retried, Ok(()));
        assert_eq!(calls.get(), 1);
        assert!(Arc::ptr_eq(&failed.borrow()[0], &seen.borrow()[0]));

        state.open_all();
        assert!(failed.borrow()[0].is_open());
    }

    #[test]
    fn opening_opens_every_issued_gate_and_is_idempotent() {
        let state = GateState::default();
        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        for _ in 0..2 {
            state.arm();
            assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        }
        assert_eq!(state.issued_len(), 2);
        state.open_all();
        assert!(seen.borrow().iter().all(|latch| latch.is_open()));
        assert_eq!(state.issued_len(), 0);
        state.open_all();
        assert!(seen.borrow().iter().all(|latch| latch.is_open()));
    }

    #[test]
    fn an_opened_gate_is_dropped_from_the_issued_list_on_the_next_attach() {
        let state = GateState::default();
        let calls = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        state.arm();
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        seen.borrow()[0].open();
        state.arm();
        assert_eq!(state.attach_with(recording(&calls, &seen)), Ok(()));
        assert_eq!(state.issued_len(), 1);
    }

    #[test]
    fn waiting_on_a_closed_gate_returns_false_after_the_limit() {
        let latch = GateLatch::default();
        assert!(!latch.wait_open(Duration::from_millis(10)));
        assert!(!latch.is_open());
    }

    #[test]
    fn waiting_returns_true_once_another_thread_opens_the_gate() {
        let latch = Arc::new(GateLatch::default());
        let opener = {
            let latch = Arc::clone(&latch);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                latch.open();
            })
        };
        assert!(latch.wait_open(Duration::from_secs(10)));
        opener.join().expect("opener thread");
    }
}

/// 門で止めた投入の、CUDA の device に触る試験（TASK-345 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
mod gate_device_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// 門を仕込んだ後、`poll` が `Pending` を返す側へ寄せるための待ち。
    const SETTLE: Duration = Duration::from_millis(50);

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// 空の記録先を投入して印を返す。
    fn submit_empty(d: &CudaDevice) -> SubmitToken {
        d.submit(d.create_encoder(), &[]).expect("submit")
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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

    /// 門で止めた投入は、開けるまで `Pending` のまま。開けると上限より早く完了する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_gated_submission_stays_pending_until_the_gate_opens() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let t = submit_empty(&d);
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
        let start = Instant::now();
        assert_eq!(d.open_gate(), Ok(()));
        poll_until_complete(&d, &t);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
        assert_eq!(d.open_gate(), Ok(()));
    }

    /// 門で止めた投入の後ろの投入も、門が開くまで `Pending` のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_later_submission_waits_behind_the_gate() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let first = submit_empty(&d);
        let second = submit_empty(&d);
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&second)), CompletionState::Pending);
        assert_eq!(d.open_gate(), Ok(()));
        poll_until_complete(&d, &first);
        poll_until_complete(&d, &second);
    }

    /// 開けない門は上限が過ぎると戻り、投入は完了する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_closed_gate_expires_and_the_submission_completes() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let t = submit_empty(&d);
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
        poll_until_complete(&d, &t);
    }

    /// 投入の前に開けた門は積まれず、投入は上限を待たずに完了する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn opening_before_the_submission_leaves_it_ungated() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        assert_eq!(d.open_gate(), Ok(()));
        let start = Instant::now();
        let t = submit_empty(&d);
        poll_until_complete(&d, &t);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }

    /// 閉じた門を積んだままの `Drop` は、上限を待たずに戻る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dropping_with_a_closed_gate_returns_before_the_expiry() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let _token = submit_empty(&d);
        let start = Instant::now();
        drop(d);
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }

    /// 閉じた門を積んだままの `destroy` は、上限を待たずに戻る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_with_a_closed_gate_returns_before_the_expiry() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let _token = submit_empty(&d);
        let start = Instant::now();
        Box::new(d).destroy();
        assert!(start.elapsed() < GATE_EXPIRY / 2);
    }
}

/// 門で止めた投入に登録した完了の callback の、CUDA の device に触る試験。device の無い環境では流さない（TASK-607 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
mod on_complete_gate_device_tests {
    use super::*;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    /// 門を仕込んだ後、`poll` が `Pending` を返す側へ寄せるための待ち。
    const SETTLE: Duration = Duration::from_millis(50);

    /// callback が受けた状態と、呼ばれたスレッドの記録。
    struct Recorded {
        states: Arc<Mutex<Vec<CompletionState>>>,
        threads: Arc<Mutex<Vec<ThreadId>>>,
    }

    impl Recorded {
        fn states(&self) -> Vec<CompletionState> {
            self.states.lock().unwrap().clone()
        }

        fn threads(&self) -> Vec<ThreadId> {
            self.threads.lock().unwrap().clone()
        }
    }

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// 空の記録先を投入して印を返す。
    fn submit_empty(d: &CudaDevice) -> SubmitToken {
        d.submit(d.create_encoder(), &[]).expect("submit")
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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
    fn recorder() -> (Recorded, Box<dyn FnOnce(CompletionState) + Send>) {
        let states = Arc::new(Mutex::new(Vec::new()));
        let threads = Arc::new(Mutex::new(Vec::new()));
        let (s, t) = (Arc::clone(&states), Arc::clone(&threads));
        let callback = Box::new(move |state| {
            s.lock().unwrap().push(state);
            t.lock().unwrap().push(std::thread::current().id());
        });
        (Recorded { states, threads }, callback)
    }

    /// 登録の表の件数。
    fn registered(d: &CudaDevice) -> usize {
        d.lock_submissions().callbacks.len()
    }

    // CMD-32
    /// 門で止めた投入に登録した callback は、登録・`poll`・門の開けでは呼ばれず、完了の後の `poll` の中で `Complete` を 1 回受ける。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_callback_registered_on_a_gated_token_is_called_complete_once_by_a_later_poll() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let t = submit_empty(&d);
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
        let (rec, cb) = recorder();
        d.on_complete(copy_of(&t), cb);
        assert_eq!(rec.states(), Vec::<CompletionState>::new());
        assert_eq!(registered(&d), 1);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
        assert_eq!(rec.states(), Vec::<CompletionState>::new());
        assert_eq!(d.open_gate(), Ok(()));
        assert_eq!(rec.states(), Vec::<CompletionState>::new());
        poll_until_complete(&d, &t);
        assert_eq!(rec.states(), vec![CompletionState::Complete]);
        assert_eq!(rec.threads(), vec![std::thread::current().id()]);
        assert_eq!(registered(&d), 0);
        d.poll(copy_of(&t));
        assert_eq!(rec.states().len(), 1);
    }

    // CMD-34
    /// 門で止めた投入に登録した callback は、模擬のロストの呼び出しの中で `Lost` を 1 回受け、門を開けた後も破棄の後も再び呼ばれない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_callback_registered_on_a_gated_token_is_called_lost_once_by_a_simulated_loss() {
        let d = device();
        assert_eq!(d.arm_gate(), Ok(()));
        let t = submit_empty(&d);
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
        let (rec, cb) = recorder();
        d.on_complete(copy_of(&t), cb);
        assert_eq!(rec.states(), Vec::<CompletionState>::new());
        assert_eq!(registered(&d), 1);
        assert_eq!(d.simulate_device_lost(DeviceLostReason::Unknown), Ok(()));
        assert_eq!(rec.states(), vec![CompletionState::Lost]);
        assert_eq!(rec.threads(), vec![std::thread::current().id()]);
        assert_eq!(registered(&d), 0);
        assert_eq!(d.open_gate(), Ok(()));
        std::thread::sleep(SETTLE);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
        drop(d);
        assert_eq!(rec.states(), vec![CompletionState::Lost]);
    }
}

/// バッファのコピー・クリアの記録の時点の照らし・投入の時点の組み立て・解放の保留の部品の、device に触らない試験（TASK-624 のポインタ）。
#[cfg(test)]
mod copy_clear_tests {
    use super::*;

    const LEN: u64 = 64;
    const GEN: u64 = 1;

    /// 表に項目があり、世代・払い出しの世代・大きさが合う、同じ device のハンドル。
    fn operand(buffer_id: u64, usage: BufferUsage) -> TransferOperand {
        TransferOperand {
            same_device: true,
            generation_current: true,
            entry: Some(TransferEntry {
                buffer_id,
                generation: GEN,
                issued_matches: true,
                size_matches: true,
                usage,
                allocation_len: LEN,
            }),
        }
    }

    fn src() -> TransferOperand {
        operand(1, BufferUsage::DOWNLOAD)
    }

    fn dst() -> TransferOperand {
        operand(2, BufferUsage::UPLOAD)
    }

    fn other_device(mut o: TransferOperand) -> TransferOperand {
        o.same_device = false;
        o
    }

    fn stale_generation(mut o: TransferOperand) -> TransferOperand {
        o.generation_current = false;
        o
    }

    fn without_entry(mut o: TransferOperand) -> TransferOperand {
        o.entry = None;
        o
    }

    fn other_issue(mut o: TransferOperand) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.issued_matches = false;
        }
        o
    }

    fn wrong_size(mut o: TransferOperand) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.size_matches = false;
        }
        o
    }

    fn with_usage(mut o: TransferOperand, usage: BufferUsage) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.usage = usage;
        }
        o
    }

    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>, needle: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => {
                assert!(msg.contains(needle), "{msg:?} lacks {needle:?}");
            }
            other => panic!("expected InvalidArgument containing {needle:?}, got {other:?}"),
        }
    }

    fn assert_mismatch<T: std::fmt::Debug>(result: Result<T, ContractError>) {
        assert!(
            matches!(result, Err(ContractError::DeviceMismatch)),
            "{result:?}"
        );
    }

    fn recorded(buffer_id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id,
            generation: GEN,
        }
    }

    #[test]
    fn copy_passes_and_records_the_operands() {
        let record = check_copy_record(src(), 4, dst(), 8, 16).expect("copy");
        assert_eq!(
            record,
            Some(TransferRecord::Copy {
                src: recorded(1),
                src_offset: 4,
                dst: recorded(2),
                dst_offset: 8,
                size: 16,
            })
        );
    }

    #[test]
    fn clear_passes_and_records_the_operand() {
        let record = check_clear_record(dst(), 4, 16).expect("clear");
        assert_eq!(
            record,
            Some(TransferRecord::Clear {
                buffer: recorded(2),
                offset: 4,
                size: 16,
            })
        );
    }

    #[test]
    fn copy_rejects_each_row() {
        assert_mismatch(check_copy_record(other_device(src()), 0, dst(), 0, 4));
        assert_mismatch(check_copy_record(src(), 0, other_device(dst()), 0, 4));
        assert_invalid(
            check_copy_record(stale_generation(src()), 0, dst(), 0, 4),
            "generation",
        );
        assert_invalid(
            check_copy_record(src(), 0, stale_generation(dst()), 0, 4),
            "generation",
        );
        assert_invalid(
            check_copy_record(without_entry(src()), 0, dst(), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_copy_record(src(), 0, without_entry(dst()), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_copy_record(other_issue(src()), 0, dst(), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_copy_record(src(), 0, other_issue(dst()), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_copy_record(wrong_size(src()), 0, dst(), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_copy_record(src(), 0, wrong_size(dst()), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 4),
            "DOWNLOAD",
        );
        assert_invalid(
            check_copy_record(src(), 0, with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
            "UPLOAD",
        );
        assert_invalid(
            check_copy_record(src(), LEN, dst(), 0, 4),
            "buffer range end",
        );
        assert_invalid(
            check_copy_record(src(), 0, dst(), LEN - 4, 8),
            "buffer range end",
        );
        assert_invalid(check_copy_record(src(), 2, dst(), 0, 4), "multiples");
        assert_invalid(check_copy_record(src(), 0, dst(), 6, 4), "multiples");
        assert_invalid(check_copy_record(src(), 0, dst(), 0, 6), "multiples");
        let same = operand(1, BufferUsage::DOWNLOAD | BufferUsage::UPLOAD);
        assert_invalid(check_copy_record(same, 0, same, 32, 4), "different buffers");
    }

    #[test]
    fn clear_rejects_each_row() {
        assert_mismatch(check_clear_record(other_device(dst()), 0, 4));
        assert_invalid(
            check_clear_record(stale_generation(dst()), 0, 4),
            "generation",
        );
        assert_invalid(
            check_clear_record(without_entry(dst()), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_clear_record(other_issue(dst()), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_clear_record(wrong_size(dst()), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
            "UPLOAD",
        );
        assert_invalid(check_clear_record(dst(), LEN, 4), "buffer range end");
        assert_invalid(check_clear_record(dst(), 2, 4), "multiples");
        assert_invalid(check_clear_record(dst(), 0, 6), "multiples");
    }

    #[test]
    fn copy_reports_the_earlier_row_when_two_adjacent_rows_apply() {
        // device と世代。
        assert_mismatch(check_copy_record(
            other_device(stale_generation(src())),
            0,
            dst(),
            0,
            4,
        ));
        // 世代と表。
        assert_invalid(
            check_copy_record(stale_generation(without_entry(src())), 0, dst(), 0, 4),
            "generation",
        );
        // 表と大きさ。
        assert_invalid(
            check_copy_record(other_issue(wrong_size(src())), 0, dst(), 0, 4),
            "unknown buffer handle",
        );
        // 大きさと用途。
        assert_invalid(
            check_copy_record(
                wrong_size(with_usage(src(), BufferUsage::UPLOAD)),
                0,
                dst(),
                0,
                4,
            ),
            "size does not match",
        );
        // 用途と範囲。
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), LEN, dst(), 0, 4),
            "DOWNLOAD",
        );
        // 範囲と整列。
        assert_invalid(
            check_copy_record(src(), LEN + 1, dst(), 0, 4),
            "buffer range end",
        );
        // 整列と同じバッファ。
        let same = operand(1, BufferUsage::DOWNLOAD | BufferUsage::UPLOAD);
        assert_invalid(check_copy_record(same, 2, same, 2, 4), "multiples");
        // 同じバッファと長さ 0。
        assert_invalid(check_copy_record(same, 0, same, 0, 0), "different buffers");
        // 行の中は元が先: 元の表に無く、先の世代が古い。
        assert_invalid(
            check_copy_record(without_entry(src()), 0, stale_generation(dst()), 0, 4),
            "unknown buffer handle",
        );
        // 行の中は元が先: 元の用途が足りず、先の用途も足りない。
        assert_invalid(
            check_copy_record(
                with_usage(src(), BufferUsage::UPLOAD),
                0,
                with_usage(dst(), BufferUsage::DOWNLOAD),
                0,
                4,
            ),
            "DOWNLOAD",
        );
    }

    #[test]
    fn clear_reports_the_earlier_row_when_two_adjacent_rows_apply() {
        assert_mismatch(check_clear_record(
            other_device(stale_generation(dst())),
            0,
            4,
        ));
        assert_invalid(
            check_clear_record(stale_generation(without_entry(dst())), 0, 4),
            "generation",
        );
        assert_invalid(
            check_clear_record(other_issue(wrong_size(dst())), 0, 4),
            "unknown buffer handle",
        );
        assert_invalid(
            check_clear_record(wrong_size(with_usage(dst(), BufferUsage::DOWNLOAD)), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), LEN, 4),
            "UPLOAD",
        );
        assert_invalid(check_clear_record(dst(), LEN + 1, 4), "buffer range end");
        assert_invalid(check_clear_record(dst(), LEN - 2, 0), "multiples");
    }

    #[test]
    fn u64_overflow_is_rejected() {
        assert_invalid(
            check_copy_record(src(), u64::MAX - 3, dst(), 0, 8),
            "overflows",
        );
        assert_invalid(
            check_copy_record(src(), 0, dst(), u64::MAX - 3, 8),
            "overflows",
        );
        assert_invalid(check_clear_record(dst(), u64::MAX - 3, 8), "overflows");
    }

    #[test]
    fn zero_length_records_nothing_unless_an_earlier_row_applies() {
        assert_eq!(check_copy_record(src(), 0, dst(), 0, 0).unwrap(), None);
        assert_eq!(check_copy_record(src(), LEN, dst(), 0, 0).unwrap(), None);
        assert_eq!(check_clear_record(dst(), 0, 0).unwrap(), None);
        assert_mismatch(check_copy_record(other_device(src()), 0, dst(), 0, 0));
        assert_invalid(
            check_copy_record(without_entry(src()), 0, dst(), 0, 0),
            "unknown buffer handle",
        );
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 0),
            "DOWNLOAD",
        );
        assert_invalid(
            check_copy_record(src(), LEN + 4, dst(), 0, 0),
            "buffer range end",
        );
        assert_invalid(check_copy_record(src(), 2, dst(), 0, 0), "multiples");
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 0),
            "UPLOAD",
        );
        assert_invalid(check_clear_record(dst(), LEN + 4, 0), "buffer range end");
        assert_invalid(check_clear_record(dst(), 2, 0), "multiples");
    }

    #[test]
    fn usage_rejections_name_the_operation_and_the_missing_usage() {
        for (result, usage) in [
            (
                check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 4),
                "DOWNLOAD",
            ),
            (
                check_copy_record(src(), 0, with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
                "UPLOAD",
            ),
        ] {
            assert_invalid(result.clone(), "copy_buffer_to_buffer");
            assert_invalid(result, usage);
        }
        let cleared = check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4);
        assert_invalid(cleared.clone(), "clear_buffer");
        assert_invalid(cleared, "UPLOAD");
    }

    fn copy_record(src: u64, dst: u64) -> TransferRecord {
        TransferRecord::Copy {
            src: recorded(src),
            src_offset: 4,
            dst: recorded(dst),
            dst_offset: 8,
            size: 16,
        }
    }

    fn clear_record(buffer: u64, offset: u64, size: u64) -> TransferRecord {
        TransferRecord::Clear {
            buffer: recorded(buffer),
            offset,
            size,
        }
    }

    /// 識別子 1〜3 が世代 `GEN`・長さ `LEN` で表にある。
    fn table(id: u64) -> Option<(u64, u64)> {
        (1..=3).contains(&id).then_some((GEN, LEN))
    }

    #[test]
    fn plan_keeps_the_record_order_and_converts_the_ranges() {
        let records = [copy_record(1, 2), clear_record(3, 0, 4), copy_record(2, 1)];
        let jobs = plan_transfers(&records, table, GEN).expect("plan");
        assert_eq!(
            jobs,
            vec![
                TransferJob::Copy {
                    src: 1,
                    src_range: (4, 20),
                    dst: 2,
                    dst_range: (8, 24),
                },
                TransferJob::Clear {
                    buffer: 3,
                    range: (0, 4),
                },
                TransferJob::Copy {
                    src: 2,
                    src_range: (4, 20),
                    dst: 1,
                    dst_range: (8, 24),
                },
            ]
        );
        assert_eq!(plan_transfers(&[], table, GEN).expect("empty"), vec![]);
    }

    #[test]
    fn plan_rejects_a_freed_or_stale_buffer_before_any_range() {
        let freed = "freed before submit";
        for records in [
            vec![copy_record(9, 2)],
            vec![copy_record(1, 9)],
            vec![clear_record(9, 0, 4)],
        ] {
            assert_invalid(plan_transfers(&records, table, GEN), freed);
        }
        // 表の項目の払い出しの世代が記録の世代と違う。
        let reissued = |id: u64| (1..=3).contains(&id).then_some((GEN + 1, LEN));
        assert_invalid(plan_transfers(&[copy_record(1, 2)], reissued, GEN), freed);
        // 記録の世代が今の世代と違う。
        assert_invalid(plan_transfers(&[copy_record(1, 2)], table, GEN + 1), freed);
        // 前の記録の範囲が外れていても、後ろの解放済みを先に返す。
        assert_invalid(
            plan_transfers(
                &[clear_record(1, LEN, 4), clear_record(9, 0, 4)],
                table,
                GEN,
            ),
            freed,
        );
        // 解放済みが無ければ、表の長さで範囲を照らし直す。
        assert_invalid(
            plan_transfers(&[clear_record(1, LEN, 4)], table, GEN),
            "exceeds the buffer",
        );
        let short = |id: u64| (1..=3).contains(&id).then_some((GEN, 8));
        assert_invalid(
            plan_transfers(&[copy_record(1, 2)], short, GEN),
            "exceeds the buffer",
        );
        // あふれる範囲は拒む。
        assert_invalid(
            plan_transfers(&[clear_record(1, u64::MAX - 3, 8)], table, GEN),
            "exceeds the buffer",
        );
    }

    #[test]
    fn jobs_name_the_buffers_they_touch() {
        let copy = TransferJob::Copy {
            src: 1,
            src_range: (0, 4),
            dst: 2,
            dst_range: (0, 4),
        };
        let clear = TransferJob::Clear {
            buffer: 3,
            range: (0, 4),
        };
        assert_eq!(copy.buffer_ids(), vec![1, 2]);
        assert_eq!(clear.buffer_ids(), vec![3]);
        assert_eq!(copy_record(1, 2).buffers(), vec![recorded(1), recorded(2)]);
        assert_eq!(clear_record(3, 0, 4).buffers(), vec![recorded(3)]);
    }

    #[test]
    fn open_encoders_record_only_to_open_ids_and_claim_returns_the_records_in_order() {
        let open = OpenEncoders::default();
        open.open(0);
        assert!(!open.is_open(0));
        assert!(matches!(
            open.record(0, clear_record(1, 0, 4)),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            open.record(7, clear_record(1, 0, 4)),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(open.lock().is_empty());
        open.open(5);
        open.open(6);
        assert_eq!(open.record(5, clear_record(1, 0, 4)), Ok(()));
        assert_eq!(open.record(6, clear_record(2, 0, 4)), Ok(()));
        assert_eq!(open.record(5, clear_record(3, 0, 4)), Ok(()));
        for ids in [&[0_u64][..], &[7], &[5, 5], &[5, 7]] {
            assert!(matches!(
                open.claim(ids),
                Err(ContractError::InvalidArgument(_))
            ));
            assert_eq!(open.lock().len(), 2);
            assert!(open.is_open(5) && open.is_open(6));
        }
        assert_eq!(
            open.claim(&[6, 5]),
            Ok(vec![
                clear_record(2, 0, 4),
                clear_record(1, 0, 4),
                clear_record(3, 0, 4),
            ])
        );
        assert!(open.lock().is_empty());
        // 破棄された記録先は、記録ごと表から外れる。
        open.open(9);
        assert_eq!(open.record(9, clear_record(1, 0, 4)), Ok(()));
        open.close(9);
        assert!(!open.is_open(9));
        assert!(matches!(
            open.record(9, clear_record(1, 0, 4)),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn pair_mut_borrows_two_distinct_entries() {
        let mut map: BTreeMap<u64, i32> = BTreeMap::from([(1, 10), (2, 20), (3, 30)]);
        {
            let (shared, unique) = pair_mut(&mut map, 3, 1).expect("pair");
            assert_eq!(*shared, 30);
            *unique += *shared;
        }
        assert_eq!(map[&1], 40);
        assert_eq!(map[&3], 30);
        assert!(pair_mut(&mut map, 2, 2).is_none());
        assert!(pair_mut(&mut map, 9, 1).is_none());
        assert!(pair_mut(&mut map, 1, 9).is_none());
    }

    #[test]
    fn hold_or_release_holds_only_while_the_last_submission_is_unfinished() {
        let mut pending = PendingReleases::<u32>::default();
        let unfinished = |sequence: u64| sequence == 5;
        assert_eq!(hold_or_release(1, None, unfinished, &mut pending), Some(1));
        assert_eq!(pending.len(), 0);
        assert_eq!(hold_or_release(2, Some(5), unfinished, &mut pending), None);
        assert_eq!(pending.len(), 1);
        assert_eq!(
            hold_or_release(3, Some(6), unfinished, &mut pending),
            Some(3)
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(
            hold_or_release(4, Some(5), |_| false, &mut pending),
            Some(4)
        );
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn release_step_holds_native_items_while_a_transfer_remains() {
        use ReleaseStep::{Hold, Release, Retire};
        use ReleaseTo::{Native, Pool};
        let table = [
            (Pool, false, false, Retire),
            (Pool, false, true, Retire),
            (Pool, true, false, Hold),
            (Pool, true, true, Hold),
            (Native, false, false, Release),
            (Native, false, true, Hold),
            (Native, true, false, Hold),
            (Native, true, true, Hold),
        ];
        for (to, unfinished, left, expected) in table {
            assert_eq!(
                release_step(to, unfinished, left),
                expected,
                "{to:?} {unfinished} {left}"
            );
        }
    }

    #[test]
    fn pending_releases_take_ready_keeps_order_and_destination() {
        let held = |entry, to| Held { entry, to };
        let mut pending = PendingReleases::<Held<char>>::default();
        pending.push(3, held('a', ReleaseTo::Pool));
        pending.push(1, held('b', ReleaseTo::Native));
        pending.push(2, held('c', ReleaseTo::Pool));
        pending.push(4, held('d', ReleaseTo::Native));
        assert_eq!(pending.len(), 4);
        let taken = pending.take_ready(|sequence, _| sequence == 1 || sequence == 2);
        let taken: Vec<(char, ReleaseTo)> = taken.into_iter().map(|h| (h.entry, h.to)).collect();
        assert_eq!(
            taken,
            vec![('b', ReleaseTo::Native), ('c', ReleaseTo::Pool)]
        );
        assert_eq!(pending.len(), 2);
        let rest = pending.take_ready(|_, _| true);
        let rest: Vec<(char, ReleaseTo)> = rest.into_iter().map(|h| (h.entry, h.to)).collect();
        assert_eq!(rest, vec![('a', ReleaseTo::Pool), ('d', ReleaseTo::Native)]);
        assert_eq!(pending.len(), 0);
    }

    #[test]
    fn take_ready_with_release_step_holds_native_until_the_transfer_ends() {
        let fill = || {
            let mut pending = PendingReleases::<Held<char>>::default();
            pending.push(
                0,
                Held {
                    entry: 'n',
                    to: ReleaseTo::Native,
                },
            );
            pending.push(
                0,
                Held {
                    entry: 'p',
                    to: ReleaseTo::Pool,
                },
            );
            pending
        };
        let ready = |left: bool| {
            move |_: u64, item: &Held<char>| release_step(item.to, false, left) != ReleaseStep::Hold
        };
        let mut pending = fill();
        let out = pending.take_ready(ready(true));
        assert_eq!(out.iter().map(|h| h.entry).collect::<Vec<_>>(), vec!['p']);
        assert_eq!(pending.len(), 1);
        let out = pending.take_ready(ready(false));
        assert_eq!(out.iter().map(|h| h.entry).collect::<Vec<_>>(), vec!['n']);
        let mut pending = fill();
        let out = pending.take_ready(ready(false));
        assert_eq!(
            out.iter().map(|h| h.entry).collect::<Vec<_>>(),
            vec!['n', 'p']
        );
    }

    #[test]
    fn remove_issued_on_held_entries_ignores_forged_ids() {
        let mut map = BTreeMap::new();
        map.insert(
            1u64,
            (
                Held {
                    entry: 'a',
                    to: ReleaseTo::Native,
                },
                1u64,
            ),
        );
        assert!(remove_issued(&mut map, 2, 1, |e| e.1).is_none());
        assert!(remove_issued(&mut map, 1, 9, |e| e.1).is_none());
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn pending_releases_take_finished_keeps_the_unfinished_in_order() {
        let mut pending = PendingReleases::<char>::default();
        pending.push(3, 'a');
        pending.push(1, 'b');
        pending.push(2, 'c');
        pending.push(4, 'd');
        assert_eq!(pending.len(), 4);
        let finished = pending.take_finished(|sequence| sequence == 3 || sequence == 4);
        assert_eq!(finished, vec!['b', 'c']);
        assert_eq!(pending.len(), 2);
        assert!(pending.take_finished(|_| true).is_empty());
        assert_eq!(pending.len(), 2);
        assert_eq!(pending.take_finished(|_| false), vec!['a', 'd']);
        assert_eq!(pending.len(), 0);
    }

    #[test]
    fn a_sequence_stays_unfinished_until_reclaim_removes_it() {
        let mut subs = Submissions::<GroupState>::new();
        for state in [
            GroupState::Completed,
            GroupState::Failed,
            GroupState::Pending,
            GroupState::Completed,
        ] {
            subs.issue(|| Ok(state)).expect("issue");
        }
        assert!((1..=4).all(|sequence| subs.is_unfinished(sequence)));
        subs.reclaim(|state| *state);
        assert!(!subs.is_unfinished(1));
        // 失敗として回収した番号は、表から外れても真。
        assert!(subs.is_unfinished(2));
        assert!(subs.is_unfinished(3));
        // 先頭が未完了で止まっているので、完了していても残る。
        assert!(subs.is_unfinished(4));
        assert!(!subs.is_unfinished(0));
        assert!(!subs.is_unfinished(5));
    }
}

/// バッファのコピーとクリアの記録と投入の、CUDA の device に触る試験。device の無い環境では流さない（TASK-624 のポインタ）。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod copy_clear_device_tests {
    use super::*;
    use std::time::{Duration, Instant};

    const LEN: u64 = 64;

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// 読み書きの両方を許す用途。
    fn both() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 0 でない値が並ぶ長さ `LEN` の列。`seed` で並びを変える。
    fn pattern(seed: u8) -> Vec<u8> {
        (0..LEN)
            .map(|i| u8::try_from(i % 200).unwrap_or(0).wrapping_add(seed) | 1)
            .collect()
    }

    /// 確保して `bytes` を先頭から書く。
    fn filled(d: &CudaDevice, bytes: &[u8]) -> BufferHandle {
        let h = d.allocate(LEN, both()).expect("allocate");
        d.upload(&h, 0, bytes).expect("upload");
        h
    }

    /// バッファ全体の読み戻し。
    fn read(d: &CudaDevice, h: &BufferHandle) -> Vec<u8> {
        d.download_blocking(h, 0, LEN).expect("download")
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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

    /// CPU の参照。`dst` の `dst_offset` へ、`src` の `src_offset` からの `size` バイトを写した列。
    fn copied(
        dst: &[u8],
        src: &[u8],
        src_offset: usize,
        dst_offset: usize,
        size: usize,
    ) -> Vec<u8> {
        let mut out = dst.to_vec();
        out[dst_offset..dst_offset + size].copy_from_slice(&src[src_offset..src_offset + size]);
        out
    }

    /// CPU の参照。`bytes` の `offset` からの `size` バイトを 0 にした列。
    fn cleared(bytes: &[u8], offset: usize, size: usize) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out[offset..offset + size].fill(0);
        out
    }

    /// 記録の後・投入の前の読み戻しは元の値のまま。投入の完了の後に写しが現れる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_recorded_copy_takes_effect_only_after_submit() {
        let d = device();
        let src_bytes = pattern(1);
        let zeros = vec![0u8; LEN as usize];
        let src = filled(&d, &src_bytes);
        let dst = d.allocate(LEN, both()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut enc, &src, 8, &dst, 16, 32),
            Ok(())
        );
        assert_eq!(read(&d, &dst), zeros);
        let t = d.submit(enc, &[]).expect("submit");
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &dst), copied(&zeros, &src_bytes, 8, 16, 32));
        assert_eq!(read(&d, &src), src_bytes);
    }

    /// クリアは範囲だけを 0 にし、効くのは投入の完了の後。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_recorded_clear_zeroes_only_the_range() {
        let d = device();
        let bytes = pattern(2);
        let buf = filled(&d, &bytes);
        let mut enc = d.create_encoder();
        assert_eq!(d.clear_buffer(&mut enc, &buf, 4, 32), Ok(()));
        assert_eq!(read(&d, &buf), bytes);
        let t = d.submit(enc, &[]).expect("submit");
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &buf), cleared(&bytes, 4, 32));
    }

    /// 1 つの記録先の記録は、記録の順に効く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn records_take_effect_in_record_order() {
        let d = device();
        let bytes = pattern(3);
        let a = filled(&d, &bytes);
        let b = d.allocate(LEN, both()).expect("allocate");
        let c = d.allocate(LEN, both()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, LEN), Ok(()));
        assert_eq!(d.clear_buffer(&mut enc, &b, 0, 16), Ok(()));
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &b, 0, &c, 0, LEN), Ok(()));
        let t = d.submit(enc, &[]).expect("submit");
        poll_until_complete(&d, &t);
        let expected = cleared(&bytes, 0, 16);
        assert_eq!(read(&d, &b), expected);
        assert_eq!(read(&d, &c), expected);
    }

    /// `submit_many` は渡した記録先の順に効く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn submit_many_runs_each_encoder_in_the_given_order() {
        let d = device();
        let bytes = pattern(4);
        let a = filled(&d, &bytes);
        let b = d.allocate(LEN, both()).expect("allocate");
        let c = d.allocate(LEN, both()).expect("allocate");
        let mut first = d.create_encoder();
        let mut second = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut first, &a, 0, &b, 0, LEN),
            Ok(())
        );
        assert_eq!(
            d.copy_buffer_to_buffer(&mut second, &b, 0, &c, 0, LEN),
            Ok(())
        );
        let t = d
            .submit_many(vec![first, second], &[], &[])
            .expect("submit_many");
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &c), bytes);
    }

    /// 拒まれた記録は記録先を変えず、続く正しい記録は投入で効く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_rejected_record_leaves_the_encoder_usable() {
        let d = device();
        let bytes = pattern(5);
        let a = filled(&d, &bytes);
        let b = d.allocate(LEN, both()).expect("allocate");
        let download_only = d.allocate(LEN, BufferUsage::DOWNLOAD).expect("allocate");
        let mut enc = d.create_encoder();
        let rejected = [
            // コピーの用途: 先に `UPLOAD` が無い。
            d.copy_buffer_to_buffer(&mut enc, &a, 0, &download_only, 0, 4),
            // コピーの範囲: 元の範囲が終わりを越える。
            d.copy_buffer_to_buffer(&mut enc, &a, 4, &b, 0, LEN),
            // コピーの整列: 長さが 4 の倍数でない。
            d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, 3),
            // コピーの元と先が同じバッファ。
            d.copy_buffer_to_buffer(&mut enc, &a, 0, &a, 0, 4),
            // クリアの用途: `UPLOAD` が無い。
            d.clear_buffer(&mut enc, &download_only, 0, 4),
            // クリアの範囲。
            d.clear_buffer(&mut enc, &a, 0, LEN + 4),
            // クリアの整列: offset が 4 の倍数でない。
            d.clear_buffer(&mut enc, &a, 2, 4),
        ];
        for (index, result) in rejected.iter().enumerate() {
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "record {index}: {result:?}"
            );
        }
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, LEN), Ok(()));
        let t = d.submit(enc, &[]).expect("submit");
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &b), bytes);
        assert_eq!(read(&d, &download_only), vec![0u8; LEN as usize]);
    }

    /// 長さ 0 のコピーとクリアは `Ok(())` で、何も変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_zero_length_record_changes_nothing() {
        let d = device();
        let bytes = pattern(6);
        let a = filled(&d, &bytes);
        let b = d.allocate(LEN, both()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, 0), Ok(()));
        assert_eq!(d.clear_buffer(&mut enc, &a, 0, 0), Ok(()));
        let t = d.submit(enc, &[]).expect("submit");
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &a), bytes);
        assert_eq!(read(&d, &b), vec![0u8; LEN as usize]);
    }

    /// 記録の後に元を `free` すると `submit` は拒まれ、投入の数も次の通し番号も進まない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn freeing_a_recorded_buffer_before_submit_rejects_the_submit() {
        let d = device();
        let a = filled(&d, &pattern(7));
        let b = d.allocate(LEN, both()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, LEN), Ok(()));
        d.free(a);
        let before = d.test_submitted_count();
        let rejected = d.submit(enc, &[]);
        assert!(
            matches!(rejected, Err(ContractError::InvalidArgument(_))),
            "{rejected:?}"
        );
        assert_eq!(d.test_submitted_count(), before);
        let next = d.submit(d.create_encoder(), &[]).expect("submit");
        assert_eq!(next.sequence, before + 1);
        poll_until_complete(&d, &next);
        assert_eq!(read(&d, &b), vec![0u8; LEN as usize]);
    }

    /// 投入の直後に元を `free` しても結果は保たれ、同じ長さの次の確保は全 0。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn freeing_a_buffer_right_after_submit_keeps_the_result() {
        let d = device();
        let bytes = pattern(8);
        let a = filled(&d, &bytes);
        let b = d.allocate(LEN, both()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(d.copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, LEN), Ok(()));
        let t = d.submit(enc, &[]).expect("submit");
        d.free(a);
        poll_until_complete(&d, &t);
        assert_eq!(read(&d, &b), bytes);
        let next = d.allocate(LEN, both()).expect("allocate");
        assert_eq!(read(&d, &next), vec![0u8; LEN as usize]);
    }
}

/// 門で止めたコピーに使ったバッファの解放の保留と回収の、CUDA の device に触る試験。device の無い環境では流さない（TASK-624 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
mod copy_clear_gate_device_tests {
    use super::*;
    use std::time::{Duration, Instant};

    const LEN: u64 = 64;

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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

    /// 解放を保留しているバッファの数。
    fn held(d: &CudaDevice) -> usize {
        d.lock().pending.len()
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// コピーに使ったバッファの `free` だけが投入の完了まで保留され、完了の後に解かれる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn buffers_freed_while_their_copy_is_gated_are_held_until_completion() {
        let d = device();
        let src = d.allocate(LEN, usage()).expect("allocate");
        let dst = d.allocate(LEN, usage()).expect("allocate");
        let unused = d.allocate(LEN, usage()).expect("allocate");
        d.upload(&src, 0, &[1u8; 64]).expect("upload");
        assert_eq!(d.arm_gate(), Ok(()));
        let mut enc = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN),
            Ok(())
        );
        let t = d.submit(enc, &[]).expect("submit");
        d.free(unused);
        assert_eq!(held(&d), 0);
        d.free(src);
        assert_eq!(held(&d), 1);
        d.free(dst);
        assert_eq!(held(&d), 2);
        assert_eq!(d.open_gate(), Ok(()));
        poll_until_complete(&d, &t);
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Complete);
        assert_eq!(held(&d), 0);
    }

    /// 保留したバッファは、`allocate`・`submit`・`submit_many`・`poll` のどれを呼んでも、投入が終わっていれば解かれる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn held_buffers_are_released_at_each_recovery_point() {
        let d = device();
        for point in ["allocate", "submit", "submit_many", "poll"] {
            let src = d.allocate(LEN, usage()).expect("allocate");
            let dst = d.allocate(LEN, usage()).expect("allocate");
            let sync = d.allocate(LEN, usage()).expect("allocate");
            d.upload(&src, 0, &[1u8; 64]).expect("upload");
            assert_eq!(d.arm_gate(), Ok(()));
            let mut enc = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN),
                Ok(())
            );
            let t = d.submit(enc, &[]).expect("submit");
            d.free(src);
            assert_eq!(held(&d), 1, "{point}: before opening");
            assert_eq!(d.open_gate(), Ok(()));
            // 4 バイトの書き込みは stream を同期するが、保留の回収はしない。
            d.upload(&sync, 0, &[2u8; 4]).expect("upload");
            assert_eq!(held(&d), 1, "{point}: after syncing");
            match point {
                "allocate" => {
                    let h = d.allocate(LEN, usage()).expect("allocate");
                    d.free(h);
                }
                "submit" => {
                    d.submit(d.create_encoder(), &[]).expect("submit");
                }
                "submit_many" => {
                    d.submit_many(vec![d.create_encoder()], &[], &[])
                        .expect("submit_many");
                }
                _ => assert_eq!(d.poll(copy_of(&t)), CompletionState::Complete),
            }
            assert_eq!(held(&d), 0, "{point}: after the recovery point");
            d.free(dst);
            d.free(sync);
        }
    }
}

/// バッファの明示の破棄の内部の入口の、CUDA の device に触る試験。device の無い環境では流さない（TASK-350 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
mod destroy_buffer_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    const LEN: u64 = 64;

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 読み書きの両方を許す用途。
    fn both() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// dispatch の束縛に使える用途。
    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `h` と同じ欄を持つ写し。
    fn copy_of(h: &BufferHandle) -> BufferHandle {
        forged(
            h,
            h.__backend_generation(),
            h.__backend_id(),
            h.__backend_device_id(),
        )
    }

    /// `h` の世代・識別子・device の識別子だけを差し替えた写し。
    fn forged(h: &BufferHandle, generation: u64, id: u64, device_id: u64) -> BufferHandle {
        BufferHandle::__backend_new(generation, id, device_id, h.size(), h.usage())
    }

    /// 再利用の一覧の件数。
    fn pool_len(d: &CudaDevice) -> usize {
        d.lock().pool.entries
    }

    /// 解放の保留の数。
    fn held(d: &CudaDevice) -> u64 {
        d.pending_release_count().expect("pending count")
    }

    /// 手放した数と、手放せず漏らした数。
    fn released(d: &CudaDevice) -> (u64, u64) {
        (
            d.returned_buffers.load(Ordering::SeqCst),
            d.leaked_buffers.load(Ordering::SeqCst),
        )
    }

    /// 識別子 `id` のバッファが表にあるか。
    fn in_map(d: &CudaDevice, id: u64) -> bool {
        d.lock().map.contains_key(&id)
    }

    /// 開いている記録先の記録の数。集合に無い記録先は `None`。
    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> Option<usize> {
        d.open.lock().get(&encoder.__backend_id()).map(Vec::len)
    }

    /// 投入済みの表の件数。
    fn submitted_table(d: &CudaDevice) -> usize {
        d.lock_submissions().pending.len()
    }

    /// `COUNT` のパイプライン。配置は slot 0 だけ。
    fn count_pipeline(d: &CudaDevice) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source: COUNT,
                entry_point: "count",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("pipeline")
    }

    // MEM-43
    /// 使用中でないバッファの破棄は、表から外して手放す。解放の保留の数は 0 のままで、再利用の一覧は増えない。
    /// 同じ手順の `free` は一覧の件数が 1 増え、手放した数は変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_an_unused_buffer_hands_it_back_without_the_pool() {
        within(|| {
            let d = device();
            let h = d.allocate(LEN, both()).expect("allocate");
            d.upload(&h, 0, &[3u8; LEN as usize]).expect("upload");
            let id = h.__backend_id();
            let (pool, (returned, leaked)) = (pool_len(&d), released(&d));
            d.destroy_buffer(h);
            assert!(!in_map(&d, id));
            assert_eq!(held(&d), 0);
            assert_eq!(pool_len(&d), pool);
            assert_eq!(released(&d), (returned + 1, leaked));

            let control = d.allocate(LEN, both()).expect("allocate");
            d.upload(&control, 0, &[3u8; LEN as usize]).expect("upload");
            d.free(control);
            assert_eq!(held(&d), 0);
            assert_eq!(pool_len(&d), pool + 1);
            assert_eq!(released(&d), (returned + 1, leaked));
        });
    }

    // MEM-43
    /// 別の device・表に無い識別子・世代の違うハンドル・`free` 済みと破棄済みの写しの破棄は何も変えない。
    /// 自 device の同じ識別子のバッファは残り、後で破棄できる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_foreign_unknown_or_stale_handles_changes_nothing() {
        within(|| {
            let d = device();
            let other = device();
            let own = d.allocate(LEN, both()).expect("allocate");
            let theirs = other.allocate(LEN, both()).expect("allocate");
            let freed = d.allocate(LEN, both()).expect("allocate");
            let freed_copy = copy_of(&freed);
            d.free(freed);
            let gone = d.allocate(LEN, both()).expect("allocate");
            let gone_copy = copy_of(&gone);
            d.destroy_buffer(gone);

            let (own_id, device_id) = (own.__backend_id(), own.__backend_device_id());
            let generation = own.__backend_generation();
            let map_len = d.lock().map.len();
            let before = (map_len, pool_len(&d), held(&d), released(&d));
            let candidates = [
                copy_of(&theirs),
                forged(&own, generation, own_id, device_id ^ u64::MAX),
                forged(&own, generation, 0, device_id),
                forged(&own, generation, u64::MAX, device_id),
                forged(&own, generation + 1, own_id, device_id),
                freed_copy,
                gone_copy,
            ];
            for candidate in candidates {
                d.destroy_buffer(candidate);
                let map_len = d.lock().map.len();
                let now = (map_len, pool_len(&d), held(&d), released(&d));
                assert_eq!(now, before);
            }
            assert!(in_map(&d, own_id));
            assert!(in_map(&other, theirs.__backend_id()));
            assert_eq!(d.upload(&own, 0, &[1u8; 4]), Ok(()));

            let returned = released(&d).0;
            d.destroy_buffer(own);
            assert!(!in_map(&d, own_id));
            assert_eq!(released(&d).0, returned + 1);
            let theirs_id = theirs.__backend_id();
            other.destroy_buffer(theirs);
            assert!(!in_map(&other, theirs_id));
        });
    }

    // MEM-43
    /// 破棄したバッファを使うコピーとクリアの記録は `InvalidArgument`。破棄の前に記録したコピーを含む投入も
    /// `InvalidArgument` で、投入の数も投入済みの表の件数も増えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_destroyed_buffer_is_rejected_by_later_records_and_by_the_submit() {
        within(|| {
            let d = device();
            let a = d.allocate(LEN, both()).expect("allocate");
            let b = d.allocate(LEN, both()).expect("allocate");
            let stale = copy_of(&a);
            d.destroy_buffer(a);
            let mut enc = d.create_encoder();
            let copied = d.copy_buffer_to_buffer(&mut enc, &stale, 0, &b, 0, LEN);
            assert!(
                matches!(copied, Err(ContractError::InvalidArgument(_))),
                "{copied:?}"
            );
            let cleared = d.clear_buffer(&mut enc, &stale, 0, LEN);
            assert!(
                matches!(cleared, Err(ContractError::InvalidArgument(_))),
                "{cleared:?}"
            );

            let src = d.allocate(LEN, both()).expect("allocate");
            let mut enc = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut enc, &src, 0, &b, 0, LEN),
                Ok(())
            );
            d.destroy_buffer(src);
            let (count, table) = (d.test_submitted_count(), submitted_table(&d));
            let rejected = d.submit(enc, &[]);
            assert!(
                matches!(rejected, Err(ContractError::InvalidArgument(_))),
                "{rejected:?}"
            );
            assert_eq!(d.test_submitted_count(), count);
            assert_eq!(submitted_table(&d), table);
            let next = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(next.sequence, count + 1);
        });
    }

    // MEM-43
    /// 破棄したバッファを束縛する `dispatch` と `dispatch_ex` は `unknown buffer handle` で、記録先の記録を変えない。
    /// 束縛を記録してから束縛したバッファを破棄すると、投入は slot を含む `InvalidArgument` で、投入の数は進まない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_destroyed_bound_buffer_is_rejected_by_dispatch_and_by_the_submit() {
        within(|| {
            let d = device();
            let p = count_pipeline(&d);
            let kept = d.allocate(4, usage()).expect("allocate");
            let doomed = d.allocate(4, usage()).expect("allocate");
            let stale = copy_of(&doomed);
            let dims = [4, 1, 1];
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &kept, 0)], dims)
                .expect("dispatch");
            d.dispatch(&mut e, &p, &[Binding::new(0, &doomed, 0)], dims)
                .expect("dispatch");
            d.destroy_buffer(doomed);
            let (count, table) = (d.test_submitted_count(), submitted_table(&d));
            assert_eq!(
                d.submit(e, &[]).map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "a bound buffer was freed before submit (binding slot 0)".into()
                ))
            );
            assert_eq!(d.test_submitted_count(), count);
            assert_eq!(submitted_table(&d), table);

            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &kept, 0)], dims)
                .expect("dispatch");
            let bindings = [Binding::new(0, &stale, 0)];
            let rejected = [
                d.dispatch(&mut e, &p, &bindings, dims),
                d.dispatch_ex(&mut e, &p, &bindings, &[], dims, [1, 1, 1], &[]),
            ];
            for result in rejected {
                assert_eq!(
                    result,
                    Err(ContractError::InvalidArgument(
                        "dispatch_ex: unknown buffer handle".into()
                    ))
                );
            }
            assert_eq!(records_of(&d, &e), Some(1));
        });
    }

    // MEM-43
    /// 模擬のロストの後に破棄しても panic せず、表から外れる。写しの破棄は何も変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_after_a_simulated_loss_removes_the_entry_without_panicking() {
        within(|| {
            let d = device();
            let h = d.allocate(LEN, both()).expect("allocate");
            let again = copy_of(&h);
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            assert_eq!(d.lock().map.len(), 1);
            let (returned, leaked) = released(&d);
            d.destroy_buffer(h);
            assert_eq!(d.lock().map.len(), 0);
            let (returned_now, leaked_now) = released(&d);
            assert_eq!(returned_now + leaked_now, returned + leaked + 1);
            d.destroy_buffer(again);
            assert_eq!(d.lock().map.len(), 0);
            assert_eq!(released(&d), (returned_now, leaked_now));
        });
    }
}

/// 使用中のバッファの破棄と `free` との違いの、CUDA の device に触る試験。device の無い環境では流さない（TASK-350 のポインタ）。
#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
mod destroy_in_use_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    const LEN: u64 = 64;

    /// 期限つきの待ちの期限。門が自分で開く時間より短い。
    const WAIT: Duration = Duration::from_millis(100);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 解放の保留の数。
    fn held(d: &CudaDevice) -> u64 {
        d.pending_release_count().expect("pending count")
    }

    /// 手放した数と、手放せず漏らした数。
    fn released(d: &CudaDevice) -> (u64, u64) {
        (
            d.returned_buffers.load(Ordering::SeqCst),
            d.leaked_buffers.load(Ordering::SeqCst),
        )
    }

    /// 再利用の一覧の件数。
    fn pool_len(d: &CudaDevice) -> usize {
        d.lock().pool.entries
    }

    /// 投入済みの表の件数。
    fn submitted_table(d: &CudaDevice) -> usize {
        d.lock_submissions().pending.len()
    }

    /// 門で止めたコピーの準備。元・先・同期用のバッファと、元に書いた内容を返す。
    /// 3 つとも門を仕込む前に確保して書き終える。
    fn prepare(d: &CudaDevice) -> (BufferHandle, BufferHandle, BufferHandle, Vec<u8>) {
        let src = d.allocate(LEN, usage()).expect("allocate");
        let dst = d.allocate(LEN, usage()).expect("allocate");
        let sync = d.allocate(LEN, usage()).expect("allocate");
        let bytes = vec![5u8; LEN as usize];
        d.upload(&src, 0, &bytes).expect("upload");
        (src, dst, sync, bytes)
    }

    /// 門を仕込み、`src` から `dst` へのコピーを投入する。
    fn submit_gated_copy(d: &CudaDevice, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
        assert_eq!(d.arm_gate(), Ok(()));
        let mut enc = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut enc, src, 0, dst, 0, LEN),
            Ok(())
        );
        d.submit(enc, &[]).expect("submit")
    }

    // MEM-43
    /// 門で止めたコピーの元を破棄しても、完了までは手放さない。投入済みの表の件数と投入の結果は変わらない。
    /// 完了の前の `poll` は回収の点だが、手放さない。完了の後の回収の点で手放し、再利用の一覧には入れない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroying_the_source_of_a_gated_copy_releases_it_after_completion() {
        within(|| {
            let d = device();
            let (src, dst, sync, bytes) = prepare(&d);
            let (pool, (returned, leaked)) = (pool_len(&d), released(&d));
            let t = submit_gated_copy(&d, &src, &dst);
            d.destroy_buffer(src);
            assert_eq!(held(&d), 1);
            assert_eq!(submitted_table(&d), 1);
            assert_eq!(released(&d), (returned, leaked));
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Pending);
            assert_eq!(held(&d), 1);
            assert_eq!(released(&d), (returned, leaked));

            assert_eq!(d.open_gate(), Ok(()));
            // 4 バイトの書き込みは stream を同期するが、保留の回収はしない。
            d.upload(&sync, 0, &[2u8; 4]).expect("upload");
            assert_eq!(held(&d), 1);
            assert_eq!(released(&d), (returned, leaked));

            assert_eq!(d.poll(copy_of(&t)), CompletionState::Complete);
            assert_eq!(held(&d), 0);
            assert_eq!(released(&d), (returned + 1, leaked));
            assert_eq!(pool_len(&d), pool);
            assert_eq!(d.download_blocking(&dst, 0, LEN), Ok(bytes));
            d.free(dst);
            d.free(sync);
        });
    }

    // MEM-43
    /// 期限つきの `wait_blocking` が `Timeout` を返している間は、破棄したバッファを手放さない。
    /// 完了まで待つ `wait_blocking` の回収の点で手放す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_timed_out_wait_keeps_a_destroyed_buffer_until_completion() {
        within(|| {
            let d = device();
            let (src, dst, sync, bytes) = prepare(&d);
            let (pool, (returned, leaked)) = (pool_len(&d), released(&d));
            let t = submit_gated_copy(&d, &src, &dst);
            d.destroy_buffer(src);
            assert_eq!(held(&d), 1);
            assert_eq!(
                d.wait_blocking(copy_of(&t), Some(WAIT)),
                Err(ContractError::Timeout)
            );
            assert_eq!(held(&d), 1);
            assert_eq!(submitted_table(&d), 1);
            assert_eq!(released(&d), (returned, leaked));
            assert_eq!(
                d.poll_ex(copy_of(&t)),
                fandhe_silicon_core::error::CompletionStateEx::Pending
            );
            assert_eq!(held(&d), 1);

            assert_eq!(d.open_gate(), Ok(()));
            assert_eq!(d.wait_blocking(copy_of(&t), None), Ok(()));
            assert_eq!(held(&d), 0);
            assert_eq!(released(&d), (returned + 1, leaked));
            assert_eq!(pool_len(&d), pool);
            assert_eq!(d.download_blocking(&dst, 0, LEN), Ok(bytes));
            d.free(dst);
            d.free(sync);
        });
    }

    /// 門で止めたコピーの元を `free` か破棄で手放し、完了の後の回収の点を通す。
    /// 返す値は、回収の前の解放の保留の数・回収の後の解放の保留の数・再利用の一覧の件数の増え・手放した数の増え。
    /// 腕ごとに新しい device を使うので、確保による一覧の再利用が基準の値を動かさない。
    fn hand_back_under_gate(destroy: bool) -> (u64, u64, usize, u64) {
        let d = device();
        let (src, dst, sync, _) = prepare(&d);
        let (pool, (returned, _)) = (pool_len(&d), released(&d));
        let t = submit_gated_copy(&d, &src, &dst);
        if destroy {
            d.destroy_buffer(src);
        } else {
            d.free(src);
        }
        let before = held(&d);
        assert_eq!(d.open_gate(), Ok(()));
        d.upload(&sync, 0, &[2u8; 4]).expect("upload");
        assert_eq!(d.poll(copy_of(&t)), CompletionState::Complete);
        (
            before,
            held(&d),
            pool_len(&d) - pool,
            released(&d).0 - returned,
        )
    }

    // MEM-43
    /// 同じ手順で、`free` は再利用の一覧の件数を 1 増やし、破棄は増やさずネイティブへ手放す。
    /// どちらも完了までは手放しを遅らせ、完了の後の回収の点で 0 に戻る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn free_returns_a_gated_buffer_to_the_pool_while_destroy_does_not() {
        within(|| {
            assert_eq!(hand_back_under_gate(false), (1, 0, 1, 0));
            assert_eq!(hand_back_under_gate(true), (1, 0, 0, 1));
        });
    }

    // MEM-43
    /// 同じ投入に使った 2 つのバッファの片方を破棄し、もう片方を `free` すると、解放の保留の数は合計で 2 になる。
    /// 完了の後の回収の点で、`free` の側だけが再利用の一覧に入る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroy_and_free_on_one_submission_are_counted_together() {
        within(|| {
            let d = device();
            let (src, dst, sync, _) = prepare(&d);
            let (pool, (returned, leaked)) = (pool_len(&d), released(&d));
            let t = submit_gated_copy(&d, &src, &dst);
            d.destroy_buffer(src);
            d.free(dst);
            assert_eq!(held(&d), 2);
            assert_eq!(released(&d), (returned, leaked));
            assert_eq!(d.open_gate(), Ok(()));
            d.upload(&sync, 0, &[2u8; 4]).expect("upload");
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Complete);
            assert_eq!(held(&d), 0);
            assert_eq!(pool_len(&d), pool + 1);
            assert_eq!(released(&d), (returned + 1, leaked));
            d.free(sync);
        });
    }
}

/// 解放の保留の数の数え方の、device に触らない試験（TASK-345 のポインタ）。
#[cfg(test)]
mod pending_release_count_tests {
    use super::*;

    // MEM-12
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

/// 完了を確かめられなかった投入のバッファの保留の、device に触らない試験（TASK-606 のポインタ）。
#[cfg(test)]
mod unconfirmed_release_tests {
    use super::*;
    use std::cell::Cell;

    // CMD-84
    /// 失敗として回収した番号のバッファは、後ろの投入が完了しても保留のまま。
    #[test]
    fn a_buffer_of_a_failed_submission_is_held_after_later_ones_finish() {
        let mut subs = Submissions::<GroupState>::new();
        let mut pending = PendingReleases::<char>::default();
        for state in [GroupState::Failed, GroupState::Completed] {
            subs.issue(|| Ok(state)).expect("issue");
        }
        subs.reclaim(|state| *state);
        assert_eq!(
            hold_or_release('a', Some(1), |s| subs.is_unfinished(s), &mut pending),
            None
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(
            hold_or_release('b', Some(2), |s| subs.is_unfinished(s), &mut pending),
            Some('b')
        );
        subs.issue(|| Ok(GroupState::Completed)).expect("issue");
        subs.reclaim(|state| *state);
        assert!(pending.take_finished(|s| subs.is_unfinished(s)).is_empty());
        assert_eq!(pending.len(), 1);
    }

    // CMD-84
    /// 保留に積んだ後で投入が失敗しても、そのバッファは保留のまま。完了した投入のバッファだけが外れる。
    #[test]
    fn a_held_buffer_stays_held_when_its_submission_fails() {
        let first = Cell::new(GroupState::Pending);
        let second = Cell::new(GroupState::Pending);
        let mut subs = Submissions::<&Cell<GroupState>>::new();
        let mut pending = PendingReleases::<char>::default();
        subs.issue(|| Ok(&first)).expect("issue");
        subs.issue(|| Ok(&second)).expect("issue");
        subs.reclaim(|cell| cell.get());
        for (item, sequence) in [('a', 1), ('b', 2)] {
            assert_eq!(
                hold_or_release(
                    item,
                    Some(sequence),
                    |s| subs.is_unfinished(s),
                    &mut pending
                ),
                None
            );
        }
        assert_eq!(pending.len(), 2);
        first.set(GroupState::Failed);
        second.set(GroupState::Completed);
        subs.reclaim(|cell| cell.get());
        assert_eq!(pending.take_finished(|s| subs.is_unfinished(s)), vec!['b']);
        assert_eq!(pending.len(), 1);
        assert!(pending.take_finished(|s| subs.is_unfinished(s)).is_empty());
    }
}

/// `wait_blocking` の照らしの順と待ちの部品の、device に触らない試験（TASK-606 のポインタ）。
#[cfg(test)]
mod wait_blocking_tests {
    use super::*;
    use std::cell::Cell;
    use std::time::Duration;

    fn token(sequence: u64, device_id: u64, generation: u64) -> SubmitToken {
        SubmitToken::__backend_new(generation, sequence, device_id)
    }

    /// 完了・失敗・未完了・完了の 4 つを払い出し、回収した表。1 は回収済み、2 は失敗、3・4 は表に残る。
    fn table() -> Submissions<GroupState> {
        let mut t = Submissions::<GroupState>::new();
        for g in [
            GroupState::Completed,
            GroupState::Failed,
            GroupState::Pending,
            GroupState::Completed,
        ] {
            let _ = t.issue(|| Ok(g));
        }
        t.reclaim(|g| *g);
        t
    }

    // CMD-78
    /// ロスト済みは別 device の印より先に今の世代の `DeviceLost`、次に別 device、次に世代違い。
    #[test]
    fn lost_is_checked_before_the_owner_and_the_generation() {
        assert_eq!(
            check_wait_token(true, &token(1, 9, 1), 7, 2),
            Err(ContractError::DeviceLost { generation: 2 })
        );
        assert_eq!(
            check_wait_token(false, &token(1, 9, 1), 7, 2),
            Err(ContractError::DeviceMismatch)
        );
        assert_eq!(
            check_wait_token(false, &token(1, 7, 1), 7, 2),
            Err(ContractError::DeviceLost { generation: 1 })
        );
        assert_eq!(check_wait_token(false, &token(1, 7, 2), 7, 2), Ok(()));
    }

    // CMD-82
    /// 払い出していない番号（0 と最後の番号より大きいもの）は待たずに `Unissued`。表は変わらない。
    #[test]
    fn unissued_sequences_are_rejected_without_changing_the_table() {
        let t = table();
        let before = (
            t.next_sequence,
            t.watermark,
            t.pending.len(),
            t.failed.len(),
        );
        assert_eq!(t.wait_step(0), WaitStep::Unissued { last: 4 });
        assert_eq!(t.wait_step(5), WaitStep::Unissued { last: 4 });
        assert_eq!(t.wait_step(u64::MAX), WaitStep::Unissued { last: 4 });
        assert_eq!(
            (
                t.next_sequence,
                t.watermark,
                t.pending.len(),
                t.failed.len()
            ),
            before
        );
        let empty = Submissions::<GroupState>::new();
        assert_eq!(empty.wait_step(1), WaitStep::Unissued { last: 0 });
    }

    // CMD-82
    /// 払い出していない番号の値は `InvalidArgument` で、操作名・要求した番号・最後の番号を載せる。
    #[test]
    fn the_unissued_error_names_the_operation_and_both_sequences() {
        let ContractError::InvalidArgument(text) = unissued_wait_error(9, 4) else {
            panic!("expected InvalidArgument");
        };
        assert!(text.contains("wait_blocking"), "{text}");
        assert!(text.contains('9'), "{text}");
        assert!(text.contains('4'), "{text}");
    }

    /// 回収済みは `Done`、表に残る番号は `Wait`、失敗の集合の番号は `BackendFailure`。
    #[test]
    fn issued_sequences_map_to_done_wait_or_failed() {
        let t = table();
        assert_eq!(t.wait_step(1), WaitStep::Done);
        assert_eq!(t.wait_step(2), WaitStep::Failed(failed_wait_error()));
        assert_eq!(t.wait_step(3), WaitStep::Wait);
        assert_eq!(t.wait_step(4), WaitStep::Wait);
        assert!(matches!(
            failed_wait_error(),
            ContractError::BackendFailure {
                op: "wait_blocking",
                backend: BackendKind::Cuda,
                ..
            }
        ));
    }

    // CMD-84
    /// 待ちの失敗の印は最初の値を持ち続け、失敗した投入の値より先に返る。`state_of` は `Lost`、表から外れても完了とみなさない。
    #[test]
    fn a_marked_sequence_keeps_its_first_error_and_stays_unfinished() {
        let mut t = table();
        let first = backend_failure("event_synchronize", "first");
        t.mark_wait_failure(3, first.clone());
        t.mark_wait_failure(3, backend_failure("event_synchronize", "second"));
        assert_eq!(t.wait_step(3), WaitStep::Failed(first));
        let failed = backend_failure("event_synchronize", "failed");
        t.mark_wait_failure(2, failed.clone());
        assert_eq!(t.wait_step(2), WaitStep::Failed(failed));
        assert_eq!(t.state_of(3, |g| *g), CompletionState::Lost);
        t.pending.remove(&3);
        assert!(t.is_unfinished(3));
        assert!(!t.is_unfinished(1));
    }

    // CMD-40
    /// 期限つきの待ちは、確かめが終端を返せば止まり、期限に届けば `Timeout`。挟む時間は残りと上限の短い方。
    #[test]
    fn the_limited_wait_stops_on_a_terminal_state_or_at_the_limit() {
        let now = Cell::new(Duration::ZERO);
        let slept = std::cell::RefCell::new(Vec::new());
        let probes = Cell::new(0);
        let r = wait_until_limit(
            Duration::from_micros(500),
            || {
                probes.set(probes.get() + 1);
                CompletionState::Pending
            },
            || now.get(),
            |d| {
                slept.borrow_mut().push(d);
                now.set(now.get() + d);
            },
        );
        assert_eq!(r, Err(ContractError::Timeout));
        assert_eq!(
            *slept.borrow(),
            vec![
                Duration::from_micros(200),
                Duration::from_micros(200),
                Duration::from_micros(100)
            ]
        );
        assert_eq!(probes.get(), 4);

        let calls = Cell::new(0);
        let r = wait_until_limit(
            Duration::from_secs(1),
            || {
                calls.set(calls.get() + 1);
                if calls.get() < 3 {
                    CompletionState::Pending
                } else {
                    CompletionState::Complete
                }
            },
            || Duration::ZERO,
            |_| {},
        );
        assert_eq!(r, Ok(CompletionState::Complete));
        assert_eq!(calls.get(), 3);
    }

    // CMD-40
    /// 期限 0 でも 1 回は確かめ、終端なら値を返し、未完了なら眠らずに `Timeout`。
    #[test]
    fn a_zero_limit_probes_once_and_never_sleeps() {
        let slept = Cell::new(false);
        assert_eq!(
            wait_until_limit(
                Duration::ZERO,
                || CompletionState::Lost,
                || Duration::ZERO,
                |_| slept.set(true)
            ),
            Ok(CompletionState::Lost)
        );
        assert_eq!(
            wait_until_limit(
                Duration::ZERO,
                || CompletionState::Pending,
                || Duration::ZERO,
                |_| slept.set(true)
            ),
            Err(ContractError::Timeout)
        );
        assert!(!slept.get());
    }
}

/// 解放の保留の数・投入済みの表の件数・ゼロ化の完了待ちの、CUDA の device に触る試験。device の無い環境では流さない（TASK-346 のポインタ）。
#[cfg(all(test, feature = "fault-injection"))]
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

    /// くり返しの試験の上限。本体も各回の初めにこの上限を照らす。
    const ROUNDS_LIMIT: Duration = Duration::from_secs(120);

    /// ほかの試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `pending_release_count` の値。`None` なら失敗とする。
    fn held(d: &CudaDevice) -> u64 {
        match d.pending_release_count() {
            Some(n) => n,
            None => panic!("pending_release_count returned None"),
        }
    }

    /// 投入済みの表の件数。
    fn submitted(d: &CudaDevice) -> u64 {
        u64::try_from(d.lock_submissions().pending.len()).unwrap_or(u64::MAX)
    }

    /// 再利用の一覧でゼロ化の完了を待つバッファの数。
    fn zeroing(d: &CudaDevice) -> usize {
        d.lock().pool.zeroing.len()
    }

    /// 1 回の標本。解放の保留の数・投入済みの表の件数・ゼロ化の完了を待つバッファの数（TASK-563）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct RoundSample {
        held: u64,
        submitted: u64,
        zeroing: u64,
    }

    impl RoundSample {
        /// `zeroing` は `usize` から写し、`u64` に収まらなければ `u64::MAX` にする。
        fn new(held: u64, submitted: u64, zeroing: usize) -> Self {
            Self {
                held,
                submitted,
                zeroing: u64::try_from(zeroing).unwrap_or(u64::MAX),
            }
        }

        /// 投入済みの表の件数とゼロ化の完了を待つ数の和。あふれたら `u64::MAX`。
        fn total(&self) -> u64 {
            self.submitted.saturating_add(self.zeroing)
        }
    }

    /// 標本の各件数の最大値・合計の最大値・`zeroing` が 0 でなかった標本の数・標本の数（TASK-563）。
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Maxima {
        held: u64,
        submitted: u64,
        zeroing: u64,
        total: u64,
        zeroing_samples: u64,
        samples: u64,
    }

    impl Maxima {
        /// 標本を 1 つためる。
        fn record(&mut self, s: RoundSample) {
            self.held = self.held.max(s.held);
            self.submitted = self.submitted.max(s.submitted);
            self.zeroing = self.zeroing.max(s.zeroing);
            self.total = self.total.max(s.total());
            if s.zeroing != 0 {
                self.zeroing_samples = self.zeroing_samples.saturating_add(1);
            }
            self.samples = self.samples.saturating_add(1);
        }

        /// ためた値を 1 行にする。
        fn line(&self) -> String {
            format!(
                "max_pending_release_count={} max_submissions={} max_zeroing={} max_total={} zeroing_samples={} samples={}",
                self.held,
                self.submitted,
                self.zeroing,
                self.total,
                self.zeroing_samples,
                self.samples
            )
        }
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &CudaDevice, t: &SubmitToken) {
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
    fn submit_clear(d: &CudaDevice, buffer: &BufferHandle) -> SubmitToken {
        let mut enc = d.create_encoder();
        assert_eq!(d.clear_buffer(&mut enc, buffer, 0, LEN), Ok(()));
        d.submit(enc, &[]).expect("submit")
    }

    // MEM-11
    /// 未完了の投入を 8 件までに保ち、確保・0 埋めの投入・`free` を 10,000 回くり返すと、各回の後の解放の保留の数と
    /// 投入済みの表の件数はどちらも 9 以下。全部の印を `poll` で `Complete` まで待ち、もう 1 回 `poll` を呼ぶと、どちらも 0。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero() {
        within(ROUNDS_LIMIT, || {
            let start = Instant::now();
            let d = device();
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

    // MEM-13
    /// 解放の保留から外れてゼロ化の完了を待つバッファは、`pending_release_count` に数えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn buffers_waiting_for_zeroing_are_not_counted() {
        within(LIMIT, || {
            let d = device();
            let buffer = d.allocate(LEN, usage()).expect("allocate");
            let sync = d.allocate(LEN, usage()).expect("allocate");
            assert_eq!(d.arm_gate(), Ok(()));
            let first = submit_clear(&d, &buffer);
            d.free(buffer);
            assert_eq!(d.pending_release_count(), Some(1));
            assert_eq!(zeroing(&d), 0);
            assert_eq!(d.open_gate(), Ok(()));
            // 4 バイトの書き込みは stream を同期するが、保留の回収はしない。
            assert_eq!(d.upload(&sync, 0, &[1u8; 4]), Ok(()));
            assert_eq!(d.pending_release_count(), Some(1));
            assert_eq!(d.arm_gate(), Ok(()));
            let start = Instant::now();
            // 空の投入の中で保留が外れ、そのバッファの 0 埋めは門の後ろに積まれる。
            let second = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(zeroing(&d), 1);
            assert_eq!(d.poll(copy_of(&second)), CompletionState::Pending);
            assert_eq!(d.poll(copy_of(&first)), CompletionState::Complete);
            assert_eq!(d.pending_release_count(), Some(0));
            assert!(start.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(d.open_gate(), Ok(()));
            poll_until_complete(&d, &second);
            assert_eq!(d.upload(&sync, 0, &[2u8; 4]), Ok(()));
            let again = d.allocate(LEN, usage()).expect("allocate");
            assert_eq!(zeroing(&d), 0);
            assert_eq!(d.pending_release_count(), Some(0));
            d.free(again);
            d.free(sync);
        });
    }

    /// `within` の打ち切り。本体の照らしより先に打ち切らないよう、`ROUNDS_LIMIT` より長くする。
    const WITHIN_LIMIT: Duration = Duration::from_secs(130);

    /// 門を開け、窓の全部の印を `poll` で `Complete` まで待ち、最後の印にもう 1 回 `poll` を呼ぶ。
    /// その後の `pending_release_count` が `Some(0)`、投入済みの表の件数が 0 であることを照らす。
    ///
    /// 門は stream に積んだ host の関数で、`open_gate` が仕込み済みと積んだ門を全部開ける。stream は順に流れるので、
    /// 窓の先頭の門が開くまで後ろの投入は終わらない。
    fn open_and_drain(d: &CudaDevice, window: &mut VecDeque<SubmitToken>) {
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
    /// 門の仕込み・0 埋めの投入・`free` を行う回を 10,000 回くり返す。バッファは回ごとに別で、8 回分を窓の初めに
    /// 確保する（新しいバッファの `allocate` は stream の完了を待つので、門を閉じた後に呼ぶと門が開くまで戻らない）。
    /// 印が 8 つたまるごとに門を開けて全部を待ち、最後の印にもう 1 回 `poll` を呼ぶ。各回の後の解放の保留の数と
    /// 投入済みの表の件数はどちらも 9 以下で、印が 8 つたまった回の後はどちらも 8、待った後はどちらも 0。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_backlog_reaches_eight_under_the_gate_over_ten_thousand_rounds_and_ends_at_zero() {
        within(WITHIN_LIMIT, || {
            let start = Instant::now();
            let d = device();
            let full = WINDOW as u64;
            let mut buffers = VecDeque::with_capacity(WINDOW);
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
                    for _ in 0..WINDOW {
                        buffers.push_back(d.allocate(LEN, usage()).expect("allocate"));
                    }
                    window_start = Instant::now();
                }
                let buffer = match buffers.pop_front() {
                    Some(buffer) => buffer,
                    None => panic!("round {round}: no buffer is left for the window"),
                };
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
            assert!(buffers.is_empty(), "buffers are left for the window");
        });
    }

    // MEM-13
    /// 標本 (1,2,0)・(3,1,5)・(0,0,2) の各件数の最大値は 3・2・5。
    #[test]
    fn maxima_keep_the_largest_value_of_each_count() {
        let mut m = Maxima::default();
        m.record(RoundSample::new(1, 2, 0));
        m.record(RoundSample::new(3, 1, 5));
        m.record(RoundSample::new(0, 0, 2));
        assert_eq!((m.held, m.submitted, m.zeroing), (3, 2, 5));
        // 合計の最大値は各標本の合計 3・6・2 の最大で、各件数の最大値の和 7 とは違う。
        assert_eq!(m.total, 6);
    }

    // MEM-13
    /// 各件数が互いに違う非 0 の値のとき、1 行は各欄の値をその名前の位置に出す。
    #[test]
    fn the_line_shows_each_non_zero_field_in_its_place() {
        let mut m = Maxima::default();
        m.record(RoundSample::new(1, 2, 0));
        m.record(RoundSample::new(3, 1, 5));
        m.record(RoundSample::new(0, 0, 2));
        assert_eq!(
            m.line(),
            "max_pending_release_count=3 max_submissions=2 max_zeroing=5 max_total=6 zeroing_samples=2 samples=3"
        );
    }

    // MEM-13
    /// 合計は 2 つの件数の和で、あふれたら `u64::MAX`。
    #[test]
    fn total_is_the_sum_of_the_table_count_and_the_zeroing_count() {
        assert_eq!(RoundSample::new(1, 2, 3).total(), 5);
        assert_eq!(RoundSample::new(0, u64::MAX, 1).total(), u64::MAX);
    }

    // MEM-13
    /// `zeroing` が 0 でない標本だけを数える。
    #[test]
    fn zeroing_samples_count_only_non_zero_zeroing() {
        let mut m = Maxima::default();
        for z in [0, 0, 4, 1] {
            m.record(RoundSample::new(0, 0, z));
        }
        assert_eq!((m.zeroing_samples, m.samples), (2, 4));
        assert!(m.line().ends_with("zeroing_samples=2 samples=4"));
    }

    // MEM-13
    /// 空の値の 1 行は固定の形になる。
    #[test]
    fn the_line_has_the_fixed_shape() {
        assert_eq!(
            Maxima::default().line(),
            "max_pending_release_count=0 max_submissions=0 max_zeroing=0 max_total=0 zeroing_samples=0 samples=0"
        );
    }

    // MEM-13
    /// 未完了の投入を 8 件までに保ち、確保・0 埋めの投入・`free` を 10,000 回くり返す。各回に 0 埋めの投入の直後と
    /// `free` の直後の 2 つの点で、解放の保留の数・投入済みの表の件数・ゼロ化の完了を待つバッファの数を読み、
    /// 各件数の最大値を 1 行に出す。`free` の直後の解放の保留の数と投入済みの表の件数は 9 以下。
    /// 全部の印を待ち最後の印にもう 1 回 `poll` を呼ぶと、この 2 つは 0。待った後のゼロ化の数も出す（TASK-563）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn zeroing_is_read_at_two_points_over_ten_thousand_rounds() {
        within(WITHIN_LIMIT, || {
            let start = Instant::now();
            let d = device();
            let mut window = VecDeque::with_capacity(WINDOW + 1);
            let mut maxima = Maxima::default();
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
                maxima.record(RoundSample::new(held(&d), submitted(&d), zeroing(&d)));
                d.free(buffer);
                window.push_back(token);
                let after_free = RoundSample::new(held(&d), submitted(&d), zeroing(&d));
                assert!(
                    after_free.held <= BOUND,
                    "round {round}: pending_release_count={}",
                    after_free.held
                );
                assert!(
                    after_free.submitted <= BOUND,
                    "round {round}: submissions={}",
                    after_free.submitted
                );
                maxima.record(after_free);
            }
            println!("{}", maxima.line());
            let last = match window.back() {
                Some(t) => copy_of(t),
                None => panic!("no token is left in the window"),
            };
            for token in window.drain(..) {
                poll_until_complete(&d, &token);
            }
            assert_eq!(d.poll(last), CompletionState::Complete);
            println!("final_zeroing={}", zeroing(&d));
            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(submitted(&d), 0);
        });
    }
}

/// 完了を確かめられなかった投入のバッファの保留の、CUDA の device に触る試験。device の無い環境では流さない（TASK-606 のポインタ）。
#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
mod unconfirmed_release_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    const LEN: u64 = 64;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    fn usage() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `pending_release_count` の値。`None` なら失敗とする。
    fn held(d: &CudaDevice) -> u64 {
        match d.pending_release_count() {
            Some(n) => n,
            None => panic!("pending_release_count returned None"),
        }
    }

    /// `buffer` 全体の 0 埋めを記録して投入する。
    fn submit_clear(d: &CudaDevice, buffer: &BufferHandle) -> SubmitToken {
        let mut enc = d.create_encoder();
        assert_eq!(d.clear_buffer(&mut enc, buffer, 0, LEN), Ok(()));
        d.submit(enc, &[]).expect("submit")
    }

    /// 失敗を受けた投入のバッファの後で、空の投入が完了しても保留のままで、同じ長さと用途の確保が再利用に回らず、
    /// device はロストにならない。最後に device を落とす。保留の数は 1 であること。
    fn stays_held_and_unused(d: CudaDevice, held_slot: u64) {
        let empty = d.submit(d.create_encoder(), &[]).expect("submit");
        assert_eq!(d.wait_blocking(copy_of(&empty), None), Ok(()));
        assert_eq!(d.poll(copy_of(&empty)), CompletionState::Complete);
        assert_eq!(held(&d), 1);
        let reused = d.test_pool_reuse_count();
        let mut again = Vec::new();
        for _ in 0..3 {
            let buffer = d.allocate(LEN, usage()).expect("allocate");
            assert_ne!(d.test_slot_of(&buffer), Some(held_slot));
            again.push(buffer);
        }
        assert_eq!(d.test_pool_reuse_count(), reused);
        assert_eq!(held(&d), 1);
        assert!(!d.is_lost());
        drop(again);
        drop(d);
    }

    // CMD-84
    /// 完了の問い合わせが失敗した投入のバッファを `free` すると、保留になって再利用に回らない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_buffer_freed_after_its_submission_failed_is_not_reused() {
        within(|| {
            let d = device();
            let buffer = d.allocate(LEN, usage()).expect("allocate");
            let slot = d.test_slot_of(&buffer).expect("slot");
            // 仕込む前の回収で投入が片づかないよう、門で止める。
            assert_eq!(d.arm_gate(), Ok(()));
            let t = submit_clear(&d, &buffer);
            d.injection.arm(
                "cuEventQuery",
                cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE,
            );
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
            assert_eq!(d.open_gate(), Ok(()));
            d.free(buffer);
            assert_eq!(held(&d), 1);
            stays_held_and_unused(d, slot);
        });
    }

    // CMD-84
    /// 保留したバッファの投入の完了の問い合わせが失敗しても、保留のまま再利用に回らない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_buffer_held_before_its_submission_failed_is_not_reused() {
        within(|| {
            let d = device();
            let buffer = d.allocate(LEN, usage()).expect("allocate");
            let slot = d.test_slot_of(&buffer).expect("slot");
            assert_eq!(d.arm_gate(), Ok(()));
            let t = submit_clear(&d, &buffer);
            d.free(buffer);
            assert_eq!(held(&d), 1);
            d.injection.arm(
                "cuEventQuery",
                cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE,
            );
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
            assert_eq!(held(&d), 1);
            assert_eq!(d.open_gate(), Ok(()));
            stays_held_and_unused(d, slot);
        });
    }
}

/// `upload` と読み戻しの待ち直しの、CUDA の device に触る試験。device の無い環境では流さない（TASK-342 のポインタ）。
#[cfg(test)]
mod transfer_confirm_device_tests {
    use super::*;
    use cudarc::driver::sys::CUresult as R;

    const LEN: usize = 4096;
    const FAILED: R = R::CUDA_ERROR_INVALID_VALUE;
    const STICKY: R = R::CUDA_ERROR_ILLEGAL_ADDRESS;

    /// 失敗させる所。
    #[derive(Debug, Clone, Copy)]
    enum At {
        /// 呼ぶ前から残っている記録。転送を積む呼び出しが、積まずに失敗を返す。
        BeforeTheCall,
        /// 転送は積まれ、積む呼び出しの結果だけが失敗になる。
        Enqueue,
        /// 転送の後に残った記録。最初の同期が、待たずに失敗を返す。
        Wait,
    }

    const EVERYWHERE: [At; 3] = [At::BeforeTheCall, At::Enqueue, At::Wait];

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 全バイトが `byte` のバッファ。
    fn filled(d: &CudaDevice, byte: u8) -> BufferHandle {
        let h = d
            .allocate(LEN as u64, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
            .expect("allocate");
        assert_eq!(d.upload(&h, 0, &[byte; LEN]), Ok(()));
        h
    }

    /// 次の転送を `at` で失敗させる。`op` は転送を積む呼び出しの名前。
    fn fail_next(d: &CudaDevice, at: At, op: &'static str, code: R) {
        match at {
            At::BeforeTheCall => d.stream.context().record_err::<()>(Err(DriverError(code))),
            At::Enqueue => d.injection.arm(op, code),
            At::Wait => *d.transfer_record.lock().expect("record") = Some((0, code)),
        }
    }

    /// 呼んだ後の待ち直しの結果を取り出す。
    fn confirmations(d: &CudaDevice) -> Vec<bool> {
        std::mem::take(&mut *d.transfer_confirmations.lock().expect("confirmations"))
    }

    fn read(d: &CudaDevice, h: &BufferHandle) -> Result<Vec<u8>, ContractError> {
        d.read("download_blocking", h, 0, LEN as u64)
    }

    fn upload_failure() -> Result<(), ContractError> {
        Err(backend_failure("memcpy_htod", DriverError(FAILED)))
    }

    fn read_failure(at: At) -> Result<Vec<u8>, ContractError> {
        let op = match at {
            At::BeforeTheCall | At::Enqueue => "memcpy_dtoh",
            At::Wait => "synchronize",
        };
        Err(backend_failure(op, DriverError(FAILED)))
    }

    /// `upload` がどこで失敗しても、待ち直してから最初の失敗を返す。積まれた転送の値は読み戻せて、次の `upload` が通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_failed_upload_is_confirmed_and_returns_the_first_failure() {
        let d = device();
        let h = filled(&d, 1);
        assert_eq!(confirmations(&d), []);
        for at in EVERYWHERE {
            assert_eq!(d.upload(&h, 0, &[1u8; LEN]), Ok(()));
            fail_next(&d, at, "memcpy_htod", FAILED);
            assert_eq!(d.upload(&h, 0, &[2u8; LEN]), upload_failure(), "{at:?}");
            assert_eq!(confirmations(&d), [true], "{at:?}");
            assert!(!d.is_lost());
            let written = match at {
                At::BeforeTheCall => 1,
                At::Enqueue | At::Wait => 2,
            };
            assert_eq!(read(&d, &h), Ok(vec![written; LEN]), "{at:?}");
        }
        assert_eq!(d.upload(&h, 0, &[3u8; LEN]), Ok(()));
        assert_eq!(read(&d, &h), Ok(vec![3; LEN]));
        assert_eq!(confirmations(&d), []);
    }

    /// 読み戻しがどこで失敗しても、待ち直してから最初の失敗を返す。次の読み戻しは通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_failed_read_back_is_confirmed_and_returns_the_first_failure() {
        let d = device();
        let h = filled(&d, 1);
        for at in EVERYWHERE {
            fail_next(&d, at, "memcpy_dtoh", FAILED);
            assert_eq!(read(&d, &h), read_failure(at), "{at:?}");
            assert_eq!(confirmations(&d), [true], "{at:?}");
            assert!(!d.is_lost());
            assert_eq!(read(&d, &h), Ok(vec![1; LEN]), "{at:?}");
            assert_eq!(confirmations(&d), []);
        }
    }

    /// 最初の失敗が sticky error なら、待ち直しの後に、移した後の世代の `DeviceLost` を返す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_sticky_first_failure_is_confirmed_and_loses_the_device() {
        for at in EVERYWHERE {
            for op in ["memcpy_htod", "memcpy_dtoh"] {
                let d = device();
                let h = filled(&d, 1);
                fail_next(&d, at, op, STICKY);
                let got = if op == "memcpy_htod" {
                    d.upload(&h, 0, &[2u8; LEN])
                } else {
                    read(&d, &h).map(|_| ())
                };
                assert!(d.is_lost(), "{op} {at:?}");
                let generation = d.generation();
                assert_eq!(
                    got,
                    Err(ContractError::DeviceLost { generation }),
                    "{op} {at:?}"
                );
                assert_eq!(confirmations(&d), [true], "{op} {at:?}");
            }
        }
    }

    /// 待ち直しも失敗したら、返す値は最初の失敗のまま。待ち直しの失敗が sticky error のときだけロストへ移る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_failed_second_wait_keeps_the_first_failure() {
        for upload in [true, false] {
            let d = device();
            let h = filled(&d, 1);
            for code in [FAILED, STICKY] {
                fail_next(&d, At::Wait, "", FAILED);
                d.injection.arm("transfer_synchronize", code);
                if upload {
                    assert_eq!(d.upload(&h, 0, &[1u8; LEN]), upload_failure());
                } else {
                    assert_eq!(read(&d, &h), read_failure(At::Wait));
                }
                assert_eq!(confirmations(&d), [false]);
                assert_eq!(d.is_lost(), code == STICKY);
                if !d.is_lost() {
                    assert_eq!(read(&d, &h), Ok(vec![1; LEN]));
                }
            }
        }
    }

    /// 同期を確かめられず手放した解決の転送があると、後の drain は空の一覧でも偽を返す（宛先を解放しない）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_unconfirmed_resolve_transfer_blocks_the_later_drain() {
        let d = device();
        let mut buffers = Buffers::default();
        let inflight = d.new_resolve_inflight().expect("new inflight");
        d.injection.arm("transfer_synchronize", FAILED);
        assert!(!d.abandon_resolve_inflight(&mut buffers, inflight));
        assert!(buffers.unconfirmed_resolve_transfer);
        assert!(buffers.resolve_inflight.is_empty());
        assert!(!d.drain_resolve_inflight(&mut buffers));
    }

    /// 小分けの境目をまたぐ長さと位置の `upload` が、読み戻しで同じ列になり、範囲の外は変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_upload_across_chunk_boundaries_reads_back_unchanged() {
        const CHUNK: usize = UPLOAD_CHUNK_BYTES;
        let d = device();
        let len = 2 * CHUNK + 8192;
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        for (at, n) in [
            (0, CHUNK),
            (0, CHUNK + 1),
            (4099, CHUNK - 1),
            (4099, 2 * CHUNK + 5),
            (0, len),
        ] {
            let h = d.allocate(len as u64, usage).expect("allocate");
            let bytes: Vec<u8> = (0..n).map(|i| (i % 251) as u8 + 1).collect();
            assert_eq!(d.upload(&h, at as u64, &bytes), Ok(()));
            let mut expected = vec![0; len];
            expected[at..at + n].copy_from_slice(&bytes);
            let got = d.read("download_blocking", &h, 0, len as u64);
            assert!(got == Ok(expected), "at={at} n={n}");
            d.free(h);
        }
    }

    /// 2 つ目の小分けの転送の後に記録が残ったら、待ち直して最初の失敗を返し、3 つ目は送らない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_failure_in_the_second_chunk_sends_no_further_chunk() {
        const CHUNK: usize = UPLOAD_CHUNK_BYTES;
        let d = device();
        let len = 2 * CHUNK + 64;
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let h = d.allocate(len as u64, usage).expect("allocate");
        *d.transfer_record.lock().expect("record") = Some((1, FAILED));
        assert_eq!(d.upload(&h, 0, &vec![9; len]), upload_failure());
        assert_eq!(confirmations(&d), [true]);
        let rest = d.read("download_blocking", &h, 2 * CHUNK as u64, 64);
        assert_eq!(rest, Ok(vec![0; 64]));
        assert_eq!(d.upload(&h, 0, &vec![8; len]), Ok(()));
        let all = d.read("download_blocking", &h, 0, len as u64);
        assert!(all == Ok(vec![8; len]));
        assert_eq!(confirmations(&d), []);
    }

    /// 門で止めた投入の後の `upload`・読み戻しが、積んだ後に失敗しても、戻った時点でその投入まで終わっている。
    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_failed_transfer_returns_only_after_the_stream_has_drained() {
        let d = device();
        let h = filled(&d, 1);
        for at in EVERYWHERE {
            for upload in [true, false] {
                d.arm_gate().expect("arm_gate");
                let token = d.submit(d.create_encoder(), &[]).expect("submit");
                if upload {
                    fail_next(&d, at, "memcpy_htod", FAILED);
                    assert_eq!(d.upload(&h, 0, &[1u8; LEN]), upload_failure(), "{at:?}");
                } else {
                    fail_next(&d, at, "memcpy_dtoh", FAILED);
                    assert_eq!(read(&d, &h), read_failure(at), "{at:?}");
                }
                assert_eq!(d.poll(token), CompletionState::Complete, "{at:?}");
                assert_eq!(confirmations(&d), [true], "{at:?}");
            }
        }
        assert_eq!(read(&d, &h), Ok(vec![1; LEN]));
    }
}

/// バッファを GPU に返す直前の同期の確かめの、CUDA の device に触る試験。device の無い環境では流さない（TASK-340・TASK-346 のポインタ）。
///
/// どの試験も、device のそのままの分岐と、memory pool を持たない device の分岐（`release_as_without_pools`）の両方を通す。
#[cfg(test)]
mod release_sync_device_tests {
    use super::*;
    use cudarc::driver::sys::CUresult as R;

    /// 再利用の一覧に入らない大きさ。
    const OVER_POOL: u64 = POOL_MAX_BYTES + 4;

    /// device を作り、`without_pools` なら memory pool を持たない device の分岐を選ぶ。解放が stream の順に積まれるかと一緒に返す。
    fn device(without_pools: bool) -> (CudaDevice, bool) {
        let d = open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device");
        d.release_as_without_pools
            .store(without_pools, Ordering::SeqCst);
        let pools = d.stream.context().has_async_alloc();
        println!("memory_pools_supported={pools}");
        (d, pools && !without_pools)
    }

    fn rw() -> BufferUsage {
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 一覧に入らないバッファを確保し、0 埋めを積んだ後で失敗する投入を 1 回行って返す。投入は番号を持たない。
    fn touched_by_a_failed_submission(d: &CudaDevice) -> BufferHandle {
        let buffer = d.allocate(OVER_POOL, rw()).expect("allocate");
        let mut enc = d.create_encoder();
        assert_eq!(d.clear_buffer(&mut enc, &buffer, 0, OVER_POOL), Ok(()));
        d.injection.arm("record_event", R::CUDA_ERROR_INVALID_VALUE);
        assert!(matches!(
            d.submit(enc, &[]),
            Err(ContractError::BackendFailure {
                op: "record_event",
                ..
            })
        ));
        assert_eq!(d.test_submitted_count(), 0);
        buffer
    }

    /// 返した数、手放した数、保留の数、一覧の件数。
    fn counts(d: &CudaDevice) -> (u64, u64, Option<u64>, usize) {
        (
            d.returned_buffers.load(Ordering::SeqCst),
            d.leaked_buffers.load(Ordering::SeqCst),
            d.pending_release_count(),
            d.lock().pool.entries,
        )
    }

    /// 前の失敗の記録を 1 つ残す。
    fn leave_a_record(d: &CudaDevice, code: R) {
        d.stream.context().record_err::<()>(Err(DriverError(code)));
    }

    /// 確保と書き込みが通る。
    fn still_works(d: &CudaDevice) {
        let next = d.allocate(64, rw()).expect("allocate");
        assert_eq!(d.upload(&next, 0, &[7u8; 64]), Ok(()));
    }

    /// 一部を積んだ後に失敗した投入が触ったバッファは、前の失敗の記録が残っていても、`free` の中で返る（手放さない）。
    /// memory pool を持たない device の分岐は記録を取り出し、それが sticky error なら device をロストへ移す。持つ device の分岐は記録に触らない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_buffer_of_a_failed_submission_is_returned_despite_an_earlier_record() {
        for without_pools in [false, true] {
            let (d, ordered) = device(without_pools);
            let buffer = touched_by_a_failed_submission(&d);
            d.free(buffer);
            assert_eq!(counts(&d), (1, 0, Some(0), 0));

            let buffer = touched_by_a_failed_submission(&d);
            leave_a_record(&d, R::CUDA_ERROR_INVALID_VALUE);
            d.free(buffer);
            assert_eq!(counts(&d), (2, 0, Some(0), 0));
            assert_eq!(d.stream.context().check_err().is_err(), ordered);
            assert!(!d.is_lost());
            still_works(&d);

            let buffer = touched_by_a_failed_submission(&d);
            leave_a_record(&d, R::CUDA_ERROR_ILLEGAL_ADDRESS);
            d.free(buffer);
            assert_eq!(counts(&d), (3, 0, Some(0), 0));
            assert_eq!(d.stream.context().check_err().is_err(), ordered);
            assert_eq!(d.is_lost(), !ordered);
        }
    }

    /// 返す直前の同期が失敗すると、memory pool を持たない device の分岐では返さずに手放し、持つ device の分岐では同期せずに返す。
    /// 手放したバッファは保留にも一覧にも数えず、device はその後も使えて、破棄できる。同期の失敗が sticky error ならロストへ移る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_buffer_is_kept_when_the_wait_before_its_release_fails() {
        for without_pools in [false, true] {
            let (d, ordered) = device(without_pools);
            for (round, code) in [R::CUDA_ERROR_INVALID_VALUE, R::CUDA_ERROR_ILLEGAL_ADDRESS]
                .into_iter()
                .enumerate()
            {
                let buffer = touched_by_a_failed_submission(&d);
                d.injection.arm("release_synchronize", code);
                d.free(buffer);
                let done = round as u64 + 1;
                let expected = if ordered { (done, 0) } else { (0, done) };
                assert_eq!(counts(&d), (expected.0, expected.1, Some(0), 0));
                // 同期しなければ仕込みが残る。
                assert_eq!(d.injection.take("release_synchronize").is_some(), ordered);
                let sticky = code == R::CUDA_ERROR_ILLEGAL_ADDRESS;
                assert_eq!(d.is_lost(), sticky && !ordered);
                if !sticky {
                    still_works(&d);
                }
            }
            drop(d);
        }
    }

    /// 完了の問い合わせが失敗したゼロ化のバッファと、新しい確保の後の同期が失敗したバッファも、`release_slice` を通って返る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn unconfirmed_zeroing_and_failed_allocations_release_through_the_same_path() {
        for without_pools in [false, true] {
            let (d, _) = device(without_pools);
            let buffer = d.allocate(64, rw()).expect("allocate");
            d.free(buffer);
            assert_eq!(counts(&d), (0, 0, Some(0), 1));
            d.injection.arm("cuEventQuery", R::CUDA_ERROR_INVALID_VALUE);
            let next = d.allocate(64, rw()).expect("allocate");
            assert_eq!(counts(&d), (1, 0, Some(0), 0));
            d.injection.arm("synchronize", R::CUDA_ERROR_INVALID_VALUE);
            assert!(matches!(
                d.allocate(32, rw()),
                Err(ContractError::BackendFailure {
                    op: "synchronize",
                    ..
                })
            ));
            assert_eq!(counts(&d), (2, 0, Some(0), 0));
            assert!(!d.is_lost());
            d.free(next);
        }
    }
}

/// `Ptx` の入力の分類と、読み込む PTX を作るときに NVRTC の呼び出し口を呼ぶかの、device に触らない試験（TASK-804 のポインタ）。
#[cfg(test)]
mod ptx_input_tests {
    use super::*;
    use std::cell::RefCell;

    /// `module_input` に渡す呼び出し口の代わり。受けたソースを `seen` に積み、`result` を返す。
    fn recording<'s>(
        seen: &'s RefCell<Vec<String>>,
        result: Result<&'static str, ContractError>,
    ) -> impl FnOnce(&str, Option<Vec<String>>) -> Result<Ptx, ContractError> + 's {
        move |source, _options| {
            seen.borrow_mut().push(source.to_string());
            result.map(Ptx::from_src)
        }
    }

    // COMP-91
    /// `Ptx` の入力は呼び出し口を呼ばずに、テキストがそのまま読み込む PTX になる。
    #[test]
    fn ptx_input_becomes_the_module_text_without_calling_the_compiler() {
        let seen = RefCell::new(Vec::new());
        let text =
            ".version 8.0\n.target sm_80\n.address_size 64\n.visible .entry k()\n{\n\tret;\n}\n";
        let (ptx, entry_point) = module_input(
            AcceptedInput::Ptx {
                source: text,
                entry_point: "k",
            },
            (12, 1),
            recording(&seen, Ok("compiled")),
        )
        .expect("ptx");
        assert_eq!(ptx.to_src(), text);
        assert_eq!(entry_point, "k");
        assert_eq!(seen.borrow().len(), 0);
    }

    /// `CudaC` の入力は呼び出し口を 1 回だけ呼び、その結果を読み込む PTX にする。呼び出し口の失敗はそのまま返る。
    #[test]
    fn cuda_c_input_calls_the_compiler_once_with_the_source() {
        let seen = RefCell::new(Vec::new());
        let (ptx, entry_point) = module_input(
            AcceptedInput::CudaC {
                source: "s",
                entry_point: "e",
            },
            (12, 1),
            recording(&seen, Ok("compiled")),
        )
        .expect("cuda c");
        assert_eq!(ptx.to_src(), "compiled");
        assert_eq!(entry_point, "e");
        assert_eq!(*seen.borrow(), vec!["s".to_string()]);

        let seen = RefCell::new(Vec::new());
        let failure = ContractError::ArtifactRejected {
            kind: "cuda-c",
            reason: "x".into(),
        };
        let r = module_input(
            AcceptedInput::CudaC {
                source: "s",
                entry_point: "e",
            },
            (12, 1),
            recording(&seen, Err(failure.clone())),
        );
        assert_eq!(r.map(|(ptx, e)| (ptx.to_src(), e)), Err(failure));
        assert_eq!(seen.borrow().len(), 1);
    }

    /// NUL のバイトは呼び出し口を呼ぶ前に拒む。`Ptx` のテキストは `module`、`CudaC` のソースは `cuda-c`、
    /// 入口名はどちらも `function`。
    #[test]
    fn nul_bytes_are_rejected_before_the_module_text_is_made() {
        let cases = [
            (
                AcceptedInput::Ptx {
                    source: "a\0b",
                    entry_point: "k",
                },
                "module",
            ),
            (
                AcceptedInput::Ptx {
                    source: "p",
                    entry_point: "k\0",
                },
                "function",
            ),
            (
                AcceptedInput::Ptx {
                    source: "a\0b",
                    entry_point: "k\0",
                },
                "module",
            ),
            (
                AcceptedInput::CudaC {
                    source: "a\0b",
                    entry_point: "k",
                },
                "cuda-c",
            ),
            (
                AcceptedInput::CudaC {
                    source: "s",
                    entry_point: "k\0",
                },
                "function",
            ),
        ];
        for (input, expected) in cases {
            let seen = RefCell::new(Vec::new());
            let r = module_input(input, (12, 1), recording(&seen, Ok("compiled")));
            assert!(
                matches!(&r, Err(ContractError::ArtifactRejected { kind, .. }) if *kind == expected),
                "{input:?}"
            );
            assert_eq!(seen.borrow().len(), 0, "{input:?}");
        }
    }
}

/// `CudaCWithOptions` の入力の分類と、NVRTC の呼び出し口が受ける列の、device に触らない試験（TASK-526）。
#[cfg(test)]
mod cuda_c_options_input_tests {
    use super::*;
    use std::cell::RefCell;

    type Seen = RefCell<Vec<(String, Option<Vec<String>>)>>;

    /// 受けたソースと列を `seen` に積み、`result` を返す呼び出し口の代わり。
    fn recording<'s>(
        seen: &'s Seen,
        result: Result<&'static str, ContractError>,
    ) -> impl FnOnce(&str, Option<Vec<String>>) -> Result<Ptx, ContractError> + 's {
        move |source, options| {
            seen.borrow_mut().push((source.to_string(), options));
            result.map(Ptx::from_src)
        }
    }

    fn with_options<'a>(paths: &'a [&'a str], fmad: bool, seed: Option<u64>) -> AcceptedInput<'a> {
        AcceptedInput::CudaCWithOptions {
            source: "src",
            entry_point: "e",
            include_paths: paths,
            fmad,
            seed,
        }
    }

    // ART-9
    /// 分類は `CudaCOptions` の欄をそのまま写す。
    #[test]
    fn classify_copies_every_option_field() {
        let paths = ["/a", "/b"];
        let default = PipelineInput::CudaCWithOptions {
            source: "src",
            entry_point: "e",
            options: CudaCOptions::new(),
        };
        assert_eq!(
            classify_pipeline_input(&default),
            Ok(with_options(&[], true, None))
        );
        let custom = PipelineInput::CudaCWithOptions {
            source: "src",
            entry_point: "e",
            options: CudaCOptions::new()
                .with_include_paths(&paths)
                .with_fmad(false)
                .with_seed(42),
        };
        assert_eq!(
            classify_pipeline_input(&custom),
            Ok(with_options(&paths, false, Some(42)))
        );
    }

    // ART-10
    /// 呼び出し口は 1 回だけ呼ばれ、組み立てた列を受ける。
    #[test]
    fn compiler_receives_the_assembled_list_once() {
        let paths = ["/a", "/b"];
        let seen = RefCell::new(Vec::new());
        let (ptx, entry_point) = module_input(
            with_options(&paths, false, Some(42)),
            (12, 1),
            recording(&seen, Ok("compiled")),
        )
        .expect("options");
        assert_eq!(ptx.to_src(), "compiled");
        assert_eq!(entry_point, "e");
        let expected = vec![
            "--gpu-architecture=compute_121".to_string(),
            "--include-path=/a".to_string(),
            "--include-path=/b".to_string(),
            "--fmad=false".to_string(),
            "--frandom-seed=42".to_string(),
        ];
        assert_eq!(*seen.borrow(), vec![("src".to_string(), Some(expected))]);
    }

    // ART-10
    /// 既定の選択の列は `CudaC` の列と同じで、`CudaC` の入力は列を渡さない。
    #[test]
    fn default_options_match_the_cuda_c_list() {
        let seen = RefCell::new(Vec::new());
        module_input(
            with_options(&[], true, None),
            (8, 6),
            recording(&seen, Ok("compiled")),
        )
        .expect("options");
        let cuda_c_list = compile_options((8, 6)).expect("options").options;
        assert_eq!(*seen.borrow(), vec![("src".to_string(), Some(cuda_c_list))]);

        let seen = RefCell::new(Vec::new());
        module_input(
            AcceptedInput::CudaC {
                source: "src",
                entry_point: "e",
            },
            (8, 6),
            recording(&seen, Ok("compiled")),
        )
        .expect("cuda c");
        assert_eq!(*seen.borrow(), vec![("src".to_string(), None)]);
    }

    // ART-36
    /// 呼び出し口の失敗は 1 回の結果のまま返り、置き場所を足した再試行はしない。
    #[test]
    fn compiler_failure_is_returned_after_one_call() {
        let paths = ["/a"];
        for failure in [
            ContractError::ArtifactRejected {
                kind: "cuda-c",
                reason: "x".into(),
            },
            ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            },
        ] {
            let seen = RefCell::new(Vec::new());
            let r = module_input(
                with_options(&paths, true, None),
                (12, 1),
                recording(&seen, Err(failure.clone())),
            );
            assert_eq!(r.map(|(ptx, e)| (ptx.to_src(), e)), Err(failure));
            let seen = seen.borrow();
            assert_eq!(seen.len(), 1);
            let list = seen[0].1.as_ref().expect("list");
            assert_eq!(
                list.iter()
                    .filter(|o| o.starts_with("--include-path"))
                    .count(),
                1
            );
        }
    }

    // ART-10
    /// NUL のバイトと不正な置き場所は、呼び出し口を 1 度も呼ばずに拒否する。
    #[test]
    fn invalid_input_is_rejected_without_calling_the_compiler() {
        let nul_source = AcceptedInput::CudaCWithOptions {
            source: "s\0",
            entry_point: "e",
            include_paths: &[],
            fmad: true,
            seed: None,
        };
        let nul_entry = AcceptedInput::CudaCWithOptions {
            source: "src",
            entry_point: "e\0",
            include_paths: &[],
            fmad: true,
            seed: None,
        };
        let empty_path = ["/a", ""];
        let nul_path = ["/a\0"];
        let cases = [
            (nul_source, "cuda-c"),
            (nul_entry, "function"),
            (with_options(&empty_path, true, None), "invalid"),
            (with_options(&nul_path, true, None), "invalid"),
        ];
        for (input, expected) in cases {
            let seen = RefCell::new(Vec::new());
            let r = module_input(input, (12, 1), recording(&seen, Ok("compiled")));
            match (&r, expected) {
                (Err(ContractError::ArtifactRejected { kind, .. }), k) if *kind == k => {}
                (Err(ContractError::InvalidArgument(_)), "invalid") => {}
                _ => panic!("unexpected: {r:?}"),
            }
            assert_eq!(seen.borrow().len(), 0);
        }
    }

    // ART-10
    /// NVRTC に渡す `CompileOptions` は列だけを持ち、型つきの欄は既定のまま。
    #[test]
    fn options_only_keeps_typed_fields_default() {
        let list = vec!["--gpu-architecture=compute_80".to_string()];
        let o = options_only(list.clone());
        let d = CompileOptions::default();
        assert_eq!(o.options, list);
        assert_eq!(o.include_paths, d.include_paths);
        assert_eq!(o.fmad, d.fmad);
        assert_eq!(o.arch, d.arch);
    }

    /// 公開の入力から分類と変換へ、`create_pipeline_requiring` と同じ順に通す。
    fn through_pipeline_input(
        input: PipelineInput<'_>,
        capability: (i32, i32),
        compile: impl FnOnce(&str, Option<Vec<String>>) -> Result<Ptx, ContractError>,
    ) -> Result<(Ptx, String), ContractError> {
        let accepted = classify_pipeline_input(&input)?;
        module_input(accepted, capability, compile).map(|(ptx, e)| (ptx, e.to_string()))
    }

    fn options_input<'a>(
        source: &'a str,
        entry_point: &'a str,
        paths: &'a [&'a str],
        fmad: bool,
        seed: Option<u64>,
    ) -> PipelineInput<'a> {
        let mut options = CudaCOptions::new()
            .with_include_paths(paths)
            .with_fmad(fmad);
        if let Some(seed) = seed {
            options = options.with_seed(seed);
        }
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options,
        }
    }

    // ART-10
    /// 不正な置き場所の理由は添字だけを載せ、パスの文字列は載せない。呼び出し口は呼ばない。
    #[test]
    fn include_path_rejections_name_only_the_index_and_skip_the_compiler() {
        let cases: [(&[&str], &str); 7] = [
            (&[""], "include path 0 is empty"),
            (&["\0"], "include path 0 contains a NUL byte"),
            (&["a\0b"], "include path 0 contains a NUL byte"),
            (&["/a", ""], "include path 1 is empty"),
            (&["/a", "/b\0"], "include path 1 contains a NUL byte"),
            (&["", "\0"], "include path 0 is empty"),
            (&["\0", ""], "include path 0 contains a NUL byte"),
        ];
        for (paths, reason) in cases {
            for (fmad, seed) in [(true, None), (false, Some(7))] {
                let seen = RefCell::new(Vec::new());
                let r = through_pipeline_input(
                    options_input("src", "e", paths, fmad, seed),
                    (12, 1),
                    recording(&seen, Ok("compiled")),
                );
                let expected = ContractError::InvalidArgument(reason.to_string());
                assert_eq!(r.map(|(p, e)| (p.to_src(), e)), Err(expected));
                for p in paths.iter().filter(|p| !p.is_empty() && !p.contains('\0')) {
                    assert!(!reason.contains(p), "{reason}");
                }
                assert_eq!(seen.borrow().len(), 0, "{paths:?}");
            }
        }
    }

    // ART-10
    /// ソースと入口名の NUL は、置き場所の検査より先に拒否する。
    #[test]
    fn nul_in_source_or_entry_point_is_reported_before_include_paths() {
        let cases = [
            (
                "s\0",
                "e",
                &[""][..],
                "cuda-c",
                "CUDA C source contains a NUL byte",
            ),
            (
                "src",
                "e\0",
                &["\0"][..],
                "function",
                "entry point contains a NUL byte",
            ),
            (
                "s\0",
                "e\0",
                &[""][..],
                "cuda-c",
                "CUDA C source contains a NUL byte",
            ),
        ];
        for (source, entry, paths, kind, reason) in cases {
            let seen = RefCell::new(Vec::new());
            let r = through_pipeline_input(
                options_input(source, entry, paths, true, None),
                (12, 1),
                recording(&seen, Ok("compiled")),
            );
            let expected = ContractError::ArtifactRejected {
                kind,
                reason: reason.into(),
            };
            assert_eq!(r.map(|(p, e)| (p.to_src(), e)), Err(expected));
            assert_eq!(seen.borrow().len(), 0);
        }
    }

    // ART-36
    /// NVRTC の失敗は、1 回の呼び出しの結果のまま返り、列は組み立てたものと同じで置き場所を足した再試行はしない。
    #[test]
    fn nvrtc_failure_is_returned_unchanged_after_one_call() {
        use cudarc::nvrtc::result::NvrtcError;
        use cudarc::nvrtc::sys::nvrtcResult;
        let compile = CompileError::CompileError {
            nvrtc: NvrtcError(nvrtcResult::NVRTC_ERROR_COMPILATION),
            options: vec![],
            log: std::ffi::CString::new("log").unwrap(),
        };
        let failures = [
            nvrtc_failure(compile),
            nvrtc_failure(CompileError::CreationError(NvrtcError(
                nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY,
            ))),
            ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            },
        ];
        let path_sets: [&[&str]; 3] = [&[], &["/a"], &["/a", "/b"]];
        for failure in failures {
            for paths in path_sets {
                for (fmad, seed) in [(true, None), (false, Some(7))] {
                    let seen = RefCell::new(Vec::new());
                    let input = options_input("src", "e", paths, fmad, seed);
                    let options = match &input {
                        PipelineInput::CudaCWithOptions { options, .. } => options.clone(),
                        _ => unreachable!(),
                    };
                    let r = through_pipeline_input(
                        input,
                        (12, 1),
                        recording(&seen, Err(failure.clone())),
                    );
                    assert_eq!(r.map(|(p, e)| (p.to_src(), e)), Err(failure.clone()));
                    let seen = seen.borrow();
                    assert_eq!(seen.len(), 1);
                    let list = seen[0].1.clone().expect("list");
                    assert_eq!(Ok(list.clone()), nvrtc_options((12, 1), &options));
                    let count = list
                        .iter()
                        .filter(|o| o.starts_with("--include-path="))
                        .count();
                    assert_eq!(count, paths.len());
                }
            }
        }
    }
}

/// `compile_diagnostics` の本体と NVRTC のログの取り出しの試験。device にも NVRTC にも触れない。
#[cfg(test)]
mod compile_diagnostics_tests {
    use super::*;
    use cudarc::nvrtc::result::NvrtcError;
    use cudarc::nvrtc::sys::nvrtcResult;
    use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
    use fandhe_silicon_core::execution::{MslFloatFunctions, MslMathMode};
    use std::cell::RefCell;

    type Seen = RefCell<Vec<(String, Option<Vec<String>>)>>;

    /// 受けたソースと列を `seen` に積み、`result` を返す呼び出し口の代わり。
    fn recording<'s>(
        seen: &'s Seen,
        result: Result<Option<&'static str>, ContractError>,
    ) -> impl FnOnce(&str, Option<Vec<String>>) -> Result<Option<String>, ContractError> + 's {
        move |source, options| {
            seen.borrow_mut().push((source.to_string(), options));
            result.map(|log| log.map(str::to_string))
        }
    }

    fn run(
        input: &PipelineInput<'_>,
        layout: &BindingLayout,
        result: Result<Option<&'static str>, ContractError>,
    ) -> (Result<Vec<CompileDiagnostic>, ContractError>, usize) {
        let seen = RefCell::new(Vec::new());
        let r = diagnostics_for_input(input, layout, (12, 1), recording(&seen, result));
        let calls = seen.borrow().len();
        (r, calls)
    }

    fn cuda_c<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
        PipelineInput::CudaC {
            source,
            entry_point,
        }
    }

    fn with_options<'a>(
        source: &'a str,
        entry_point: &'a str,
        options: CudaCOptions<'a>,
    ) -> PipelineInput<'a> {
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options,
        }
    }

    const LOG: &str = "k.cu(3): error: x\n1 error detected in the compilation of \"k.cu\".";

    #[test]
    fn cuda_c_calls_the_compiler_once_without_a_list() {
        let seen = RefCell::new(Vec::new());
        let layout = BindingLayout::new(vec![0]);
        let r = diagnostics_for_input(
            &cuda_c("src", "e"),
            &layout,
            (12, 1),
            recording(&seen, Ok(None)),
        );
        assert_eq!(r, Ok(Vec::new()));
        assert_eq!(*seen.borrow(), vec![("src".to_string(), None)]);
    }

    #[test]
    fn options_input_calls_the_compiler_once_with_the_assembled_list() {
        let paths = ["/a", "/b"];
        let options = CudaCOptions::new()
            .with_include_paths(&paths)
            .with_fmad(false)
            .with_seed(42);
        let expected = nvrtc_options((12, 1), &options).expect("list");
        let seen = RefCell::new(Vec::new());
        let r = diagnostics_for_input(
            &with_options("src", "e", options),
            &BindingLayout::new(vec![0, 1]),
            (12, 1),
            recording(&seen, Ok(None)),
        );
        assert_eq!(r, Ok(Vec::new()));
        assert_eq!(*seen.borrow(), vec![("src".to_string(), Some(expected))]);
    }

    #[test]
    fn a_log_becomes_the_parsed_diagnostics() {
        let layout = BindingLayout::new(vec![0]);
        let (r, calls) = run(&cuda_c("src", "e"), &layout, Ok(Some(LOG)));
        let list = r.expect("diagnostics");
        assert_eq!(calls, 1);
        assert_eq!(list, nvrtc_diagnostics::diagnostics_from_log(LOG));
        assert!(list.iter().any(|d| d.severity == DiagnosticSeverity::Error));
    }

    #[test]
    fn a_compiler_failure_is_returned_after_one_call() {
        let layout = BindingLayout::new(vec![0]);
        let failure = nvrtc_failure(CompileError::CreationError(NvrtcError(
            nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY,
        )));
        let (r, calls) = run(&cuda_c("src", "e"), &layout, Err(failure.clone()));
        assert_eq!(r, Err(failure));
        assert_eq!(calls, 1);
    }

    #[test]
    fn ptx_and_wgsl_are_unsupported_without_a_call() {
        let layout = BindingLayout::new(vec![0]);
        let expected = ContractError::Unsupported {
            op: "compile_diagnostics",
            backend: BACKEND,
        };
        for input in [
            PipelineInput::Ptx {
                source: "p",
                entry_point: "e",
            },
            PipelineInput::Wgsl {
                source: "w",
                entry_point: "e",
            },
        ] {
            let (r, calls) = run(&input, &layout, Ok(None));
            assert_eq!(r, Err(expected.clone()));
            assert_eq!(calls, 0);
        }
    }

    #[test]
    fn other_languages_are_rejected_without_a_call() {
        let layout = BindingLayout::new(vec![0]);
        for input in [
            PipelineInput::Msl {
                source: "m",
                entry_point: "e",
            },
            PipelineInput::SpirV {
                words: &[],
                entry_point: "e",
            },
            PipelineInput::Dxil {
                bytes: &[],
                entry_point: "e",
            },
            PipelineInput::MslSpecialized {
                source: "m",
                entry_point: "e",
                function_constants: &[],
            },
            PipelineInput::MslWithOptions {
                source: "m",
                entry_point: "e",
                math_mode: MslMathMode::Fast,
            },
            PipelineInput::MslSpecializedWithOptions {
                source: "m",
                entry_point: "e",
                function_constants: &[],
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Precise,
            },
        ] {
            let (r, calls) = run(&input, &layout, Ok(None));
            assert!(matches!(
                r,
                Err(ContractError::ArtifactRejected {
                    kind: "unsupported-input",
                    ..
                })
            ));
            assert_eq!(calls, 0);
        }
    }

    #[test]
    fn nul_bytes_are_rejected_source_first_without_a_call() {
        let layout = BindingLayout::new(vec![0]);
        let source_nul = "CUDA C source must not contain a NUL byte";
        let entry_nul = "entry point must not contain a NUL byte";
        let cases = [
            ("s\0", "e", source_nul),
            ("s", "e\0", entry_nul),
            ("s\0", "e\0", source_nul),
        ];
        for (source, entry, message) in cases {
            for input in [
                cuda_c(source, entry),
                with_options(source, entry, CudaCOptions::new()),
            ] {
                let (r, calls) = run(&input, &layout, Ok(None));
                assert_eq!(r, Err(ContractError::InvalidArgument(message.to_string())));
                assert_eq!(calls, 0);
            }
        }
    }

    #[test]
    fn duplicate_slots_are_rejected_after_nul_without_a_call() {
        let dup = BindingLayout::new(vec![0, 0]);
        let (r, calls) = run(&cuda_c("src", "e"), &dup, Ok(None));
        assert_eq!(
            r,
            Err(ContractError::InvalidArgument(
                "duplicate slot in binding layout: 0".to_string()
            ))
        );
        assert_eq!(calls, 0);
        let (r, _) = run(&cuda_c("s\0", "e"), &dup, Ok(None));
        assert_eq!(
            r,
            Err(ContractError::InvalidArgument(
                "CUDA C source must not contain a NUL byte".to_string()
            ))
        );
    }

    #[test]
    fn bad_include_paths_are_rejected_without_a_call() {
        let layout = BindingLayout::new(vec![0]);
        for paths in [&[""][..], &["a\0"][..]] {
            let options = CudaCOptions::new().with_include_paths(paths);
            let expected = nvrtc_options((12, 1), &options).expect_err("rejected");
            let (r, calls) = run(&with_options("src", "e", options), &layout, Ok(None));
            assert_eq!(r, Err(expected));
            assert_eq!(calls, 0);
        }
    }

    fn compile_error(code: nvrtcResult) -> CompileError {
        CompileError::CompileError {
            nvrtc: NvrtcError(code),
            options: vec![],
            log: std::ffi::CString::new("log").unwrap(),
        }
    }

    #[test]
    fn log_outcome_maps_each_nvrtc_result() {
        assert_eq!(nvrtc_log_outcome(Ok(Ptx::from_src("p"))), Ok(None));
        for code in [
            nvrtcResult::NVRTC_ERROR_COMPILATION,
            nvrtcResult::NVRTC_ERROR_INVALID_OPTION,
        ] {
            assert_eq!(
                nvrtc_log_outcome(Err(compile_error(code))),
                Ok(Some("log".to_string()))
            );
        }
        for code in [
            nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY,
            nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR,
        ] {
            assert_eq!(
                nvrtc_log_outcome(Err(compile_error(code))),
                Err(nvrtc_failure(compile_error(code)))
            );
        }
        let other = CompileError::CreationError(NvrtcError(nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY));
        assert_eq!(
            nvrtc_log_outcome(Err(other)),
            Err(nvrtc_failure(CompileError::CreationError(NvrtcError(
                nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY
            ))))
        );
    }

    #[test]
    fn only_the_create_pipeline_unsupported_is_renamed() {
        let renamed = |op| ContractError::Unsupported {
            op,
            backend: BACKEND,
        };
        assert_eq!(
            rename_unsupported_for_diagnostics(renamed("create_pipeline")),
            renamed("compile_diagnostics")
        );
        assert_eq!(
            rename_unsupported_for_diagnostics(renamed("other")),
            renamed("other")
        );
        let invalid = ContractError::InvalidArgument("x".into());
        assert_eq!(rename_unsupported_for_diagnostics(invalid.clone()), invalid);
        assert_eq!(
            nvrtc_version_gate(NvrtcVersion::LibraryMissing)
                .map_err(rename_unsupported_for_diagnostics),
            Err(renamed("compile_diagnostics"))
        );
    }
}

/// `Ptx` の入力のパイプラインの生成と、device の NVRTC の呼び出し口に入った回数の、CUDA の device に触る試験。
/// device の無い環境では流さない（TASK-804 のポインタ）。
#[cfg(test)]
mod ptx_pipeline_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 要素に 1 を足す小さなカーネル。
    const ADD_ONE: &str = "extern \"C\" __global__ void add_one(float* out, const float* inp, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] + 1.0f; } }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    /// device の NVRTC の呼び出し口に入った回数。
    fn nvrtc_calls(d: &CudaDevice) -> u64 {
        d.nvrtc_calls.load(Ordering::SeqCst)
    }

    /// `ADD_ONE` を、`compile_options` の `--gpu-architecture` に `--frandom-seed=0x5eed` を足して NVRTC で PTX のテキストにする。
    /// device の NVRTC の呼び出し口を通らない。
    fn nvrtc_ptx(capability: (i32, i32)) -> String {
        let mut options = compile_options(capability).expect("options");
        options.options.push("--frandom-seed=0x5eed".to_string());
        cudarc::nvrtc::compile_ptx_with_opts(ADD_ONE, options)
            .expect("NVRTC")
            .to_src()
    }

    fn add_one_cuda_c() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: ADD_ONE,
            entry_point: "add_one",
        }
    }

    // COMP-23
    /// NVRTC で作った PTX のテキストを `Ptx` で渡すと、この device のパイプラインが作られて表に 1 件足される。
    /// 2 回作ると識別子が異なる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn nvrtc_ptx_text_creates_a_pipeline_of_this_device() {
        within(|| {
            let d = device();
            let text = nvrtc_ptx(d.compute_capability);
            assert!(text.contains(".entry add_one"));
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let before = table_len(&d);
            let a = d
                .create_pipeline(
                    PipelineInput::Ptx {
                        source: &text,
                        entry_point: "add_one",
                    },
                    &layout,
                )
                .expect("first pipeline");
            assert_eq!(a.__backend_device_id(), d.id);
            assert_eq!(table_len(&d), before + 1);
            let b = d
                .create_pipeline(
                    PipelineInput::Ptx {
                        source: &text,
                        entry_point: "add_one",
                    },
                    &layout,
                )
                .expect("second pipeline");
            assert_eq!(b.__backend_device_id(), d.id);
            assert_ne!(a.__backend_id(), b.__backend_id());
            assert_eq!(table_len(&d), before + 2);
        });
    }

    // COMP-91
    /// `Ptx` の生成は NVRTC の呼び出し口に入らない。同じ device の `CudaC` の生成は 1 回だけ入る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_creation_does_not_enter_the_nvrtc_call_site() {
        within(|| {
            let d = device();
            let text = nvrtc_ptx(d.compute_capability);
            let layout = BindingLayout::new(vec![0, 1, 2]);
            assert_eq!(nvrtc_calls(&d), 0);
            for _ in 0..2 {
                d.create_pipeline(
                    PipelineInput::Ptx {
                        source: &text,
                        entry_point: "add_one",
                    },
                    &layout,
                )
                .expect("ptx pipeline");
            }
            assert_eq!(nvrtc_calls(&d), 0);
            d.create_pipeline(add_one_cuda_c(), &layout)
                .expect("cuda c pipeline");
            assert_eq!(nvrtc_calls(&d), 1);
        });
    }

    // COMP-91
    /// 読み込めない `Ptx` は `ArtifactRejected` で、表に足さず、NVRTC の呼び出し口に入らない。
    /// 読めないテキストと NUL のバイトを含むテキストは `module`、無い入口名と NUL のバイトを含む入口名は `function`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_load_failures_are_artifact_rejected_without_entering_the_nvrtc_call_site() {
        within(|| {
            let d = device();
            let text = nvrtc_ptx(d.compute_capability);
            let with_nul = format!("{text}\0");
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let before = table_len(&d);
            let cases: [(&str, &str, &str); 4] = [
                ("this is not PTX", "add_one", "module"),
                (&with_nul, "add_one", "module"),
                (&text, "absent", "function"),
                (&text, "add\0one", "function"),
            ];
            for (source, entry_point, expected) in cases {
                let r = d.create_pipeline(
                    PipelineInput::Ptx {
                        source,
                        entry_point,
                    },
                    &layout,
                );
                assert!(
                    matches!(&r, Err(ContractError::ArtifactRejected { kind, .. }) if *kind == expected),
                    "{expected}: {entry_point:?}"
                );
                assert_eq!(table_len(&d), before);
            }
            assert_eq!(nvrtc_calls(&d), 0);
            d.create_pipeline(add_one_cuda_c(), &layout)
                .expect("cuda c pipeline");
            assert_eq!(nvrtc_calls(&d), 1);
        });
    }
}

/// `create_pipeline` の受け付けない入力の理由と、失敗の写しの関数が返す値の、device に触らない試験（TASK-291 のポインタ）。
#[cfg(test)]
mod pipeline_error_tests {
    use super::*;
    use fandhe_silicon_core::execution::{
        FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };

    /// 入力のソースの字句。理由の文に載らないことを照らす。
    const SOURCE: &str = "SOURCE-TEXT-OF-THE-INPUT";

    // ERR-7
    /// 受け付けない 6 つの入力は `unsupported-input` で、理由に受け取った variant と受け付ける `CudaC`・`Ptx` を載せる。
    /// `MslSpecializedWithOptions` の理由だけが Metal 専用であることを載せる。入力のソースは理由に載らない。
    #[test]
    fn unsupported_inputs_name_the_variant_and_the_accepted_inputs() {
        let constants = [FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(4),
        }];
        let words = [0x0723_0203_u32];
        let bytes = [0x44_u8];
        let cases = [
            (
                PipelineInput::Msl {
                    source: SOURCE,
                    entry_point: "k",
                },
                "pipeline input Msl is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
            (
                PipelineInput::MslSpecialized {
                    source: SOURCE,
                    entry_point: "k",
                    function_constants: &constants,
                },
                "pipeline input MslSpecialized is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
            (
                PipelineInput::MslWithOptions {
                    source: SOURCE,
                    entry_point: "k",
                    math_mode: MslMathMode::Safe,
                },
                "pipeline input MslWithOptions is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
            (
                PipelineInput::MslSpecializedWithOptions {
                    source: SOURCE,
                    entry_point: "k",
                    function_constants: &constants,
                    math_mode: MslMathMode::Safe,
                    float_functions: MslFloatFunctions::Precise,
                },
                "pipeline input MslSpecializedWithOptions is Metal-only and is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
            (
                PipelineInput::SpirV {
                    words: &words,
                    entry_point: "k",
                },
                "pipeline input SpirV is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
            (
                PipelineInput::Dxil {
                    bytes: &bytes,
                    entry_point: "k",
                },
                "pipeline input Dxil is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx",
            ),
        ];
        for (input, expected) in &cases {
            let Err(ContractError::ArtifactRejected { kind, reason }) =
                classify_pipeline_input(input)
            else {
                panic!("{input:?} is not ArtifactRejected");
            };
            assert_eq!(kind, "unsupported-input", "{input:?}");
            assert_eq!(reason, *expected, "{input:?}");
            assert!(!reason.contains(SOURCE), "{input:?}: {reason}");
        }
    }

    // ERR-11
    /// ドライバの呼び出しの失敗は、呼び出しの名前と `Debug` の文字列を載せた `BackendFailure` になる。
    /// `allocate` のメモリ不足は `AllocationFailed` で、要求したバイト数を載せる。
    #[test]
    fn driver_failures_carry_the_call_name_and_the_debug_text() {
        assert_eq!(
            backend_failure("memcpy_htod", "detail"),
            ContractError::BackendFailure {
                op: "memcpy_htod",
                backend: BackendKind::Cuda,
                detail: "\"detail\"".to_string(),
            }
        );
        assert_eq!(
            allocation_failure(
                "alloc_zeros",
                64,
                DriverError(cudarc::driver::sys::CUresult::CUDA_ERROR_OUT_OF_MEMORY)
            ),
            ContractError::AllocationFailed {
                requested_bytes: 64
            }
        );
    }

    // ERR-63
    /// 成果物の読み込みの失敗は、入力の成果物に原因があれば `ArtifactRejected` で理由に呼び出しの名前と `Debug` の文字列を載せ、
    /// ほかは `BackendFailure` で `op` に呼び出しの名前を載せる。NVRTC のコンパイルの失敗は `cuda-c` で `nvrtcCompileProgram` を載せる。
    #[test]
    fn artifact_failures_carry_the_call_name_and_the_debug_text() {
        for (kind, call) in [
            ("module", "cuModuleLoadData"),
            ("function", "cuModuleGetFunction"),
        ] {
            assert_eq!(
                artifact_failure(kind, call, true, "detail"),
                ContractError::ArtifactRejected {
                    kind,
                    reason: format!("{call}: \"detail\""),
                }
            );
            assert_eq!(
                artifact_failure(kind, call, false, "detail"),
                ContractError::BackendFailure {
                    op: call,
                    backend: BackendKind::Cuda,
                    detail: "\"detail\"".to_string(),
                }
            );
        }
        use cudarc::nvrtc::result::NvrtcError;
        use cudarc::nvrtc::sys::nvrtcResult;
        let compile = CompileError::CompileError {
            nvrtc: NvrtcError(nvrtcResult::NVRTC_ERROR_COMPILATION),
            options: vec![],
            log: std::ffi::CString::new("log").unwrap(),
        };
        let expected = format!("nvrtcCompileProgram: {compile:?}");
        assert_eq!(
            nvrtc_failure(compile),
            ContractError::ArtifactRejected {
                kind: "cuda-c",
                reason: expected,
            }
        );
        let out_of_memory =
            CompileError::CreationError(NvrtcError(nvrtcResult::NVRTC_ERROR_OUT_OF_MEMORY));
        let detail = format!("{out_of_memory:?}");
        assert_eq!(
            nvrtc_failure(out_of_memory),
            ContractError::BackendFailure {
                op: "nvrtcCreateProgram",
                backend: BackendKind::Cuda,
                detail,
            }
        );
    }
}

/// `create_pipeline` の受け付けない入力と成果物の生成の失敗の、CUDA の device に触る試験。
/// device の無い環境では流さない（TASK-291 のポインタ）。
#[cfg(test)]
mod pipeline_error_device_tests {
    use super::*;
    use fandhe_silicon_core::execution::{
        FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 要素に 1 を足す小さなカーネル。
    const ADD_ONE: &str = "extern \"C\" __global__ void add_one(float* out, const float* inp, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] + 1.0f; } }";

    /// 入口 `k` の MSL。Metal の背後実装の試験の `KERNEL` と同じ文字列。
    const MSL_KERNEL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) {\n\
            out[tid] = 1.0;\n\
        }\n";

    /// function constant の 0 番（`uint`）と 1 番（`bool`）を持つ入口 `k` の MSL。Metal の背後実装の試験の `SPECIALIZED_KERNEL` と同じ文字列。
    const MSL_SPECIALIZED_KERNEL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        constant uint N [[function_constant(0)]];\n\
        constant bool B [[function_constant(1)]];\n\
        kernel void k(device uint* out [[buffer(0)]]) {\n\
            out[0] = N;\n\
            if (B) { out[1] = 1; }\n\
        }\n";

    /// 公開の SPIR-V の仕様のバイナリ形式で組んだ、何もしない compute の入口 `k` の語の列
    /// （`Shader`・`Logical GLSL450`・`GLCompute`・`LocalSize 1 1 1`）。
    const SPIRV_WORDS: [u32; 34] = [
        0x0723_0203,
        0x0001_0000,
        0,
        5,
        0,
        0x0002_0011,
        1,
        0x0003_000E,
        0,
        1,
        0x0004_000F,
        5,
        3,
        0x0000_006B,
        0x0006_0010,
        3,
        17,
        1,
        1,
        1,
        0x0002_0013,
        1,
        0x0003_0021,
        2,
        1,
        0x0005_0036,
        1,
        3,
        0,
        2,
        0x0002_00F8,
        4,
        0x0001_00FD,
        0x0001_0038,
    ];

    /// DXBC のコンテナの見出しだけの 32 バイト（`DXBC`・0 の digest・版 1.0・全体の長さ 32・部の数 0）。
    const DXBC_HEADER: [u8; 32] = [
        0x44, 0x58, 0x42, 0x43, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x00,
        0x00, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    /// device の NVRTC の呼び出し口に入った回数。
    fn nvrtc_calls(d: &CudaDevice) -> u64 {
        d.nvrtc_calls.load(Ordering::SeqCst)
    }

    /// `create_pipeline` が `bind_to_thread`・モジュールの読み込み・関数の取り出しの前に数えた回数。
    fn driver_calls(d: &CudaDevice) -> u64 {
        d.pipeline_driver_calls.load(Ordering::SeqCst)
    }

    // ERR-7
    /// 受け付けない 6 つの入力は `unsupported-input` で、理由に受け取った variant と `CudaC`・`Ptx` を載せ、
    /// `Metal` の語は `MslSpecializedWithOptions` の理由だけに載る。表に足さず、NVRTC の呼び出し口にも
    /// 下位の API の呼び出しにも入らない。続く `CudaC` の生成は NVRTC に 1 回、下位の API に 3 回入る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn unsupported_inputs_are_rejected_without_entering_nvrtc_or_the_driver() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0]);
            let constants = [
                FunctionConstant {
                    index: 0,
                    value: FunctionConstantValue::U32(4),
                },
                FunctionConstant {
                    index: 1,
                    value: FunctionConstantValue::Bool(true),
                },
            ];
            let before = table_len(&d);
            let cases = [
                (
                    PipelineInput::Msl {
                        source: MSL_KERNEL,
                        entry_point: "k",
                    },
                    "Msl",
                    false,
                ),
                (
                    PipelineInput::MslSpecialized {
                        source: MSL_SPECIALIZED_KERNEL,
                        entry_point: "k",
                        function_constants: &constants,
                    },
                    "MslSpecialized",
                    false,
                ),
                (
                    PipelineInput::MslWithOptions {
                        source: MSL_KERNEL,
                        entry_point: "k",
                        math_mode: MslMathMode::Safe,
                    },
                    "MslWithOptions",
                    false,
                ),
                (
                    PipelineInput::MslSpecializedWithOptions {
                        source: MSL_SPECIALIZED_KERNEL,
                        entry_point: "k",
                        function_constants: &constants,
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                    "MslSpecializedWithOptions",
                    true,
                ),
                (
                    PipelineInput::SpirV {
                        words: &SPIRV_WORDS,
                        entry_point: "k",
                    },
                    "SpirV",
                    false,
                ),
                (
                    PipelineInput::Dxil {
                        bytes: &DXBC_HEADER,
                        entry_point: "k",
                    },
                    "Dxil",
                    false,
                ),
            ];
            for (input, variant, metal_only) in cases {
                match d.create_pipeline(input, &layout) {
                    Err(ContractError::ArtifactRejected { kind, reason }) => {
                        assert_eq!(kind, "unsupported-input", "{variant}");
                        assert!(
                            reason.starts_with(&format!("pipeline input {variant} ")),
                            "{variant}: {reason}"
                        );
                        assert!(reason.contains("CudaC"), "{variant}: {reason}");
                        assert!(reason.contains("Ptx"), "{variant}: {reason}");
                        assert_eq!(reason.contains("Metal"), metal_only, "{variant}: {reason}");
                        assert!(!reason.contains("metal_stdlib"), "{variant}: {reason}");
                    }
                    other => panic!("{variant}: {other:?}"),
                }
                assert_eq!(table_len(&d), before, "{variant}");
                assert_eq!(nvrtc_calls(&d), 0, "{variant}");
                assert_eq!(driver_calls(&d), 0, "{variant}");
            }
            d.create_pipeline(
                PipelineInput::CudaC {
                    source: ADD_ONE,
                    entry_point: "add_one",
                },
                &BindingLayout::new(vec![0, 1, 2]),
            )
            .expect("cuda c pipeline");
            assert_eq!(nvrtc_calls(&d), 1);
            assert_eq!(driver_calls(&d), 3);
            assert_eq!(table_len(&d), before + 1);
        });
    }

    // ERR-63
    /// コンパイルできない `CudaC` は `cuda-c`、宣言に無い入口名は `function`、読み込めない `Ptx` は `module` で、
    /// 理由は失敗した呼び出しの名前で始まる（入口名は関数の取り出しの前に拒み、理由に入口名を載せる）。
    /// どれも表に足さない。NVRTC の呼び出し口と下位の API に入った回数は、失敗した呼び出しまでの分だけ増える。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn artifact_failures_name_the_failed_call_and_add_no_pipeline() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let before = table_len(&d);
            let cases = [
                (
                    PipelineInput::CudaC {
                        source: "this is not CUDA C",
                        entry_point: "add_one",
                    },
                    "cuda-c",
                    "nvrtcCompileProgram: ",
                    false,
                    1,
                    0,
                ),
                (
                    PipelineInput::CudaC {
                        source: ADD_ONE,
                        entry_point: "absent",
                    },
                    "function",
                    "entry point \"absent\" is not declared in the PTX",
                    true,
                    2,
                    2,
                ),
                (
                    PipelineInput::Ptx {
                        source: "this is not PTX",
                        entry_point: "add_one",
                    },
                    "module",
                    "cuModuleLoadData: ",
                    false,
                    2,
                    4,
                ),
            ];
            for (input, expected_kind, expected, exact, nvrtc, driver) in cases {
                match d.create_pipeline(input, &layout) {
                    Err(ContractError::ArtifactRejected { kind, reason }) => {
                        assert_eq!(kind, expected_kind, "{expected}");
                        if exact {
                            assert_eq!(reason, expected);
                        } else {
                            assert!(reason.starts_with(expected), "{expected}: {reason}");
                        }
                    }
                    other => panic!("{expected}: {other:?}"),
                }
                assert_eq!(table_len(&d), before, "{expected}");
                assert_eq!(nvrtc_calls(&d), nvrtc, "{expected}");
                assert_eq!(driver_calls(&d), driver, "{expected}");
            }
        });
    }
}

/// 入口名の判定の順（モジュールの読み込みの後・関数の取り出しの前）を、呼び出しを数える偽の閉包で確かめる。device に触らない。
#[cfg(test)]
mod entry_precheck_tests {
    use super::*;
    use std::cell::RefCell;

    const PTX: &str = ".version 7.0\n.target sm_80\n.address_size 64\n.visible .entry k(\n.param .u64 p\n)\n{\nret;\n}\n";

    fn failure(op: &'static str) -> ContractError {
        ContractError::InvalidArgument(op.into())
    }

    /// 呼び出しの記録つきで `load_entry_in_order` を流す。
    fn run(
        text: Option<&str>,
        name: &str,
        module_fails: bool,
        function_fails: bool,
        check_fails: bool,
    ) -> (Result<(u8, u8), ContractError>, Vec<&'static str>) {
        let log = RefCell::new(Vec::new());
        let result = load_entry_in_order(
            text,
            name,
            || {
                log.borrow_mut().push("module");
                if module_fails {
                    Err(ContractError::ArtifactRejected {
                        kind: "module",
                        reason: "m".into(),
                    })
                } else {
                    Ok(1u8)
                }
            },
            |_| {
                log.borrow_mut().push("function");
                if function_fails {
                    Err(failure("function"))
                } else {
                    Ok(2u8)
                }
            },
            |_| {
                log.borrow_mut().push("check");
                if check_fails {
                    Err(failure("check"))
                } else {
                    Ok(())
                }
            },
        );
        (result, log.into_inner())
    }

    #[test]
    fn absent_entry_is_rejected_before_load_function() {
        let (result, log) = run(Some(PTX), "absent", false, false, false);
        match result {
            Err(ContractError::ArtifactRejected { kind, reason }) => {
                assert_eq!(kind, "function");
                assert_eq!(reason, "entry point \"absent\" is not declared in the PTX");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(log, ["module"]);
    }

    #[test]
    fn declared_entry_reaches_load_function_and_then_the_check() {
        let (result, log) = run(Some(PTX), "k", false, false, false);
        assert_eq!(result.expect("ok"), (1, 2));
        assert_eq!(log, ["module", "function", "check"]);
    }

    #[test]
    fn undetermined_or_missing_text_falls_through_to_load_function() {
        for text in [Some("this is not PTX"), Some(".target sm_80\n"), None] {
            let (result, log) = run(text, "absent", false, true, false);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(ref m)) if m == "function")
            );
            assert_eq!(log, ["module", "function"]);
        }
    }

    #[test]
    fn module_failure_is_returned_before_the_entry_check() {
        let (result, log) = run(Some(PTX), "absent", true, false, false);
        assert!(matches!(
            result,
            Err(ContractError::ArtifactRejected { kind: "module", .. })
        ));
        assert_eq!(log, ["module"]);
    }

    #[test]
    fn declared_check_runs_only_after_load_function() {
        let (result, log) = run(Some(PTX), "absent", false, false, true);
        assert!(matches!(
            result,
            Err(ContractError::ArtifactRejected {
                kind: "function",
                ..
            })
        ));
        assert_eq!(log, ["module"]);
        let (result, log) = run(Some(PTX), "k", false, false, true);
        assert!(matches!(result, Err(ContractError::InvalidArgument(ref m)) if m == "check"));
        assert_eq!(log, ["module", "function", "check"]);
    }

    #[test]
    fn function_failure_skips_the_check() {
        let (result, log) = run(Some(PTX), "k", false, true, true);
        assert!(matches!(result, Err(ContractError::InvalidArgument(ref m)) if m == "function"));
        assert_eq!(log, ["module", "function"]);
    }

    #[test]
    fn ptx_text_reads_source_text_and_gives_none_for_binary() {
        assert_eq!(ptx_text(&Ptx::from_src("abc")).as_deref(), Some("abc"));
        assert_eq!(ptx_text(&Ptx::from_binary(vec![1, 2, 3])), None);
    }
}

/// 入口名の事前検査を含む `create_pipeline` の失敗の入力ごとの値の、CUDA の device に触る試験。
/// device の無い環境では流さない（TASK-530）。
#[cfg(test)]
mod entry_precheck_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 要素に 1 を足す小さなカーネル。
    const ADD_ONE: &str = "extern \"C\" __global__ void add_one(float* out, const float* inp, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] + 1.0f; } }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    /// device の NVRTC の呼び出し口に入った回数。
    fn nvrtc_calls(d: &CudaDevice) -> u64 {
        d.nvrtc_calls.load(Ordering::SeqCst)
    }

    /// `create_pipeline` が下位の呼び出しの前に数えた回数。
    fn driver_calls(d: &CudaDevice) -> u64 {
        d.pipeline_driver_calls.load(Ordering::SeqCst)
    }

    /// 空のカーネルを device の NVRTC の PTX にし、`.version ` の行と `.target ` の行を 1 つずつ返す。
    /// device の NVRTC の呼び出し口を通らない。
    fn own_header(d: &CudaDevice) -> (String, String) {
        let mut options = compile_options(d.compute_capability).expect("options");
        options.options.push("--frandom-seed=0x5eed".to_string());
        let text = cudarc::nvrtc::compile_ptx_with_opts(
            "extern \"C\" __global__ void probe() {}",
            options,
        )
        .expect("NVRTC")
        .to_src();
        let line_of = |prefix: &str| {
            text.lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("no line starting with {prefix:?}"))
                .to_string()
        };
        (line_of(".version "), line_of(".target "))
    }

    /// `body` を 1 つだけ持つ空のカーネル `probe` の PTX。
    fn ptx(version_line: &str, target_line: &str, body: &str) -> String {
        format!(
            "{version_line}\n{target_line}\n.address_size 64\n.visible .entry probe()\n{{\n\t{body}\n\tret;\n}}\n"
        )
    }

    /// 入力を流して失敗の値を返す。
    fn rejection(d: &CudaDevice, input: PipelineInput<'_>) -> (&'static str, String) {
        match d.create_pipeline(input, &BindingLayout::new(vec![])) {
            Err(ContractError::ArtifactRejected { kind, reason }) => (kind, reason),
            other => panic!("expected ArtifactRejected: {:?}", other.map(|_| ())),
        }
    }

    // ART-75
    /// 失敗する 5 つの入力は、拒んだ段の値を返し、表に足さない。解釈できない PTX は事前検査の値を出さず、
    /// 下位の API の失敗の値になる。同じ PTX で入口名が宣言にあれば生成できる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn failing_inputs_return_the_value_of_the_stage_that_rejects_them() {
        within(|| {
            let d = device();
            let (version, target) = own_header(&d);
            let declared = ptx(&version, &target, "");
            let garbage = ptx(&version, &target, "this_is_not_an_instruction;");
            let no_version = declared.replacen(&version, "", 1);
            assert_eq!(lookup_entry(&declared, "absent"), EntryLookup::Absent);
            assert_eq!(lookup_entry(&declared, "probe"), EntryLookup::Present);
            assert_eq!(lookup_entry(&garbage, "absent"), EntryLookup::Absent);
            assert_eq!(
                lookup_entry(&no_version, "absent"),
                EntryLookup::Undetermined
            );
            let absent = "entry point \"absent\" is not declared in the PTX";
            let before = table_len(&d);

            let (kind, reason) = rejection(
                &d,
                PipelineInput::CudaC {
                    source: "this is not CUDA C",
                    entry_point: "add_one",
                },
            );
            assert_eq!(kind, "cuda-c");
            assert!(reason.starts_with("nvrtcCompileProgram: "), "{reason}");
            assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (1, 0));
            assert_eq!(table_len(&d), before);

            let (kind, reason) = rejection(
                &d,
                PipelineInput::CudaC {
                    source: ADD_ONE,
                    entry_point: "absent",
                },
            );
            assert_eq!((kind, reason.as_str()), ("function", absent));
            assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (2, 2));
            assert_eq!(table_len(&d), before);

            let (kind, reason) = rejection(
                &d,
                PipelineInput::Ptx {
                    source: &declared,
                    entry_point: "absent",
                },
            );
            assert_eq!((kind, reason.as_str()), ("function", absent));
            assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (2, 4));
            assert_eq!(table_len(&d), before);

            let (kind, reason) = rejection(
                &d,
                PipelineInput::Ptx {
                    source: "this is not PTX",
                    entry_point: "probe",
                },
            );
            assert_eq!(kind, "module");
            assert!(reason.starts_with("cuModuleLoadData: "), "{reason}");
            assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (2, 6));
            assert_eq!(table_len(&d), before);

            let mut driver = 6;
            for source in [&garbage, &no_version] {
                let (kind, reason) = rejection(
                    &d,
                    PipelineInput::Ptx {
                        source,
                        entry_point: "absent",
                    },
                );
                assert_eq!(kind, "module");
                assert!(reason.starts_with("cuModuleLoadData: "), "{reason}");
                assert!(!reason.contains("is not declared"), "{reason}");
                driver += 2;
                assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (2, driver));
                assert_eq!(table_len(&d), before);
            }

            d.create_pipeline(
                PipelineInput::Ptx {
                    source: &declared,
                    entry_point: "probe",
                },
                &BindingLayout::new(vec![]),
            )
            .expect("declared entry point");
            assert_eq!((nvrtc_calls(&d), driver_calls(&d)), (2, 13));
            assert_eq!(table_len(&d), before + 1);
        });
    }
}

#[cfg(test)]
mod dispatch_record_tests {
    use super::*;

    /// 試験の記録が使う世代。
    const GEN: u64 = 7;

    fn recorded(id: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id: id,
            generation: GEN,
        }
    }

    fn arg(slot: u32, id: u64, offset: u64) -> DispatchBufferArg {
        DispatchBufferArg {
            slot,
            buffer: recorded(id),
            offset,
            buffer_len: u64::MAX,
        }
    }

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    // COMP-3
    // COMP-4
    // COMP-5
    // BIND-9
    /// 束縛と定数を slot の昇順に並べ、定数の bytes を写し、共有メモリの合計を持つ。`index` は使わない。
    #[test]
    fn record_orders_buffers_and_constants_by_slot_and_sums_shared_memory() {
        let bytes = [1_u8, 2, 3, 4];
        let record = check_dispatch_record(
            5,
            &[0, 1, 2],
            &[arg(2, 3, 16), arg(0, 1, 0)],
            &[(1, &bytes[..])],
            [4, 2, 1],
            [32, 1, 1],
            &[64, 128],
        )
        .expect("record");
        assert_eq!(
            record,
            DispatchRecord {
                pipeline: 5,
                args: vec![
                    RecordedArg::Buffer {
                        slot: 0,
                        buffer: recorded(1),
                        offset: 0,
                    },
                    RecordedArg::Constant {
                        slot: 1,
                        bytes: vec![1, 2, 3, 4],
                    },
                    RecordedArg::Buffer {
                        slot: 2,
                        buffer: recorded(3),
                        offset: 16,
                    },
                ],
                grid: [4, 2, 1],
                block: [32, 1, 1],
                shared_mem_bytes: 192,
            }
        );
        assert_eq!(
            TransferRecord::Dispatch(record).buffers(),
            vec![recorded(1), recorded(3)]
        );
    }

    // COMP-88
    /// `offset` はバッファの長さと比べず、そのまま記録する。
    #[test]
    fn record_keeps_the_offset_without_an_upper_check() {
        let record = check_dispatch_record(
            1,
            &[0],
            &[arg(0, 1, u64::MAX)],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        )
        .expect("record");
        assert_eq!(
            record.args,
            vec![RecordedArg::Buffer {
                slot: 0,
                buffer: recorded(1),
                offset: u64::MAX,
            }]
        );
    }

    // COMP-29
    /// 空の定数が複数あるときは、渡した順で最初の空の定数の slot を含む `InvalidArgument`（TASK-813）。
    #[test]
    fn record_names_the_first_empty_constant_when_several_are_empty() {
        let empty: &[u8] = &[];
        let four = [0_u8; 4];
        assert_invalid(
            check_dispatch_record(
                1,
                &[3, 4, 5],
                &[],
                &[(5, empty), (3, empty), (4, &four[..])],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: constant slot 5 is empty",
        );
        assert_invalid(
            check_dispatch_record(
                1,
                &[3, 4, 5],
                &[],
                &[(3, empty), (5, empty), (4, &four[..])],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: constant slot 3 is empty",
        );
        assert_invalid(
            check_dispatch_record(1, &[0], &[], &[(0, empty)], [1, 1, 1], [1, 1, 1], &[]),
            "dispatch_ex: constant slot 0 is empty",
        );
    }

    // COMP-29
    /// 空の定数は、slot を含む `InvalidArgument`。配置にあって渡されない slot は、空の定数より先に当たる。
    #[test]
    fn record_rejects_an_empty_constant_with_its_slot() {
        let empty: &[u8] = &[];
        assert_invalid(
            check_dispatch_record(
                1,
                &[0, 3],
                &[arg(0, 1, 0)],
                &[(3, empty)],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: constant slot 3 is empty",
        );
        assert_invalid(
            check_dispatch_record(
                1,
                &[0, 3, 5],
                &[arg(0, 1, 0)],
                &[(3, empty)],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: slot 5 of the binding layout is not provided",
        );
    }

    // BIND-3
    // COMP-35
    /// slot ごとの重なり・配置に無い slot と、その後の配置にあって渡されない slot を拒む。
    #[test]
    fn record_rejects_duplicate_unknown_and_missing_slots_in_this_order() {
        let four = [0_u8; 4];
        assert_invalid(
            check_dispatch_record(
                1,
                &[0],
                &[arg(0, 1, 0)],
                &[(0, &four[..])],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: duplicate slot in dispatch: 0",
        );
        assert_invalid(
            check_dispatch_record(
                1,
                &[0],
                &[arg(0, 1, 0), arg(9, 2, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: slot 9 is not in the binding layout",
        );
        assert_invalid(
            check_dispatch_record(1, &[0, 1], &[arg(0, 1, 0)], &[], [1, 1, 1], [1, 1, 1], &[]),
            "dispatch_ex: slot 1 of the binding layout is not provided",
        );
        // 束縛を定数より先に見るので、束縛の配置に無い slot が、定数の配置に無い slot より先に当たる。
        assert_invalid(
            check_dispatch_record(
                1,
                &[0],
                &[arg(9, 1, 0)],
                &[(8, &four[..])],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: slot 9 is not in the binding layout",
        );
        // slot ごとに重なり・配置に無いの順で見るので、配置に無い slot の 2 回目より先に、1 回目の配置に無いが当たる。
        assert_invalid(
            check_dispatch_record(
                1,
                &[0],
                &[arg(9, 1, 0), arg(9, 2, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
            "dispatch_ex: slot 9 is not in the binding layout",
        );
    }

    /// 共有メモリの合計が `u32` をあふれると `InvalidArgument`。空の定数は、合計のあふれより先に当たる。
    #[test]
    fn record_rejects_a_shared_memory_total_that_overflows() {
        assert_invalid(
            check_dispatch_record(1, &[], &[], &[], [1, 1, 1], [1, 1, 1], &[u32::MAX, 1]),
            "dispatch_ex: threadgroup memory total overflows",
        );
        let empty: &[u8] = &[];
        assert_invalid(
            check_dispatch_record(
                1,
                &[0],
                &[],
                &[(0, empty)],
                [1, 1, 1],
                [1, 1, 1],
                &[u32::MAX, 1],
            ),
            "dispatch_ex: constant slot 0 is empty",
        );
        let record = check_dispatch_record(1, &[], &[], &[], [1, 1, 1], [1, 1, 1], &[u32::MAX, 0])
            .expect("record");
        assert_eq!(record.shared_mem_bytes, u32::MAX);
    }

    fn dispatch_record(slot: u32, id: u64) -> TransferRecord {
        TransferRecord::Dispatch(
            check_dispatch_record(
                1,
                &[slot],
                &[arg(slot, id, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("record"),
        )
    }

    fn table(id: u64) -> Option<(u64, u64)> {
        (1..=3).contains(&id).then_some((GEN, 64))
    }

    // COMP-39
    /// 束縛のバッファの解放済みは、範囲を見ずに slot を載せた `InvalidArgument`。前のコピー・クリアの記録より先に、全記録を見る。
    #[test]
    fn plan_rejects_a_freed_bound_buffer_with_its_slot() {
        assert_invalid(
            plan_transfers(&[dispatch_record(4, 9)], table, GEN),
            "a bound buffer was freed before submit (binding slot 4)",
        );
        assert_invalid(
            plan_transfers(&[dispatch_record(4, 1)], table, GEN + 1),
            "a bound buffer was freed before submit (binding slot 4)",
        );
        let clear = TransferRecord::Clear {
            buffer: recorded(1),
            offset: 64,
            size: 4,
        };
        assert_invalid(
            plan_transfers(&[clear, dispatch_record(2, 9)], table, GEN),
            "a bound buffer was freed before submit (binding slot 2)",
        );
    }

    /// dispatch の記録はそのまま件になり、門が閉じていれば dispatch の件を含む列は `Unsupported`（`op` は `submit`）。
    /// コピー・クリアだけの列と、開いた門は通す。
    #[test]
    fn gate_rejects_lists_with_a_dispatch_only_when_closed() {
        let dispatch = dispatch_record(0, 1);
        let clear = TransferRecord::Clear {
            buffer: recorded(2),
            offset: 0,
            size: 4,
        };
        let jobs = plan_transfers(&[clear.clone(), dispatch.clone()], table, GEN).expect("plan");
        let TransferRecord::Dispatch(record) = dispatch else {
            unreachable!()
        };
        assert_eq!(
            jobs,
            vec![
                TransferJob::Clear {
                    buffer: 2,
                    range: (0, 4),
                },
                TransferJob::Dispatch(record),
            ]
        );
        assert_eq!(jobs[1].buffer_ids(), vec![1]);
        assert_eq!(
            check_dispatch_gate(&jobs, false),
            Err(ContractError::Unsupported {
                op: "submit",
                backend: BACKEND,
            })
        );
        assert_eq!(check_dispatch_gate(&jobs, true), Ok(()));
        let clear_only = plan_transfers(&[clear], table, GEN).expect("plan");
        assert_eq!(check_dispatch_gate(&clear_only, false), Ok(()));
    }

    /// 仮引数の数と大きさが記録した引数とちょうど同じなら通り、問う回数は引数の数 + 1。
    #[test]
    fn kernel_params_pass_when_count_and_sizes_match() {
        let sizes = [8_usize, 4, 8];
        let mut asked = Vec::new();
        let result = check_kernel_params(&[8, 4, 8], |index| {
            asked.push(index);
            Ok(sizes.get(index).copied())
        });
        assert_eq!(result, Ok(()));
        assert_eq!(asked, vec![0, 1, 2, 3]);
        assert_eq!(check_kernel_params(&[], |_| Ok(None)), Ok(()));
    }

    /// 大きさの食い違い・仮引数が少ない・仮引数が多いは `InvalidArgument` で、問い合わせの失敗はそのまま返す。
    #[test]
    fn kernel_params_reject_size_and_count_mismatches() {
        let sizes = [8_usize, 4];
        let query = |index: usize| Ok(sizes.get(index).copied());
        assert_invalid(
            check_kernel_params(&[8, 8], query),
            "submit: kernel parameter 1 takes 4 bytes but 8 were recorded",
        );
        assert_invalid(
            check_kernel_params(&[8, 4, 4], query),
            "submit: the kernel takes 2 parameters but 3 were recorded",
        );
        assert_invalid(
            check_kernel_params(&[8], query),
            "submit: the kernel takes more than the 1 recorded parameters",
        );
        let failure = ContractError::BackendFailure {
            op: "cuFuncGetParamInfo",
            backend: BACKEND,
            detail: "x".into(),
        };
        assert_eq!(
            check_kernel_params(&[8], |_| Err(failure.clone())),
            Err(failure)
        );
    }
}

#[cfg(all(test, feature = "native-blocking-wait"))]
mod dispatch_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// `out[i] = inp[i] * k + bias` を n 要素で書く。引数の順は slot 0〜4。
    const SCALE: &str = "extern \"C\" __global__ void scale(float* out, const float* inp, float k, float bias, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] * k + bias; } }";

    /// ブロックごとに動的な共有メモリへ写し、ブロックの中で逆順に書き戻す。
    const REVERSE: &str = "extern \"C\" __global__ void reverse(float* out, const float* inp) { extern __shared__ float tile[]; unsigned int t = threadIdx.x; unsigned int base = blockIdx.x * blockDim.x; tile[t] = inp[base + t]; __syncthreads(); out[base + t] = tile[blockDim.x - 1 - t]; }";

    /// 各スレッドが、ブロックの番号とブロックの大きさを書く。
    const SHAPE: &str = "extern \"C\" __global__ void shape(unsigned int* out) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; out[2 * i] = blockIdx.x; out[2 * i + 1] = blockDim.x; }";

    /// 2 つのポインタのアドレスを整数にしてから差を書く。ポインタの先は読まない。
    const DIFF: &str = "extern \"C\" __global__ void diff(unsigned long long* out, const char* a, const char* b) { out[0] = (unsigned long long)b - (unsigned long long)a; }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn pipeline(
        d: &CudaDevice,
        source: &'static str,
        entry: &'static str,
        slots: Vec<u32>,
    ) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source,
                entry_point: entry,
            },
            &BindingLayout::new(slots),
        )
        .expect("pipeline")
    }

    fn floats(d: &CudaDevice, values: &[f32]) -> BufferHandle {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let h = d.allocate(bytes.len() as u64, usage()).expect("allocate");
        d.upload(&h, 0, &bytes).expect("upload");
        h
    }

    fn read_floats(d: &CudaDevice, h: &BufferHandle) -> Vec<f32> {
        let bytes = d.download_blocking(h, 0, h.size()).expect("download");
        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        words.iter().map(|w| f32::from_ne_bytes(*w)).collect()
    }

    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
        d.open
            .lock()
            .get(&encoder.__backend_id())
            .map_or(0, Vec::len)
    }

    // COMP-3
    // COMP-4
    // COMP-26
    // COMP-27
    // COMP-32
    // COMP-6
    /// 束縛と定数を slot の順にカーネル引数として渡し、グリッドとブロックの大きさで起動した結果が CPU 参照と一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_passes_bindings_and_constants_and_launches_the_grid() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
            let input: Vec<f32> = (0..50).map(|i| i as f32).collect();
            let inp = floats(&d, &input);
            let out = floats(&d, &[0.0; 64]);
            let (k, bias, n) = (
                3.0_f32.to_ne_bytes(),
                0.5_f32.to_ne_bytes(),
                50_u32.to_ne_bytes(),
            );
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(1, &inp, 0), Binding::new(0, &out, 0)],
                &[
                    ConstantBinding::new(4, &n),
                    ConstantBinding::new(2, &k),
                    ConstantBinding::new(3, &bias),
                ],
                [2, 1, 1],
                [32, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            d.submit(e, &[]).expect("submit");
            let got = read_floats(&d, &out);
            for (i, value) in got.iter().enumerate() {
                let expected = if i < 50 { input[i] * 3.0 + 0.5 } else { 0.0 };
                assert_eq!(value.to_bits(), expected.to_bits(), "element {i}");
            }
        });
    }

    /// `UPLOAD` の無い対象へのクリアは拒み、同じ記録先の投入の後も、カーネルが書いた非ゼロの内容が残る。
    /// 公開の口からは `UPLOAD` の無いバッファへ書けないので、dispatch で非ゼロを置く（dispatch の投入は単体の試験のビルドだけで通る）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_rejected_clear_keeps_the_nonzero_contents_written_by_a_kernel() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SHAPE, "shape", vec![0]);
            let target = d
                .allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
                .expect("allocate");
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &target, 0)],
                &[],
                [1, 1, 1],
                [2, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            let rejected = d.clear_buffer(&mut e, &target, 0, 16);
            assert!(
                matches!(rejected, Err(ContractError::InvalidArgument(_))),
                "{rejected:?}"
            );
            assert_eq!(records_of(&d, &e), 1);
            d.submit(e, &[]).expect("submit");
            let expected: Vec<u8> = [0_u32, 2, 0, 2]
                .iter()
                .flat_map(|v| v.to_ne_bytes())
                .collect();
            assert_eq!(
                d.download_blocking(&target, 0, 16).expect("download"),
                expected
            );
            d.free(target);
        });
    }

    // COMP-33
    /// `ThreadgroupMemory` の `bytes` の合計を動的な共有メモリとして起動し、`index` は使わない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_launches_with_the_sum_of_threadgroup_memory_as_dynamic_shared_memory() {
        within(|| {
            let d = device();
            let p = pipeline(&d, REVERSE, "reverse", vec![0, 1]);
            let input: Vec<f32> = (0..128).map(|i| i as f32).collect();
            let inp = floats(&d, &input);
            let out = floats(&d, &[0.0; 128]);
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0), Binding::new(1, &inp, 0)],
                &[],
                [2, 1, 1],
                [64, 1, 1],
                &[
                    ThreadgroupMemory::new(7, 128),
                    ThreadgroupMemory::new(7, 128),
                ],
            )
            .expect("dispatch_ex");
            d.submit(e, &[]).expect("submit");
            let got = read_floats(&d, &out);
            let expected: Vec<f32> = (0..2)
                .flat_map(|block| (0..64).rev().map(move |t| (block * 64 + t) as f32))
                .collect();
            assert_eq!(got, expected);
        });
    }

    // COMP-34
    /// 簡易版の `dispatch` は、ブロックの大きさ `[1, 1, 1]` で起動する。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_launches_blocks_of_one_thread() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SHAPE, "shape", vec![0]);
            let out = d.allocate(32, usage()).expect("allocate");
            d.upload(&out, 0, &[0xff; 32]).expect("upload");
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            d.submit(e, &[]).expect("submit");
            let bytes = d.download_blocking(&out, 0, 32).expect("download");
            let got: Vec<u32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|w| u32::from_ne_bytes(*w))
                .collect();
            assert_eq!(got, vec![0, 1, 1, 1, 2, 1, 3, 1]);
        });
    }

    // COMP-36
    /// 同じ記録先に記録した 2 つの dispatch とクリアは記録の順に走り、後の dispatch は前の書き込みを読む。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatches_run_in_record_order_and_see_earlier_writes() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
            let input: Vec<f32> = (0..32).map(|i| i as f32).collect();
            let a = floats(&d, &input);
            let b = floats(&d, &[0.0; 32]);
            let c = floats(&d, &[0.0; 32]);
            let n = 32_u32.to_ne_bytes();
            let (two, one, zero) = (
                2.0_f32.to_ne_bytes(),
                1.0_f32.to_ne_bytes(),
                0.0_f32.to_ne_bytes(),
            );
            let mut e = d.create_encoder();
            // b = a * 2 + 1
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &b, 0), Binding::new(1, &a, 0)],
                &[
                    ConstantBinding::new(2, &two),
                    ConstantBinding::new(3, &one),
                    ConstantBinding::new(4, &n),
                ],
                [1, 1, 1],
                [32, 1, 1],
                &[],
            )
            .expect("first");
            // a の先頭 16 バイトを 0 にする。
            d.clear_buffer(&mut e, &a, 0, 16).expect("clear");
            // c = b * 2 + 0
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &c, 0), Binding::new(1, &b, 0)],
                &[
                    ConstantBinding::new(2, &two),
                    ConstantBinding::new(3, &zero),
                    ConstantBinding::new(4, &n),
                ],
                [1, 1, 1],
                [32, 1, 1],
                &[],
            )
            .expect("second");
            d.submit(e, &[]).expect("submit");
            let expected: Vec<f32> = input.iter().map(|x| (x * 2.0 + 1.0) * 2.0).collect();
            assert_eq!(read_floats(&d, &c), expected);
            let mut cleared = input.clone();
            cleared[..4].fill(0.0);
            assert_eq!(read_floats(&d, &a), cleared);
        });
    }

    // COMP-88
    /// 束縛のポインタには `offset` を足す。長さちょうどの `offset` も通る（ポインタの先は読まない）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_adds_the_offset_to_the_pointer() {
        within(|| {
            let d = device();
            let p = pipeline(&d, DIFF, "diff", vec![0, 1, 2]);
            let out = d.allocate(8, usage()).expect("allocate");
            let target = d.allocate(4096, usage()).expect("allocate");
            for offset in [16_u64, 4096] {
                let mut e = d.create_encoder();
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[
                        Binding::new(0, &out, 0),
                        Binding::new(1, &target, 0),
                        Binding::new(2, &target, offset),
                    ],
                    &[],
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                )
                .expect("dispatch_ex");
                d.submit(e, &[]).expect("submit");
                let got = d.download_blocking(&out, 0, 8).expect("download");
                assert_eq!(u64::from_ne_bytes(got.try_into().expect("8 bytes")), offset);
            }
        });
    }

    // BIND-29
    // COMP-29
    /// 空の定数は記録の時点で slot を含む `InvalidArgument` で、記録先に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_rejects_an_empty_constant_before_recording() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
            let a = floats(&d, &[0.0; 4]);
            let four = [0_u8; 4];
            let mut e = d.create_encoder();
            let result = d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &a, 0), Binding::new(1, &a, 0)],
                &[
                    ConstantBinding::new(2, &four),
                    ConstantBinding::new(3, &[]),
                    ConstantBinding::new(4, &four),
                ],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            match result {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(msg, "dispatch_ex: constant slot 3 is empty")
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(records_of(&d, &e), 0);
        });
    }

    // COMP-29
    /// 空の定数を拒んだ記録先は、続けて空でない定数の `dispatch_ex` を記録して投入でき、結果が host の計算と一致する（TASK-813）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_rejected_empty_constant_leaves_the_record_target_usable() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SCALE, "scale", vec![0, 1, 2, 3, 4]);
            let input: Vec<f32> = (0..32).map(|i| i as f32).collect();
            let inp = floats(&d, &input);
            let out = floats(&d, &[0.0; 32]);
            let (k, bias, n) = (
                3.0_f32.to_ne_bytes(),
                0.5_f32.to_ne_bytes(),
                32_u32.to_ne_bytes(),
            );
            let mut e = d.create_encoder();
            let result = d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0), Binding::new(1, &inp, 0)],
                &[
                    ConstantBinding::new(2, &k),
                    ConstantBinding::new(3, &[]),
                    ConstantBinding::new(4, &n),
                ],
                [1, 1, 1],
                [32, 1, 1],
                &[],
            );
            match result {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(msg, "dispatch_ex: constant slot 3 is empty")
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(records_of(&d, &e), 0);
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0), Binding::new(1, &inp, 0)],
                &[
                    ConstantBinding::new(2, &k),
                    ConstantBinding::new(3, &bias),
                    ConstantBinding::new(4, &n),
                ],
                [1, 1, 1],
                [32, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait_blocking");
            for (i, got) in read_floats(&d, &out).iter().enumerate() {
                let expected = input[i] * 3.0 + 0.5;
                assert_eq!(got.to_bits(), expected.to_bits(), "element {i}");
            }
        });
    }

    // COMP-35
    /// 配置にある slot を省いた dispatch は、記録の時点で欠けた slot を含む `InvalidArgument` で、記録先に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_rejects_an_omitted_slot_before_recording() {
        within(|| {
            let d = device();
            let p = pipeline(&d, REVERSE, "reverse", vec![0, 1]);
            let a = floats(&d, &[0.0; 4]);
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &a, 0), Binding::new(1, &a, 0)],
                &[],
                [1, 1, 1],
                [4, 1, 1],
                &[ThreadgroupMemory::new(0, 16)],
            )
            .expect("first");
            let result = d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &a, 0)],
                &[],
                [1, 1, 1],
                [4, 1, 1],
                &[ThreadgroupMemory::new(0, 16)],
            );
            match result {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(
                        msg,
                        "dispatch_ex: slot 1 of the binding layout is not provided"
                    )
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(records_of(&d, &e), 1);
        });
    }

    // COMP-39
    /// 束縛したバッファを投入の前に `free` すると、投入は slot を含む `InvalidArgument` で、同じ記録先の前のクリアも積まない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn submit_rejects_a_bound_buffer_freed_before_submit_and_enqueues_nothing() {
        within(|| {
            let d = device();
            let p = pipeline(&d, REVERSE, "reverse", vec![0, 1]);
            let kept = floats(&d, &[5.0; 4]);
            let freed = floats(&d, &[1.0; 4]);
            let mut e = d.create_encoder();
            d.clear_buffer(&mut e, &kept, 0, 16).expect("clear");
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &kept, 0), Binding::new(1, &freed, 0)],
                &[],
                [1, 1, 1],
                [4, 1, 1],
                &[ThreadgroupMemory::new(0, 16)],
            )
            .expect("dispatch_ex");
            d.free(freed);
            match d.submit(e, &[]) {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(
                        msg,
                        "a bound buffer was freed before submit (binding slot 1)"
                    )
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(read_floats(&d, &kept), vec![5.0; 4]);
        });
    }

    /// カーネルの仮引数と記録した引数の数が食い違うと（記録が多い・少ないのどちらも）、投入は `InvalidArgument` で、
    /// 同じ記録先の前のクリアも積まない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn submit_rejects_a_parameter_count_mismatch_and_enqueues_nothing() {
        within(|| {
            let d = device();
            // カーネルの仮引数は 2 つで、配置は 3 つの slot を宣言する。
            let p = pipeline(&d, REVERSE, "reverse", vec![0, 1, 2]);
            let kept = floats(&d, &[5.0; 4]);
            let four = 4_u32.to_ne_bytes();
            let mut e = d.create_encoder();
            d.clear_buffer(&mut e, &kept, 0, 16).expect("clear");
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &kept, 0), Binding::new(1, &kept, 0)],
                &[ConstantBinding::new(2, &four)],
                [1, 1, 1],
                [4, 1, 1],
                &[ThreadgroupMemory::new(0, 16)],
            )
            .expect("dispatch_ex");
            match d.submit(e, &[]) {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(
                        msg,
                        "submit: the kernel takes 2 parameters but 3 were recorded"
                    )
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(read_floats(&d, &kept), vec![5.0; 4]);
            // カーネルの仮引数は 3 つで、配置は 2 つの slot を宣言する。
            let short = pipeline(&d, DIFF, "diff", vec![0, 1]);
            let mut e = d.create_encoder();
            d.clear_buffer(&mut e, &kept, 0, 16).expect("clear");
            d.dispatch_ex(
                &mut e,
                &short,
                &[Binding::new(0, &kept, 0), Binding::new(1, &kept, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            match d.submit(e, &[]) {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(
                        msg,
                        "submit: the kernel takes more than the 2 recorded parameters"
                    )
                }
                other => panic!("unexpected: {other:?}"),
            }
            assert_eq!(read_floats(&d, &kept), vec![5.0; 4]);
        });
    }

    // COMP-3
    /// 別の device のパイプラインを渡した `dispatch` と `dispatch_ex` は `DeviceMismatch` で、記録先に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_reject_a_pipeline_of_another_device_before_recording() {
        within(|| {
            let d = device();
            let other = device();
            let p = pipeline(&other, SHAPE, "shape", vec![0]);
            let out = d.allocate(32, usage()).expect("allocate");
            let mut e = d.create_encoder();
            assert_eq!(
                d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[Binding::new(0, &out, 0)],
                    &[],
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(records_of(&d, &e), 0);
        });
    }
}

#[cfg(all(test, feature = "native-blocking-wait"))]
mod native_kernel_tests {
    use super::native_run::*;
    use super::*;
    use fandhe_silicon_core::native_kernel::{
        NativeKernelOp, NativeKernelRequest, NativeKernelRoute,
    };

    const DEVICE: u64 = 7;
    const OPS: [NativeKernelOp; 4] = [
        NativeKernelOp::F16Fma,
        NativeKernelOp::SubgroupSumU32,
        NativeKernelOp::SubgroupSumF32,
        NativeKernelOp::AtomicAdd,
    ];
    const LENGTHS: [u64; 13] = [
        1,
        31,
        32,
        33,
        255,
        256,
        257,
        1000,
        65_539,
        1 << 12,
        1 << 16,
        1 << 18,
        1 << 22,
    ];
    const MS: [u64; 3] = [1, 64, 4096];

    fn request(
        op: NativeKernelOp,
        route: NativeKernelRoute,
        n: u64,
        m: u64,
    ) -> NativeKernelRequest {
        NativeKernelRequest {
            op,
            route,
            n,
            m: (op == NativeKernelOp::AtomicAdd).then_some(m),
        }
    }

    fn buf(size: u64, device: u64) -> BufferHandle {
        BufferHandle::__backend_new(1, 1, device, size, BufferUsage::STORAGE)
    }

    fn level(compute_capability: (i32, i32), f: FeatureId) -> CapabilityLevel {
        cuda_capability_of(
            &CapabilitySnapshot {
                compute_capability,
                can_map_host_memory: None,
            },
            f,
        )
        .level
    }

    fn unsupported(op: NativeKernelOp) -> ContractError {
        ContractError::Unsupported {
            op: op.name(),
            backend: BackendKind::Cuda,
        }
    }

    fn all_requests() -> Vec<NativeKernelRequest> {
        let mut v = Vec::new();
        for op in OPS {
            for n in LENGTHS {
                if op == NativeKernelOp::AtomicAdd {
                    for m in MS {
                        v.push(request(op, NativeKernelRoute::Native, n, m));
                    }
                } else {
                    v.push(request(op, NativeKernelRoute::Native, n, 0));
                }
            }
        }
        v
    }

    #[test]
    fn entry_names_cover_both_routes() {
        let mut names = Vec::new();
        for op in OPS {
            let n = kernel_entry(op, NativeKernelRoute::Native).unwrap();
            let g = kernel_entry(op, NativeKernelRoute::GpuEmulated).unwrap();
            assert!(n.ends_with("_n"), "{n}");
            assert!(g.ends_with("_g"), "{g}");
            names.push(n);
            names.push(g);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn params_bytes_follow_the_declared_layout() {
        let b = native_params_bytes(0x0102_0304_0506_0708, 9, 0x1112_1314, 1);
        assert_eq!(b.len(), 32);
        assert_eq!(b[0..8], 0x0102_0304_0506_0708_u64.to_le_bytes());
        assert_eq!(b[8..16], 9_u64.to_le_bytes());
        assert_eq!(b[16..24], 0x1112_1314_u64.to_le_bytes());
        assert_eq!(b[24..28], 1_u32.to_le_bytes());
        assert!(b[28..].iter().all(|x| *x == 0));
    }

    #[test]
    fn launch_plans_cover_each_stage_without_gaps() {
        for req in all_requests() {
            let plan = native_launch_plan(&req, u32::MAX).unwrap();
            let out_len = req.output_len().unwrap();
            let stages: Vec<(u32, u64)> = if req.op == NativeKernelOp::AtomicAdd {
                vec![(0, out_len), (1, req.n)]
            } else {
                vec![(0, req.n)]
            };
            for (phase, elems) in stages {
                let blocks: u64 = plan
                    .iter()
                    .filter(|d| d.phase == phase)
                    .map(|d| u64::from(d.blocks))
                    .sum();
                assert!(blocks * 256 >= elems);
                assert!((blocks - 1) * 256 < elems);
            }
            if matches!(
                req.op,
                NativeKernelOp::SubgroupSumU32 | NativeKernelOp::SubgroupSumF32
            ) {
                let blocks: u64 = plan.iter().map(|d| u64::from(d.blocks)).sum();
                assert_eq!(blocks, out_len);
            }
        }
    }

    #[test]
    fn launch_plans_split_by_the_block_limit_without_gaps() {
        let req = request(
            NativeKernelOp::AtomicAdd,
            NativeKernelRoute::Native,
            256 * 10,
            256 * 4,
        );
        let plan = native_launch_plan(&req, 3).unwrap();
        let phases: Vec<u32> = plan.iter().map(|d| d.phase).collect();
        assert_eq!(phases, [0, 0, 1, 1, 1, 1]);
        let bases: Vec<u64> = plan.iter().map(|d| d.base_group).collect();
        assert_eq!(bases, [0, 3, 0, 3, 6, 9]);
        assert!(plan.iter().all(|d| d.blocks <= 3));
        let total: u64 = plan.iter().map(|d| u64::from(d.blocks)).sum();
        assert_eq!(total, 4 + 10);
    }

    #[test]
    fn precheck_orders_lost_values_foreign_buffers_then_capability() {
        let ok = request(NativeKernelOp::F16Fma, NativeKernelRoute::Native, 4, 0);
        let inputs = [buf(8, DEVICE), buf(8, DEVICE), buf(8, DEVICE)];
        let refs: Vec<&BufferHandle> = inputs.iter().collect();
        let out = buf(8, DEVICE);
        type Args<'a> = (
            Result<(), ContractError>,
            &'a NativeKernelRequest,
            &'a BufferHandle,
            (i32, i32),
        );
        let run = |(lost, req, mark, cc): Args<'_>| {
            precheck_native_run(
                lost,
                req,
                &NativeOperands {
                    inputs: &refs,
                    output: &out,
                    marker: mark,
                },
                DEVICE,
                1 << 30,
                |f| level(cc, f),
            )
        };
        let bad = request(NativeKernelOp::F16Fma, NativeKernelRoute::Native, 0, 0);
        let own_mark = buf(4, DEVICE);
        let foreign_mark = buf(4, DEVICE + 1);
        let lost = Err(ContractError::DeviceLost { generation: 1 });
        assert!(matches!(
            run((lost, &bad, &foreign_mark, (7, 0))),
            Err(ContractError::DeviceLost { .. })
        ));
        assert!(matches!(
            run((Ok(()), &bad, &foreign_mark, (7, 0))),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            run((Ok(()), &ok, &foreign_mark, (7, 0))),
            Err(ContractError::DeviceMismatch)
        ));
        assert!(run((Ok(()), &ok, &own_mark, (7, 5))).is_ok());
        assert!(matches!(
            run((Ok(()), &ok, &own_mark, (7, 0))),
            Err(e) if e == unsupported(NativeKernelOp::F16Fma)
        ));
    }

    #[test]
    fn precheck_rejects_atomic_add_without_a_positive_m() {
        let op = NativeKernelOp::AtomicAdd;
        let inputs = [buf(64, DEVICE)];
        let refs: Vec<&BufferHandle> = inputs.iter().collect();
        let (out, mark) = (buf(64, DEVICE), buf(4, DEVICE));
        for m in [None, Some(0)] {
            let req = NativeKernelRequest {
                op,
                route: NativeKernelRoute::Native,
                n: 4,
                m,
            };
            let got = precheck_native_run(
                Ok(()),
                &req,
                &NativeOperands {
                    inputs: &refs,
                    output: &out,
                    marker: &mark,
                },
                DEVICE,
                1 << 30,
                |f| level((8, 6), f),
            );
            assert!(
                matches!(got, Err(ContractError::InvalidArgument(_))),
                "{m:?}"
            );
        }
    }

    #[test]
    fn precheck_follows_the_capability_table() {
        for op in OPS {
            let req = request(op, NativeKernelRoute::Native, 4, 4);
            let inputs: Vec<BufferHandle> =
                (0..op.input_count()).map(|_| buf(64, DEVICE)).collect();
            let refs: Vec<&BufferHandle> = inputs.iter().collect();
            let (out, mark) = (buf(64, DEVICE), buf(4, DEVICE));
            for cc in [(7, 0), (7, 5), (8, 6), (9, 0)] {
                let got = precheck_native_run(
                    Ok(()),
                    &req,
                    &NativeOperands {
                        inputs: &refs,
                        output: &out,
                        marker: &mark,
                    },
                    DEVICE,
                    1 << 30,
                    |f| level(cc, f),
                );
                let expect = level_runs(level(cc, op.feature()));
                assert_eq!(got.is_ok(), expect, "{op:?} {cc:?}");
                if let Err(e) = got {
                    assert_eq!(e, unsupported(op));
                }
            }
            assert!(level_runs(level((7, 5), op.feature())));
            assert!(!level_runs(level((7, 0), op.feature())));
            let g = request(op, NativeKernelRoute::GpuEmulated, 4, 4);
            for cc in [(7, 0), (7, 5), (8, 6), (9, 0)] {
                let got = precheck_native_run(
                    Ok(()),
                    &g,
                    &NativeOperands {
                        inputs: &refs,
                        output: &out,
                        marker: &mark,
                    },
                    DEVICE,
                    1 << 30,
                    |f| level(cc, f),
                );
                assert_eq!(got, Ok(()), "{op:?} {cc:?}");
            }
        }
    }

    #[test]
    fn cuda_source_declares_the_emulated_entries_without_shuffle_or_float_atomic_add() {
        const DECL: &str = "extern \"C\" __global__ void";
        for op in OPS {
            let name = kernel_entry(op, NativeKernelRoute::GpuEmulated).unwrap();
            let decl = format!("{DECL} {name}(");
            assert_eq!(NATIVE_KERNELS_CU.matches(&decl).count(), 1, "{name}");
            let start = NATIVE_KERNELS_CU.find(&decl).unwrap();
            let rest = &NATIVE_KERNELS_CU[start + decl.len()..];
            let body = &rest[..rest.find(DECL).unwrap_or(rest.len())];
            assert!(!body.contains("atomicAdd"), "{name}");
            assert!(!body.contains("__shfl"), "{name}");
        }
        assert_eq!(NATIVE_KERNELS_CU.matches(DECL).count(), 8);
        assert!(!NATIVE_KERNELS_CU.contains("#include"));
        assert!(NATIVE_KERNELS_CU.contains("0x47"));
        assert_eq!(NativeKernelRoute::GpuEmulated.marker(), 0x47);
    }

    #[test]
    fn cuda_source_declares_the_native_entries_without_headers() {
        let mut declared = Vec::new();
        for op in OPS {
            let name = kernel_entry(op, NativeKernelRoute::Native).unwrap();
            let decl = format!("extern \"C\" __global__ void {name}(");
            assert_eq!(NATIVE_KERNELS_CU.matches(&decl).count(), 1, "{name}");
            declared.push(name);
        }
        assert_eq!(declared.len(), 4);
        assert!(!NATIVE_KERNELS_CU.contains("#include"));
        assert!(NATIVE_KERNELS_CU.contains("0x4E"));
        assert!(NATIVE_KERNELS_CU.contains("#define FANDHE_NATIVE_BLOCK 256u"));
        assert_eq!(NATIVE_THREADS_PER_BLOCK, 256);
        assert_eq!(NativeKernelRoute::Native.marker(), 0x4E);
    }

    // FB-21
    /// G の 4 入口の本文に inline PTX と 16 ビットの浮動小数の字句が無いことを確かめる。
    #[test]
    fn cuda_source_emulated_entries_carry_no_inline_ptx_or_sixteen_bit_float_words() {
        const DECL: &str = "extern \"C\" __global__ void";
        for op in OPS {
            let name = kernel_entry(op, NativeKernelRoute::GpuEmulated).unwrap();
            let decl = format!("{DECL} {name}(");
            let start = NATIVE_KERNELS_CU.find(&decl).unwrap();
            let rest = &NATIVE_KERNELS_CU[start + decl.len()..];
            let body = &rest[..rest.find(DECL).unwrap_or(rest.len())];
            for word in ["asm", "cvt", "f16", "half"] {
                assert!(!body.contains(word), "{name} {word}");
            }
        }
    }

    // FB-21
    /// 最初の入口より前の補助の関数に inline PTX が無く、入口が 8 つのままであることを確かめる。
    #[test]
    fn cuda_source_helpers_before_the_first_entry_carry_no_inline_ptx() {
        const DECL: &str = "extern \"C\" __global__ void";
        let first = NATIVE_KERNELS_CU
            .find(DECL)
            .expect("the source declares entries");
        assert!(!NATIVE_KERNELS_CU[..first].contains("asm"));
        assert_eq!(NATIVE_KERNELS_CU.matches(DECL).count(), 8);
    }

    /// `native_kernels.cu` の `fandhe_native_bits16_to_f32` と同じ手順の Rust の写し。
    fn emu_bits16_to_f32(h: u16) -> u32 {
        let sign = ((h as u32) & 0x8000) << 16;
        let ex = ((h as u32) >> 10) & 0x1F;
        let mut man = (h as u32) & 0x3FF;
        if ex == 31 {
            let mut out = sign | 0x7F80_0000 | (man << 13);
            if man != 0 {
                out |= 0x0040_0000;
            }
            out
        } else if ex != 0 {
            sign | ((ex + 112) << 23) | (man << 13)
        } else if man == 0 {
            sign
        } else {
            let mut e = 113u32;
            while man & 0x400 == 0 {
                man <<= 1;
                e -= 1;
            }
            man &= 0x3FF;
            sign | (e << 23) | (man << 13)
        }
    }

    /// `native_kernels.cu` の `fandhe_native_f32_to_bits16` と同じ手順の Rust の写し。
    fn emu_f32_to_bits16(f: u32) -> u16 {
        let x = f;
        let sign = (x >> 16) & 0x8000;
        let ex = (x >> 23) & 0xFF;
        let man = x & 0x7F_FFFF;
        let e = ex as i32 - 112;
        let mut r;
        if ex == 255 {
            r = 0x7C00;
            if man != 0 {
                r |= 0x200 | (man >> 13);
            }
        } else if e >= 31 {
            r = 0x7C00;
        } else if e <= 0 {
            if e < -10 {
                r = 0;
            } else {
                let m = man | 0x80_0000;
                let shift = (14 - e) as u32;
                r = m >> shift;
                let rem = m & ((1u32 << shift) - 1);
                let mid = 1u32 << (shift - 1);
                if rem > mid || (rem == mid && r & 1 != 0) {
                    r += 1;
                }
            }
        } else {
            r = ((e as u32) << 10) | (man >> 13);
            let rem = man & 0x1FFF;
            if rem > 0x1000 || (rem == 0x1000 && r & 1 != 0) {
                r += 1;
            }
        }
        (sign | r) as u16
    }

    /// 非負の有限な f16 のビット（0 以上 0x7BFF 以下）の値を f64 で返す（f64 では正確）。
    pub(super) fn half_value(bits: u16) -> f64 {
        let ex = (bits >> 10) as i32;
        let man = (bits & 0x3FF) as f64;
        if ex == 0 {
            man * 2f64.powi(-24)
        } else {
            (1.0 + man / 1024.0) * 2f64.powi(ex - 15)
        }
    }

    /// 厳密な値の比べで f32 を f16 のビットへ丸める参照（最近の値・中間は偶数・65520 以上は無限大）。
    pub(super) fn reference_f32_to_bits16(f: u32) -> u16 {
        let sign = ((f >> 16) & 0x8000) as u16;
        let v = f32::from_bits(f);
        if v.is_nan() {
            return sign | 0x7E00 | (((f & 0x7F_FFFF) >> 13) as u16);
        }
        let a = (v.abs()) as f64;
        if a >= 65520.0 {
            return sign | 0x7C00;
        }
        // half_value は単調増加なので、a 以下で最大のビットを二分探索で求め、上の隣と比べる。
        let (mut lo, mut hi) = (0u16, 0x7BFFu16);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if half_value(mid) <= a {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let best = if lo == 0x7BFF {
            lo
        } else {
            let (d_lo, d_hi) = (a - half_value(lo), half_value(lo + 1) - a);
            if d_lo < d_hi || (d_lo == d_hi && lo & 1 == 0) {
                lo
            } else {
                lo + 1
            }
        };
        sign | best
    }

    // FB-21
    /// 補助の関数の f16 から f32 への変換が、全 65536 通りで厳密な値と一致する（非正規化数・符号付きゼロ・無限大・NaN を含む）。
    #[test]
    fn emulated_f16_to_f32_matches_the_exact_value_for_every_bit_pattern() {
        for h in 0..=u16::MAX {
            let got = emu_bits16_to_f32(h);
            let ex = (h >> 10) & 0x1F;
            let man = h & 0x3FF;
            let neg = h & 0x8000 != 0;
            if ex == 31 && man != 0 {
                let v = f32::from_bits(got);
                assert!(v.is_nan(), "{h:#06x}");
                assert_eq!(got >> 31 != 0, neg, "{h:#06x}");
            } else if ex == 31 {
                let expect = if neg {
                    f32::NEG_INFINITY
                } else {
                    f32::INFINITY
                };
                assert_eq!(got, expect.to_bits(), "{h:#06x}");
            } else {
                let mag = half_value(h & 0x7FFF);
                let expect = if neg { -mag } else { mag } as f32;
                assert_eq!(got, expect.to_bits(), "{h:#06x}");
            }
        }
    }

    // FB-21
    /// 補助の関数の f32 から f16 への丸めが、境界の入力と乱数の入力で厳密な参照と一致する。
    #[test]
    fn emulated_f32_to_f16_matches_the_exact_rounding_on_boundaries_and_samples() {
        let mut inputs: Vec<u32> = Vec::new();
        let mut push_around = |v: f64| {
            let b = (v as f32).to_bits();
            for d in [b.wrapping_sub(1), b, b + 1] {
                inputs.push(d);
                inputs.push(d | 0x8000_0000);
            }
        };
        // 各 f16 の値と、隣の値との中間点（偶数への丸めの境界・桁上がり・非正規化数への移り目）。
        for bits in 0..0x7BFFu16 {
            let lo = half_value(bits);
            let hi = half_value(bits + 1);
            push_around(lo);
            push_around((lo + hi) / 2.0);
        }
        push_around(half_value(0x7BFF));
        // オーバーフロー・アンダーフローの境界。
        for v in [
            65504.0,
            65519.0,
            65520.0,
            65536.0,
            2f64.powi(-25),
            2f64.powi(-24),
            1e-30,
        ] {
            push_around(v);
        }
        for special in [
            0u32,
            0x8000_0000,
            0x7F80_0000,
            0xFF80_0000,
            0x7FC0_0000,
            0xFFC0_0000,
            0x7F80_0001,
            0x7FFF_FFFF,
            1,
            0x007F_FFFF,
        ] {
            inputs.push(special);
        }
        let mut s = 0x1234_5678_u32;
        for _ in 0..3000 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            // 指数を f16 の範囲の近くに寄せる。
            let exp = 100 + ((s >> 3) % 40);
            inputs.push((s & 0x8000_0000) | (exp << 23) | (s.rotate_left(11) & 0x7F_FFFF));
        }
        for f in inputs {
            let got = emu_f32_to_bits16(f);
            let expect = reference_f32_to_bits16(f);
            assert_eq!(got, expect, "{f:#010x}");
        }
    }
}

#[cfg(all(test, feature = "native-blocking-wait"))]
mod native_kernel_device_tests {
    use super::*;
    use fandhe_silicon_core::native_kernel::{
        NativeKernelOp, NativeKernelOps, NativeKernelRequest, NativeKernelRoute,
    };
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(60);
    const SENTINEL: u8 = 0xA5;
    const OPS: [NativeKernelOp; 4] = [
        NativeKernelOp::F16Fma,
        NativeKernelOp::SubgroupSumU32,
        NativeKernelOp::SubgroupSumF32,
        NativeKernelOp::AtomicAdd,
    ];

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn filled(d: &CudaDevice, bytes: u64, byte: u8) -> BufferHandle {
        let h = d
            .allocate(
                bytes,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("allocate");
        d.upload(&h, 0, &vec![byte; bytes as usize])
            .expect("upload");
        h
    }

    fn request(op: NativeKernelOp, n: u64, m: u64) -> NativeKernelRequest {
        NativeKernelRequest {
            op,
            route: NativeKernelRoute::Native,
            n,
            m: (op == NativeKernelOp::AtomicAdd).then_some(m),
        }
    }

    fn elem(op: NativeKernelOp) -> u64 {
        if op == NativeKernelOp::F16Fma { 2 } else { 4 }
    }

    /// 入力を 0 で、出力を番兵で、印を 0 で埋めて `run` を呼ぶ。バッファは終わりに解放する。
    fn call(
        d: &CudaDevice,
        req: &NativeKernelRequest,
    ) -> (Result<(), ContractError>, Vec<u8>, Vec<u8>) {
        let inputs: Vec<BufferHandle> = (0..req.op.input_count())
            .map(|_| filled(d, req.n * elem(req.op), 0))
            .collect();
        let refs: Vec<&BufferHandle> = inputs.iter().collect();
        let out_bytes = req.output_len().expect("length") * elem(req.op);
        let out = filled(d, out_bytes, SENTINEL);
        let marker = filled(d, 4, 0);
        let result = NativeKernelOps::run(d, req, &refs, &out, &marker);
        let out_read = d.download_blocking(&out, 0, out_bytes).expect("output");
        let marker_read = d.download_blocking(&marker, 0, 4).expect("marker");
        for h in inputs.into_iter().chain([out, marker]) {
            d.free(h);
        }
        (result, out_read, marker_read)
    }

    fn emulated(op: NativeKernelOp, n: u64, m: u64) -> NativeKernelRequest {
        NativeKernelRequest {
            route: NativeKernelRoute::GpuEmulated,
            ..request(op, n, m)
        }
    }

    /// G の 4 操作を境界の長さで流し、出力の範囲が番兵から変わり、印が `0x47` になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn emulated_route_changes_the_output_range_and_writes_the_marker() {
        within(|| {
            let d = device();
            for op in OPS {
                for n in [1_u64, 256, 257] {
                    let req = emulated(op, n, 5);
                    let (result, out, marker) = call(&d, &req);
                    result.unwrap_or_else(|e| panic!("{op:?} n={n}: {e:?}"));
                    assert!(out.iter().all(|b| *b != SENTINEL), "{op:?} n={n}");
                    assert_eq!(marker, 0x47_u32.to_le_bytes(), "{op:?} n={n}");
                }
            }
        });
    }

    /// N の 4 操作を境界の長さで流し、出力の範囲が番兵から変わり、印が `0x4E` になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn native_route_changes_the_output_range_and_writes_the_marker() {
        within(|| {
            let d = device();
            for op in OPS {
                for n in [1_u64, 256, 257] {
                    let req = request(op, n, 5);
                    let (result, out, marker) = call(&d, &req);
                    result.unwrap_or_else(|e| panic!("{op:?} n={n}: {e:?}"));
                    assert!(out.iter().all(|b| *b != SENTINEL), "{op:?} n={n}");
                    assert_eq!(marker, 0x4E_u32.to_le_bytes(), "{op:?} n={n}");
                }
            }
        });
    }

    /// 0 以上 2047 以下の整数を f16 のビットへ写す（整数は正確に表せる）。
    fn f16_bits(v: u32) -> u16 {
        assert!(v < 2048);
        if v == 0 {
            return 0;
        }
        let e = 31 - v.leading_zeros();
        let frac = (v - (1 << e)) << (10 - e);
        (((e + 15) << 10) | frac) as u16
    }

    /// 小さな整数だけの入力で、出力の値を CPU の参照と比べる。整数なので、和の順や丸めの違いは出ない。
    fn run_values(
        d: &CudaDevice,
        route: NativeKernelRoute,
        op: NativeKernelOp,
        n: u64,
        m: u64,
    ) -> Vec<u8> {
        let req = NativeKernelRequest {
            route,
            ..request(op, n, m)
        };
        let count = n as usize;
        let columns: Vec<Vec<u8>> = (0..op.input_count())
            .map(|col| {
                (0..count)
                    .flat_map(|i| {
                        let v = ((i * 7 + col * 3) % 9) as u32;
                        match op {
                            NativeKernelOp::F16Fma => f16_bits(v).to_le_bytes().to_vec(),
                            NativeKernelOp::SubgroupSumU32 => v.to_le_bytes().to_vec(),
                            _ => (v as f32).to_le_bytes().to_vec(),
                        }
                    })
                    .collect()
            })
            .collect();
        let inputs: Vec<BufferHandle> = columns
            .iter()
            .map(|bytes| {
                let h = filled(d, bytes.len() as u64, 0);
                d.upload(&h, 0, bytes).expect("upload");
                h
            })
            .collect();
        let refs: Vec<&BufferHandle> = inputs.iter().collect();
        let out_bytes = req.output_len().expect("length") * elem(op);
        let out = filled(d, out_bytes, SENTINEL);
        let marker = filled(d, 4, 0);
        NativeKernelOps::run(d, &req, &refs, &out, &marker)
            .unwrap_or_else(|e| panic!("{op:?} n={n}: {e:?}"));
        let read = d.download_blocking(&out, 0, out_bytes).expect("output");
        for h in inputs.into_iter().chain([out, marker]) {
            d.free(h);
        }
        read
    }

    /// 入力の `i` 番目の整数（`run_values` と同じ式）。
    fn input_value(i: u64, col: u64) -> u32 {
        ((i * 7 + col * 3) % 9) as u32
    }

    /// G と N の出力の値を CPU の参照と比べる。n は 1・256・257 と複数の block にまたがる長さ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn both_routes_match_the_cpu_reference_values() {
        within(|| {
            let d = device();
            for route in [NativeKernelRoute::GpuEmulated, NativeKernelRoute::Native] {
                for n in [1_u64, 256, 257, 1000] {
                    let blocks = n.div_ceil(256);
                    let out = run_values(&d, route, NativeKernelOp::F16Fma, n, 0);
                    for i in 0..n {
                        let expect =
                            f16_bits(input_value(i, 0) * input_value(i, 1) + input_value(i, 2));
                        let at = i as usize * 2;
                        let got = u16::from_le_bytes([out[at], out[at + 1]]);
                        assert_eq!(got, expect, "{route:?} f16 n={n} i={i}");
                    }
                    let out = run_values(&d, route, NativeKernelOp::SubgroupSumU32, n, 0);
                    for b in 0..blocks {
                        let expect: u32 = (b * 256..((b + 1) * 256).min(n))
                            .map(|i| input_value(i, 0))
                            .sum();
                        let at = b as usize * 4;
                        let got = u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
                        assert_eq!(got, expect, "{route:?} sum_u32 n={n} block={b}");
                    }
                    let out = run_values(&d, route, NativeKernelOp::SubgroupSumF32, n, 0);
                    for b in 0..blocks {
                        let expect: u32 = (b * 256..((b + 1) * 256).min(n))
                            .map(|i| input_value(i, 0))
                            .sum();
                        let at = b as usize * 4;
                        let got = f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
                        assert_eq!(got, expect as f32, "{route:?} sum_f32 n={n} block={b}");
                    }
                    for m in [1_u64, 5] {
                        let out = run_values(&d, route, NativeKernelOp::AtomicAdd, n, m);
                        for j in 0..m {
                            let expect: u32 = (0..n)
                                .filter(|i| i % m == j)
                                .map(|i| input_value(i, 0))
                                .sum();
                            let at = j as usize * 4;
                            let got = f32::from_le_bytes(out[at..at + 4].try_into().unwrap());
                            assert_eq!(got, expect as f32, "{route:?} atomic n={n} m={m} j={j}");
                        }
                    }
                }
            }
        });
    }

    /// 3 つの列を G の `f16_fma` へ渡し、出力の f16 のビットの列を返す。
    fn run_f16_emulated(d: &CudaDevice, cols: [&[u16]; 3]) -> Vec<u16> {
        let n = cols[0].len() as u64;
        let req = emulated(NativeKernelOp::F16Fma, n, 0);
        let inputs: Vec<BufferHandle> = cols
            .iter()
            .map(|c| {
                let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_le_bytes()).collect();
                let h = filled(d, bytes.len() as u64, 0);
                d.upload(&h, 0, &bytes).expect("upload");
                h
            })
            .collect();
        let refs: Vec<&BufferHandle> = inputs.iter().collect();
        let out = filled(d, n * 2, SENTINEL);
        let marker = filled(d, 4, 0);
        NativeKernelOps::run(d, &req, &refs, &out, &marker).expect("run");
        let read = d.download_blocking(&out, 0, n * 2).expect("output");
        for h in inputs.into_iter().chain([out, marker]) {
            d.free(h);
        }
        read.as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect()
    }

    /// f16 のビットの値を符号つきの f32 で返す（有限の値だけ。f16 は f32 で正確に表せる）。
    fn signed_half(bits: u16) -> f32 {
        let mag = super::native_kernel_tests::half_value(bits & 0x7FFF) as f32;
        if bits & 0x8000 != 0 { -mag } else { mag }
    }

    /// G の `f16_fma` が使う実際の補助関数を、全 65536 通りの入力と境界の積和で厳密な参照と比べる。
    /// 積は f32 で正確なので、`mul_add` の結果は device の `fmaf` と同じになり、違いは変換だけに出る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn emulated_f16_fma_matches_the_exact_reference_on_boundaries() {
        within(|| {
            let d = device();
            let finite = |h: u16| (h >> 10) & 0x1F != 0x1F;
            let mut a: Vec<u16> = (0..=u16::MAX).collect();
            let mut b: Vec<u16> = vec![0x3C00; a.len()];
            let mut c: Vec<u16> = vec![0; a.len()];
            // 中間点・桁上がり・非正規化数・オーバーフローを突く積と和の入力。
            let edges: [u16; 14] = [
                0x0000, 0x8000, 0x0001, 0x03FF, 0x0400, 0x3C00, 0x3C01, 0x3BFF, 0x7BFF, 0xFBFF,
                0x0200, 0x4000, 0x5640, 0x7800,
            ];
            for &x in &edges {
                for &y in &edges {
                    for &z in &edges {
                        a.push(x);
                        b.push(y);
                        c.push(z);
                    }
                }
            }
            let mut s = 0x2468_ace1_u32;
            for _ in 0..20000 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                a.push((s >> 16) as u16);
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                b.push((s >> 16) as u16);
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                c.push((s >> 16) as u16);
            }
            let out = run_f16_emulated(&d, [&a, &b, &c]);
            for i in 0..a.len() {
                if !(finite(a[i]) && finite(b[i]) && finite(c[i])) {
                    // 全通りの部分（b が 1・c が 0）の無限大と NaN だけを確かめる。
                    if !finite(a[i]) && b[i] == 0x3C00 && c[i] == 0 {
                        if a[i] & 0x3FF == 0 {
                            assert_eq!(out[i], a[i], "inf {:#06x}", a[i]);
                        } else {
                            let nan = out[i] & 0x7C00 == 0x7C00 && out[i] & 0x3FF != 0;
                            assert!(nan, "nan {:#06x}", a[i]);
                        }
                    }
                    continue;
                }
                let v = signed_half(a[i]).mul_add(signed_half(b[i]), signed_half(c[i]));
                let expect = super::native_kernel_tests::reference_f32_to_bits16(v.to_bits());
                assert_eq!(
                    out[i], expect,
                    "i={i} a={:#06x} b={:#06x} c={:#06x}",
                    a[i], b[i], c[i]
                );
            }
        });
    }

    /// 能力の段階が S2 未満なら `Unsupported` で、出力と印は元のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn native_route_below_the_capability_level_leaves_the_buffers_unchanged() {
        within(|| {
            let mut d = device();
            d.capabilities.compute_capability = (7, 0);
            d.probe = None;
            for op in OPS {
                let req = request(op, 257, 5);
                let (result, out, marker) = call(&d, &req);
                assert_eq!(
                    result,
                    Err(ContractError::Unsupported {
                        op: op.name(),
                        backend: BackendKind::Cuda,
                    }),
                    "{op:?}"
                );
                assert!(out.iter().all(|b| *b == SENTINEL), "{op:?}");
                assert_eq!(marker, [0; 4], "{op:?}");
            }
        });
    }
}

/// N・G の 8 入口の CUDA C を製品の NVRTC の経路で PTX にし、入口ごとの検索の件数を期待に照らす試験（TASK-956）。
/// GPU には何も投入しない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "test-support"))]
mod native_ptx_search_device_tests {
    use super::native_run::{NATIVE_KERNELS_CU, kernel_entry};
    use super::*;
    use crate::cuda_native_ptx_search_tests::{NATIVE_PTX_ENTRIES, check_ptx, result_lines};
    use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRoute};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(60);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 対応表の入口名が `kernel_entry` の 8 つの値と過不足なく一致する。
    #[test]
    fn the_entry_table_matches_the_kernel_entry_names() {
        for e in &NATIVE_PTX_ENTRIES {
            assert_eq!(kernel_entry(e.op, e.route), Some(e.name), "{}", e.name);
        }
        let mut from_fn = Vec::new();
        for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
            for op in [
                NativeKernelOp::F16Fma,
                NativeKernelOp::SubgroupSumU32,
                NativeKernelOp::SubgroupSumF32,
                NativeKernelOp::AtomicAdd,
            ] {
                from_fn.push(kernel_entry(op, route).expect("entry name"));
            }
        }
        let mut from_table: Vec<&str> = NATIVE_PTX_ENTRIES.iter().map(|e| e.name).collect();
        from_fn.sort_unstable();
        from_table.sort_unstable();
        assert_eq!(from_fn.len(), 8);
        assert_eq!(from_fn, from_table);
    }

    // FB-21
    /// NVRTC が出した PTX の 8 入口が期待の件数に当たる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn nvrtc_ptx_of_the_eight_entries_meets_the_expected_counts() {
        within(|| {
            let d = device();
            let ptx = match compile_cuda_c(NATIVE_KERNELS_CU, d.compute_capability) {
                Ok(ptx) => ptx,
                Err(ContractError::Unsupported { .. }) => {
                    panic!("NVRTC library is not available")
                }
                Err(e) => panic!("NVRTC failed: {e:?}"),
            };
            let text = ptx_text(&ptx).expect("PTX text");
            let checks = check_ptx(&text);
            let lines = result_lines(&text, &checks);
            for line in &lines {
                println!("{line}");
            }
            assert_eq!(checks.len(), 8);
            for (check, line) in checks.iter().zip(lines.iter().skip(1)) {
                assert!(check.is_ok(), "{line}");
            }
        });
    }
}

#[cfg(test)]
mod dispatch_check_tests {
    use super::*;

    /// 試験の上限。x は 2^31 - 1、y・z は 65,535。
    const MAX: [u32; 3] = [2_147_483_647, 65_535, 65_535];

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    // COMP-86
    /// 各軸が上限ちょうどまでの `dispatch_dims` は通る。
    #[test]
    fn dispatch_dims_pass_up_to_the_limit_on_each_axis() {
        for dims in [
            [1, 1, 1],
            [2_147_483_647, 1, 1],
            [1, 65_535, 1],
            [1, 1, 65_535],
            [2_147_483_647, 65_535, 65_535],
        ] {
            assert_eq!(check_dispatch_dims(dims, MAX), Ok(()), "{dims:?}");
        }
        assert_eq!(check_dispatch_dims([u32::MAX; 3], [u32::MAX; 3]), Ok(()));
    }

    // COMP-82
    /// どれかの軸が 0 なら、上限を超える軸があっても 0 の文を返す。
    #[test]
    fn dispatch_dims_reject_a_zero_on_any_axis_before_the_limit() {
        for dims in [
            [0, 1, 1],
            [1, 0, 1],
            [1, 1, 0],
            [0, 0, 0],
            [0, 65_536, 1],
            [2_147_483_648, 1, 0],
        ] {
            assert_invalid(
                check_dispatch_dims(dims, MAX),
                "dispatch_dims contains zero",
            );
        }
    }

    // COMP-86
    /// どれかの軸が上限を 1 でも超えれば、上限の文を返す。
    #[test]
    fn dispatch_dims_reject_one_more_than_the_limit_on_each_axis() {
        for (dims, max) in [
            ([2_147_483_648, 1, 1], MAX),
            ([1, 65_536, 1], MAX),
            ([1, 1, 65_536], MAX),
            ([u32::MAX, u32::MAX, u32::MAX], MAX),
            ([5, 1, 1], [4, 4, 4]),
        ] {
            assert_invalid(
                check_dispatch_dims(dims, max),
                "dispatch_dims exceeds the limit",
            );
        }
    }
}

#[cfg(test)]
mod dispatch_extent_tests {
    use super::*;

    fn bound(slot: u32, offset: u64, buffer_len: u64) -> DispatchBufferArg {
        DispatchBufferArg {
            slot,
            buffer: RecordedBuffer {
                buffer_id: 1,
                generation: 1,
            },
            offset,
            buffer_len,
        }
    }

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    // BIND-150
    /// 上限は compute capability と driver の版の両方が下限以上のときだけ大きい値になる。
    #[test]
    fn the_constant_limit_follows_the_capability_and_the_driver() {
        for (capability, driver) in [((7, 0), 12010), ((7, 0), 13000), ((12, 1), 13000)] {
            assert_eq!(max_immediate_size(capability, driver), 32_764);
        }
        for (capability, driver) in [
            ((7, 0), 12009),
            ((6, 9), 13000),
            ((12, 1), 12000),
            ((-1, 0), 13000),
            ((7, 0), 0),
        ] {
            assert_eq!(max_immediate_size(capability, driver), 4_096);
        }
    }

    // BIND-28
    // COMP-88
    /// 長さちょうどまでの `offset` は通り、1 でも超えれば最初に超えた束縛の slot を含む文で拒む。
    #[test]
    fn an_offset_up_to_the_buffer_length_passes_and_one_more_is_rejected_with_its_slot() {
        for offset in [0, 63, 64] {
            assert_eq!(
                check_dispatch_extents(&[bound(3, offset, 64)], &[], 4_096),
                Ok(())
            );
        }
        for offset in [65, u64::MAX] {
            assert_invalid(
                check_dispatch_extents(&[bound(3, offset, 64)], &[], 4_096),
                "dispatch_ex: binding slot 3 offset exceeds the buffer length",
            );
        }
        assert_invalid(
            check_dispatch_extents(&[bound(1, 64, 64), bound(5, 65, 64)], &[], 4_096),
            "dispatch_ex: binding slot 5 offset exceeds the buffer length",
        );
        assert_eq!(
            check_dispatch_extents(&[bound(0, u64::MAX, u64::MAX)], &[], 4_096),
            Ok(())
        );
    }

    // BIND-150
    /// 合計が上限ちょうどまでは通り、1 バイトでも超えれば合計と上限を含む文で拒む。
    #[test]
    fn constants_pass_up_to_the_limit_in_total_and_one_more_byte_is_rejected() {
        for limit in [32_764_u64, 4_096] {
            for lens in [
                vec![],
                vec![limit],
                vec![limit - 1, 1],
                vec![limit / 2, limit - limit / 2],
            ] {
                assert_eq!(
                    check_dispatch_extents(&[], &lens, limit),
                    Ok(()),
                    "{lens:?}"
                );
            }
            let expected = format!(
                "dispatch_ex: constants total {} bytes exceeds the limit of {limit} bytes",
                limit + 1
            );
            for lens in [vec![limit + 1], vec![limit, 1], vec![limit - 1, 2]] {
                assert_invalid(check_dispatch_extents(&[], &lens, limit), &expected);
            }
        }
        assert_invalid(
            check_dispatch_extents(&[], &[u64::MAX, 1], 32_764),
            "dispatch_ex: constants total overflows",
        );
    }

    /// `offset` の超過と合計の超過が重なるときは、`offset` の文を返す。
    #[test]
    fn the_offset_is_checked_before_the_constant_total() {
        assert_invalid(
            check_dispatch_extents(&[bound(2, 65, 64)], &[4_097], 4_096),
            "dispatch_ex: binding slot 2 offset exceeds the buffer length",
        );
    }
}

/// dispatch の記録の時点の拒否の、CUDA の device に触る試験。拒んだ呼び出しが記録先の記録を変えないことを照らし、
/// 通った記録は投入して結果を読む。device の無い環境では流さない（TASK-806 のポインタ）。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod dispatch_check_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `COUNT` のパイプライン。配置は slot 0 だけ。
    fn count_pipeline(d: &CudaDevice) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source: COUNT,
                entry_point: "count",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("pipeline")
    }

    /// 0 で始まる 4 バイトの数え先。
    fn counter(d: &CudaDevice) -> BufferHandle {
        let h = d.allocate(4, usage()).expect("allocate");
        d.upload(&h, 0, &[0; 4]).expect("upload");
        h
    }

    fn read_count(d: &CudaDevice, h: &BufferHandle) -> u32 {
        let bytes = d.download_blocking(h, 0, 4).expect("download");
        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        assert_eq!(words.len(), 1);
        u32::from_ne_bytes(words[0])
    }

    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
        d.open
            .lock()
            .get(&encoder.__backend_id())
            .map_or(0, Vec::len)
    }

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    // COMP-77
    /// 内部 id 999,999 の偽造したパイプラインを渡す `dispatch` と `dispatch_ex` は `dispatch_ex: unknown pipeline` で、
    /// 記録先の前の記録を変えない。偽造したパイプラインは、0 を含む `dispatch_dims` より先に当たる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_reject_a_forged_pipeline_before_recording() {
        within(|| {
            let d = device();
            let p = count_pipeline(&d);
            assert_ne!(p.__backend_id(), 999_999);
            let forged = PipelineHandle::__backend_new(999_999, d.id);
            let out = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            assert_invalid(
                d.dispatch(&mut e, &forged, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                "dispatch_ex: unknown pipeline",
            );
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &forged,
                    &[Binding::new(0, &out, 0)],
                    &[],
                    [0, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                "dispatch_ex: unknown pipeline",
            );
            assert_eq!(records_of(&d, &e), 1);
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &out), 4);
        });
    }

    // COMP-78
    /// 別の device で作った、自 device のパイプラインと同じ内部 id のパイプラインを渡す `dispatch` と `dispatch_ex` は
    /// `DeviceMismatch` で、記録先の前の記録を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_reject_a_pipeline_of_another_device_with_the_same_id() {
        within(|| {
            let d = device();
            let other = device();
            let p = count_pipeline(&d);
            let q = count_pipeline(&other);
            assert_eq!(q.__backend_id(), p.__backend_id());
            assert_ne!(q.__backend_device_id(), p.__backend_device_id());
            let out = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            assert_eq!(
                d.dispatch(&mut e, &q, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                d.dispatch_ex(
                    &mut e,
                    &q,
                    &[Binding::new(0, &out, 0)],
                    &[],
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(records_of(&d, &e), 1);
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &out), 4);
        });
    }

    // COMP-89
    /// 作っていない記録先・投入した記録先と同じ id の値・別の device の記録先を渡す `dispatch` と `dispatch_ex` は
    /// `encoder is not open on this device` で、どの記録先にも記録しない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_reject_an_encoder_that_is_not_open() {
        within(|| {
            let d = device();
            let other = device();
            let p = count_pipeline(&d);
            let out = counter(&d);
            let mut done = d.create_encoder();
            let done_id = done.__backend_id();
            d.dispatch(&mut done, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            d.submit(done, &[]).expect("submit");
            let mut forged = CommandEncoder::__backend_new(u64::MAX, None);
            let mut stale = CommandEncoder::__backend_new(done_id, None);
            let mut foreign = other.create_encoder();
            for e in [&mut forged, &mut stale, &mut foreign] {
                assert_invalid(
                    d.dispatch(e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                    "encoder is not open on this device",
                );
                assert_invalid(
                    d.dispatch_ex(
                        e,
                        &p,
                        &[Binding::new(0, &out, 0)],
                        &[],
                        [4, 1, 1],
                        [1, 1, 1],
                        &[],
                    ),
                    "encoder is not open on this device",
                );
                assert_eq!(records_of(&d, e), 0);
            }
            assert_eq!(records_of(&other, &foreign), 0);
            assert_eq!(read_count(&d, &out), 4);
        });
    }

    // COMP-82
    /// どれかの軸が 0 の `dispatch_dims` を渡す `dispatch` と `dispatch_ex` は `dispatch_dims contains zero` で、
    /// 記録先の前の記録を変えない。未知のバッファは 0 より先に、0 は配置にあって渡されない slot より先に当たる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_reject_dispatch_dims_with_a_zero_before_recording() {
        within(|| {
            let d = device();
            let p = count_pipeline(&d);
            let out = counter(&d);
            let unknown =
                BufferHandle::__backend_new(d.current_generation(), 999_999, d.id, 4, usage());
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            for dims in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
                assert_invalid(
                    d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], dims),
                    "dispatch_dims contains zero",
                );
                assert_invalid(
                    d.dispatch_ex(
                        &mut e,
                        &p,
                        &[Binding::new(0, &out, 0)],
                        &[],
                        dims,
                        [1, 1, 1],
                        &[],
                    ),
                    "dispatch_dims contains zero",
                );
            }
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[Binding::new(0, &unknown, 0)],
                    &[],
                    [0, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                "dispatch_ex: unknown buffer handle",
            );
            assert_invalid(
                d.dispatch_ex(&mut e, &p, &[], &[], [0, 1, 1], [1, 1, 1], &[]),
                "dispatch_dims contains zero",
            );
            assert_eq!(records_of(&d, &e), 1);
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &out), 4);
        });
    }

    // COMP-86
    /// y・z が 65,535 の `dispatch_dims` は記録して起動し、y・z の 65,536 と、x が `limits().max_dispatch_dims` の x を
    /// 1 超える値は `dispatch_dims exceeds the limit` で記録しない。上限の超過は、配置にあって渡されない slot より先に当たる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_and_dispatch_ex_record_the_y_and_z_limit_and_reject_one_more() {
        within(|| {
            let d = device();
            assert_eq!(d.limits().max_dispatch_dims[1], 65_535);
            assert_eq!(d.limits().max_dispatch_dims[2], 65_535);
            let p = count_pipeline(&d);
            let y = counter(&d);
            let z = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &y, 0)], [1, 65_535, 1])
                .expect("dispatch");
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &z, 0)],
                &[],
                [1, 1, 65_535],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            let x = d.limits().max_dispatch_dims[0] + 1;
            for dims in [[x, 1, 1], [1, 65_536, 1], [1, 1, 65_536]] {
                assert_invalid(
                    d.dispatch(&mut e, &p, &[Binding::new(0, &y, 0)], dims),
                    "dispatch_dims exceeds the limit",
                );
                assert_invalid(
                    d.dispatch_ex(
                        &mut e,
                        &p,
                        &[Binding::new(0, &z, 0)],
                        &[],
                        dims,
                        [1, 1, 1],
                        &[],
                    ),
                    "dispatch_dims exceeds the limit",
                );
            }
            assert_invalid(
                d.dispatch_ex(&mut e, &p, &[], &[], [1, 65_536, 1], [1, 1, 1], &[]),
                "dispatch_dims exceeds the limit",
            );
            assert_eq!(records_of(&d, &e), 2);
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &y), 65_535);
            assert_eq!(read_count(&d, &z), 65_535);
        });
    }
}

/// dispatch に渡したバッファとパイプラインのハンドルの拒否の、CUDA の device に触る試験（TASK-456）。device の無い環境では流さない。
///
/// 別の device のハンドル・ロストの後のハンドル・表に無いバッファ・解放の後のバッファを `dispatch`・`dispatch_ex` に渡し、
/// 記録先の記録と、取り違えれば変わる数え先の値が変わらないことを照らす。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod dispatch_handle_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

    /// 1 回の dispatch が数え先に足す数（`DIMS` のスレッドの数）。
    const STEP: u32 = 4;

    /// どの dispatch にも渡す `dispatch_dims`。
    const DIMS: [u32; 3] = [STEP, 1, 1];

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// `COUNT` のパイプライン。配置は slot 0 だけ。
    fn count_pipeline(d: &CudaDevice) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source: COUNT,
                entry_point: "count",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("pipeline")
    }

    /// `value` で始まる 4 バイトの数え先。
    fn counter(d: &CudaDevice, value: u32) -> BufferHandle {
        let h = d.allocate(4, usage()).expect("allocate");
        d.upload(&h, 0, &value.to_ne_bytes()).expect("upload");
        h
    }

    fn read_count(d: &CudaDevice, h: &BufferHandle) -> u32 {
        let bytes = d.download_blocking(h, 0, 4).expect("download");
        u32::from_ne_bytes(bytes.try_into().expect("4 bytes"))
    }

    /// `h` と同じ世代・device・大きさ・用途で、識別子だけが `id` のハンドル。
    fn with_id(h: &BufferHandle, id: u64) -> BufferHandle {
        BufferHandle::__backend_new(
            h.__backend_generation(),
            id,
            h.__backend_device_id(),
            h.size(),
            h.usage(),
        )
    }

    /// 開いている記録先の記録の数。集合に無い記録先は `None`。
    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> Option<usize> {
        d.open.lock().get(&encoder.__backend_id()).map(Vec::len)
    }

    /// `out` を slot 0 に渡す同じ dispatch を、`dispatch` と `dispatch_ex` で 1 回ずつ呼んだ結果。
    fn dispatch_both(
        d: &CudaDevice,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        out: &BufferHandle,
    ) -> [Result<(), ContractError>; 2] {
        let bindings = [Binding::new(0, out, 0)];
        [
            d.dispatch(encoder, pipeline, &bindings, DIMS),
            d.dispatch_ex(encoder, pipeline, &bindings, &[], DIMS, [1, 1, 1], &[]),
        ]
    }

    /// バッファを `free` し、stream を同期してから同じ大きさと用途で確保し直す。確保し直したバッファは、
    /// 解放したバッファの実体（slot）を再利用の一覧から取り出したもので、識別子は違う。
    fn free_and_reuse(d: &CudaDevice, freed: BufferHandle, value: u32) -> BufferHandle {
        let id = freed.__backend_id();
        let slot = d.test_slot_of(&freed).expect("slot");
        d.free(freed);
        d.stream.synchronize().expect("synchronize");
        let reused = counter(d, value);
        assert_eq!(d.test_slot_of(&reused), Some(slot));
        assert_ne!(reused.__backend_id(), id);
        reused
    }

    // BIND-24
    /// 2 つの device の最初のバッファは識別子が同じで、最初のパイプラインも内部 id が同じ。別の device のバッファかパイプラインを渡す
    /// `dispatch` と `dispatch_ex` は `DeviceMismatch` で、記録先の前の記録を変えない。投入の後に増えるのは、通った dispatch の数え先だけ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn another_devices_handles_are_rejected_by_dispatch_and_the_same_ids_stay_intact() {
        within(|| {
            let d = device();
            let other = device();
            let own = counter(&d, 22);
            let foreign = counter(&other, 11);
            assert_eq!(foreign.__backend_id(), own.__backend_id());
            assert_ne!(foreign.__backend_device_id(), own.__backend_device_id());
            let own_pipeline = count_pipeline(&d);
            let foreign_pipeline = count_pipeline(&other);
            assert_eq!(foreign_pipeline.__backend_id(), own_pipeline.__backend_id());
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &own_pipeline, &[Binding::new(0, &own, 0)], DIMS)
                .expect("dispatch");
            for (pipeline, out) in [
                (&own_pipeline, &foreign),
                (&foreign_pipeline, &own),
                (&foreign_pipeline, &foreign),
            ] {
                assert_eq!(
                    dispatch_both(&d, &mut e, pipeline, out),
                    [
                        Err(ContractError::DeviceMismatch),
                        Err(ContractError::DeviceMismatch)
                    ]
                );
                assert_eq!(records_of(&d, &e), Some(1));
            }
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &own), 22 + STEP);
            assert_eq!(read_count(&other, &foreign), 11);
        });
    }

    // BIND-54
    /// 模擬のロストの後は、ロストの前に作ったハンドルを渡す `dispatch` と `dispatch_ex` が `DeviceLost` で、記録先の前の記録を変えない。
    /// 別の device のハンドルは `DeviceMismatch` より先に、解放したバッファのハンドルは表の照らしより先に、`DeviceLost` になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_after_a_loss_returns_device_lost_before_checking_the_handles() {
        within(|| {
            let d = device();
            let other = device();
            let own = counter(&d, 0);
            let foreign = counter(&other, 11);
            let own_pipeline = count_pipeline(&d);
            let foreign_pipeline = count_pipeline(&other);
            let freed = counter(&d, 0);
            let stale = with_id(&freed, freed.__backend_id());
            d.free(freed);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &own_pipeline, &[Binding::new(0, &own, 0)], DIMS)
                .expect("dispatch");

            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            let generation = d.generation();
            assert!(generation > own.__backend_generation());
            let lost = || Err(ContractError::DeviceLost { generation });
            for (pipeline, out) in [
                (&own_pipeline, &own),
                (&own_pipeline, &foreign),
                (&foreign_pipeline, &own),
                (&own_pipeline, &stale),
            ] {
                assert_eq!(dispatch_both(&d, &mut e, pipeline, out), [lost(), lost()]);
                assert_eq!(records_of(&d, &e), Some(1));
            }
            assert_eq!(read_count(&other, &foreign), 11);
        });
    }

    // BIND-25
    /// 払い出していない識別子のバッファと、`free` の前に写したハンドルを渡す `dispatch` と `dispatch_ex` は
    /// `dispatch_ex: unknown buffer handle` で、記録先の前の記録を変えない。解放した実体を再利用したバッファの値も変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn unknown_and_freed_buffers_are_rejected_by_dispatch_before_recording() {
        within(|| {
            let d = device();
            let p = count_pipeline(&d);
            let out = counter(&d, 0);
            let freed = counter(&d, 5);
            let stale = with_id(&freed, freed.__backend_id());
            let reused = free_and_reuse(&d, freed, 7);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], DIMS)
                .expect("dispatch");
            for unknown in [&with_id(&out, 0), &with_id(&out, u64::MAX), &stale] {
                for result in dispatch_both(&d, &mut e, &p, unknown) {
                    assert_eq!(
                        result,
                        Err(ContractError::InvalidArgument(
                            "dispatch_ex: unknown buffer handle".into()
                        ))
                    );
                }
                assert_eq!(records_of(&d, &e), Some(1));
            }
            d.submit(e, &[]).expect("submit");
            assert_eq!(read_count(&d, &out), STEP);
            assert_eq!(read_count(&d, &reused), 7);
        });
    }

    // BIND-25
    /// dispatch を記録した後に束縛したバッファを `free` し、解放した実体を別のバッファが再利用してから投入すると、`submit` は
    /// slot を含む `InvalidArgument` で、同じ記録先の前の dispatch も積まず、投入の数も進まない。再利用したバッファの値は変わらず、
    /// そのバッファを束縛し直した dispatch は通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn submit_rejects_a_bound_buffer_freed_and_reused_after_recording() {
        within(|| {
            let d = device();
            let p = count_pipeline(&d);
            let kept = counter(&d, 5);
            let freed = counter(&d, 0);
            let mut e = d.create_encoder();
            for out in [&kept, &freed] {
                d.dispatch(&mut e, &p, &[Binding::new(0, out, 0)], DIMS)
                    .expect("dispatch");
            }
            let reused = free_and_reuse(&d, freed, 7);
            let submitted = d.test_submitted_count();
            assert_eq!(
                d.submit(e, &[]).map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "a bound buffer was freed before submit (binding slot 0)".into()
                ))
            );
            assert_eq!(d.test_submitted_count(), submitted);
            assert_eq!(read_count(&d, &kept), 5);
            assert_eq!(read_count(&d, &reused), 7);

            let mut again = d.create_encoder();
            d.dispatch(&mut again, &p, &[Binding::new(0, &reused, 0)], DIMS)
                .expect("dispatch");
            d.submit(again, &[]).expect("submit");
            assert_eq!(read_count(&d, &reused), 7 + STEP);
            assert_eq!(read_count(&d, &kept), 5);
        });
    }
}

/// dispatch の slot・`offset`・定数の合計の上限の、CUDA の device に触る試験。拒んだ呼び出しが記録先の記録を変えないことを照らし、
/// 通った記録は投入して結果を読む。device の無い環境では流さない（TASK-454）。
#[cfg(all(test, feature = "native-blocking-wait"))]
mod dispatch_extent_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// `out[i] = inp[i] * k + bias` を n 要素で書く。引数の順は slot 0〜4。
    const SCALE: &str = "extern \"C\" __global__ void scale(float* out, const float* inp, float k, float bias, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { out[i] = inp[i] * k + bias; } }";

    /// 2 つのポインタのアドレスを整数にしてから差を書く。ポインタの先は読まない。
    const DIFF: &str = "extern \"C\" __global__ void diff(unsigned long long* out, const char* a, const char* b) { out[0] = (unsigned long long)b - (unsigned long long)a; }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn pipeline(d: &CudaDevice, source: &str, entry: &str, slots: Vec<u32>) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source,
                entry_point: entry,
            },
            &BindingLayout::new(slots),
        )
        .expect("pipeline")
    }

    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
        d.open
            .lock()
            .get(&encoder.__backend_id())
            .map_or(0, Vec::len)
    }

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    /// 長さ `len` の、0 で埋めた確保。
    fn zeroed(d: &CudaDevice, len: u64) -> BufferHandle {
        let h = d.allocate(len, usage()).expect("allocate");
        d.upload(&h, 0, &vec![0_u8; len as usize]).expect("upload");
        h
    }

    fn floats(d: &CudaDevice, values: &[f32]) -> BufferHandle {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let h = d.allocate(bytes.len() as u64, usage()).expect("allocate");
        d.upload(&h, 0, &bytes).expect("upload");
        h
    }

    fn read_words(d: &CudaDevice, h: &BufferHandle) -> Vec<u32> {
        let bytes = d.download_blocking(h, 0, h.size()).expect("download");
        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        words.iter().map(|w| u32::from_ne_bytes(*w)).collect()
    }

    /// 定数 1 件の構造体を値で受けるカーネルのソースの先頭。`words` 語の構造体 `Blob`。
    fn blob(words: u64) -> String {
        format!("struct Blob {{ unsigned int w[{words}]; }};")
    }

    // BIND-3
    /// 配置の `slots` の並びと渡す順に関わらず、実引数は slot の昇順に並ぶ。配置に無い slot と同じ slot の 2 回の束縛は
    /// slot を含む `InvalidArgument` で、記録先の記録を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn slots_select_the_arguments_and_unknown_or_repeated_slots_are_rejected() {
        within(|| {
            let d = device();
            let p = pipeline(&d, SCALE, "scale", vec![4, 1, 3, 0, 2]);
            let host_in = [1.0_f32, 2.0, 3.0, 4.0];
            let inp = floats(&d, &host_in);
            let out = floats(&d, &[0.0; 4]);
            let k = 3.0_f32.to_ne_bytes();
            let bias = 1.0_f32.to_ne_bytes();
            let n = 4_u32.to_ne_bytes();
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(1, &inp, 0), Binding::new(0, &out, 0)],
                &[
                    ConstantBinding::new(4, &n),
                    ConstantBinding::new(2, &k),
                    ConstantBinding::new(3, &bias),
                ],
                [1, 1, 1],
                [4, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            let consts = [
                ConstantBinding::new(2, &k),
                ConstantBinding::new(3, &bias),
                ConstantBinding::new(4, &n),
            ];
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[
                        Binding::new(0, &out, 0),
                        Binding::new(1, &inp, 0),
                        Binding::new(9, &inp, 0),
                    ],
                    &consts,
                    [1, 1, 1],
                    [4, 1, 1],
                    &[],
                ),
                "dispatch_ex: slot 9 is not in the binding layout",
            );
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[
                        Binding::new(0, &out, 0),
                        Binding::new(0, &out, 0),
                        Binding::new(1, &inp, 0),
                    ],
                    &consts,
                    [1, 1, 1],
                    [4, 1, 1],
                    &[],
                ),
                "dispatch_ex: duplicate slot in dispatch: 0",
            );
            assert_eq!(records_of(&d, &e), 1);
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait_blocking");
            let got: Vec<u32> = read_words(&d, &out);
            let want: Vec<u32> = host_in.iter().map(|v| (v * 3.0 + 1.0).to_bits()).collect();
            assert_eq!(got, want);
        });
    }

    // BIND-28
    // COMP-88
    /// 確保の長さを超える `offset` は記録の時点で slot を含む `InvalidArgument` で、記録先に何も足さない。
    /// 長さちょうどの `offset` は記録して投入できる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_offset_past_the_buffer_is_rejected_before_recording() {
        within(|| {
            let d = device();
            let p = pipeline(&d, DIFF, "diff", vec![0, 1, 2]);
            let out = zeroed(&d, 8);
            let target = zeroed(&d, 64);
            let mut e = d.create_encoder();
            for offset in [65_u64, u64::MAX] {
                assert_invalid(
                    d.dispatch_ex(
                        &mut e,
                        &p,
                        &[
                            Binding::new(0, &out, 0),
                            Binding::new(1, &target, 0),
                            Binding::new(2, &target, offset),
                        ],
                        &[],
                        [1, 1, 1],
                        [1, 1, 1],
                        &[],
                    ),
                    "dispatch_ex: binding slot 2 offset exceeds the buffer length",
                );
                assert_eq!(records_of(&d, &e), 0);
            }
            d.dispatch_ex(
                &mut e,
                &p,
                &[
                    Binding::new(0, &out, 0),
                    Binding::new(1, &target, 0),
                    Binding::new(2, &target, 64),
                ],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait_blocking");
            let got = d.download_blocking(&out, 0, 8).expect("download");
            assert_eq!(u64::from_ne_bytes(got.try_into().expect("8 bytes")), 64);
        });
    }

    // BIND-150
    /// 上限ちょうどの定数は記録・投入・待ちが通り、1 バイト多い定数は合計と上限を含む `InvalidArgument` で、
    /// 記録先に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn constants_of_exactly_the_limit_launch_and_one_more_byte_is_rejected() {
        within(|| {
            let d = device();
            let limit = max_immediate_size(d.compute_capability, d.driver_version);
            println!("constant limit={limit}");
            let source = format!(
                "{} extern \"C\" __global__ void take_constants(Blob blob) {{}}",
                blob(limit / 4)
            );
            let p = pipeline(&d, &source, "take_constants", vec![0]);
            let exact = vec![0xA5_u8; limit as usize];
            let over = vec![0xA5_u8; limit as usize + 1];
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[],
                &[ConstantBinding::new(0, &exact)],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[],
                    &[ConstantBinding::new(0, &over)],
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                &format!(
                    "dispatch_ex: constants total {} bytes exceeds the limit of {limit} bytes",
                    limit + 1
                ),
            );
            assert_eq!(records_of(&d, &e), 1);
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait_blocking");
        });
    }

    // BIND-150
    /// ポインタの引数と並べて上限の残りを埋める定数は、先頭と末尾の語まで欠けずに届く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn constants_filling_the_rest_of_the_limit_next_to_a_pointer_arrive_whole() {
        within(|| {
            let d = device();
            let limit = max_immediate_size(d.compute_capability, d.driver_version);
            let words = (limit - 8) / 4;
            let source = format!(
                "{} extern \"C\" __global__ void copy_ends(unsigned int* out, Blob blob) {{ out[0] = blob.w[0]; out[1] = blob.w[{} - 1]; }}",
                blob(words),
                words
            );
            let p = pipeline(&d, &source, "copy_ends", vec![0, 1]);
            let out = zeroed(&d, 8);
            let mut host: Vec<u32> = vec![0x3333_3333; words as usize];
            host[0] = 0x1111_1111;
            host[words as usize - 1] = 0x2222_2222;
            let bytes: Vec<u8> = host.iter().flat_map(|w| w.to_ne_bytes()).collect();
            assert_eq!(bytes.len() as u64, limit - 8);
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0)],
                &[ConstantBinding::new(1, &bytes)],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            let token = d.submit(e, &[]).expect("submit");
            d.wait_blocking(token, None).expect("wait_blocking");
            assert_eq!(read_words(&d, &out), vec![0x1111_1111, 0x2222_2222]);
        });
    }
}

/// ロストの後の操作の照らし `lost_result` の、device に触らない試験（TASK-188）。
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

/// CUDA の device に触る、模擬のロストの後の操作の拒否と作り直した device の試験（TASK-188）。device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod lost_invalidation_device_tests {
    use super::*;
    use fandhe_silicon_core::error::CompletionStateEx;
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

    /// 確保の長さ。
    const LEN: u64 = 64;

    /// `download_async` の callback が受けた結果を溜める入れ物。
    type Received = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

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

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn device() -> CudaDevice {
        open_device(request()).expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn lose(d: &dyn Device) {
        inject(
            d.fault_hooks(),
            HookFault::DeviceLost(DeviceLostReason::Unknown),
        )
        .expect("loss");
    }

    /// `COUNT` のパイプライン。配置は slot 0 だけ。
    fn count_pipeline(compute: &dyn ComputeOps) -> PipelineHandle {
        compute
            .create_pipeline(
                PipelineInput::CudaC {
                    source: COUNT,
                    entry_point: "count",
                },
                &BindingLayout::new(vec![0]),
            )
            .expect("pipeline")
    }

    fn pattern() -> Vec<u8> {
        (0..LEN)
            .map(|i| (i as u8).wrapping_mul(7).wrapping_add(3))
            .collect()
    }

    /// 開いている記録先の記録の数。集合に無い記録先は `None`。
    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> Option<usize> {
        d.open.lock().get(&encoder.__backend_id()).map(Vec::len)
    }

    /// 投入済みの表にある通し番号の完了の印の持ち手の数。表に無い番号は `None`。
    fn event_holders(d: &CudaDevice, sequence: u64) -> Option<usize> {
        d.lock_submissions()
            .pending
            .get(&sequence)
            .map(|span| Arc::strong_count(&span.end))
    }

    /// 未通知のロストをここで作る（通知は配らない）。次の device の操作の戻りで配られる。
    fn mark_lost_without_delivery(d: &CudaDevice) {
        d.lost
            .mark(DeviceLostReason::Unknown, &d.generation, &NEXT_GENERATION)
            .expect("mark lost");
    }

    /// ロストの通知が panic しても、`download_async` の callback には `DeviceLost` が 1 回渡り、panic は呼び出し側へ届く（TASK-194）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_panicking_lost_notice_still_hands_device_lost_to_download_async() {
        within(|| {
            let d = device();
            let a = d.allocate(LEN, usage()).expect("buffer");
            d.set_lost_callback(Box::new(|_| panic!("lost notice panic")));
            mark_lost_without_delivery(&d);
            let generation = d.generation();

            let got: Received = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&got);
            let caught = catch_unwind(AssertUnwindSafe(|| {
                d.download_async(&a, 0, LEN, Box::new(move |r| sink.lock().unwrap().push(r)));
            }));
            let payload = caught.expect_err("the notice panic reaches the caller");
            assert_eq!(payload.downcast_ref::<&str>(), Some(&"lost notice panic"));
            assert_eq!(
                *got.lock().unwrap(),
                vec![Err(ContractError::DeviceLost { generation })]
            );
        });
    }

    /// 世代の古い完了の callback が panic しても、`download_async` の callback には `DeviceLost` が 1 回渡り、panic は呼び出し側へ届く（TASK-194）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_panicking_stale_completion_callback_still_hands_device_lost_to_download_async() {
        within(|| {
            let d = device();
            let a = d.allocate(LEN, usage()).expect("buffer");
            let old_generation = d.current_generation();
            d.lock_submissions().callbacks.push((
                1,
                old_generation,
                Box::new(|_| panic!("stale callback panic")),
            ));
            mark_lost_without_delivery(&d);
            let generation = d.generation();

            let got: Received = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&got);
            let caught = catch_unwind(AssertUnwindSafe(|| {
                d.download_async(&a, 0, LEN, Box::new(move |r| sink.lock().unwrap().push(r)));
            }));
            let payload = caught.expect_err("the stale callback panic reaches the caller");
            assert_eq!(
                payload.downcast_ref::<&str>(),
                Some(&"stale callback panic")
            );
            assert_eq!(
                *got.lock().unwrap(),
                vec![Err(ContractError::DeviceLost { generation })]
            );
        });
    }

    // DEV-139
    // DEV-140
    /// 2 回の模擬のロストでも通知は 1 回で、世代は 1 回目にだけ進む。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn two_losses_call_the_callback_once_and_move_the_generation_once() {
        within(|| {
            let d = device();
            let seen = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&seen);
            d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(r)));
            let before = d.generation();
            lose(&d);
            let after = d.generation();
            lose(&d);
            assert_eq!(*seen.lock().unwrap(), vec![DeviceLostReason::Unknown]);
            assert!(after > before);
            assert_eq!(d.generation(), after);
        });
    }

    // DEV-141
    /// ロストの後は、並べた操作が呼んだ時点の世代の `DeviceLost`（`poll`・`poll_ex` は `Lost`）を返し、何も記録・投入・払い出しをしない。
    /// 0 の長さ・表に無いハンドル・開いていない記録先・0 の要素・空でない `wait`・空の `submit_many` も `DeviceLost` になる。
    /// 2 回繰り返しても同じで、世代は変わらない。ロスト前のバッファは `free` で表から外れる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_listed_operations_issue_nothing_after_the_loss() {
        within(|| {
            let d = device();
            let a = d.allocate(LEN, usage()).expect("allocate a");
            let b = d.allocate(LEN, usage()).expect("allocate b");
            let c = d.allocate(4, usage()).expect("allocate c");
            d.upload(&a, 0, &pattern()).expect("upload");
            let issued = d.submit(d.create_encoder(), &[]).expect("submit");
            d.wait_blocking(issued, None).expect("wait_blocking");
            let p = count_pipeline(&d);
            let recorded = |count: usize| -> Vec<CommandEncoder> {
                (0..count)
                    .map(|_| {
                        let mut e = d.create_encoder();
                        d.dispatch(&mut e, &p, &[Binding::new(0, &c, 0)], [4, 1, 1])
                            .expect("dispatch");
                        e
                    })
                    .collect()
            };
            let mut for_submit = recorded(2);
            let mut for_many = recorded(2);
            let mut empties = [d.create_encoder(), d.create_encoder()];
            let buffers_before = {
                let guard = d.lock();
                (guard.map.len(), guard.next_id)
            };
            let sequence_before = d.lock_submissions().next_sequence;

            lose(&d);
            let generation = d.generation();
            let lost = || Err(ContractError::DeviceLost { generation });
            let forged = BufferHandle::__backend_new(generation, 999_999, d.id, LEN, usage());
            let shape = [1_u64];
            let stride = [1_i64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            }];

            for empty in &mut empties {
                assert_eq!(d.allocate(LEN, usage()).map(|_| ()), lost());
                assert_eq!(d.allocate(0, usage()).map(|_| ()), lost());
                assert_eq!(d.upload(&a, 0, &pattern()), lost());
                assert_eq!(d.upload(&forged, 0, &[1]), lost());
                assert_eq!(d.download_blocking(&a, 0, LEN).map(|_| ()), lost());
                let got: Received = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&got);
                d.download_async(&a, 0, LEN, Box::new(move |r| sink.lock().unwrap().push(r)));
                assert_eq!(*got.lock().unwrap(), vec![lost().map(|()| Vec::new())]);
                let started = Instant::now();
                assert_eq!(
                    d.wait_blocking(issued, Some(Duration::from_secs(5))),
                    lost()
                );
                assert!(started.elapsed() < Duration::from_secs(5));
                assert_eq!(
                    d.dispatch(empty, &p, &[Binding::new(0, &c, 0)], [4, 1, 1]),
                    lost()
                );
                assert_eq!(
                    d.dispatch_ex(
                        &mut CommandEncoder::__backend_new(u64::MAX, None),
                        &p,
                        &[Binding::new(0, &c, 0)],
                        &[],
                        [0, 1, 1],
                        [1, 1, 1],
                        &[],
                    ),
                    lost()
                );
                assert_eq!(
                    d.dispatch_checked(
                        empty,
                        &p,
                        &[Binding::new(0, &c, 0)],
                        &[],
                        &declared,
                        [4, 1, 1],
                        [1, 1, 1],
                        &[],
                    ),
                    lost()
                );
                assert_eq!(d.copy_buffer_to_buffer(empty, &a, 0, &b, 0, LEN), lost());
                assert_eq!(d.clear_buffer(empty, &a, 0, LEN), lost());
                assert_eq!(
                    d.copy_buffer_to_buffer(
                        &mut CommandEncoder::__backend_new(u64::MAX, None),
                        &a,
                        0,
                        &b,
                        0,
                        LEN
                    ),
                    lost()
                );
                assert_eq!(
                    d.clear_buffer(
                        &mut CommandEncoder::__backend_new(u64::MAX, None),
                        &a,
                        0,
                        LEN
                    ),
                    lost()
                );
                assert_eq!(d.submit(for_submit.remove(0), &[]).map(|_| ()), lost());
                assert_eq!(
                    d.submit(
                        d.create_encoder(),
                        &[ImportedSemaphoreHandle::__backend_new(1)]
                    )
                    .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.submit_many(vec![for_many.remove(0)], &[], &[])
                        .map(|_| ()),
                    lost()
                );
                assert_eq!(d.submit_many(Vec::new(), &[], &[]).map(|_| ()), lost());
                assert_eq!(d.poll(issued), CompletionState::Lost);
                assert_eq!(d.poll_ex(issued), CompletionStateEx::Lost);
                assert_eq!(
                    d.poll(SubmitToken::__backend_new(
                        generation,
                        issued.sequence,
                        d.id
                    )),
                    CompletionState::Lost
                );
                assert_eq!(records_of(&d, empty), Some(0));
                assert_eq!(d.generation(), generation);
            }

            {
                let guard = d.lock();
                assert_eq!((guard.map.len(), guard.next_id), buffers_before);
            }
            assert_eq!(d.lock_submissions().next_sequence, sequence_before);
            d.free(a);
            assert_eq!(d.lock().map.len(), buffers_before.0 - 1);
        });
    }

    // DEV-141
    /// 門で止めた投入の待ちに入ったこと（完了の印の持ち手が 2 つになること）を見てから模擬のロストを起こし、門を開けて
    /// 投入が終わると、待ちは呼んだ後の世代の `DeviceLost` を返す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_wait_that_spans_the_loss_returns_device_lost() {
        within(|| {
            let d = device();
            let started = Instant::now();
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(event_holders(&d, token.sequence), Some(1));
            std::thread::scope(|s| {
                let waiter = s.spawn(|| d.wait_blocking(token, Some(Duration::from_secs(10))));
                while event_holders(&d, token.sequence) != Some(2) {
                    assert!(!waiter.is_finished(), "the wait ended before the loss");
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert!(
                    started.elapsed() < GATE_EXPIRY / 2,
                    "the wait was reached too late"
                );
                lose(&d);
                assert_eq!(d.open_gate(), Ok(()));
                assert_eq!(
                    waiter.join().expect("waiter"),
                    Err(ContractError::DeviceLost {
                        generation: d.generation()
                    })
                );
            });
            assert_eq!(d.poll(token), CompletionState::Lost);
        });
    }

    // DEV-147
    /// ロストの後に `request` で得た新しい device は、確保・upload・コピーと dispatch の投入・読み戻しが通る。
    /// ロストした device は作り直されず、`allocate` は `DeviceLost` のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_new_request_after_the_loss_runs_a_dispatch_and_reads_back() {
        within(|| {
            let lost_device = device();
            let before = lost_device.generation();
            lose(&lost_device);
            let after = lost_device.generation();

            let fresh = CudaDeviceProvider::request(request()).expect("request");
            assert!(fresh.generation() > before);
            assert!(fresh.generation() > after);
            let memory = fresh.memory();
            let queue = fresh.queue();
            let src = memory.allocate(LEN, usage()).expect("allocate src");
            let dst = memory.allocate(LEN, usage()).expect("allocate dst");
            let counter = memory.allocate(4, usage()).expect("allocate counter");
            memory.upload(&src, 0, &pattern()).expect("upload");
            memory.upload(&counter, 0, &[0; 4]).expect("upload counter");
            let p = count_pipeline(fresh.compute().expect("compute"));
            let mut e = queue.create_encoder();
            memory
                .copy_buffer_to_buffer(&mut e, &src, 0, &dst, 0, LEN)
                .expect("copy");
            queue
                .dispatch(&mut e, &p, &[Binding::new(0, &counter, 0)], [16, 1, 1])
                .expect("dispatch");
            let token = queue.submit(e, &[]).expect("submit");
            queue
                .wait_blocking(token, Some(Duration::from_secs(10)))
                .expect("wait_blocking");
            assert_eq!(
                memory.download_blocking(&dst, 0, LEN).expect("download"),
                pattern()
            );
            assert_eq!(
                memory
                    .download_blocking(&counter, 0, 4)
                    .expect("download counter"),
                16_u32.to_ne_bytes()
            );
            assert_eq!(
                lost_device.allocate(LEN, usage()).map(|_| ()),
                Err(ContractError::DeviceLost {
                    generation: lost_device.generation()
                })
            );
        });
    }
}

/// CUDA の device に触る、模擬のロストの後のパイプラインの生成とロストの理由の試験（TASK-561）。device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection"))]
mod lost_pipeline_device_tests {
    use super::*;
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    /// `COUNT` の入力。
    fn count() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: COUNT,
            entry_point: "count",
        }
    }

    /// パイプラインの表の件数と次の識別子。
    fn pipelines_of(d: &CudaDevice) -> (usize, u64) {
        let pipelines = d
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (pipelines.map.len(), pipelines.next_id)
    }

    /// NVRTC の呼び出し口に入った回数と、パイプラインの生成が下位の呼び出しの前に数えた回数。
    fn calls_of(d: &CudaDevice) -> (u64, u64) {
        (
            d.nvrtc_calls.load(Ordering::SeqCst),
            d.pipeline_driver_calls.load(Ordering::SeqCst),
        )
    }

    // ERR-55
    /// ロストの後は、`create_pipeline` が `CudaC`・`Ptx`・`Msl`・`Wgsl`・ソースに NUL のバイトを持つ `CudaC`・重複した slot の
    /// どれにも呼んだ時点の世代の `DeviceLost` を返し、NVRTC の呼び出し口と下位の呼び出しに入らず、パイプラインの表を変えない。
    /// 引数の宣言が合う `create_pipeline_checked` と、`Device::compute` から呼んでも同じ。2 回繰り返しても同じで、世代は変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn create_pipeline_after_the_loss_returns_device_lost_without_compiling() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0]);
            let calls_at_open = calls_of(&d);
            d.create_pipeline(count(), &layout)
                .expect("pipeline before the loss");
            let pipelines_before = pipelines_of(&d);
            let calls_before = calls_of(&d);
            assert!(calls_before.0 > calls_at_open.0);
            assert!(calls_before.1 > calls_at_open.1);

            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            let lost = || Err(ContractError::DeviceLost { generation });
            let shape = [1_u64];
            let stride = [1_i64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            }];

            for _ in 0..2 {
                assert_eq!(d.create_pipeline(count(), &layout).map(|_| ()), lost());
                assert_eq!(
                    d.create_pipeline(
                        PipelineInput::Ptx {
                            source: "",
                            entry_point: "count",
                        },
                        &layout,
                    )
                    .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.create_pipeline(
                        PipelineInput::Msl {
                            source: "",
                            entry_point: "count",
                        },
                        &layout,
                    )
                    .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.create_pipeline(
                        PipelineInput::Wgsl {
                            source: "",
                            entry_point: "count",
                        },
                        &layout,
                    )
                    .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.create_pipeline(
                        PipelineInput::CudaC {
                            source: "\0",
                            entry_point: "count",
                        },
                        &layout,
                    )
                    .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.create_pipeline(count(), &BindingLayout::new(vec![0, 0]))
                        .map(|_| ()),
                    lost()
                );
                assert_eq!(
                    d.create_pipeline_checked(count(), &layout, &declared)
                        .map(|_| ()),
                    lost()
                );
                let compute = (&d as &dyn Device).compute().expect("compute");
                assert_eq!(
                    compute.create_pipeline(count(), &layout).map(|_| ()),
                    lost()
                );
                assert_eq!(d.generation(), generation);
            }

            assert_eq!(pipelines_of(&d), pipelines_before);
            assert_eq!(calls_of(&d), calls_before);
        });
    }

    // ERR-34
    /// 理由に `Unknown`・`Unrecoverable` を指定した模擬のロストは、通知にその理由で 1 回届く。検証の報告の受け口に登録した
    /// 関数は、報告を模す差し込み（`UnsupportedExtensionDefault` を返し、ロストもしない）でも、模擬のロストでも呼ばれない。
    /// ロストの後の `create_pipeline` は、呼んだ時点の世代の `DeviceLost` を返す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_simulated_loss_keeps_its_reason_and_calls_no_validation_callback() {
        within(|| {
            for reason in [
                DeviceLostReason::Unknown,
                DeviceLostReason::Unrecoverable("injected".into()),
            ] {
                let d = device();
                let notified = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&notified);
                d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(r)));
                let reports = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&reports);
                ValidationIntake::set_validation_callback(
                    &d,
                    Box::new(move |e| sink.lock().unwrap().push(e)),
                );
                let before = d.generation();

                assert_eq!(
                    d.simulate_validation_report("injected".into()),
                    Err(ContractError::UnsupportedExtensionDefault {
                        op: "simulate_validation_report"
                    })
                );
                assert!(!d.lost.is_lost());
                assert_eq!(d.generation(), before);

                lose(&d, reason.clone());
                assert_eq!(*notified.lock().unwrap(), vec![reason]);
                assert!(d.generation() > before);
                assert!(reports.lock().unwrap().is_empty());
                assert_eq!(d.validation.delivered_count(), 0);
                assert_eq!(d.validation.undelivered_count(), 0);
                assert_eq!(
                    d.create_pipeline(count(), &BindingLayout::new(vec![0]))
                        .map(|_| ()),
                    Err(ContractError::DeviceLost {
                        generation: d.generation()
                    })
                );
            }
        });
    }
}

/// CUDA の device に触る、能力の要求つきのパイプラインの生成の試験（TASK-178）。device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection"))]
mod requirement_pipeline_device_tests {
    use super::*;
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_MESH_SHADER;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    /// `COUNT` の入力。
    fn count() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: COUNT,
            entry_point: "count",
        }
    }

    /// パイプラインの表の件数と次の識別子。
    fn pipelines_of(d: &CudaDevice) -> (usize, u64) {
        let pipelines = d
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (pipelines.map.len(), pipelines.next_id)
    }

    /// NVRTC の呼び出し口に入った回数と、パイプラインの生成が下位の呼び出しの前に数えた回数。
    fn calls_of(d: &CudaDevice) -> (u64, u64) {
        (
            d.nvrtc_calls.load(Ordering::SeqCst),
            d.pipeline_driver_calls.load(Ordering::SeqCst),
        )
    }

    fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    // DEV-109
    /// 不足する要求は、下位の API に入らず、表を変えずに最初の 1 件の `CapabilityInsufficient` で返る。
    /// 2 回繰り返しても、`Device::compute` から呼んでも、引数の宣言が合う `create_pipeline_checked_with_requirements` から呼んでも同じ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn create_pipeline_with_requirements_returns_a_shortage_without_compiling() {
        within(|| {
            let d = device();
            let atomic_level = d.query(FEATURE_SHADER_FLOAT32_ATOMIC);
            let layout = BindingLayout::new(vec![0]);
            let mesh = req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1);
            let atomic4 = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S4);
            let mesh_error = Err(ContractError::CapabilityInsufficient {
                feature: FEATURE_EXPERIMENTAL_MESH_SHADER,
                required: CapabilityLevel::S1,
                actual: CapabilityLevel::Unsupported,
            });
            let atomic_error = Err(ContractError::CapabilityInsufficient {
                feature: FEATURE_SHADER_FLOAT32_ATOMIC,
                required: CapabilityLevel::S4,
                actual: atomic_level,
            });
            let pipelines_before = pipelines_of(&d);
            let calls_before = calls_of(&d);
            let shape = [1_u64];
            let stride = [1_i64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            }];
            for _ in 0..2 {
                assert_eq!(
                    d.create_pipeline_with_requirements(count(), &layout, &[mesh])
                        .map(|_| ()),
                    mesh_error
                );
                assert_eq!(
                    d.create_pipeline_with_requirements(count(), &layout, &[atomic4])
                        .map(|_| ()),
                    atomic_error
                );
                assert_eq!(
                    d.create_pipeline_with_requirements(count(), &layout, &[mesh, atomic4])
                        .map(|_| ()),
                    mesh_error
                );
                let compute = (&d as &dyn Device).compute().expect("compute");
                assert_eq!(
                    compute
                        .create_pipeline_with_requirements(count(), &layout, &[mesh])
                        .map(|_| ()),
                    mesh_error
                );
                assert_eq!(
                    d.create_pipeline_checked_with_requirements(
                        count(),
                        &layout,
                        &declared,
                        &[mesh]
                    )
                    .map(|_| ()),
                    mesh_error
                );
            }
            assert_eq!(pipelines_of(&d), pipelines_before);
            assert_eq!(calls_of(&d), calls_before);
        });
    }

    // DEV-109
    /// 満たす要求の生成は通って表に 1 件ずつ増え、印はまとめた要求の列を持つ。空の宣言の印の列は空。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn create_pipeline_with_requirements_creates_a_pipeline_holding_the_merged_requirements() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0]);
            let s1 = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S1);
            let s2 = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S2);
            let (n0, _) = pipelines_of(&d);

            let one = d
                .create_pipeline_with_requirements(count(), &layout, &[s2])
                .expect("one requirement");
            assert_eq!(one.__backend_requirements(), &[s2]);
            assert_eq!(pipelines_of(&d).0, n0 + 1);

            let two = d
                .create_pipeline_with_requirements(count(), &layout, &[s1, s2])
                .expect("two declarations");
            assert_eq!(two.__backend_requirements(), &[s2]);
            assert_eq!(pipelines_of(&d).0, n0 + 2);

            let none = d
                .create_pipeline_with_requirements(count(), &layout, &[])
                .expect("empty");
            assert!(none.__backend_requirements().is_empty());
            assert_eq!(pipelines_of(&d).0, n0 + 3);
        });
    }

    // DEV-109
    /// ロストの後は、宣言・入力・`slots`・能力のどの誤りよりも先に、呼んだ時点の世代の `DeviceLost` を返し、回数と表を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn create_pipeline_with_requirements_after_the_loss_returns_device_lost_first() {
        within(|| {
            let d = device();
            let layout = BindingLayout::new(vec![0]);
            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            let lost = || Err(ContractError::DeviceLost { generation });
            let pipelines_before = pipelines_of(&d);
            let calls_before = calls_of(&d);
            let ok = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S2);
            let bad = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S0);
            let short = req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1);
            let msl = PipelineInput::Msl {
                source: "",
                entry_point: "count",
            };

            assert_eq!(
                d.create_pipeline_with_requirements(count(), &layout, &[bad])
                    .map(|_| ()),
                lost()
            );
            assert_eq!(
                d.create_pipeline_with_requirements(msl, &layout, &[ok])
                    .map(|_| ()),
                lost()
            );
            assert_eq!(
                d.create_pipeline_with_requirements(
                    count(),
                    &BindingLayout::new(vec![0, 0]),
                    &[ok]
                )
                .map(|_| ()),
                lost()
            );
            assert_eq!(
                d.create_pipeline_with_requirements(count(), &layout, &[short])
                    .map(|_| ()),
                lost()
            );
            let shape = [1_u64];
            let stride = [1_i64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            }];
            assert_eq!(
                d.create_pipeline_checked_with_requirements(count(), &layout, &declared, &[ok])
                    .map(|_| ()),
                lost()
            );
            assert_eq!(pipelines_of(&d), pipelines_before);
            assert_eq!(calls_of(&d), calls_before);
        });
    }
}

/// CUDA の device に触る、パイプラインの要求の当て直しの dispatch の記録の試験（TASK-178）。device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection"))]
mod requirement_dispatch_device_tests {
    use super::*;
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_MESH_SHADER;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    /// 記録先に積まれた記録の件数。
    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
        d.open
            .lock()
            .get(&encoder.__backend_id())
            .map_or(0, Vec::len)
    }

    /// 満たす印 `ok` と、満たさない要求を持つ印 `short`、出力のバッファ、開いた記録先。
    fn setup(d: &CudaDevice) -> (PipelineHandle, PipelineHandle, BufferHandle, CommandEncoder) {
        let s2 = req(FEATURE_SHADER_FLOAT32_ATOMIC, CapabilityLevel::S2);
        let ok = d
            .create_pipeline_with_requirements(
                PipelineInput::CudaC {
                    source: COUNT,
                    entry_point: "count",
                },
                &BindingLayout::new(vec![0]),
                &[s2],
            )
            .expect("pipeline");
        assert_eq!(ok.__backend_requirements(), &[s2]);
        let short = PipelineHandle::__backend_new_with_requirements(
            ok.__backend_id(),
            d.id,
            vec![req(FEATURE_EXPERIMENTAL_MESH_SHADER, CapabilityLevel::S1)],
        );
        let out = d
            .allocate(
                4,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("out");
        (ok, short, out, d.create_encoder())
    }

    /// 束縛 slot 0 の 1 件、定数なし、共有メモリなしの `dispatch_ex`。
    fn ex(
        d: &CudaDevice,
        e: &mut CommandEncoder,
        p: &PipelineHandle,
        out: &BufferHandle,
        dims: [u32; 3],
    ) -> Result<(), ContractError> {
        d.dispatch_ex(e, p, &[Binding::new(0, out, 0)], &[], dims, [1, 1, 1], &[])
    }

    /// 宣言が合う（slot 0・`U32`・`[1]`）`dispatch_checked`。`declared` が false なら宣言は空。
    fn checked(
        d: &CudaDevice,
        e: &mut CommandEncoder,
        p: &PipelineHandle,
        out: &BufferHandle,
        dims: [u32; 3],
        declared: bool,
    ) -> Result<(), ContractError> {
        let shape = [1_u64];
        let stride = [1_i64];
        let spec = [OperandSpec {
            slot: 0,
            dtype: DType::U32,
            shape: &shape,
            stride: &stride,
            alignment: 4,
        }];
        let operands: &[OperandSpec<'_>] = if declared { &spec } else { &[] };
        d.dispatch_checked(
            e,
            p,
            &[Binding::new(0, out, 0)],
            &[],
            operands,
            dims,
            [1, 1, 1],
            &[],
        )
    }

    /// 空の定数だけを渡す `dispatch_ex`（束縛なし）。
    fn empty_constant(
        d: &CudaDevice,
        e: &mut CommandEncoder,
        p: &PipelineHandle,
    ) -> Result<(), ContractError> {
        d.dispatch_ex(
            e,
            p,
            &[],
            &[ConstantBinding::new(0, &[])],
            [4, 1, 1],
            [1, 1, 1],
            &[],
        )
    }

    // DEV-109
    /// 満たす印は 3 つの口で記録され、不足する印は 3 つの口のどれでも最初の不足 1 件で拒まれ、記録先を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording() {
        within(|| {
            let d = device();
            let (p, short, out, mut e) = setup(&d);
            let shortage = || {
                Err(ContractError::CapabilityInsufficient {
                    feature: FEATURE_EXPERIMENTAL_MESH_SHADER,
                    required: CapabilityLevel::S1,
                    actual: CapabilityLevel::Unsupported,
                })
            };

            assert_eq!(ex(&d, &mut e, &p, &out, [4, 1, 1]), Ok(()));
            assert_eq!(records_of(&d, &e), 1);
            assert_eq!(
                d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                Ok(())
            );
            assert_eq!(records_of(&d, &e), 2);
            assert_eq!(checked(&d, &mut e, &p, &out, [4, 1, 1], true), Ok(()));
            assert_eq!(records_of(&d, &e), 3);

            for _ in 0..2 {
                assert_eq!(ex(&d, &mut e, &short, &out, [4, 1, 1]), shortage());
                assert_eq!(
                    d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                    shortage()
                );
                assert_eq!(
                    checked(&d, &mut e, &short, &out, [4, 1, 1], true),
                    shortage()
                );
                assert_eq!(records_of(&d, &e), 3);
            }
        });
    }

    // DEV-109
    /// 不足する印でも、記録の前の照らしの誤りが先に返り、ロストの後は世代つきの `DeviceLost` が先に返る。どの場合も記録先を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_checks_the_record_operands_before_the_pipeline_requirements() {
        within(|| {
            let d = device();
            let (p, short, out, mut e) = setup(&d);
            assert_eq!(ex(&d, &mut e, &p, &out, [4, 1, 1]), Ok(()));
            let before = records_of(&d, &e);
            let not_open = || CommandEncoder::__backend_new(u64::MAX, None);
            let invalid = |msg: &str| Err(ContractError::InvalidArgument(msg.into()));

            let closed = "encoder is not open on this device";
            assert_eq!(
                ex(&d, &mut not_open(), &short, &out, [4, 1, 1]),
                invalid(closed)
            );
            assert_eq!(
                d.dispatch(
                    &mut not_open(),
                    &short,
                    &[Binding::new(0, &out, 0)],
                    [4, 1, 1]
                ),
                invalid(closed)
            );
            assert_eq!(
                checked(&d, &mut not_open(), &short, &out, [4, 1, 1], true),
                invalid(closed)
            );

            let zero = "dispatch_dims contains zero";
            assert_eq!(ex(&d, &mut e, &short, &out, [0, 1, 1]), invalid(zero));
            assert_eq!(
                d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [0, 1, 1]),
                invalid(zero)
            );
            assert_eq!(
                checked(&d, &mut e, &short, &out, [0, 1, 1], true),
                invalid(zero)
            );

            assert_eq!(
                empty_constant(&d, &mut e, &short),
                invalid("dispatch_ex: constant slot 0 is empty")
            );
            assert_eq!(
                checked(&d, &mut e, &short, &out, [4, 1, 1], false),
                invalid("C7: slot 0: binding slot is not declared")
            );
            assert_eq!(records_of(&d, &e), before);

            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            let lost = || Err(ContractError::DeviceLost { generation });
            assert_eq!(ex(&d, &mut e, &short, &out, [4, 1, 1]), lost());
            assert_eq!(
                d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                lost()
            );
            assert_eq!(checked(&d, &mut e, &short, &out, [4, 1, 1], true), lost());
            assert_eq!(ex(&d, &mut not_open(), &short, &out, [4, 1, 1]), lost());
            assert_eq!(ex(&d, &mut e, &short, &out, [0, 1, 1]), lost());
            assert_eq!(empty_constant(&d, &mut e, &short), lost());
            assert_eq!(records_of(&d, &e), before);
        });
    }
}

/// CUDA の device に触る、device が持たない機能を使う入力のパイプラインの生成の試験（TASK-178）。
/// 生成までを見て、作れたパイプラインは使わない。device の無い環境では流さない。
#[cfg(test)]
mod foreign_feature_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// `sm_90a` の世代だけの命令。オペランドを持たない。
    const FENCE: &str = "wgmma.fence.sync.aligned;";
    /// 全部の target で使える、オペランドの無い命令。対の入力に使う。
    const PLAIN: &str = "membar.cta;";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// パイプラインの表の件数と次の識別子。
    fn pipelines_of(d: &CudaDevice) -> (usize, u64) {
        let pipelines = d
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (pipelines.map.len(), pipelines.next_id)
    }

    /// NVRTC の呼び出し口に入った回数と、パイプラインの生成が下位の呼び出しの前に数えた回数。
    fn calls_of(d: &CudaDevice) -> (u64, u64) {
        (
            d.nvrtc_calls.load(Ordering::SeqCst),
            d.pipeline_driver_calls.load(Ordering::SeqCst),
        )
    }

    /// 空のカーネルを device の NVRTC の PTX にし、`.version ` の行と `.target ` の行を 1 つずつ返す。
    /// device の NVRTC の呼び出し口を通らない。
    fn own_header(d: &CudaDevice) -> (String, String) {
        let mut options = compile_options(d.compute_capability).expect("options");
        options.options.push("--frandom-seed=0x5eed".to_string());
        let text = cudarc::nvrtc::compile_ptx_with_opts(
            "extern \"C\" __global__ void probe() {}",
            options,
        )
        .expect("NVRTC")
        .to_src();
        let line_of = |prefix: &str| {
            text.lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("no line starting with {prefix:?}"))
                .to_string()
        };
        (line_of(".version "), line_of(".target "))
    }

    /// `instruction` を 1 つだけ持つ空のカーネルの PTX。
    fn ptx(version_line: &str, target_line: &str, instruction: &str) -> String {
        format!(
            "{version_line}\n{target_line}\n.address_size 64\n.visible .entry probe()\n{{\n\t{instruction}\n\tret;\n}}\n"
        )
    }

    /// `instruction` を 1 つだけ持つ空のカーネルの CUDA C。
    fn cuda_c(instruction: &str) -> String {
        format!("extern \"C\" __global__ void probe() {{ asm volatile(\"{instruction}\"); }}")
    }

    fn create(d: &CudaDevice, input: PipelineInput<'_>) -> Result<(), ContractError> {
        d.create_pipeline(input, &BindingLayout::new(vec![]))
            .map(|_| ())
    }

    /// `create` の前後の呼び出しの回数の差と結果を 1 行で出し、結果を返す。
    fn attempt(d: &CudaDevice, name: &str, input: PipelineInput<'_>) -> Result<(), ContractError> {
        let before = calls_of(d);
        let result = create(d, input);
        let after = calls_of(d);
        println!(
            "foreign-feature: input={name} result={} nvrtc-calls={} driver-calls={} error={}",
            if result.is_ok() {
                "created"
            } else {
                "rejected"
            },
            after.0 - before.0,
            after.1 - before.1,
            match &result {
                Ok(()) => "none".to_string(),
                Err(e) => format!("{e:?}"),
            }
        );
        result
    }

    fn ptx_input(text: &str) -> PipelineInput<'_> {
        PipelineInput::Ptx {
            source: text,
            entry_point: "probe",
        }
    }

    fn cuda_c_input(text: &str) -> PipelineInput<'_> {
        PipelineInput::CudaC {
            source: text,
            entry_point: "probe",
        }
    }

    // ERR-63
    /// `.target sm_90a` の PTX と、device 自身の `.target` の PTX の中の `wgmma.fence` は、`create_pipeline` が `Err` を返す。
    /// 命令を `membar.cta` に替えた PTX は作れ、`Err` の後も表と `is_lost()` は変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_that_uses_a_feature_of_another_generation_is_not_created() {
        within(|| {
            let d = device();
            // 対の入力の `.target sm_90` を読めて、`sm_90a` の機能を持たない device が要る。
            assert!(
                d.compute_capability.0 > 9,
                "this test needs a device above compute capability 9.x"
            );
            let own = own_header(&d);
            let plain_other = ptx(".version 8.0", ".target sm_90", PLAIN);
            let plain_own = ptx(&own.0, &own.1, PLAIN);
            assert_eq!(create(&d, ptx_input(&plain_other)), Ok(()));
            assert_eq!(create(&d, ptx_input(&plain_own)), Ok(()));
            let before = pipelines_of(&d);
            let fence_other = ptx(".version 8.0", ".target sm_90a", FENCE);
            let fence_own = ptx(&own.0, &own.1, FENCE);
            let results = vec![
                (
                    "ptx-other-target",
                    attempt(&d, "ptx-other-target", ptx_input(&fence_other)),
                ),
                (
                    "ptx-own-target",
                    attempt(&d, "ptx-own-target", ptx_input(&fence_own)),
                ),
            ];
            for (name, result) in &results {
                assert!(result.is_err(), "{name} was created");
            }
            let after = pipelines_of(&d);
            assert_eq!(after, before);
            assert!(!d.is_lost());
            assert_eq!(create(&d, ptx_input(&plain_other)), Ok(()));
            assert_eq!(create(&d, ptx_input(&plain_own)), Ok(()));
        });
    }

    // ERR-63
    /// `asm volatile` の中の `wgmma.fence` を持つ CUDA C は、`create_pipeline` が `Err` を返す。
    /// 命令を `membar.cta` に替えた CUDA C は作れ、`Err` の後も表と `is_lost()` は変わらない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_c_that_uses_a_feature_of_another_generation_is_not_created() {
        within(|| {
            let d = device();
            assert_ne!(
                d.compute_capability.0, 9,
                "this test needs a device outside compute capability 9.x"
            );
            let plain = cuda_c(PLAIN);
            assert_eq!(create(&d, cuda_c_input(&plain)), Ok(()));
            let before = pipelines_of(&d);
            let fence = cuda_c(FENCE);
            let results = vec![("cuda-c", attempt(&d, "cuda-c", cuda_c_input(&fence)))];
            for (name, result) in &results {
                assert!(result.is_err(), "{name} was created");
            }
            let after = pipelines_of(&d);
            assert_eq!(after, before);
            assert!(!d.is_lost());
            assert_eq!(create(&d, cuda_c_input(&plain)), Ok(()));
        });
    }
}

/// CUDA の device に触る、明示の破棄と理由を指定した模擬のロストで通知に届く理由の試験（TASK-293 のポインタ）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection"))]
mod lost_reason_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// ロストの通知・完了の callback・検証の報告の受け口が受けた値。
    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Lost(DeviceLostReason),
        Completion(CompletionState),
        Report(ContractError),
    }

    /// 受けた値を呼ばれた順に溜める入れ物。
    type Log = Arc<Mutex<Vec<Event>>>;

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    /// ロストの通知と検証の報告の受け口に、受けた値を `log` へ足す関数を登録する。
    fn register(d: &CudaDevice, log: &Log) {
        let sink = Arc::clone(log);
        d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(Event::Lost(r))));
        let sink = Arc::clone(log);
        ValidationIntake::set_validation_callback(
            d,
            Box::new(move |e| sink.lock().unwrap().push(Event::Report(e))),
        );
    }

    // ERR-32
    /// 門で止めた投入に完了の callback を登録した device を明示に破棄すると、完了の callback が `Lost` を 1 回受けた後に、
    /// ロストの通知が `Destroyed` を 1 回受ける。検証の報告の受け口に登録した関数は呼ばれない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn destroy_notifies_destroyed_once_after_the_gated_completion_callback() {
        within(|| {
            let d = device();
            let log = Log::default();
            register(&d, &log);
            assert_eq!(d.arm_gate(), Ok(()));
            let token = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(d.poll(token), CompletionState::Pending);
            let sink = Arc::clone(&log);
            d.on_complete(
                token,
                Box::new(move |s| sink.lock().unwrap().push(Event::Completion(s))),
            );
            assert_eq!(*log.lock().unwrap(), Vec::<Event>::new());

            (Box::new(d) as Box<dyn Device>).destroy();
            assert_eq!(
                *log.lock().unwrap(),
                vec![
                    Event::Completion(CompletionState::Lost),
                    Event::Lost(DeviceLostReason::Destroyed),
                ]
            );
        });
    }

    // ERR-34
    /// 理由に `ValidationError` を指定した模擬のロストは、通知にその理由で 1 回届き、世代が進む。2 回目の模擬のロストは
    /// 通知も世代も変えない。検証の報告の受け口に登録した関数は呼ばれず、届けた報告も届けなかった報告も 0。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_simulated_validation_error_loss_reaches_only_the_lost_callback() {
        within(|| {
            let d = device();
            let log = Log::default();
            register(&d, &log);
            let before = d.generation();

            lose(&d, DeviceLostReason::ValidationError("injected".into()));
            let after = d.generation();
            assert!(after > before);
            lose(&d, DeviceLostReason::Unknown);
            assert_eq!(d.generation(), after);

            assert_eq!(
                *log.lock().unwrap(),
                vec![Event::Lost(DeviceLostReason::ValidationError(
                    "injected".into()
                ))]
            );
            assert_eq!(d.validation.delivered_count(), 0);
            assert_eq!(d.validation.undelivered_count(), 0);
        });
    }
}

/// CUDA の device に触る、`request` で得た device の、dispatch を記録した記録先の投入の試験（TASK-604）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod requested_dispatch_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各 block が `out[blockIdx.x] = inp[blockIdx.x] * 3 + 7` を u32 で書く。
    const SCALE_ADD: &str = "extern \"C\" __global__ void scale_add_words(unsigned int* out, const unsigned int* inp) { unsigned int i = blockIdx.x; out[i] = inp[i] * 3u + 7u; }";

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

    // CMD-11
    /// 門で止めた dispatch に束縛した入力を `free` した直後、`pending_release_count` は 1 で `poll` は Pending を返す。
    /// 門を開けて待ち終えると `pending_release_count` は 0 になり、出力が CPU の参照とバイトで一致する。
    #[test]
    #[ignore = "requires a CUDA device"]
    #[allow(clippy::assertions_on_constants)]
    fn a_freed_input_of_a_gated_dispatch_is_held_and_the_output_matches_the_cpu_reference() {
        assert!(DISPATCH_EXECUTION_ENABLED, "the dispatch gate is closed");
        within(|| {
            let d = CudaDeviceProvider::request(DeviceRequest {
                backend: BackendKind::Cuda,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            })
            .expect("CUDA device");
            let p = d
                .compute()
                .expect("compute")
                .create_pipeline(
                    PipelineInput::CudaC {
                        source: SCALE_ADD,
                        entry_point: "scale_add_words",
                    },
                    &BindingLayout::new(vec![0, 1]),
                )
                .expect("pipeline");
            let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
            let input: Vec<u32> = (0..64u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect();
            let input_bytes: Vec<u8> = input.iter().flat_map(|v| v.to_ne_bytes()).collect();
            let expected: Vec<u8> = input
                .iter()
                .flat_map(|v| v.wrapping_mul(3).wrapping_add(7).to_ne_bytes())
                .collect();
            let inp = d.memory().allocate(256, usage).expect("allocate");
            let out = d.memory().allocate(256, usage).expect("allocate");
            d.memory().upload(&inp, 0, &input_bytes).expect("upload");
            d.memory().upload(&out, 0, &[0; 256]).expect("upload");
            let mut e = d.queue().create_encoder();
            d.queue()
                .dispatch(
                    &mut e,
                    &p,
                    &[Binding::new(0, &out, 0), Binding::new(1, &inp, 0)],
                    [64, 1, 1],
                )
                .expect("dispatch");
            let started = Instant::now();
            assert_eq!(d.fault_hooks().expect("fault hooks").arm_gate(), Ok(()));
            let token = d.queue().submit(e, &[]).expect("submit");
            d.memory().free(inp);
            assert_eq!(d.memory().pending_release_count(), Some(1));
            assert_eq!(d.queue().poll(token), CompletionState::Pending);
            assert!(
                started.elapsed() < GATE_EXPIRY / 2,
                "the gate was reached too late"
            );
            assert_eq!(d.fault_hooks().expect("fault hooks").open_gate(), Ok(()));
            assert_eq!(d.queue().wait_blocking(token, None), Ok(()));
            assert_eq!(d.memory().pending_release_count(), Some(0));
            assert_eq!(
                d.memory()
                    .download_blocking(&out, 0, 256)
                    .expect("download"),
                expected
            );
            d.memory().free(out);
        });
    }
}

/// CUDA の device に触る、dispatch を記録した記録先の破棄と、門で止めた dispatch に束縛したバッファの解放の保留の試験（TASK-347）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod submission_state_device_tests {
    use super::*;
    use fandhe_silicon_core::error::CompletionStateEx;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 各スレッドが `out[threadIdx.x]` に `value` を書く。
    const FILL: &str = "extern \"C\" __global__ void fill(unsigned int* out, unsigned int value) { out[threadIdx.x] = value; }";

    /// 各スレッドが `inp[threadIdx.x]` を `out[threadIdx.x]` に写す。
    const COPY: &str = "extern \"C\" __global__ void copy_words(unsigned int* out, const unsigned int* inp) { out[threadIdx.x] = inp[threadIdx.x]; }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn pipeline(d: &CudaDevice, source: &'static str, entry: &'static str) -> PipelineHandle {
        d.create_pipeline(
            PipelineInput::CudaC {
                source,
                entry_point: entry,
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .expect("pipeline")
    }

    fn words(d: &CudaDevice, values: &[u32]) -> BufferHandle {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let h = d.allocate(bytes.len() as u64, usage()).expect("allocate");
        d.upload(&h, 0, &bytes).expect("upload");
        h
    }

    fn read_words(d: &CudaDevice, h: &BufferHandle) -> Vec<u32> {
        let bytes = d.download_blocking(h, 0, h.size()).expect("download");
        let (chunks, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        chunks.iter().map(|w| u32::from_ne_bytes(*w)).collect()
    }

    fn records_of(d: &CudaDevice, encoder: &CommandEncoder) -> usize {
        d.open
            .lock()
            .get(&encoder.__backend_id())
            .map_or(0, Vec::len)
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// `out` の 4 語に `value` を書く dispatch を `encoder` に記録する。
    fn record_fill(
        d: &CudaDevice,
        encoder: &mut CommandEncoder,
        p: &PipelineHandle,
        out: &BufferHandle,
        value: &[u8],
    ) {
        d.dispatch_ex(
            encoder,
            p,
            &[Binding::new(0, out, 0)],
            &[ConstantBinding::new(1, value)],
            [1, 1, 1],
            [4, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
    }

    // MEM-26
    /// dispatch を記録した記録先を投入せずに捨てると、開いている数は 0 → 1 → 0 で、投入の回数と解放の保留の数は変わらない。
    /// 記録の後も捨てた後の空の投入の後も出力は書かれず、同じ dispatch を記録した別の記録先を投入すると書かれる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dropping_an_encoder_with_a_recorded_dispatch_submits_and_launches_nothing() {
        within(|| {
            let d = device();
            let p = pipeline(&d, FILL, "fill");
            let out = words(&d, &[0; 4]);
            let value = 7_u32.to_ne_bytes();
            let submitted = d.test_submitted_count();
            assert_eq!(d.test_open_encoder_count(), 0);
            let mut dropped = d.create_encoder();
            record_fill(&d, &mut dropped, &p, &out, &value);
            assert_eq!(records_of(&d, &dropped), 1);
            assert_eq!(d.test_open_encoder_count(), 1);
            assert_eq!(read_words(&d, &out), vec![0; 4]);
            drop(dropped);
            assert_eq!(d.test_open_encoder_count(), 0);
            assert_eq!(d.test_submitted_count(), submitted);
            assert_eq!(d.pending_release_count(), Some(0));
            let t = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(d.wait_blocking(t, None), Ok(()));
            assert_eq!(read_words(&d, &out), vec![0; 4]);
            assert_eq!(d.pending_release_count(), Some(0));
            let mut kept = d.create_encoder();
            record_fill(&d, &mut kept, &p, &out, &value);
            let t = d.submit(kept, &[]).expect("submit");
            assert_eq!(d.wait_blocking(t, None), Ok(()));
            assert_eq!(read_words(&d, &out), vec![7; 4]);
            assert_eq!(d.test_submitted_count(), submitted + 2);
            assert_eq!(d.test_open_encoder_count(), 0);
            d.free(out);
        });
    }

    // MEM-21
    /// 門で止めた dispatch に束縛した入力を `free` すると数が 1 になり、期限 100 ms の待ちが `Timeout` を返した後も 1 のままで、
    /// 状態は `Pending`。門を開けて待ち終えると 0 で、出力は入力の写しになる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_timeout_keeps_a_freed_buffer_bound_to_a_gated_dispatch_held() {
        within(|| {
            let d = device();
            let p = pipeline(&d, COPY, "copy_words");
            let inp = words(&d, &[1, 2, 3, 4]);
            let out = words(&d, &[0; 4]);
            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(d.arm_gate(), Ok(()));
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0), Binding::new(1, &inp, 0)],
                &[],
                [1, 1, 1],
                [4, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            let t = d.submit(e, &[]).expect("submit");
            d.free(inp);
            assert_eq!(d.pending_release_count(), Some(1));
            assert_eq!(
                d.wait_blocking(copy_of(&t), Some(Duration::from_millis(100))),
                Err(ContractError::Timeout)
            );
            assert_eq!(d.pending_release_count(), Some(1));
            assert_eq!(d.poll_ex(copy_of(&t)), CompletionStateEx::Pending);
            assert_eq!(d.pending_release_count(), Some(1));
            assert_eq!(d.open_gate(), Ok(()));
            assert_eq!(d.wait_blocking(copy_of(&t), None), Ok(()));
            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(read_words(&d, &out), vec![1, 2, 3, 4]);
            d.free(out);
        });
    }
}

/// `import_semaphore_timeline` のハンドルの照らしを、device に触らずに確かめる（TASK-727）。
#[cfg(all(test, feature = "ext-interop", unix))]
mod timeline_import_tests {
    use super::*;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;

    const NOT_TIMELINE: &str = "import_semaphore_timeline requires a timeline semaphore handle";
    const NO_FD: &str = "import_semaphore_timeline requires a handle that carries an fd";

    fn an_fd() -> OwnedFd {
        let (fd, _peer) = UnixStream::pair().expect("socket pair");
        OwnedFd::from(fd)
    }

    /// 取り込みのハンドルを `submit` の今の引数の形のまま `wait` に渡す書き方。試験は呼ばずに型だけを見る。
    fn import_then_submit(
        device: &dyn Device,
        external: ExternalSemaphoreHandle,
    ) -> Result<SubmitToken, ContractError> {
        let Some(interop) = device.external_interop() else {
            return Err(ContractError::Unsupported {
                op: "external_interop",
                backend: BACKEND,
            });
        };
        let semaphore = interop.import_semaphore_timeline(external, 7)?;
        let queue = device.queue();
        queue.submit(queue.create_encoder(), &[semaphore])
    }

    // INTEROP-31
    #[test]
    fn an_imported_handle_can_be_written_into_the_submit_wait() {
        let _: fn(&dyn Device, ExternalSemaphoreHandle) -> Result<SubmitToken, ContractError> =
            import_then_submit;
    }

    // INTEROP-60
    #[test]
    fn a_binary_handle_is_rejected_without_taking_its_fd() {
        let mut with_fd =
            ExternalSemaphoreHandle::__backend_new(1, false).__backend_with_fd(an_fd());
        assert_eq!(
            take_timeline_fd(&mut with_fd).map(|_| ()),
            Err(ContractError::InvalidArgument(NOT_TIMELINE.into()))
        );
        assert!(with_fd.__backend_take_fd().is_some());
        let mut without_fd = ExternalSemaphoreHandle::__backend_new(2, false);
        assert_eq!(
            take_timeline_fd(&mut without_fd).map(|_| ()),
            Err(ContractError::InvalidArgument(NOT_TIMELINE.into()))
        );
    }

    // INTEROP-47
    #[test]
    fn a_timeline_handle_without_an_fd_is_rejected() {
        let mut external = ExternalSemaphoreHandle::__backend_new(3, true);
        assert_eq!(
            take_timeline_fd(&mut external).map(|_| ()),
            Err(ContractError::InvalidArgument(NO_FD.into()))
        );
    }

    #[test]
    fn a_timeline_handle_with_an_fd_passes_and_gives_up_the_fd() {
        let fd = an_fd();
        let raw = fd.as_raw_fd();
        let mut external = ExternalSemaphoreHandle::__backend_new(4, true).__backend_with_fd(fd);
        assert_eq!(
            take_timeline_fd(&mut external).map(|fd| fd.as_raw_fd()),
            Ok(raw)
        );
        assert!(external.__backend_take_fd().is_none());
    }
}

/// sticky error の判定と、ロストの状態の移しと通知の分けと、driver の結果の差し替えを device に触らずに確かめる（TASK-194）。
#[cfg(test)]
mod sticky_error_tests {
    use super::*;
    use cudarc::driver::sys::CUresult as R;
    use std::sync::atomic::AtomicUsize;

    /// sticky error の 11 値。
    const STICKY: [R; 11] = [
        R::CUDA_ERROR_ILLEGAL_ADDRESS,
        R::CUDA_ERROR_LAUNCH_TIMEOUT,
        R::CUDA_ERROR_ASSERT,
        R::CUDA_ERROR_HARDWARE_STACK_ERROR,
        R::CUDA_ERROR_ILLEGAL_INSTRUCTION,
        R::CUDA_ERROR_MISALIGNED_ADDRESS,
        R::CUDA_ERROR_INVALID_ADDRESS_SPACE,
        R::CUDA_ERROR_INVALID_PC,
        R::CUDA_ERROR_LAUNCH_FAILED,
        R::CUDA_ERROR_MPS_CLIENT_TERMINATED,
        R::CUDA_ERROR_EXTERNAL_DEVICE,
    ];

    /// sticky error に当たらない値の例。成功・引数・メモリ不足・成果物・context・起動の資源・不明など。
    const NOT_STICKY: [R; 16] = [
        R::CUDA_SUCCESS,
        R::CUDA_ERROR_INVALID_VALUE,
        R::CUDA_ERROR_OUT_OF_MEMORY,
        R::CUDA_ERROR_NOT_INITIALIZED,
        R::CUDA_ERROR_DEINITIALIZED,
        R::CUDA_ERROR_INVALID_CONTEXT,
        R::CUDA_ERROR_ECC_UNCORRECTABLE,
        R::CUDA_ERROR_INVALID_PTX,
        R::CUDA_ERROR_INVALID_IMAGE,
        R::CUDA_ERROR_NOT_FOUND,
        R::CUDA_ERROR_NOT_READY,
        R::CUDA_ERROR_LAUNCH_OUT_OF_RESOURCES,
        R::CUDA_ERROR_LAUNCH_INCOMPATIBLE_TEXTURING,
        R::CUDA_ERROR_CONTEXT_IS_DESTROYED,
        R::CUDA_ERROR_NOT_PERMITTED,
        R::CUDA_ERROR_UNKNOWN,
    ];

    /// 呼ばれた回数と最後の理由を数えるコールバック。
    fn counting_callback(
        calls: &Arc<AtomicUsize>,
        last: &Arc<Mutex<Option<DeviceLostReason>>>,
    ) -> LostCallback {
        let calls = Arc::clone(calls);
        let last = Arc::clone(last);
        Box::new(move |reason| {
            calls.fetch_add(1, Ordering::SeqCst);
            *last.lock().expect("last") = Some(reason);
        })
    }

    /// 11 値は説明を返し、ほかの例の 16 値は `None`。説明は空でない英語の 1 行。
    #[test]
    fn sticky_error_description_covers_the_eleven_codes_and_not_the_others() {
        for code in STICKY {
            let description = sticky_error_description(code);
            assert!(
                description.is_some_and(|d| !d.is_empty() && d.is_ascii() && !d.contains('\n')),
                "{code:?}"
            );
        }
        for code in NOT_STICKY {
            assert_eq!(sticky_error_description(code), None, "{code:?}");
        }
    }

    /// 理由は `Unrecoverable` で、名前（`CUresult` の `Debug`）・`: `・説明の順。sticky error でなければ `None`。
    #[test]
    fn sticky_lost_reason_carries_the_name_and_the_description() {
        for code in STICKY {
            let description = sticky_error_description(code).expect("sticky");
            assert_eq!(
                sticky_lost_reason(code),
                Some(DeviceLostReason::Unrecoverable(format!(
                    "{code:?}: {description}"
                ))),
            );
        }
        assert_eq!(
            sticky_lost_reason(R::CUDA_ERROR_ILLEGAL_ADDRESS),
            Some(DeviceLostReason::Unrecoverable(
                "CUDA_ERROR_ILLEGAL_ADDRESS: a kernel accessed an invalid memory address".into()
            )),
        );
        for code in NOT_STICKY {
            assert_eq!(sticky_lost_reason(code), None, "{code:?}");
        }
    }

    /// 別の錠を持ったまま移しても、コールバックは呼ばれない。世代は進み、ロスト済みになる。
    /// 通知を取り出して錠の外で呼ぶと 1 回だけ届き、2 回目の取り出しは `None`。
    #[test]
    fn mark_keeps_the_callback_until_the_notice_is_taken() {
        let state = LostState::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None));
        state.set_callback(counting_callback(&calls, &last));
        let generation = AtomicU64::new(7);
        let source = AtomicU64::new(40);
        let outer = Mutex::new(());
        {
            let _held = outer.lock().expect("outer");
            let reason = sticky_lost_reason(R::CUDA_ERROR_LAUNCH_FAILED).expect("sticky");
            assert_eq!(state.mark(reason, &generation, &source), Ok(true));
            assert_eq!(calls.load(Ordering::SeqCst), 0);
        }
        assert!(state.is_lost());
        assert_eq!(generation.load(Ordering::SeqCst), 40);
        assert_eq!(source.load(Ordering::SeqCst), 41);
        let (reason, callback) = state.take_notice().expect("notice");
        assert_eq!(
            reason,
            sticky_lost_reason(R::CUDA_ERROR_LAUNCH_FAILED).expect("sticky")
        );
        callback.expect("callback")(reason);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            *last.lock().expect("last"),
            sticky_lost_reason(R::CUDA_ERROR_LAUNCH_FAILED)
        );
        assert!(state.take_notice().is_none());
    }

    /// 2 回目の移しは何もせず `Ok(false)` で、世代も最初の理由も変えず、通知を足さない。
    /// 移した後に登録したコールバックは、通知に入らない。
    #[test]
    fn mark_is_once_and_a_later_callback_is_not_noticed() {
        let state = LostState::default();
        let generation = AtomicU64::new(1);
        let source = AtomicU64::new(10);
        let first = sticky_lost_reason(R::CUDA_ERROR_ILLEGAL_ADDRESS).expect("sticky");
        assert_eq!(state.mark(first.clone(), &generation, &source), Ok(true));
        let (reason, callback) = state.take_notice().expect("notice");
        assert_eq!(reason, first);
        assert!(callback.is_none());
        let calls = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None));
        state.set_callback(counting_callback(&calls, &last));
        let second = sticky_lost_reason(R::CUDA_ERROR_ASSERT).expect("sticky");
        assert_eq!(state.mark(second, &generation, &source), Ok(false));
        assert_eq!(generation.load(Ordering::SeqCst), 10);
        assert_eq!(source.load(Ordering::SeqCst), 11);
        assert!(state.take_notice().is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    /// 世代の源が尽きていれば `Err` で、ロスト済みにならず、世代・通知・登録を変えない。
    #[test]
    fn mark_with_an_exhausted_source_changes_nothing() {
        let state = LostState::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let last = Arc::new(Mutex::new(None));
        state.set_callback(counting_callback(&calls, &last));
        let generation = AtomicU64::new(3);
        let source = AtomicU64::new(u64::MAX);
        let reason = sticky_lost_reason(R::CUDA_ERROR_INVALID_PC).expect("sticky");
        assert_eq!(
            state.mark(reason, &generation, &source),
            Err(GenerationExhausted)
        );
        assert!(!state.is_lost());
        assert_eq!(generation.load(Ordering::SeqCst), 3);
        assert!(state.take_notice().is_none());
        let next = sticky_lost_reason(R::CUDA_ERROR_INVALID_PC).expect("sticky");
        assert_eq!(state.mark(next, &generation, &AtomicU64::new(5)), Ok(true));
        let (_, callback) = state.take_notice().expect("notice");
        assert!(
            callback.is_some(),
            "the registration survives the failed mark"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    /// 仕込みは名前の合う呼び出しの結果を 1 回だけ失敗に置き換え、合わない名前と 2 回目は元の結果のまま。
    #[test]
    fn injection_replaces_one_matching_result_only() {
        let injection = DriverInjection::default();
        assert!(matches!(
            injection.apply("record_event", Ok::<u8, _>(1)),
            Ok(1)
        ));
        injection.arm("record_event", R::CUDA_ERROR_LAUNCH_FAILED);
        assert!(matches!(
            injection.apply("memcpy_dtod", Ok::<u8, _>(2)),
            Ok(2)
        ));
        assert!(matches!(
            injection.apply("record_event", Ok::<u8, _>(3)),
            Err(DriverError(R::CUDA_ERROR_LAUNCH_FAILED))
        ));
        assert!(matches!(
            injection.apply("record_event", Ok::<u8, _>(4)),
            Ok(4)
        ));
        injection.arm("cuEventQuery", R::CUDA_ERROR_ILLEGAL_ADDRESS);
        injection.arm("cuEventQuery", R::CUDA_ERROR_INVALID_VALUE);
        assert!(matches!(
            injection.apply(
                "cuEventQuery",
                Err::<u8, _>(DriverError(R::CUDA_ERROR_NOT_READY))
            ),
            Err(DriverError(R::CUDA_ERROR_INVALID_VALUE))
        ));
    }
}

/// CUDA の device に触る、driver の結果に sticky error を差し込んだときのロストへの移しの試験（TASK-194）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
mod sticky_error_device_tests {
    use super::*;
    use cudarc::driver::sys::CUresult as R;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(60);

    /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
    const COUNT: &str =
        "extern \"C\" __global__ void count(unsigned int* out) { atomicAdd(out, 1u); }";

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// `COUNT` の入力。
    fn count() -> PipelineInput<'static> {
        PipelineInput::CudaC {
            source: COUNT,
            entry_point: "count",
        }
    }

    /// ロストの通知が受けた理由の列。
    fn notices(d: &CudaDevice) -> Arc<Mutex<Vec<DeviceLostReason>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        d.set_lost_callback(Box::new(move |reason| {
            sink.lock().expect("notices").push(reason);
        }));
        seen
    }

    /// 完了の callback が受けた状態の列と、その callback。
    fn states() -> (Arc<Mutex<Vec<CompletionState>>>, CompletionCallback) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        (
            seen,
            Box::new(move |state| sink.lock().expect("states").push(state)),
        )
    }

    fn reason(code: R) -> DeviceLostReason {
        sticky_lost_reason(code).expect("sticky")
    }

    /// 前の状態を作ってから `arm` を呼び、差し込んだ後の操作を 1 つ呼ぶ。`arm` は `op` の名前の呼び出しの結果を差し替える。
    struct Case {
        name: &'static str,
        op: &'static str,
        run: fn(&CudaDevice, &dyn Fn()) -> Result<(), ContractError>,
    }

    /// `COUNT` のパイプラインと、`out` に束縛した 1 件の dispatch を記録した記録先。
    fn counted(d: &CudaDevice, out: &BufferHandle) -> CommandEncoder {
        let p = d
            .create_pipeline(count(), &BindingLayout::new(vec![0]))
            .expect("pipeline");
        let mut e = d.create_encoder();
        d.dispatch(&mut e, &p, &[Binding::new(0, out, 0)], [1, 1, 1])
            .expect("dispatch");
        e
    }

    const CASES: [Case; 16] = [
        Case {
            name: "allocate",
            op: "alloc_zeros",
            run: |d, arm| {
                arm();
                d.allocate(64, rw()).map(|_| ())
            },
        },
        Case {
            name: "allocate",
            op: "synchronize",
            run: |d, arm| {
                arm();
                d.allocate(64, rw()).map(|_| ())
            },
        },
        Case {
            name: "upload",
            op: "memcpy_htod",
            run: |d, arm| {
                let h = d.allocate(64, rw()).expect("allocate");
                arm();
                d.upload(&h, 0, &[1u8; 64])
            },
        },
        Case {
            name: "download_blocking",
            op: "memcpy_dtoh",
            run: |d, arm| {
                let h = d.allocate(64, rw()).expect("allocate");
                arm();
                d.download_blocking(&h, 0, 64).map(|_| ())
            },
        },
        Case {
            name: "download_blocking",
            op: "synchronize",
            run: |d, arm| {
                let h = d.allocate(64, rw()).expect("allocate");
                arm();
                d.download_blocking(&h, 0, 64).map(|_| ())
            },
        },
        Case {
            name: "create_pipeline",
            op: "bind_to_thread",
            run: |d, arm| {
                arm();
                d.create_pipeline(count(), &BindingLayout::new(vec![0]))
                    .map(|_| ())
            },
        },
        Case {
            name: "create_pipeline",
            op: "cuModuleLoadData",
            run: |d, arm| {
                arm();
                d.create_pipeline(count(), &BindingLayout::new(vec![0]))
                    .map(|_| ())
            },
        },
        Case {
            name: "create_pipeline",
            op: "cuModuleGetFunction",
            run: |d, arm| {
                arm();
                d.create_pipeline(count(), &BindingLayout::new(vec![0]))
                    .map(|_| ())
            },
        },
        Case {
            name: "submit",
            op: "record_event",
            run: |d, arm| {
                arm();
                d.submit(d.create_encoder(), &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a dispatch",
            op: "bind_to_thread",
            run: |d, arm| {
                let out = d.allocate(64, rw()).expect("allocate");
                let e = counted(d, &out);
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a dispatch",
            op: "cuFuncGetParamInfo",
            run: |d, arm| {
                let out = d.allocate(64, rw()).expect("allocate");
                let e = counted(d, &out);
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a dispatch",
            op: "device_ptr",
            run: |d, arm| {
                let out = d.allocate(64, rw()).expect("allocate");
                let e = counted(d, &out);
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a dispatch",
            op: "cuLaunchKernel",
            run: |d, arm| {
                let out = d.allocate(64, rw()).expect("allocate");
                let e = counted(d, &out);
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a copy",
            op: "memcpy_dtod",
            run: |d, arm| {
                let a = d.allocate(64, rw()).expect("allocate");
                let b = d.allocate(64, rw()).expect("allocate");
                let mut e = d.create_encoder();
                d.copy_buffer_to_buffer(&mut e, &a, 0, &b, 0, 64)
                    .expect("copy");
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit of a clear",
            op: "memset_zeros",
            run: |d, arm| {
                let a = d.allocate(64, rw()).expect("allocate");
                let mut e = d.create_encoder();
                d.clear_buffer(&mut e, &a, 0, 64).expect("clear");
                arm();
                d.submit(e, &[]).map(|_| ())
            },
        },
        Case {
            name: "submit with an armed gate",
            op: "launch_host_function",
            run: |d, arm| {
                assert_eq!(d.arm_gate(), Ok(()));
                arm();
                d.submit(d.create_encoder(), &[]).map(|_| ())
            },
        },
    ];

    /// `wait_blocking` の待ちの経路。門で止めた投入を待つ。
    fn wait_case(d: &CudaDevice, arm: &dyn Fn()) -> Result<(), ContractError> {
        assert_eq!(d.arm_gate(), Ok(()));
        let t = d.submit(d.create_encoder(), &[]).expect("submit");
        arm();
        d.wait_blocking(t, None)
    }

    // DEV-143
    /// 17 の呼び出しの経路のどれでも、sticky error を受けた呼び出しは移した後の世代の `DeviceLost` を返し、
    /// 世代が 1 回だけ進み、ロストの通知が受けたエラーの名前の `Unrecoverable` で 1 回届く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_sticky_error_on_each_call_path_returns_device_lost_and_notifies_once() {
        within(|| {
            let wait = Case {
                name: "wait_blocking",
                op: "event_synchronize",
                run: wait_case,
            };
            for case in CASES.into_iter().chain([wait]) {
                let label = format!("{} / {}", case.name, case.op);
                let d = device();
                let seen = notices(&d);
                let before = d.generation();
                let got = (case.run)(&d, &|| {
                    d.injection.arm(case.op, R::CUDA_ERROR_ILLEGAL_ADDRESS)
                });
                let after = d.generation();
                assert!(after > before, "{label}");
                assert_eq!(
                    got,
                    Err(ContractError::DeviceLost { generation: after }),
                    "{label}"
                );
                assert_eq!(
                    *seen.lock().expect("notices"),
                    vec![reason(R::CUDA_ERROR_ILLEGAL_ADDRESS)],
                    "{label}"
                );
                assert_eq!(d.open_gate(), Ok(()));
            }
        });
    }

    // DEV-143
    /// `free` のゼロ化の積みで sticky error を受けると、device はロストへ移り、`free` が戻るまでに通知が 1 回届く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_sticky_error_while_freeing_loses_the_device() {
        within(|| {
            for op in ["memset_zeros", "record_event"] {
                let d = device();
                let seen = notices(&d);
                let before = d.generation();
                let h = d.allocate(64, rw()).expect("allocate");
                d.injection.arm(op, R::CUDA_ERROR_ILLEGAL_ADDRESS);
                d.free(h);
                let generation = d.generation();
                assert!(generation > before, "{op}");
                assert!(d.is_lost(), "{op}");
                assert_eq!(
                    *seen.lock().expect("notices"),
                    vec![reason(R::CUDA_ERROR_ILLEGAL_ADDRESS)],
                    "{op}"
                );
                assert_eq!(
                    d.allocate(64, rw()).map(|_| ()),
                    Err(ContractError::DeviceLost { generation }),
                    "{op}"
                );
            }
        });
    }

    // DEV-146
    /// sticky error の後は、同じ device のどの操作も `DeviceLost`（`poll` は `Lost`）で、世代は動かず、通知は増えない。
    /// ロストの前に登録した完了の callback は、受けた呼び出しの中で、ロストの通知の後に `Lost` を 1 回受ける。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn after_a_sticky_error_every_operation_returns_device_lost() {
        within(|| {
            let d = device();
            let seen = notices(&d);
            let h = d.allocate(64, rw()).expect("allocate");
            assert_eq!(d.arm_gate(), Ok(()));
            let t = d.submit(d.create_encoder(), &[]).expect("submit");
            // 完了の callback は、受けた状態と、その時点でロストの通知が届いていた数を積む。
            let registered = Arc::new(Mutex::new(Vec::new()));
            let (sink, noticed) = (Arc::clone(&registered), Arc::clone(&seen));
            d.on_complete(
                copy_of(&t),
                Box::new(move |state| {
                    let count = noticed.lock().expect("notices").len();
                    sink.lock().expect("states").push((state, count));
                }),
            );
            assert_eq!(*registered.lock().expect("states"), Vec::new());
            d.injection.arm("record_event", R::CUDA_ERROR_LAUNCH_FAILED);
            let lost = d.submit(d.create_encoder(), &[]);
            let generation = d.generation();
            assert_eq!(lost, Err(ContractError::DeviceLost { generation }));
            assert_eq!(
                *registered.lock().expect("states"),
                vec![(CompletionState::Lost, 1)]
            );
            for _ in 0..2 {
                let expected = Err(ContractError::DeviceLost { generation });
                assert_eq!(d.allocate(64, rw()).map(|_| ()), expected);
                assert_eq!(d.upload(&h, 0, &[1u8; 64]), expected);
                assert_eq!(d.download_blocking(&h, 0, 64).map(|_| ()), expected);
                assert_eq!(
                    d.create_pipeline(count(), &BindingLayout::new(vec![0]))
                        .map(|_| ()),
                    expected
                );
                assert_eq!(d.submit(d.create_encoder(), &[]).map(|_| ()), expected);
                assert_eq!(d.wait_blocking(copy_of(&t), None), expected);
                assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
                let (later, callback) = states();
                d.on_complete(copy_of(&t), callback);
                assert_eq!(*later.lock().expect("states"), vec![CompletionState::Lost]);
                assert_eq!(d.generation(), generation);
            }
            assert_eq!(
                *seen.lock().expect("notices"),
                vec![reason(R::CUDA_ERROR_LAUNCH_FAILED)]
            );
            assert_eq!(
                *registered.lock().expect("states"),
                vec![(CompletionState::Lost, 1)]
            );
            assert_eq!(d.open_gate(), Ok(()));
        });
    }

    // DEV-143
    /// 投入の完了の問い合わせが sticky error を受けると、`poll` は `Lost` を返し、device はロストへ移り、通知が 1 回届く。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_sticky_error_from_the_event_query_loses_the_device() {
        within(|| {
            let d = device();
            let seen = notices(&d);
            let before = d.generation();
            assert_eq!(d.arm_gate(), Ok(()));
            let t = d.submit(d.create_encoder(), &[]).expect("submit");
            d.injection
                .arm("cuEventQuery", R::CUDA_ERROR_MISALIGNED_ADDRESS);
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
            let generation = d.generation();
            assert!(generation > before);
            assert_eq!(
                *seen.lock().expect("notices"),
                vec![reason(R::CUDA_ERROR_MISALIGNED_ADDRESS)]
            );
            assert_eq!(
                d.allocate(64, rw()).map(|_| ()),
                Err(ContractError::DeviceLost { generation })
            );
            assert_eq!(d.open_gate(), Ok(()));
        });
    }

    // DEV-143
    /// 11 の値のどれを受けても、通知の理由はその値の名前と説明の `Unrecoverable` で、呼び出しは `DeviceLost`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn every_sticky_code_is_reported_with_its_own_name() {
        within(|| {
            for code in [
                R::CUDA_ERROR_ILLEGAL_ADDRESS,
                R::CUDA_ERROR_LAUNCH_TIMEOUT,
                R::CUDA_ERROR_ASSERT,
                R::CUDA_ERROR_HARDWARE_STACK_ERROR,
                R::CUDA_ERROR_ILLEGAL_INSTRUCTION,
                R::CUDA_ERROR_MISALIGNED_ADDRESS,
                R::CUDA_ERROR_INVALID_ADDRESS_SPACE,
                R::CUDA_ERROR_INVALID_PC,
                R::CUDA_ERROR_LAUNCH_FAILED,
                R::CUDA_ERROR_MPS_CLIENT_TERMINATED,
                R::CUDA_ERROR_EXTERNAL_DEVICE,
            ] {
                let d = device();
                let seen = notices(&d);
                d.injection.arm("record_event", code);
                let got = d.submit(d.create_encoder(), &[]).map(|_| ());
                assert_eq!(
                    got,
                    Err(ContractError::DeviceLost {
                        generation: d.generation()
                    }),
                    "{code:?}"
                );
                assert_eq!(
                    *seen.lock().expect("notices"),
                    vec![reason(code)],
                    "{code:?}"
                );
            }
        });
    }

    // DEV-143
    /// sticky error でない失敗は、これまでどおり `BackendFailure` で、device はロストへ移らず、通知は届かず、次の投入は通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_non_sticky_error_keeps_the_device() {
        within(|| {
            let d = device();
            let seen = notices(&d);
            let before = d.generation();
            d.injection.arm("record_event", R::CUDA_ERROR_INVALID_VALUE);
            let got = d.submit(d.create_encoder(), &[]).map(|_| ());
            assert_eq!(
                got,
                Err(ContractError::BackendFailure {
                    op: "record_event",
                    backend: BACKEND,
                    detail: format!("{:?}", DriverError(R::CUDA_ERROR_INVALID_VALUE)),
                })
            );
            assert!(!d.is_lost());
            assert_eq!(d.generation(), before);
            assert_eq!(*seen.lock().expect("notices"), Vec::new());
            let t = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(d.wait_blocking(t, None), Ok(()));
        });
    }
}

/// CUDA の device に触る、`pipeline_cache_key` の試験（TASK-538）。device の無い環境では流さない。
#[cfg(test)]
mod cache_key_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    const NOOP_C: &str = "extern \"C\" __global__ void noop() {}";

    // ART-40
    /// device が保持した版の値は、独立に問い合わせ直した値と同じで、`CudaC`・`Ptx` のキーは保持した値から組み立てた値になる。
    /// `CudaC` のキーの `driver_version`・`compiler_version` は、問い合わせ直した値の `sha256_u64` と直に照らす。
    /// 2 回呼んでも同じキーを返し、`CudaC` のパイプラインも作れる。`Ptx` のキーの `options_hash` は、context から問い合わせ直した
    /// compute capability の `sm=<major>.<minor>` の `sha256_u64` と直に照らす。キーの欄の値を 1 行ずつ出す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn keys_follow_the_held_versions_and_are_stable() {
        within(|| {
            let d = device();
            let driver = query_driver_version().map_err(|e| e.0);
            assert_eq!(Ok(d.driver_version), driver);
            let driver = driver.expect("cuDriverGetVersion");
            let nvrtc = read_nvrtc_version(nvrtc_library_present(), query_nvrtc_version);
            assert_eq!(d.nvrtc_version, nvrtc);
            let NvrtcVersion::Known { major, minor } = nvrtc else {
                panic!("NVRTC version: {nvrtc:?}");
            };
            let cuda_c = PipelineInput::CudaC {
                source: NOOP_C,
                entry_point: "noop",
            };
            let key = d.pipeline_cache_key(&cuda_c, false).expect("CudaC key");
            assert_eq!(
                Some(key),
                cuda_cache_key(
                    &cuda_c,
                    false,
                    d.compute_capability,
                    d.driver_version,
                    d.nvrtc_version
                )
            );
            assert_eq!(d.pipeline_cache_key(&cuda_c, false), Some(key));
            assert_eq!(
                key.driver_version,
                Some(sha256_u64(driver.to_string().as_bytes()))
            );
            assert_eq!(
                key.compiler_version,
                sha256_u64(format!("nvrtc {major}.{minor}").as_bytes())
            );
            let layout = BindingLayout::new(vec![]);
            d.create_pipeline(cuda_c, &layout).expect("CudaC pipeline");
            let ptx = PipelineInput::Ptx {
                source: ".version 7.0\n.target sm_52\n.address_size 64\n.visible .entry noop()\n{\n\tret;\n}\n",
                entry_point: "noop",
            };
            let ptx_key = d.pipeline_cache_key(&ptx, true).expect("Ptx key");
            assert_eq!(Some(ptx_key.compiler_version), ptx_key.driver_version);
            assert_eq!(ptx_key.driver_version, key.driver_version);
            let capability = d
                .stream
                .context()
                .compute_capability()
                .expect("compute capability");
            assert_eq!(d.compute_capability, capability);
            assert_eq!(
                ptx_key.options_hash,
                sha256_u64(format!("sm={}.{}", capability.0, capability.1).as_bytes())
            );
            println!("cuda-c key: {key:?}");
            println!("ptx key: {ptx_key:?}");
        });
    }
}

/// 仮引数の情報の取り出しの、device に触らない試験（TASK-532）。
#[cfg(test)]
mod kernel_param_tests {
    use super::*;

    fn param(offset: usize, size: usize) -> KernelParam {
        KernelParam { offset, size }
    }

    /// device の口 `kernel_params` の受ける値と返す値の型。
    #[test]
    fn the_device_entry_takes_a_function_and_returns_the_params() {
        let _: fn(&CudaDevice, &CudaFunction) -> Result<Vec<KernelParam>, ContractError> =
            CudaDevice::kernel_params;
    }

    /// 保持した版が 12040 より前なら `op` が `kernel_params` の `Unsupported`、12040 以上なら通す。
    #[test]
    fn the_gate_passes_from_driver_12040() {
        let unsupported = Err(ContractError::Unsupported {
            op: "kernel_params",
            backend: BACKEND,
        });
        assert_eq!(kernel_param_info_gate(12039), unsupported);
        assert_eq!(kernel_param_info_gate(0), unsupported);
        assert_eq!(kernel_param_info_gate(-1), unsupported);
        assert_eq!(kernel_param_info_gate(12040), Ok(()));
        assert_eq!(kernel_param_info_gate(13000), Ok(()));
    }

    /// 番号 0 から順に問い、最初に `None` が返った番号で止める。問う回数は仮引数の数 + 1。
    #[test]
    fn params_are_collected_up_to_the_first_missing_index() {
        let table = [
            param(0, 8),
            param(8, 8),
            param(16, 8),
            param(24, 4),
            param(28, 4),
            param(32, 4),
        ];
        let mut asked = Vec::new();
        let collected = collect_kernel_params(|index| {
            asked.push(index);
            Ok(table.get(index).copied())
        });
        assert_eq!(collected, Ok(table.to_vec()));
        assert_eq!(asked, vec![0, 1, 2, 3, 4, 5, 6]);

        let mut asked = Vec::new();
        let collected = collect_kernel_params(|index| {
            asked.push(index);
            Ok(None)
        });
        assert_eq!(collected, Ok(Vec::new()));
        assert_eq!(asked, vec![0]);
    }

    /// 問合せの失敗は、その番号で止めてそのまま返す。
    #[test]
    fn a_query_failure_stops_and_is_returned_as_is() {
        let failure = ContractError::BackendFailure {
            op: "cuFuncGetParamInfo",
            backend: BACKEND,
            detail: "CUDA_ERROR_UNKNOWN".into(),
        };
        let mut asked = Vec::new();
        let collected = collect_kernel_params(|index| {
            asked.push(index);
            if index == 1 {
                Err(failure.clone())
            } else {
                Ok(Some(param(0, 8)))
            }
        });
        assert_eq!(collected, Err(failure));
        assert_eq!(asked, vec![0, 1]);
    }

    /// 番号 0 から 32764 までの 32765 回を問うても `None` が返らなければ `BackendFailure`。32764 番で `None` なら 32764 個を返す。
    #[test]
    fn a_kernel_past_the_query_limit_is_a_backend_failure() {
        let mut calls = 0_usize;
        let collected = collect_kernel_params(|_| {
            calls += 1;
            Ok(Some(param(0, 1)))
        });
        assert_eq!(
            collected,
            Err(ContractError::BackendFailure {
                op: "cuFuncGetParamInfo",
                backend: BACKEND,
                detail: "the kernel reports more than 32764 parameters".into(),
            })
        );
        assert_eq!(calls, 32765);

        let collected = collect_kernel_params(|index| Ok((index < 32764).then(|| param(index, 1))));
        assert_eq!(collected.map(|params| params.len()), Ok(32764));
    }
}

/// CUDA の device に触る、仮引数の情報の取り出しの試験（TASK-532）。device の無い環境では流さない。
#[cfg(test)]
mod kernel_param_device_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 引数の順は slot 0〜5（3 つのバッファと 3 つの `unsigned int`）。
    const GEMM_SOURCE: &str = "extern \"C\" __global__ void gemm_main(const float* a, const float* b, float* c, unsigned int m, unsigned int k, unsigned int n) { unsigned int col = blockIdx.x * blockDim.x + threadIdx.x; unsigned int row = blockIdx.y * blockDim.y + threadIdx.y; if (row < m && col < n) { float acc = 0.0f; for (unsigned int p = 0; p < k; ++p) { acc = fmaf(a[row * k + p], b[p * n + col], acc); } c[row * n + col] = acc; } }";

    /// 引数の順は slot 0〜2（2 つのバッファと 1 つの `unsigned int`）。
    const RELU_SOURCE: &str = "extern \"C\" __global__ void elementwise_relu_main(const float* input, float* output, unsigned int length) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < length) { float x = input[i]; output[i] = x > 0.0f ? x : 0.0f; } }";

    /// 引数の順は slot 0〜4（3 つのバッファと 2 つの `unsigned int`）。
    const TOPK_SOURCE: &str = "__device__ unsigned int order_key(float x) { unsigned int u = __float_as_uint(x); return (u & 0x80000000u) ? ~u : (u | 0x80000000u); } __device__ bool finite_bits(float x) { return (__float_as_uint(x) & 0x7f800000u) != 0x7f800000u; } extern \"C\" __global__ void topk_partial_main(const float* scores, unsigned int* out_indices, float* out_scores, unsigned int n, unsigned int k) { if (blockIdx.x != 0 || threadIdx.x != 0) { return; } bool have_prev = false; unsigned int prev_key = 0; unsigned int prev_slot = 0; for (unsigned int r = 0; r < k; ++r) { bool found = false; unsigned int best_key = 0; unsigned int best_slot = 0; for (unsigned int i = 0; i < n; ++i) { float x = scores[i]; if (!finite_bits(x)) { continue; } unsigned int key = order_key(x); bool after = !have_prev || key < prev_key || (key == prev_key && i > prev_slot); if (!after) { continue; } if (!found || key > best_key || (key == best_key && i < best_slot)) { found = true; best_key = key; best_slot = i; } } if (found) { out_indices[r] = best_slot; out_scores[r] = scores[best_slot]; have_prev = true; prev_key = best_key; prev_slot = best_slot; } else { out_indices[r] = 0xffffffffu; out_scores[r] = 0.0f; } } }";

    fn param(offset: usize, size: usize) -> KernelParam {
        KernelParam { offset, size }
    }

    /// `source` の `entry` を `CudaC` の入力で slot 0〜`slots - 1` のパイプラインにし、表に置いた関数を返す。
    fn function_of(d: &CudaDevice, source: &str, entry: &str, slots: u32) -> CudaFunction {
        let layout = BindingLayout::new((0..slots).collect());
        let handle = d
            .create_pipeline(
                PipelineInput::CudaC {
                    source,
                    entry_point: entry,
                },
                &layout,
            )
            .expect("CudaC pipeline");
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .get(&handle.__backend_id())
            .map(|entry| entry._function.clone())
            .expect("pipeline entry")
    }

    /// `function_of` の関数の仮引数の並びを返す。
    fn params_of(d: &CudaDevice, source: &str, entry: &str, slots: u32) -> Vec<KernelParam> {
        d.kernel_params(&function_of(d, source, entry, slots))
            .expect("kernel params")
    }

    // ART-60
    /// `gemm_main` の仮引数は 6 つで、位置と大きさは 3 つのバッファが 8 バイト、3 つの `unsigned int` が 4 バイトの並び。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn gemm_params_are_three_buffers_and_three_u32() {
        within(|| {
            let d = device();
            assert_eq!(
                params_of(&d, GEMM_SOURCE, "gemm_main", 6),
                vec![
                    param(0, 8),
                    param(8, 8),
                    param(16, 8),
                    param(24, 4),
                    param(28, 4),
                    param(32, 4),
                ]
            );
        });
    }

    // ART-60
    /// `elementwise_relu_main` の仮引数は 3 つで、2 つのバッファが 8 バイト、1 つの `unsigned int` が 4 バイトの並び。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn relu_params_are_two_buffers_and_one_u32() {
        within(|| {
            let d = device();
            assert_eq!(
                params_of(&d, RELU_SOURCE, "elementwise_relu_main", 3),
                vec![param(0, 8), param(8, 8), param(16, 4)]
            );
        });
    }

    // ART-60
    /// `topk_partial_main` の仮引数は 5 つで、3 つのバッファが 8 バイト、2 つの `unsigned int` が 4 バイトの並び。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn topk_params_are_three_buffers_and_two_u32() {
        within(|| {
            let d = device();
            assert_eq!(
                params_of(&d, TOPK_SOURCE, "topk_partial_main", 5),
                vec![
                    param(0, 8),
                    param(8, 8),
                    param(16, 8),
                    param(24, 4),
                    param(28, 4),
                ]
            );
        });
    }

    /// 開いた device の保持した driver の版を 12039 にすると、`kernel_params` は `op` が `kernel_params` の `Unsupported`。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_old_driver_version_is_unsupported() {
        within(|| {
            let mut d = device();
            let function = function_of(&d, RELU_SOURCE, "elementwise_relu_main", 3);
            d.driver_version = 12039;
            assert_eq!(
                d.kernel_params(&function),
                Err(ContractError::Unsupported {
                    op: "kernel_params",
                    backend: BACKEND,
                })
            );
        });
    }
}

/// 能力の表の外部メモリの 3 機能と表示の時刻の行の、device に触らない試験（TASK-1227）。
#[cfg(test)]
mod vulkan_only_feature_tests {
    use super::*;
    use fandhe_silicon_core::capability::KeyList;

    const EXTERNAL_MEMORY_KEYS: [FeatureId; 3] = [
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
        FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    ];

    /// 捕捉した値を読まない規則（`NoApi`・`ProvidedByVulkan`）か。
    fn ignores_the_snapshot(rule: CudaRule) -> bool {
        matches!(rule, CudaRule::NoApi | CudaRule::ProvidedByVulkan)
    }

    /// 3 つの鍵は、表に `NoApi` の規則の行を 1 つずつ持つ。
    #[test]
    fn the_three_keys_have_no_api_rows() {
        for key in EXTERNAL_MEMORY_KEYS {
            let rows: Vec<CudaRule> = CUDA_FEATURE_TABLE
                .iter()
                .filter(|row| row.feature == key)
                .map(|row| row.rule)
                .collect();
            assert_eq!(rows, vec![CudaRule::NoApi], "{key:?}");
        }
    }

    /// 3 つの鍵は、どの compute capability・属性の捕捉でも `Unsupported`・`NoApi`・根拠なしを返す。
    #[test]
    fn the_three_keys_are_no_api_for_every_snapshot() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        };
        for key in EXTERNAL_MEMORY_KEYS {
            for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
                for map in [None, Some(false), Some(true)] {
                    let snapshot = CapabilitySnapshot {
                        compute_capability: cc,
                        can_map_host_memory: map,
                    };
                    assert_eq!(
                        cuda_capability_of(&snapshot, key),
                        expected,
                        "{key:?} {cc:?} {map:?}"
                    );
                }
            }
        }
    }

    /// `ProvidedByVulkan` の規則の行は、表示の時刻の鍵と 5 つのラスタライズ・ブレンドの鍵の 6 行で、表示の時刻の鍵の行は 1 つ。
    #[test]
    fn the_display_timing_key_has_the_only_provided_by_vulkan_row() {
        let keys: Vec<FeatureId> = CUDA_FEATURE_TABLE
            .iter()
            .filter(|row| row.rule == CudaRule::ProvidedByVulkan)
            .map(|row| row.feature)
            .collect();
        assert_eq!(
            keys,
            vec![
                FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
                FEATURE_POLYGON_MODE_LINE,
                FEATURE_POLYGON_MODE_POINT,
                FEATURE_CONSERVATIVE_RASTERIZATION,
                FEATURE_DEPTH_CLIP_CONTROL,
                FEATURE_DUAL_SOURCE_BLENDING,
            ]
        );
        assert_eq!(
            CUDA_FEATURE_TABLE
                .iter()
                .filter(|row| row.feature == FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING)
                .count(),
            1
        );
    }

    /// 4 つの鍵の一覧の中で、`ProvidedBySameGpu` を返す鍵は表示の時刻と 5 つのラスタライズ・ブレンドの鍵の 6 つだけで、どの compute capability・属性の捕捉でも
    /// `Unsupported`・`backend` が `Vulkan`・根拠なしを返す。
    #[test]
    fn only_the_display_timing_key_is_provided_by_vulkan_for_every_snapshot() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            }),
            evidence: None,
        };
        for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
            for map in [None, Some(false), Some(true)] {
                let snapshot = CapabilitySnapshot {
                    compute_capability: cc,
                    can_map_host_memory: map,
                };
                let mut provided = Vec::new();
                for list in [
                    KeyList::Features,
                    KeyList::Downlevel,
                    KeyList::Limits,
                    KeyList::TextureFormats,
                ] {
                    for &key in list.keys() {
                        let q = cuda_capability_of(&snapshot, key);
                        if matches!(
                            q.unsupported_reason,
                            Some(UnsupportedReason::ProvidedBySameGpu { .. })
                        ) {
                            provided.push((key, q));
                        }
                    }
                }
                assert_eq!(
                    provided,
                    vec![
                        (FEATURE_POLYGON_MODE_LINE, expected),
                        (FEATURE_POLYGON_MODE_POINT, expected),
                        (FEATURE_CONSERVATIVE_RASTERIZATION, expected),
                        (FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING, expected),
                        (FEATURE_DEPTH_CLIP_CONTROL, expected),
                        (FEATURE_DUAL_SOURCE_BLENDING, expected),
                    ],
                    "{cc:?} {map:?}"
                );
            }
        }
    }

    /// `NoApi`・`ProvidedByVulkan` のほかの表の 8 行の鍵と規則。
    #[test]
    fn the_other_seven_rows_keep_their_keys_and_rules() {
        let rows: Vec<(FeatureId, CudaRule)> = CUDA_FEATURE_TABLE
            .iter()
            .filter(|row| !ignores_the_snapshot(row.rule))
            .map(|row| (row.feature, row.rule))
            .collect();
        assert_eq!(
            rows,
            vec![
                (
                    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
                    CudaRule::MinComputeCapability { major: 7, minor: 0 }
                ),
                (
                    FEATURE_SHADER_F16,
                    CudaRule::MinComputeCapability { major: 5, minor: 3 }
                ),
                (
                    FEATURE_SUBGROUP,
                    CudaRule::MinComputeCapability { major: 5, minor: 0 }
                ),
                (
                    FEATURE_SUBGROUP_BARRIER,
                    CudaRule::MinComputeCapability { major: 7, minor: 0 }
                ),
                (
                    FEATURE_SUBGROUP_VERTEX,
                    CudaRule::MinComputeCapability { major: 5, minor: 0 }
                ),
                (
                    FEATURE_SHADER_FLOAT32_ATOMIC,
                    CudaRule::MinComputeCapability { major: 2, minor: 0 }
                ),
                (FEATURE_MAPPABLE_PRIMARY_BUFFERS, CudaRule::CanMapHostMemory),
                (
                    FEATURE_IMMEDIATES,
                    CudaRule::VendorTable(VendorSource {
                        document: "CUDA C++ Programming Guide",
                        version: "12.6",
                        section: "14.5.10.3 Function Parameters",
                    })
                ),
            ]
        );
    }

    /// `NoApi`・`ProvidedByVulkan` のほかの表の 8 行は、compute capability が 7.5 より低ければ、属性によらず
    /// `Unsupported`・`NotSupported`・`RuntimeApi` を返す。
    #[test]
    fn the_other_rows_are_not_supported_below_7_5() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        };
        for row in CUDA_FEATURE_TABLE
            .iter()
            .filter(|row| !ignores_the_snapshot(row.rule))
        {
            for cc in [(1, 0), (5, 3), (7, 0), (7, 4)] {
                for map in [None, Some(false), Some(true)] {
                    let snapshot = CapabilitySnapshot {
                        compute_capability: cc,
                        can_map_host_memory: map,
                    };
                    assert_eq!(
                        cuda_capability_of(&snapshot, row.feature),
                        expected,
                        "{:?} {cc:?} {map:?}",
                        row.feature
                    );
                }
            }
        }
    }
}

/// 能力の表の資料を根拠にする行の、device に触らない試験（TASK-146）。
#[cfg(test)]
mod vendor_table_tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_QUERY_KEYS;

    const MAPS: [Option<bool>; 3] = [None, Some(false), Some(true)];

    fn query(cc: (i32, i32), map: Option<bool>, feature: FeatureId) -> CapabilityQuery {
        let snapshot = CapabilitySnapshot {
            compute_capability: cc,
            can_map_host_memory: map,
        };
        cuda_capability_of(&snapshot, feature)
    }

    fn vendor_row(vendor: VendorSource, source: &'static str) -> FeatureRow<CudaRule> {
        FeatureRow {
            feature: FEATURE_IMMEDIATES,
            rule: CudaRule::VendorTable(vendor),
            source,
        }
    }

    const FILLED: VendorSource = VendorSource {
        document: "d",
        version: "1",
        section: "s",
    };

    /// 7.5 以上の compute capability では、属性によらず `S1`・理由なし・`StaticVendorTable`（DEV-90）。
    #[test]
    fn immediates_are_s1_from_the_vendor_table_at_7_5_and_above() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::StaticVendorTable),
        };
        for cc in [(7, 5), (8, 0), (9, 0), (99, 9)] {
            for map in MAPS {
                assert_eq!(
                    query(cc, map, FEATURE_IMMEDIATES),
                    expected,
                    "{cc:?} {map:?}"
                );
            }
        }
    }

    /// 7.5 より低い compute capability では、資料の表より床の値が先に決まる。
    #[test]
    fn immediates_are_not_supported_below_7_5() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        };
        for cc in [(1, 0), (5, 3), (7, 0), (7, 4)] {
            for map in MAPS {
                assert_eq!(
                    query(cc, map, FEATURE_IMMEDIATES),
                    expected,
                    "{cc:?} {map:?}"
                );
            }
        }
    }

    /// 鍵の一覧の中で、`S1` か `StaticVendorTable` を返す鍵は `FEATURE_IMMEDIATES` だけで、2 つは必ず組になる。
    #[test]
    fn only_vendor_rows_return_s1_and_the_static_vendor_table() {
        for &key in FEATURE_QUERY_KEYS {
            for cc in [(1, 0), (7, 4), (7, 5), (9, 0)] {
                for map in MAPS {
                    let q = query(cc, map, key);
                    let is_vendor = key == FEATURE_IMMEDIATES && cc >= MIN_COMPUTE_CAPABILITY;
                    assert_eq!(q.level == CapabilityLevel::S1, is_vendor, "{key:?} {cc:?}");
                    assert_eq!(
                        q.evidence == Some(CapabilityEvidence::StaticVendorTable),
                        is_vendor,
                        "{key:?} {cc:?}"
                    );
                }
            }
        }
    }

    /// 資料を根拠にする行の `source` は、資料の名前・版・節をつないだ文字列と等しい。
    #[test]
    fn the_source_of_a_vendor_row_joins_document_version_and_section() {
        let mut vendor_rows = 0;
        for row in &CUDA_FEATURE_TABLE {
            if let CudaRule::VendorTable(v) = row.rule {
                vendor_rows += 1;
                assert_eq!(
                    row.source,
                    format!("{} {}: {}", v.document, v.version, v.section),
                    "{:?}",
                    row.feature
                );
            }
        }
        assert_eq!(vendor_rows, 1);
    }

    /// 資料の名前・版・節・`source` のどれかが空か空白だけの行があると、表の検査が偽になる。
    #[test]
    fn a_vendor_row_without_a_document_version_or_section_is_refused() {
        assert!(vendor_sources_are_filled(&[]));
        assert!(vendor_sources_are_filled(&[vendor_row(FILLED, "d 1: s")]));
        for blank in ["", " ", "\t\n"] {
            let rows = [
                vendor_row(
                    VendorSource {
                        document: blank,
                        ..FILLED
                    },
                    "d 1: s",
                ),
                vendor_row(
                    VendorSource {
                        version: blank,
                        ..FILLED
                    },
                    "d 1: s",
                ),
                vendor_row(
                    VendorSource {
                        section: blank,
                        ..FILLED
                    },
                    "d 1: s",
                ),
                vendor_row(FILLED, blank),
            ];
            for row in rows {
                assert!(!vendor_sources_are_filled(&[row]), "{row:?}");
                // 先頭の行が埋まっていても、後ろの行まで見る。
                assert!(
                    !vendor_sources_are_filled(&[vendor_row(FILLED, "d 1: s"), row]),
                    "{row:?}"
                );
            }
        }
    }
}

/// 能力の表の外部メモリの 3 機能と表示の時刻の行の、device の要る試験（TASK-1227）。device の無い環境では流さない。
#[cfg(test)]
mod vulkan_only_feature_device_tests {
    use super::*;

    fn device() -> Box<dyn Device> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("request")
    }

    /// 開いた device の `query_ex` が `Unsupported`・渡した理由・根拠なしで、`query` が `Unsupported`。値を 1 行で標準出力に出す。
    fn assert_unsupported_over_the_device(key: FeatureId, reason: UnsupportedReason) {
        let d = device();
        let q = d.query_ex(key);
        assert_eq!(
            q,
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(reason),
                evidence: None,
            },
            "{key:?}"
        );
        assert_eq!(d.query(key), CapabilityLevel::Unsupported, "{key:?}");
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }

    // COVF-136
    /// `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn external_memory_fd_is_no_api_over_the_device() {
        assert_unsupported_over_the_device(
            FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
            UnsupportedReason::NoApi,
        );
    }

    // COVF-140
    /// `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn external_memory_win32_is_no_api_over_the_device() {
        assert_unsupported_over_the_device(
            FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
            UnsupportedReason::NoApi,
        );
    }

    // COVF-178
    /// `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn external_memory_dma_buf_is_no_api_over_the_device() {
        assert_unsupported_over_the_device(
            FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
            UnsupportedReason::NoApi,
        );
    }

    // COVF-179
    /// `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn google_display_timing_is_provided_by_vulkan_over_the_device() {
        assert_unsupported_over_the_device(
            FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
            UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            },
        );
    }
}

/// 宣言と仮引数の数・大きさの照らし（C2）の、device に触らない試験（TASK-458）。
#[cfg(test)]
mod declared_param_tests {
    use super::*;
    use fandhe_silicon_core::execution::DType;

    fn param(offset: usize, size: usize) -> KernelParam {
        KernelParam { offset, size }
    }

    /// `shape` を行優先で詰めた stride。次元数が `shape` と同じなので、`validate_declared_operands` の C3 を通る。
    /// この module と `declared_param_device_tests` の宣言が使う形（0・1 次元と、列が 4・2 の 2 次元）だけを持つ。
    fn packed_stride(shape: &[u64]) -> &'static [i64] {
        match shape {
            [] => &[],
            [_] => &[1],
            [_, 4] => &[4, 1],
            [_, 2] => &[2, 1],
            _ => panic!("no packed stride for shape {shape:?}"),
        }
    }

    /// 試験の宣言 1 件。stride は `packed_stride`。`declared_param_device_tests` も使う。
    pub(super) fn spec(slot: u32, dtype: DType, shape: &[u64]) -> OperandSpec<'_> {
        OperandSpec {
            slot,
            dtype,
            shape,
            stride: packed_stride(shape),
            alignment: 4,
        }
    }

    /// `gemm_main` に合う 6 件（3 つのバッファを `F32` の 4×4、3 つの定数を `U32` の 1 要素）。
    pub(super) fn gemm_declared() -> [OperandSpec<'static>; 6] {
        [
            spec(0, DType::F32, &[4, 4]),
            spec(1, DType::F32, &[4, 4]),
            spec(2, DType::F32, &[4, 4]),
            spec(3, DType::U32, &[1]),
            spec(4, DType::U32, &[1]),
            spec(5, DType::U32, &[1]),
        ]
    }

    /// `elementwise_relu_main` に合う 3 件。
    pub(super) fn relu_declared() -> [OperandSpec<'static>; 3] {
        [
            spec(0, DType::F32, &[16]),
            spec(1, DType::F32, &[16]),
            spec(2, DType::U32, &[1]),
        ]
    }

    /// `topk_partial_main` に合う 5 件。
    pub(super) fn topk_declared() -> [OperandSpec<'static>; 5] {
        [
            spec(0, DType::F32, &[16]),
            spec(1, DType::U32, &[4]),
            spec(2, DType::F32, &[4]),
            spec(3, DType::U32, &[1]),
            spec(4, DType::U32, &[1]),
        ]
    }

    /// `gemm_main` の slot 3（`m`）を `U32` の 2 要素（8 バイト）で宣言した 6 件。
    pub(super) fn gemm_with_eight_byte_m() -> [OperandSpec<'static>; 6] {
        [
            spec(0, DType::F32, &[4, 4]),
            spec(1, DType::F32, &[4, 4]),
            spec(2, DType::F32, &[4, 4]),
            spec(3, DType::U32, &[2]),
            spec(4, DType::U32, &[1]),
            spec(5, DType::U32, &[1]),
        ]
    }

    /// `elementwise_relu_main` の 3 つの仮引数より 1 件少ない 2 件。
    pub(super) fn relu_short() -> [OperandSpec<'static>; 2] {
        [spec(0, DType::F32, &[16]), spec(1, DType::F32, &[16])]
    }

    fn c2(message: &str) -> Result<(), ContractError> {
        Err(ContractError::InvalidArgument(message.to_string()))
    }

    /// `gemm_main`（3 つのバッファと 3 つの `unsigned int`）の仮引数の並び。
    fn gemm_params() -> Vec<KernelParam> {
        vec![
            param(0, 8),
            param(8, 8),
            param(16, 8),
            param(24, 4),
            param(28, 4),
            param(32, 4),
        ]
    }

    /// `elementwise_relu_main`（2 つのバッファと 1 つの `unsigned int`）の仮引数の並び。
    fn relu_params() -> Vec<KernelParam> {
        vec![param(0, 8), param(8, 8), param(16, 4)]
    }

    /// `topk_partial_main`（3 つのバッファと 2 つの `unsigned int`）の仮引数の並び。
    fn topk_params() -> Vec<KernelParam> {
        vec![
            param(0, 8),
            param(8, 8),
            param(16, 8),
            param(24, 4),
            param(28, 4),
        ]
    }

    /// バッファの束縛の仮引数は 8 バイト。
    #[test]
    fn a_buffer_param_is_eight_bytes() {
        assert_eq!(BUFFER_PARAM_BYTES, 8);
    }

    /// 3 つのカーネルの仮引数の並びは、バッファを `F32`・`U32` の配列、定数を `U32` の 1 要素とした宣言と合う。
    #[test]
    fn the_three_kernels_match_their_declarations() {
        assert_eq!(
            check_declared_params(&gemm_declared(), &gemm_params()),
            Ok(())
        );
        assert_eq!(
            check_declared_params(&relu_declared(), &relu_params()),
            Ok(())
        );
        assert_eq!(
            check_declared_params(&topk_declared(), &topk_params()),
            Ok(())
        );
    }

    /// 入口を通す試験の宣言（3 つのカーネルに合う宣言・`m` を 8 バイトにした宣言・1 件少ない宣言）は、slot を 0 から
    /// 件数だけ並べた配置で `validate_declared_operands`（C1・C3）を通る。入口の照らしが C2 まで届く前提を device なしで確かめる。
    #[test]
    fn the_entry_test_declarations_pass_c1_and_c3() {
        let gemm = gemm_declared();
        let relu = relu_declared();
        let topk = topk_declared();
        let eight_byte_m = gemm_with_eight_byte_m();
        let short = relu_short();
        let sets: [&[OperandSpec<'_>]; 5] = [&gemm, &relu, &topk, &eight_byte_m, &short];
        for declared in sets {
            let slots = u32::try_from(declared.len()).expect("slot count");
            assert_eq!(
                validate_declared_operands(declared, &BindingLayout::new((0..slots).collect())),
                Ok(())
            );
        }
    }

    /// 仮引数の位置は照らさない。位置だけが違う並びでも通す。
    #[test]
    fn param_offsets_are_not_compared() {
        let moved = [param(0, 8), param(0, 8), param(64, 4)];
        assert_eq!(check_declared_params(&relu_declared(), &moved), Ok(()));
    }

    /// `gemm_main` の `m`（slot 3）を 8 バイトで宣言すると、先頭が `C2:` の `InvalidArgument`。
    #[test]
    fn an_eight_byte_m_is_rejected() {
        assert_eq!(
            check_declared_params(&gemm_with_eight_byte_m(), &gemm_params()),
            c2(
                "C2: slot 3: kernel parameter 3 takes 4 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer"
            )
        );
    }

    /// 宣言の件数と仮引数の数が違えば、先頭が `C2:` の `InvalidArgument`。どちらも 0 なら通す。
    #[test]
    fn a_count_mismatch_is_rejected() {
        let two = relu_short();
        assert_eq!(
            check_declared_params(&two, &relu_params()),
            c2("C2: the kernel takes 3 parameters but the declaration has 2")
        );
        let four = [
            spec(0, DType::F32, &[16]),
            spec(1, DType::F32, &[16]),
            spec(2, DType::U32, &[1]),
            spec(3, DType::U32, &[1]),
        ];
        assert_eq!(
            check_declared_params(&four, &relu_params()),
            c2("C2: the kernel takes 3 parameters but the declaration has 4")
        );
        assert_eq!(
            check_declared_params(&two[..1], &[]),
            c2("C2: the kernel takes 0 parameters but the declaration has 1")
        );
        assert_eq!(check_declared_params(&[], &[]), Ok(()));
    }

    /// 宣言は `slot` の昇順に並べた位置で仮引数と対応する。渡した順ではない。
    #[test]
    fn declarations_are_ordered_by_slot() {
        let shuffled = [
            spec(7, DType::U32, &[1]),
            spec(3, DType::F32, &[16]),
            spec(5, DType::F32, &[16]),
        ];
        assert_eq!(check_declared_params(&shuffled, &relu_params()), Ok(()));
        let constant_first = [
            spec(0, DType::U32, &[1]),
            spec(1, DType::F32, &[16]),
            spec(2, DType::F32, &[16]),
        ];
        assert_eq!(
            check_declared_params(&constant_first, &relu_params()),
            c2(
                "C2: slot 2: kernel parameter 2 takes 4 bytes, which is neither the declared 64 bytes nor the 8 bytes of a buffer"
            )
        );
    }

    /// 同じ `slot` の宣言は拒まず、渡された順を保って並べる。
    #[test]
    fn duplicate_slots_keep_the_given_order() {
        let params = [param(0, 8), param(8, 4)];
        let small_first = [spec(1, DType::U32, &[1]), spec(1, DType::F32, &[4])];
        assert_eq!(
            check_declared_params(&small_first, &params),
            c2(
                "C2: slot 1: kernel parameter 1 takes 4 bytes, which is neither the declared 16 bytes nor the 8 bytes of a buffer"
            )
        );
        let large_first = [spec(1, DType::F32, &[4]), spec(1, DType::U32, &[1])];
        assert_eq!(check_declared_params(&large_first, &params), Ok(()));
    }

    /// 8 バイトでない仮引数は、宣言から求めたバイト数と等しいときだけ通す。
    #[test]
    fn a_constant_matches_its_declared_bytes() {
        assert_eq!(
            check_declared_params(&[spec(0, DType::F16, &[1])], &[param(0, 2)]),
            Ok(())
        );
        assert_eq!(
            check_declared_params(&[spec(0, DType::Bool, &[])], &[param(0, 1)]),
            Ok(())
        );
        assert_eq!(
            check_declared_params(&[spec(0, DType::U32, &[3])], &[param(0, 12)]),
            Ok(())
        );
        assert_eq!(
            check_declared_params(&[spec(0, DType::F32, &[2])], &[param(0, 16)]),
            c2(
                "C2: slot 0: kernel parameter 0 takes 16 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer"
            )
        );
    }

    /// バイト数が `u64` をあふれる宣言は、8 バイトの仮引数とだけ合う。
    #[test]
    fn an_overflowing_declaration_matches_only_a_buffer() {
        let overflowing = [spec(0, DType::F32, &[u64::MAX, 2])];
        assert_eq!(check_declared_params(&overflowing, &[param(0, 8)]), Ok(()));
        assert_eq!(
            check_declared_params(&overflowing, &[param(0, 4)]),
            c2(
                "C2: slot 0: kernel parameter 0 takes 4 bytes, which is neither the declared size (overflows u64) nor the 8 bytes of a buffer"
            )
        );
    }

    /// 保持した版が 12040 より前なら、呼んだ入口の `op` の `Unsupported`。12040 以上なら通す。
    #[test]
    fn the_c2_gate_names_the_entry() {
        for op in [C2_OP_CHECKED, C2_OP_CHECKED_WITH_REQUIREMENTS] {
            let unsupported = Err(ContractError::Unsupported {
                op,
                backend: BACKEND,
            });
            assert_eq!(c2_gate(op, 12039), unsupported);
            assert_eq!(c2_gate(op, 0), unsupported);
            assert_eq!(c2_gate(op, -1), unsupported);
            assert_eq!(c2_gate(op, 12040), Ok(()));
            assert_eq!(c2_gate(op, 13000), Ok(()));
        }
        assert_eq!(C2_OP_CHECKED, "create_pipeline_checked(C2)");
        assert_eq!(
            C2_OP_CHECKED_WITH_REQUIREMENTS,
            "create_pipeline_checked_with_requirements(C2)"
        );
    }

    // COMP-52
    /// C2 は宣言の型を比べず、大きさだけを比べる。4 バイトの定数の slot の型を同じ大きさの別の型に替えても通り、
    /// 大きさを替えると拒む（TASK-812）。
    #[test]
    fn a_declared_type_is_not_compared_only_the_byte_size() {
        let base = gemm_declared();
        assert_eq!(check_declared_params(&base, &gemm_params()), Ok(()));
        for other in [DType::F32, DType::I32] {
            let mut swapped = gemm_declared();
            for s in &mut swapped[3..] {
                s.dtype = other;
            }
            for i in 3..6 {
                assert_ne!(swapped[i].dtype, base[i].dtype);
                assert_eq!(required_bytes(&swapped[i]), required_bytes(&base[i]));
            }
            assert_eq!(
                validate_declared_operands(&swapped, &BindingLayout::new((0..6).collect())),
                Ok(())
            );
            assert_eq!(check_declared_params(&swapped, &gemm_params()), Ok(()));
        }
        assert_eq!(
            check_declared_params(&gemm_with_eight_byte_m(), &gemm_params()),
            c2(
                "C2: slot 3: kernel parameter 3 takes 4 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer"
            )
        );
    }
}

/// CUDA の device に触る、宣言とカーネルの仮引数の照らしの試験（TASK-458）。device の無い環境では流さない。
#[cfg(test)]
mod declared_param_device_tests {
    use super::declared_param_tests::{
        gemm_declared, gemm_with_eight_byte_m, relu_declared, relu_short, topk_declared,
    };
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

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

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    /// 引数の順は slot 0〜5（3 つのバッファと 3 つの `unsigned int`）。
    const GEMM_SOURCE: &str = "extern \"C\" __global__ void gemm_main(const float* a, const float* b, float* c, unsigned int m, unsigned int k, unsigned int n) { unsigned int col = blockIdx.x * blockDim.x + threadIdx.x; unsigned int row = blockIdx.y * blockDim.y + threadIdx.y; if (row < m && col < n) { float acc = 0.0f; for (unsigned int p = 0; p < k; ++p) { acc = fmaf(a[row * k + p], b[p * n + col], acc); } c[row * n + col] = acc; } }";

    /// 引数の順は slot 0〜2（2 つのバッファと 1 つの `unsigned int`）。
    const RELU_SOURCE: &str = "extern \"C\" __global__ void elementwise_relu_main(const float* input, float* output, unsigned int length) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < length) { float x = input[i]; output[i] = x > 0.0f ? x : 0.0f; } }";

    /// 引数の順は slot 0〜4（3 つのバッファと 2 つの `unsigned int`）。
    const TOPK_SOURCE: &str = "__device__ unsigned int order_key(float x) { unsigned int u = __float_as_uint(x); return (u & 0x80000000u) ? ~u : (u | 0x80000000u); } __device__ bool finite_bits(float x) { return (__float_as_uint(x) & 0x7f800000u) != 0x7f800000u; } extern \"C\" __global__ void topk_partial_main(const float* scores, unsigned int* out_indices, float* out_scores, unsigned int n, unsigned int k) { if (blockIdx.x != 0 || threadIdx.x != 0) { return; } bool have_prev = false; unsigned int prev_key = 0; unsigned int prev_slot = 0; for (unsigned int r = 0; r < k; ++r) { bool found = false; unsigned int best_key = 0; unsigned int best_slot = 0; for (unsigned int i = 0; i < n; ++i) { float x = scores[i]; if (!finite_bits(x)) { continue; } unsigned int key = order_key(x); bool after = !have_prev || key < prev_key || (key == prev_key && i > prev_slot); if (!after) { continue; } if (!found || key > best_key || (key == best_key && i < best_slot)) { found = true; best_key = key; best_slot = i; } } if (found) { out_indices[r] = best_slot; out_scores[r] = scores[best_slot]; have_prev = true; prev_key = best_key; prev_slot = best_slot; } else { out_indices[r] = 0xffffffffu; out_scores[r] = 0.0f; } } }";

    fn cuda_c<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
        PipelineInput::CudaC {
            source,
            entry_point,
        }
    }

    fn layout(slots: u32) -> BindingLayout {
        BindingLayout::new((0..slots).collect())
    }

    fn table_len(d: &CudaDevice) -> usize {
        d.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .map
            .len()
    }

    fn calls_of(d: &CudaDevice) -> (u64, u64) {
        (
            d.nvrtc_calls.load(Ordering::SeqCst),
            d.pipeline_driver_calls.load(Ordering::SeqCst),
        )
    }

    /// `gemm_with_eight_byte_m`（`declared_param_tests` の宣言）に返る文言。
    const EIGHT_BYTE_M: &str = "C2: slot 3: kernel parameter 3 takes 4 bytes, which is neither the declared 8 bytes nor the 8 bytes of a buffer";

    // BIND-49
    /// 3 つのカーネルは、仮引数の数と大きさが合う宣言で `create_pipeline_checked` を通り、この device のパイプラインを
    /// 1 つずつ表に足す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_three_kernels_pass_the_checked_entry() {
        within(|| {
            let d = device();
            let gemm = gemm_declared();
            let relu = relu_declared();
            let topk = topk_declared();
            let cases: [(&str, &str, &[OperandSpec<'_>]); 3] = [
                (GEMM_SOURCE, "gemm_main", &gemm),
                (RELU_SOURCE, "elementwise_relu_main", &relu),
                (TOPK_SOURCE, "topk_partial_main", &topk),
            ];
            for (source, entry, declared) in cases {
                let before = table_len(&d);
                let slots = u32::try_from(declared.len()).expect("slot count");
                let h = d
                    .create_pipeline_checked(cuda_c(source, entry), &layout(slots), declared)
                    .expect(entry);
                assert_eq!(h.__backend_device_id(), d.id, "{entry}");
                assert_eq!(table_len(&d), before + 1, "{entry}");
            }
        });
    }

    // BIND-49
    /// `gemm_main` の `m` を 8 バイトで宣言すると、`create_pipeline_checked` は先頭が `C2:` の `InvalidArgument` を返し、
    /// パイプラインの表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_eight_byte_m_is_rejected_and_adds_no_pipeline() {
        within(|| {
            let d = device();
            let before = table_len(&d);
            let declared = gemm_with_eight_byte_m();
            assert_eq!(
                d.create_pipeline_checked(cuda_c(GEMM_SOURCE, "gemm_main"), &layout(6), &declared)
                    .map(|_| ()),
                Err(ContractError::InvalidArgument(EIGHT_BYTE_M.to_string()))
            );
            assert_eq!(table_len(&d), before);
        });
    }

    /// `create_pipeline_checked_with_requirements` も、`m` を 8 バイトで宣言すると同じ `InvalidArgument` を返し、表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_entry_with_requirements_also_rejects_an_eight_byte_m() {
        within(|| {
            let d = device();
            let before = table_len(&d);
            let declared = gemm_with_eight_byte_m();
            assert_eq!(
                d.create_pipeline_checked_with_requirements(
                    cuda_c(GEMM_SOURCE, "gemm_main"),
                    &layout(6),
                    &declared,
                    &[],
                )
                .map(|_| ()),
                Err(ContractError::InvalidArgument(EIGHT_BYTE_M.to_string()))
            );
            assert_eq!(table_len(&d), before);
        });
    }

    /// 配置と宣言が 2 件で、カーネルの仮引数が 3 つなら、件数の `C2:` の `InvalidArgument` を返し、表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_declaration_shorter_than_the_kernel_is_rejected() {
        within(|| {
            let d = device();
            let before = table_len(&d);
            let declared = relu_short();
            assert_eq!(
                d.create_pipeline_checked(
                    cuda_c(RELU_SOURCE, "elementwise_relu_main"),
                    &layout(2),
                    &declared,
                )
                .map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "C2: the kernel takes 3 parameters but the declaration has 2".to_string()
                ))
            );
            assert_eq!(table_len(&d), before);
        });
    }

    /// 保持した driver の版を 12039 にすると、2 つの入口は入口ごとの `op` の `Unsupported` を返す。NVRTC の呼び出し口にも
    /// モジュールの読み込みにも入らず、表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_old_driver_is_unsupported_before_compiling() {
        within(|| {
            let mut d = device();
            d.driver_version = 12039;
            let before = (table_len(&d), calls_of(&d));
            let declared = relu_declared();
            let input = || cuda_c(RELU_SOURCE, "elementwise_relu_main");
            assert_eq!(
                d.create_pipeline_checked(input(), &layout(3), &declared)
                    .map(|_| ()),
                Err(ContractError::Unsupported {
                    op: "create_pipeline_checked(C2)",
                    backend: BACKEND,
                })
            );
            assert_eq!(
                d.create_pipeline_checked_with_requirements(input(), &layout(3), &declared, &[])
                    .map(|_| ()),
                Err(ContractError::Unsupported {
                    op: "create_pipeline_checked_with_requirements(C2)",
                    backend: BACKEND,
                })
            );
            assert_eq!((table_len(&d), calls_of(&d)), before);
        });
    }

    // COMP-52
    /// 同じ大きさで型だけが違う宣言でも、`create_pipeline_checked` は成功し、この device のパイプラインを表に 1 つ足す
    /// （TASK-812）。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_declaration_of_another_type_with_the_same_bytes_passes_the_checked_entry() {
        within(|| {
            let d = device();
            for other in [
                fandhe_silicon_core::execution::DType::F32,
                fandhe_silicon_core::execution::DType::I32,
            ] {
                let mut declared = gemm_declared();
                for s in &mut declared[3..] {
                    s.dtype = other;
                }
                let before = table_len(&d);
                let h = d
                    .create_pipeline_checked(
                        cuda_c(GEMM_SOURCE, "gemm_main"),
                        &layout(6),
                        &declared,
                    )
                    .expect("gemm_main");
                assert_eq!(h.__backend_device_id(), d.id);
                assert_eq!(table_len(&d), before + 1);
            }
        });
    }

    /// `source` を `compile_cuda_c` で PTX のテキストにする。device の NVRTC の呼び出し口を通らない。
    fn ptx_of(d: &CudaDevice, source: &str) -> String {
        compile_cuda_c(source, d.compute_capability)
            .expect("NVRTC")
            .to_src()
    }

    /// `elementwise_relu_main` の PTX のテキストを `Ptx` の入力で渡す。
    fn relu_ptx(text: &str) -> PipelineInput<'_> {
        PipelineInput::Ptx {
            source: text,
            entry_point: "elementwise_relu_main",
        }
    }

    /// `Ptx` の入力に slot 2 つの配置と合う宣言 3 件を渡すと、`create_pipeline_checked` は件数の `C1:` の
    /// `InvalidArgument` を返す。NVRTC の呼び出し口にもモジュールの読み込みにも入らず、表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_ptx_input_with_a_count_mismatch_is_rejected_before_loading() {
        within(|| {
            let d = device();
            let text = ptx_of(&d, RELU_SOURCE);
            assert!(text.contains(".entry elementwise_relu_main"));
            let before = (table_len(&d), calls_of(&d));
            let declared = relu_declared();
            assert_eq!(
                d.create_pipeline_checked(relu_ptx(&text), &layout(2), &declared)
                    .map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "C1: declared count (3) differs from BindingLayout.slots count (2)".to_string()
                ))
            );
            assert_eq!((table_len(&d), calls_of(&d)), before);
        });
    }

    /// `Ptx` の入力に slot 3 つの配置と、合う宣言 3 件のうち slot 0 の stride だけを 2 次元にした宣言を渡すと、
    /// `create_pipeline_checked` は次元数の `C3:` の `InvalidArgument` を返す。NVRTC の呼び出し口にもモジュールの
    /// 読み込みにも入らず、表に何も足さない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_ptx_input_with_a_dimension_mismatch_is_rejected_before_loading() {
        within(|| {
            let d = device();
            let text = ptx_of(&d, RELU_SOURCE);
            assert!(text.contains(".entry elementwise_relu_main"));
            let before = (table_len(&d), calls_of(&d));
            let mut declared = relu_declared();
            declared[0].stride = &[16, 1];
            assert_eq!(
                d.create_pipeline_checked(relu_ptx(&text), &layout(3), &declared)
                    .map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "C3: slot 0: shape has 1 dimensions but stride has 2".to_string()
                ))
            );
            assert_eq!((table_len(&d), calls_of(&d)), before);
        });
    }
}

/// 能力の一覧・形式単位・表示先の鍵の、device に触らない試験（TASK-181）。
#[cfg(test)]
mod capability_list_tests {
    use super::*;
    use fandhe_silicon_core::capability::KeyList;
    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;
    use fandhe_silicon_core::texture_format::TextureFormat;
    use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_QUERY_KEYS;

    const LISTS: [KeyList; 4] = [
        KeyList::Features,
        KeyList::Downlevel,
        KeyList::Limits,
        KeyList::TextureFormats,
    ];

    /// 試験の中だけの能力の問合せ。`query`・`query_ex` は CUDA の表から引き、一覧と形式単位は既定の実装のまま。
    struct TableCaps(CapabilitySnapshot);

    impl Capabilities for TableCaps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            cuda_capability_of(&self.0, feature).level
        }

        fn limits(&self) -> &LimitsTable {
            static LIMITS: LimitsTable = LimitsTable {
                max_buffer_bytes: 1,
                max_dispatch_dims: [1, 1, 1],
                max_texture_size: 0,
            };
            &LIMITS
        }

        fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
            cuda_capability_of(&self.0, feature)
        }
    }

    /// compute capability 6 値と、ホストメモリのマップの可否の属性 3 値（不明・偽・真）の組。
    fn snapshots() -> Vec<CapabilitySnapshot> {
        let mut out = Vec::new();
        for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
            for map in [None, Some(false), Some(true)] {
                out.push(CapabilitySnapshot {
                    compute_capability: cc,
                    can_map_host_memory: map,
                });
            }
        }
        out
    }

    const WEBGPU_PORTS: [FeatureId; 2] = [WEBGPU_DEVICE_PORT, WEBGPU_HANDLE_PORT];

    /// probe の捕捉なし・全通過・全不通過の 3 通り。
    fn probes() -> [(&'static str, Option<CudaProbeSnapshot>); 3] {
        [
            ("none", None),
            (
                "all-passed",
                Some(CudaProbeSnapshot::from_passed(
                    [true; CUDA_PROBE_TABLE.len()],
                )),
            ),
            (
                "all-failed",
                Some(CudaProbeSnapshot::from_passed(
                    [false; CUDA_PROBE_TABLE.len()],
                )),
            ),
        ]
    }

    // TASK-155 のポインタ。
    /// WebGPU の 2 つの口の鍵は、どの捕捉・probe でも `WEBGPU_PORT_UNSUPPORTED`。
    #[test]
    fn webgpu_ports_return_the_unsupported_value_for_every_capture() {
        for snapshot in snapshots() {
            for key in WEBGPU_PORTS {
                assert_eq!(
                    cuda_capability_of(&snapshot, key),
                    WEBGPU_PORT_UNSUPPORTED,
                    "{key:?} {snapshot:?}"
                );
                for (name, probe) in probes() {
                    assert_eq!(
                        cuda_capability_with_probe(&snapshot, probe.as_ref(), key),
                        WEBGPU_PORT_UNSUPPORTED,
                        "{key:?} {snapshot:?} {name}"
                    );
                }
            }
        }
    }

    // TASK-155 のポインタ。
    /// 2 つの鍵は 4 つの鍵の一覧にも、機能の表・probe の表にも無い。
    #[test]
    fn webgpu_ports_are_outside_every_key_list_and_table() {
        for key in WEBGPU_PORTS {
            for list in LISTS {
                assert!(!list.keys().contains(&key), "{list:?} {key:?}");
            }
            assert!(
                fandhe_silicon_core::capability_table::find_row(&CUDA_FEATURE_TABLE, key).is_none(),
                "{key:?}"
            );
            assert!(
                CUDA_PROBE_TABLE.iter().all(|row| row.feature != key),
                "{key:?}"
            );
        }
    }

    // TASK-155 のポインタ。
    /// 全捕捉と probe の 3 通りで、共通の検査 `check_webgpu_ports` が `Ok`。
    #[cfg(feature = "test-support")]
    #[test]
    fn webgpu_ports_pass_the_common_check() {
        use fandhe_silicon_core::capability_rule::check_webgpu_ports;

        struct Probed(CapabilitySnapshot, Option<CudaProbeSnapshot>);

        impl Capabilities for Probed {
            fn query(&self, feature: FeatureId) -> CapabilityLevel {
                self.query_ex(feature).level
            }

            fn limits(&self) -> &LimitsTable {
                static LIMITS: LimitsTable = LimitsTable {
                    max_buffer_bytes: 1,
                    max_dispatch_dims: [1, 1, 1],
                    max_texture_size: 0,
                };
                &LIMITS
            }

            fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
                cuda_capability_with_probe(&self.0, self.1.as_ref(), feature)
            }
        }

        for snapshot in snapshots() {
            assert_eq!(
                check_webgpu_ports(&TableCaps(snapshot)),
                Ok(()),
                "{snapshot:?}"
            );
            for (name, probe) in probes() {
                assert_eq!(
                    check_webgpu_ports(&Probed(snapshot, probe)),
                    Ok(()),
                    "{snapshot:?} {name}"
                );
            }
        }
    }

    /// 4 つの一覧のどれでも、`query_list` の長さと鍵の並びが `keys()` と同じで、各要素の値が同じ鍵の `query_ex` と等しい。
    #[test]
    fn query_list_matches_query_ex_for_every_snapshot() {
        for snapshot in snapshots() {
            let caps = TableCaps(snapshot);
            for list in LISTS {
                let keys = list.keys();
                let rows = caps.query_list(list);
                assert_eq!(rows.len(), keys.len(), "{list:?} {snapshot:?}");
                for (&key, (row_key, row)) in keys.iter().zip(rows.iter()) {
                    assert_eq!(*row_key, key, "{list:?} {snapshot:?}");
                    assert_eq!(*row, caps.query_ex(key), "{list:?} {key:?} {snapshot:?}");
                }
            }
        }
    }

    /// 全形式で、`texture_format_features(format).format_query()` が同じ位置の形式の鍵の `query_ex` と等しい。
    #[test]
    fn texture_format_unit_matches_the_format_key_for_every_snapshot() {
        let formats = TextureFormat::all();
        assert_eq!(formats.len(), TEXTURE_FORMAT_QUERY_KEYS.len());
        for snapshot in snapshots() {
            let caps = TableCaps(snapshot);
            for (&format, &key) in formats.iter().zip(TEXTURE_FORMAT_QUERY_KEYS.iter()) {
                assert_eq!(
                    caps.texture_format_features(format).format_query(),
                    caps.query_ex(key),
                    "{format:?} {snapshot:?}"
                );
            }
        }
    }

    /// 表示先の鍵の段階は、どの捕捉でも `Unsupported`。
    #[test]
    fn surface_key_is_unsupported_for_every_snapshot() {
        for snapshot in snapshots() {
            let caps = TableCaps(snapshot);
            assert_eq!(
                caps.query_ex(FEATURE_SURFACE).level,
                CapabilityLevel::Unsupported,
                "{snapshot:?}"
            );
            assert_eq!(
                caps.query(FEATURE_SURFACE),
                CapabilityLevel::Unsupported,
                "{snapshot:?}"
            );
        }
    }

    /// 4 つの一覧の全部の鍵と表示先の鍵が、どの捕捉でも共通の規則の検査を通る。
    #[cfg(feature = "test-support")]
    #[test]
    fn every_listed_key_passes_the_common_rules() {
        use fandhe_silicon_core::capability_rule::check_query_ex;

        for snapshot in snapshots() {
            let caps = TableCaps(snapshot);
            for list in LISTS {
                for &key in list.keys() {
                    assert_eq!(
                        check_query_ex(&caps, key),
                        Ok(caps.query_ex(key)),
                        "{list:?} {key:?} {snapshot:?}"
                    );
                }
            }
            assert_eq!(
                check_query_ex(&caps, FEATURE_SURFACE),
                Ok(caps.query_ex(FEATURE_SURFACE)),
                "{snapshot:?}"
            );
        }
    }
}

/// 上限の 3 項目を、開いた device から読み直した値と照らす device の要る試験（TASK-181）。device の無い環境では流さない。
#[cfg(test)]
mod capability_list_device_tests {
    use super::*;
    use cudarc::driver::sys::CUdevice_attribute as Attr;

    /// `max_dispatch_dims` が grid の各軸の上限の属性、`max_buffer_bytes` が総メモリ量、`max_texture_size` が 0。
    /// `limits:` の行を標準出力に出す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn limits_of_an_opened_device_follow_an_independent_query() {
        let d = open_device(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device");
        let ctx = d.stream.context();
        let grid = [
            Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_X,
            Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_Y,
            Attr::CU_DEVICE_ATTRIBUTE_MAX_GRID_DIM_Z,
        ]
        .map(|attr| ctx.attribute(attr).expect("attribute"));
        let total = ctx.total_mem().expect("total_mem");
        let mem_info = ctx.mem_get_info().ok();
        let limits = *d.limits();
        println!(
            "limits: max_buffer_bytes={} max_dispatch_dims={:?} max_texture_size={} native_total_mem={total} native_max_grid_dim={grid:?} native_mem_get_info={mem_info:?}",
            limits.max_buffer_bytes, limits.max_dispatch_dims, limits.max_texture_size
        );
        assert_eq!(
            limits.max_dispatch_dims,
            grid.map(|v| u32::try_from(v).expect("grid dim"))
        );
        assert_eq!(
            limits.max_buffer_bytes,
            u64::try_from(total).expect("total_mem")
        );
        assert_eq!(limits.max_texture_size, 0);
    }
}

/// 契約の `CudaC` の経路で同じ CUDA C を繰り返し作り、NVRTC が返した PTX の再現を測る試験（TASK-536）。
/// 経路は `create_pipeline` で、PTX は外から見えないので、`compile_with_nvrtc` が試験のビルドだけで積む SHA-256 を読む。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "test-support"))]
mod cudac_reproduce_device_tests {
    use super::*;
    use crate::cuda_ptx_device_tests::{
        GEMM_ENTRY, GEMM_SOURCE, RELU_ENTRY, RELU_SOURCE, TOPK_ENTRY, TOPK_SOURCE, hex,
    };
    use std::sync::mpsc;
    use std::time::Duration;

    /// 試験の上限。2 つの device の作成と、30 回の NVRTC の呼び出しを含む。
    const LIMIT: Duration = Duration::from_secs(60);
    /// device の数。順に作り、前のものを落としてから次を作る。
    const DEVICES: usize = 2;
    /// device ごと・演算ごとの生成の回数。
    const RUNS: usize = 5;
    /// 演算ごとの標本の数。
    const PER_OP: usize = DEVICES * RUNS;

    const OPS: [(&str, &str, u32); 3] = [
        (GEMM_ENTRY, GEMM_SOURCE, 6),
        (RELU_ENTRY, RELU_SOURCE, 3),
        (TOPK_ENTRY, TOPK_SOURCE, 5),
    ];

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

    /// 標本 1 つの行。頭は `ptx-contract` で、1/2 の `ptx entry=` の行とは読み違えない。
    fn sample_line(entry: &str, sha256: &[u8; 32], device: usize, run: usize) -> String {
        format!(
            "ptx-contract entry={entry} sha256={} device={device} run={run}",
            hex(sha256)
        )
    }

    /// 演算ごとの要約の行。
    fn summary_line(entry: &str, shas: &[[u8; 32]]) -> String {
        format!(
            "ptx-contract entry={entry} samples={} identical={}",
            shas.len(),
            identical(shas)
        )
    }

    /// 標本が 1 つ以上で、すべて同じか。
    fn identical(shas: &[[u8; 32]]) -> bool {
        shas.split_first()
            .is_some_and(|(first, rest)| rest.iter().all(|s| s == first))
    }

    #[test]
    fn identical_is_true_only_for_a_non_empty_set_of_equal_hashes() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert!(identical(&[a]));
        assert!(identical(&[a, a, a]));
        assert!(!identical(&[a, a, b]));
        assert!(!identical(&[b, a]));
        assert!(!identical(&[]));
    }

    #[test]
    fn lines_use_the_contract_head_and_hold_no_path_or_name() {
        let sha = [0xabu8; 32];
        let l = sample_line("gemm_main", &sha, 1, 4);
        assert_eq!(
            l,
            format!(
                "ptx-contract entry=gemm_main sha256={} device=1 run=4",
                "ab".repeat(32)
            )
        );
        assert!(!l.contains("ptx entry="));
        let s = summary_line("gemm_main", &[sha, sha]);
        assert_eq!(s, "ptx-contract entry=gemm_main samples=2 identical=true");
        assert!(summary_line("x", &[sha, [0u8; 32]]).ends_with("identical=false"));
        assert!(!s.contains("ptx entry="));
    }

    #[test]
    fn the_plan_is_two_devices_five_runs_and_ten_samples_per_operation() {
        assert_eq!((DEVICES, RUNS, PER_OP, OPS.len() * PER_OP), (2, 5, 10, 30));
    }

    fn device() -> CudaDevice {
        open_device(DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("CUDA device")
    }

    fn hashes(d: &CudaDevice) -> Vec<[u8; 32]> {
        d.nvrtc_ptx_hashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    // ART-36
    /// 2 つの device を順に作り、device ごとに 3 演算を 5 回ずつ `CudaC` で作る（演算ごとに 10 個、計 30 個）。
    /// 全部の生成が成功し、毎回 NVRTC を通って（呼び出しの回数と積んだ SHA-256 の数が生成の回数と等しく）、
    /// SHA-256 が演算ごとに揃ったかは出力するだけで合否にしない。NVRTC に渡すオプションは `compile_options` の
    /// 試験（`compile_options_are_only_the_gpu_architecture`）が `--gpu-architecture` だけと照らしている。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_c_pipelines_are_created_through_nvrtc_each_time_and_their_ptx_hashes_are_printed() {
        within(|| {
            let mut per_op: Vec<Vec<[u8; 32]>> = vec![Vec::new(); OPS.len()];
            for device_index in 0..DEVICES {
                let d = device();
                let mut handles = Vec::new();
                for run in 0..RUNS {
                    for (op, (entry, source, slots)) in OPS.iter().enumerate() {
                        let before = hashes(&d).len();
                        let layout = BindingLayout::new((0..*slots).collect());
                        let h = d
                            .create_pipeline(
                                PipelineInput::CudaC {
                                    source,
                                    entry_point: entry,
                                },
                                &layout,
                            )
                            .expect("cuda c pipeline");
                        handles.push(h);
                        let after = hashes(&d);
                        assert_eq!(after.len(), before + 1, "{entry}");
                        let sha = after[before];
                        println!("{}", sample_line(entry, &sha, device_index, run));
                        per_op[op].push(sha);
                    }
                }
                let made = (RUNS * OPS.len()) as u64;
                assert_eq!(d.nvrtc_calls.load(Ordering::SeqCst), made);
                assert_eq!(hashes(&d).len() as u64, made);
                // 作ったパイプラインは device と一緒に落とす（既存の試験と同じ）。
                drop(handles);
                drop(d);
            }
            for (op, (entry, _, _)) in OPS.iter().enumerate() {
                assert_eq!(per_op[op].len(), PER_OP, "{entry}");
                println!("{}", summary_line(entry, &per_op[op]));
            }
        });
    }
}

/// CUDA の device に触る、呼び出しの誤りの後・差し込んだ実行時エラーの後・模擬のロストの後の継続の試験（TASK-294）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod recovery_device_tests {
    use super::*;
    use fandhe_silicon_core::error::CompletionStateEx;
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 確保の長さ。
    const LEN: u64 = 64;

    /// ロストの通知が受けた値。
    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Lost(DeviceLostReason),
    }

    /// 受けた値を呼ばれた順に溜める入れ物。
    type Log = Arc<Mutex<Vec<Event>>>;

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

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn device() -> CudaDevice {
        open_device(request()).expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    /// ロストの通知に、受けた理由を `log` へ足す関数を登録する。
    fn register(d: &CudaDevice, log: &Log) {
        let sink = Arc::clone(log);
        d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(Event::Lost(r))));
    }

    fn pattern() -> Vec<u8> {
        (0..LEN)
            .map(|i| (i as u8).wrapping_mul(5).wrapping_add(1))
            .collect()
    }

    /// 世代・確保の呼び出し数・再利用の一覧の件数・`pending_release_count` の値。
    fn counters(d: &CudaDevice) -> (u64, u64, usize, Option<u64>) {
        (
            d.generation(),
            d.test_native_allocation_calls(),
            d.test_pool_len(),
            d.pending_release_count(),
        )
    }

    /// 確保・upload・download の往復が同じバイトを返し、`free` で後始末できる。
    fn round_trip(d: &CudaDevice) {
        let buffer = d.allocate(LEN, usage()).expect("buffer");
        d.upload(&buffer, 0, &pattern()).expect("upload");
        assert_eq!(d.download_blocking(&buffer, 0, LEN), Ok(pattern()));
        d.free(buffer);
    }

    // ERR-38
    /// 呼び出しの誤りは、2 回続けても同じ値を返し、世代・確保の呼び出し数・再利用の一覧の件数・`pending_release_count` の値を変えない。
    /// 誤りの後も、確保・upload・download の往復が通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_call_error_is_repeated_identically_and_leaves_the_counters_unchanged() {
        within(|| {
            let d = device();
            let before = counters(&d);
            let first = d.allocate(0, usage()).map(|_| ());
            let second = d.allocate(0, usage()).map(|_| ());
            assert_eq!(
                first,
                Err(ContractError::InvalidArgument(
                    "allocation length must not be zero".into()
                ))
            );
            assert_eq!(first, second);
            assert_eq!(counters(&d), before);

            let upload_less = d
                .allocate(LEN, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
                .expect("buffer");
            let download_less = d
                .allocate(LEN, BufferUsage::STORAGE | BufferUsage::UPLOAD)
                .expect("buffer");
            let before = counters(&d);
            let first = d.upload(&upload_less, 0, &[1]);
            let second = d.upload(&upload_less, 0, &[1]);
            match &first {
                Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with("upload: ")),
                other => panic!("unexpected upload result: {other:?}"),
            }
            assert_eq!(first, second);
            let first = d.download_blocking(&download_less, 0, 1);
            let second = d.download_blocking(&download_less, 0, 1);
            match &first {
                Err(ContractError::InvalidArgument(m)) => {
                    assert!(m.starts_with("download_blocking: "));
                }
                other => panic!("unexpected download result: {other:?}"),
            }
            assert_eq!(first, second);
            assert_eq!(counters(&d), before);

            let token = || SubmitToken::__backend_new(d.generation(), 1, d.id);
            let first = d.wait_blocking(token(), None);
            let second = d.wait_blocking(token(), None);
            assert_eq!(
                first,
                Err(ContractError::InvalidArgument(
                    "wait_blocking: sequence 1 was not returned by submit on this device (last returned: 0)"
                        .into()
                ))
            );
            assert_eq!(first, second);
            assert_eq!(counters(&d), before);

            let layout = BindingLayout::new(vec![]);
            let msl = || PipelineInput::Msl {
                source: "x",
                entry_point: "k",
            };
            let first = d.create_pipeline(msl(), &layout).map(|_| ());
            let second = d.create_pipeline(msl(), &layout).map(|_| ());
            assert_eq!(
                first,
                Err(ContractError::ArtifactRejected {
                    kind: "unsupported-input",
                    reason: "pipeline input Msl is not accepted by the CUDA backend; accepted inputs are CudaC, CudaCWithOptions and Ptx"
                        .into()
                })
            );
            assert_eq!(first, second);
            assert_eq!(counters(&d), before);

            d.free(upload_less);
            d.free(download_less);
            round_trip(&d);
        });
    }

    // ERR-24 / ERR-42
    /// 差し込んだ実行時エラーは、投入の状態を `RuntimeError`・`Lost` と待ちの `BackendFailure` で返す。
    /// 内側の device は失われず世代も変わらず、差し込みの無い投入と往復が通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_injected_runtime_error_does_not_lose_the_device_and_the_next_submission_works() {
        within(|| {
            let d = device();
            let generation = d.generation();
            let token = d.submit(d.create_encoder(), &[]).expect("submit");
            let injected = FaultInjecting::new(
                &d,
                FaultScript::RuntimeError {
                    backend: BackendKind::Cuda,
                    detail: "injected".into(),
                },
            );
            assert_eq!(
                injected.poll_ex_with(|q| q.poll_ex(token)),
                CompletionStateEx::RuntimeError
            );
            assert_eq!(injected.poll_with(|q| q.poll(token)), CompletionState::Lost);
            assert_eq!(
                injected.wait_blocking_with(|q| q.wait_blocking(token, None)),
                Err(ContractError::BackendFailure {
                    op: "wait_blocking",
                    backend: BackendKind::Cuda,
                    detail: "injected".into()
                })
            );
            assert_eq!(d.generation(), generation);

            assert_eq!(d.wait_blocking(token, None), Ok(()));
            assert_eq!(d.poll_ex(token), CompletionStateEx::Complete);
            let next = d.submit(d.create_encoder(), &[]).expect("submit");
            assert_eq!(d.wait_blocking(next, None), Ok(()));
            assert_eq!(d.generation(), generation);
            round_trip(&d);
        });
    }

    // ERR-47
    /// 模擬のロストの通知は理由つきで 1 回だけ届く。`request` で作り直した device は世代が大きく、往復と投入・待ちが通る。
    /// 古い device の確保は `DeviceLost` を返し、通知は 1 回のまま。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn after_a_simulated_loss_a_re_requested_device_round_trips_and_the_lost_callback_fires_once() {
        within(|| {
            let old = device();
            let log = Log::default();
            register(&old, &log);
            let reason = DeviceLostReason::Unrecoverable("injected loss".into());
            lose(&old, reason.clone());
            assert_eq!(*log.lock().unwrap(), vec![Event::Lost(reason.clone())]);

            let fresh = open_device(request()).expect("CUDA device");
            assert!(fresh.generation() > old.generation());
            round_trip(&fresh);
            let token = fresh.submit(fresh.create_encoder(), &[]).expect("submit");
            assert_eq!(fresh.wait_blocking(token, None), Ok(()));

            assert_eq!(
                old.allocate(LEN, usage()).map(|_| ()),
                Err(ContractError::DeviceLost {
                    generation: old.generation()
                })
            );
            assert_eq!(*log.lock().unwrap(), vec![Event::Lost(reason)]);
        });
    }
}

/// CUDA の device に触る、模擬のロストの後の無効化と作り直した device の試験（TASK-294）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod recovery_after_loss_device_tests {
    use super::*;
    use fandhe_silicon_core::fault::{HookFault, inject};
    use std::sync::mpsc;
    use std::time::Duration;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);

    /// 確保の長さ。
    const LEN: u64 = 64;

    /// ロストの通知が受けた値。
    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Lost(DeviceLostReason),
    }

    /// 受けた値を呼ばれた順に溜める入れ物。
    type Log = Arc<Mutex<Vec<Event>>>;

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

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn device() -> CudaDevice {
        open_device(request()).expect("CUDA device")
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn lose(d: &dyn Device, reason: DeviceLostReason) {
        inject(d.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
    }

    /// ロストの通知に、受けた理由を `log` へ足す関数を登録する。
    fn register(d: &CudaDevice, log: &Log) {
        let sink = Arc::clone(log);
        d.set_lost_callback(Box::new(move |r| sink.lock().unwrap().push(Event::Lost(r))));
    }

    fn pattern() -> Vec<u8> {
        (0..LEN)
            .map(|i| (i as u8).wrapping_mul(5).wrapping_add(1))
            .collect()
    }

    /// 確保・upload・download の往復が同じバイトを返し、`free` で後始末できる。
    fn round_trip(d: &CudaDevice) {
        let buffer = d.allocate(LEN, usage()).expect("buffer");
        d.upload(&buffer, 0, &pattern()).expect("upload");
        assert_eq!(d.download_blocking(&buffer, 0, LEN), Ok(pattern()));
        d.free(buffer);
    }

    // ERR-41
    /// ロストの後も確保済みのバッファの `free` は通り、投入に使っていないバッファは再利用の一覧へ入る。
    /// 古い device の確保と投入は `DeviceLost` を返し、作り直した device は世代が大きく往復が通る。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_lost_device_invalidates_its_buffers_and_a_new_context_has_a_higher_generation() {
        within(|| {
            let old = device();
            let buffer = old.allocate(LEN, usage()).expect("buffer");
            lose(&old, DeviceLostReason::Unknown);
            let generation = old.generation();

            let pool_before = old.test_pool_len();
            old.free(buffer);
            assert_eq!(old.test_pool_len(), pool_before + 1);
            assert_eq!(old.pending_release_count(), Some(0));

            let lost = Err(ContractError::DeviceLost { generation });
            assert_eq!(old.allocate(LEN, usage()).map(|_| ()), lost);
            assert_eq!(old.submit(old.create_encoder(), &[]).map(|_| ()), lost);

            let fresh = open_device(request()).expect("CUDA device");
            assert!(fresh.generation() > old.generation());
            round_trip(&fresh);

            assert_eq!(old.allocate(LEN, usage()).map(|_| ()), lost);
        });
    }

    // ERR-41
    /// 古い device への 2 度目のロストの差し込みは、作り直した device の世代・往復・通知に響かない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_second_loss_of_the_old_device_does_not_affect_the_new_device() {
        within(|| {
            let old = device();
            let old_log = Log::default();
            register(&old, &old_log);
            lose(&old, DeviceLostReason::Unknown);
            assert_eq!(
                *old_log.lock().unwrap(),
                vec![Event::Lost(DeviceLostReason::Unknown)]
            );

            let fresh = open_device(request()).expect("CUDA device");
            let fresh_log = Log::default();
            register(&fresh, &fresh_log);
            let fresh_generation = fresh.generation();
            round_trip(&fresh);

            lose(&old, DeviceLostReason::Unknown);
            assert_eq!(fresh.generation(), fresh_generation);
            round_trip(&fresh);
            assert_eq!(old_log.lock().unwrap().len(), 1);
            assert!(fresh_log.lock().unwrap().is_empty());
        });
    }

    // ERR-41
    /// 古い device のバッファのハンドルは、作り直した device の `upload` に `DeviceMismatch` で拒まれ、
    /// 作り直した device の再利用の一覧の件数と `pending_release_count` を変えない。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn buffers_of_the_old_device_are_rejected_by_the_new_device() {
        within(|| {
            let old = device();
            let old_handle = old.allocate(LEN, usage()).expect("buffer");
            lose(&old, DeviceLostReason::Unknown);

            let fresh = open_device(request()).expect("CUDA device");
            assert_ne!(fresh.id, old.id);
            let before = (fresh.test_pool_len(), fresh.pending_release_count());
            assert_eq!(
                fresh.upload(&old_handle, 0, &[1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                (fresh.test_pool_len(), fresh.pending_release_count()),
                before
            );

            old.free(old_handle);
        });
    }
}

/// 能力の表のラスタライズ・ブレンドの 5 機能の行の、device に触らない試験（TASK-1193）。
#[cfg(test)]
mod raster_blend_feature_tests {
    use super::*;

    const RASTER_BLEND_KEYS: [FeatureId; 5] = [
        FEATURE_POLYGON_MODE_LINE,
        FEATURE_POLYGON_MODE_POINT,
        FEATURE_CONSERVATIVE_RASTERIZATION,
        FEATURE_DEPTH_CLIP_CONTROL,
        FEATURE_DUAL_SOURCE_BLENDING,
    ];

    /// 5 つの鍵は、表に `ProvidedByVulkan` の規則の行を 1 つずつ持つ。
    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    #[test]
    fn the_five_keys_have_one_provided_by_vulkan_row_each() {
        for key in RASTER_BLEND_KEYS {
            let rows: Vec<(CudaRule, &str)> = CUDA_FEATURE_TABLE
                .iter()
                .filter(|row| row.feature == key)
                .map(|row| (row.rule, row.source))
                .collect();
            assert_eq!(
                rows,
                vec![(CudaRule::ProvidedByVulkan, "CUDA Driver API reference")],
                "{key:?}"
            );
        }
    }

    /// 5 つの鍵は、どの compute capability・属性の捕捉でも `Unsupported`・`Vulkan` の `ProvidedBySameGpu`・根拠なしを返す。
    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    #[test]
    fn the_five_keys_are_provided_by_vulkan_for_every_snapshot() {
        let expected = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
                backend: BackendKind::Vulkan,
            }),
            evidence: None,
        };
        for key in RASTER_BLEND_KEYS {
            for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
                for map in [None, Some(false), Some(true)] {
                    let snapshot = CapabilitySnapshot {
                        compute_capability: cc,
                        can_map_host_memory: map,
                    };
                    assert_eq!(
                        cuda_capability_of(&snapshot, key),
                        expected,
                        "{key:?} {cc:?} {map:?}"
                    );
                }
            }
        }
    }

    /// 5 行は既存の 11 行の後ろに、鍵の順で並ぶ。
    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    #[test]
    fn the_five_rows_follow_the_existing_rows() {
        assert_eq!(CUDA_FEATURE_TABLE.len(), 17);
        let tail: Vec<FeatureId> = CUDA_FEATURE_TABLE[12..].iter().map(|r| r.feature).collect();
        assert_eq!(tail, RASTER_BLEND_KEYS.to_vec());
    }
}

/// 能力の表のラスタライズ・ブレンドの 5 機能の行の、device の要る試験（TASK-1193）。device の無い環境では流さない。
#[cfg(test)]
mod raster_blend_feature_device_tests {
    use super::*;

    fn device() -> Box<dyn Device> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("request")
    }

    /// 開いた device の `query_ex` が `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なしで、`query` が `Unsupported`。値を 1 行で標準出力に出す。
    fn assert_provided_by_vulkan_over_the_device(key: FeatureId) {
        let d = device();
        let q = d.query_ex(key);
        assert_eq!(
            q,
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
                    backend: BackendKind::Vulkan,
                }),
                evidence: None,
            },
            "{key:?}"
        );
        assert_eq!(d.query(key), CapabilityLevel::Unsupported, "{key:?}");
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }

    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    /// `FEATURE_POLYGON_MODE_LINE` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn polygon_mode_line_is_provided_by_vulkan_over_the_device() {
        assert_provided_by_vulkan_over_the_device(FEATURE_POLYGON_MODE_LINE);
    }

    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    /// `FEATURE_POLYGON_MODE_POINT` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn polygon_mode_point_is_provided_by_vulkan_over_the_device() {
        assert_provided_by_vulkan_over_the_device(FEATURE_POLYGON_MODE_POINT);
    }

    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    /// `FEATURE_CONSERVATIVE_RASTERIZATION` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn conservative_rasterization_is_provided_by_vulkan_over_the_device() {
        assert_provided_by_vulkan_over_the_device(FEATURE_CONSERVATIVE_RASTERIZATION);
    }

    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    /// `FEATURE_DEPTH_CLIP_CONTROL` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn depth_clip_control_is_provided_by_vulkan_over_the_device() {
        assert_provided_by_vulkan_over_the_device(FEATURE_DEPTH_CLIP_CONTROL);
    }

    // COVF-93・COVF-162・COVF-163・COVF-164・COVF-165
    /// `FEATURE_DUAL_SOURCE_BLENDING` は、開いた device で `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dual_source_blending_is_provided_by_vulkan_over_the_device() {
        assert_provided_by_vulkan_over_the_device(FEATURE_DUAL_SOURCE_BLENDING);
    }
}
/// 表示先の鍵の値の、device に触らない試験（TASK-203）。
#[cfg(test)]
mod surface_query_tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;

    const EXPECTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        }),
        evidence: None,
    };

    /// どの compute capability・属性の捕捉でも `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なし。
    // DEV-11・DEV-12
    #[test]
    fn surface_is_unsupported_and_provided_by_a_vulkan_device_on_the_same_gpu_for_every_snapshot() {
        for cc in [(1, 0), (5, 3), (7, 4), (7, 5), (9, 0), (99, 9)] {
            for map in [None, Some(false), Some(true)] {
                let snapshot = CapabilitySnapshot {
                    compute_capability: cc,
                    can_map_host_memory: map,
                };
                assert_eq!(
                    cuda_capability_of(&snapshot, FEATURE_SURFACE),
                    EXPECTED,
                    "{cc:?} {map:?}"
                );
            }
        }
    }

    /// 理由は `NoApi`・`NotSupported`・`UnknownFeature` と区別され、行の無い鍵の値とも異なる。
    // DEV-11・DEV-12
    #[test]
    fn the_surface_answer_is_told_apart_from_the_other_unsupported_reasons() {
        let snapshot = CapabilitySnapshot {
            compute_capability: (9, 0),
            can_map_host_memory: Some(true),
        };
        let answer = cuda_capability_of(&snapshot, FEATURE_SURFACE);
        assert_ne!(answer.unsupported_reason, Some(UnsupportedReason::NoApi));
        assert_ne!(
            answer.unsupported_reason,
            Some(UnsupportedReason::NotSupported)
        );
        assert_ne!(
            answer.unsupported_reason,
            Some(UnsupportedReason::UnknownFeature)
        );
        assert_ne!(
            answer,
            fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY
        );
    }

    /// probe の結果（なし・全部通る・全部通らない）によらず同じ値。
    // DEV-11・DEV-12
    #[test]
    fn the_surface_answer_ignores_the_probe_result() {
        let snapshot = CapabilitySnapshot {
            compute_capability: (7, 5),
            can_map_host_memory: Some(true),
        };
        let all_passed = CudaProbeSnapshot::from_passed([true; CUDA_PROBE_TABLE.len()]);
        let none_passed = CudaProbeSnapshot::from_passed([false; CUDA_PROBE_TABLE.len()]);
        for probe in [None, Some(&all_passed), Some(&none_passed)] {
            assert_eq!(
                cuda_capability_with_probe(&snapshot, probe, FEATURE_SURFACE),
                EXPECTED
            );
        }
    }

    /// 名前の近い ID には分岐が広がらず、行の無い鍵の値のまま。
    // DEV-11・DEV-12
    #[test]
    fn keys_next_to_the_surface_key_stay_unlisted() {
        let snapshot = CapabilitySnapshot {
            compute_capability: (9, 0),
            can_map_host_memory: Some(true),
        };
        for id in ["feature:surface", "feature:SURFACE ", "feature:SURFACES"] {
            assert_eq!(
                cuda_capability_of(&snapshot, FeatureId(id)),
                fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY,
                "{id:?}"
            );
        }
    }
}

/// 表示先の鍵の値の、device の要る試験（TASK-203）。device の無い環境では流さない。
#[cfg(test)]
mod surface_query_device_tests {
    use super::*;
    use fandhe_silicon_core::feature_key::FEATURE_SURFACE;

    fn device() -> Box<dyn Device> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("request")
    }

    /// 開いた device の `query_ex` が `Unsupported`・`ProvidedBySameGpu`（`Vulkan`）・根拠なしで、`query` が `Unsupported`。
    // DEV-11・DEV-12
    #[test]
    #[ignore = "requires a CUDA device"]
    fn surface_is_provided_by_a_vulkan_device_on_the_same_gpu_over_the_device() {
        let d = device();
        let q = d.query_ex(FEATURE_SURFACE);
        assert_eq!(
            q,
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
                    backend: BackendKind::Vulkan,
                }),
                evidence: None,
            }
        );
        assert_eq!(d.query(FEATURE_SURFACE), CapabilityLevel::Unsupported);
        println!(
            "surface: level={:?} reason={:?} evidence={:?}",
            q.level, q.unsupported_reason, q.evidence
        );
    }

    /// 表示先の鍵の理由は、行の無い鍵の `UnknownFeature` と異なる。
    // DEV-11・DEV-12
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_surface_answer_differs_from_an_unlisted_key_over_the_device() {
        let d = device();
        let surface = d.query_ex(FEATURE_SURFACE);
        let unlisted = d.query_ex(FeatureId("feature:any"));
        assert_ne!(surface.unsupported_reason, unlisted.unsupported_reason);
        assert_eq!(
            unlisted.unsupported_reason,
            Some(UnsupportedReason::UnknownFeature)
        );
    }
}
/// 解決の書き込みの決着・錠の順・書き込み待ちの間の完了状態（device に触らない）。
#[cfg(test)]
mod resolve_settle_tests {
    use std::cell::RefCell;

    use super::*;

    /// 通し番号 1.. を払い出し、解決の書き込み待ちに入れた表。
    fn table(states: &[GroupState]) -> Submissions<GroupState> {
        let mut subs = Submissions::<GroupState>::new();
        for state in states {
            let state = *state;
            let sequence = subs.issue(|| Ok(state)).unwrap();
            subs.host_writes_due.insert(sequence);
        }
        subs
    }

    fn settle(
        subs: &mut Submissions<GroupState>,
        lost: bool,
        writes: &RefCell<Vec<(u64, bool)>>,
        ok: bool,
    ) {
        subs.reclaim(|g| *g);
        settle_host_writes(
            subs,
            lost,
            |g| *g,
            |sequence, write| {
                writes.borrow_mut().push((sequence, write));
                if ok || !write {
                    WriteStep::Done
                } else {
                    WriteStep::Failed
                }
            },
        );
    }

    /// 完了した番号は最初の観測で 1 回だけ書き、書くまで完了を返さない。
    // CMD-51
    #[test]
    fn completed_sequence_is_written_once_in_order() {
        let mut subs = table(&[GroupState::Completed, GroupState::Completed]);
        assert_eq!(
            subs.state_of(1, |g| *g),
            CompletionState::Pending,
            "no completion before the write"
        );
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, false, &writes, true);
        assert_eq!(*writes.borrow(), [(1, true), (2, true)]);
        assert!(subs.host_writes_due.is_empty());
        assert_eq!(subs.state_of(1, |g| *g), CompletionState::Complete);
        settle(&mut subs, false, &writes, true);
        assert_eq!(writes.borrow().len(), 2);
    }

    /// 未完了の番号と、回収が止まった先頭は書かない。後ろの完了は書く。
    #[test]
    fn pending_and_stalled_sequences_are_kept() {
        let mut subs = table(&[GroupState::Pending, GroupState::Completed]);
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, false, &writes, true);
        assert_eq!(*writes.borrow(), [(2, true)]);
        assert!(subs.host_writes_due.contains(&1));
        assert_eq!(
            subs.state_of(1, |_| GroupState::Completed),
            CompletionState::Pending
        );
        assert!(subs.is_unfinished(1));
    }

    /// 正常でない完了とロストでは書かずに外し、捕まえた値は捨てる。
    #[test]
    fn failed_or_lost_sequences_do_not_write() {
        let mut subs = table(&[GroupState::Failed, GroupState::Completed]);
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, false, &writes, true);
        assert_eq!(*writes.borrow(), [(1, false), (2, true)]);
        assert_eq!(subs.state_of(1, |g| *g), CompletionState::Lost);

        let mut subs = table(&[GroupState::Completed]);
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, true, &writes, true);
        assert_eq!(*writes.borrow(), [(1, false)]);
        assert!(subs.host_writes_due.is_empty());

        let mut subs = table(&[GroupState::Completed]);
        subs.mark_wait_failure(1, failed_wait_error());
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, false, &writes, true);
        assert_eq!(*writes.borrow(), [(1, false)]);
    }

    /// 書き込みの失敗は、その投入を失敗の集合へ移し、完了を返さない。
    #[test]
    fn a_failed_write_turns_the_submission_into_a_failure() {
        let mut subs = table(&[GroupState::Completed]);
        let writes = RefCell::new(Vec::new());
        settle(&mut subs, false, &writes, false);
        assert_eq!(*writes.borrow(), [(1, true)]);
        assert!(subs.failed.contains(&1));
        assert!(subs.pending.is_empty());
        assert_eq!(subs.state_of(1, |g| *g), CompletionState::Lost);
        assert!(subs.is_unfinished(1));
        assert!(matches!(subs.wait_step(1), WaitStep::Failed(_)));
    }

    /// 錠は「バッファの表 → 投入済みの表」の順に取り、観測はその後。
    #[test]
    fn locks_are_taken_buffers_first() {
        let order = RefCell::new(Vec::new());
        let _ = lock_observed(
            || {
                order.borrow_mut().push("buffers");
                1u8
            },
            || {
                order.borrow_mut().push("submissions");
                2u8
            },
            |a, b| {
                assert_eq!((*a, *b), (1, 2));
                order.borrow_mut().push("observe");
            },
        );
        assert_eq!(*order.borrow(), ["buffers", "submissions", "observe"]);
    }

    /// 破棄の回収は解決先へ書かず、書き終えていない投入は完了として通知しない。
    #[test]
    fn teardown_reports_unwritten_resolves_as_lost() {
        let mut subs = table(&[GroupState::Completed]);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&seen);
        subs.callbacks.push((
            1,
            1,
            Box::new(move |state| sink.lock().unwrap().push(state)),
        ));
        let ready = teardown_ready(&mut subs, true, 1, |g| *g);
        assert!(subs.host_writes_due.is_empty());
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].1, CompletionState::Lost);
        assert!(subs.is_unfinished(1));
    }

    /// 転送が続く間は `Keep`。完了も待ちも返さず、解放を保留したまま、後の観測で `Done` へ進む。
    #[test]
    fn a_kept_write_stays_pending_until_it_is_done() {
        let mut subs = table(&[GroupState::Completed]);
        let steps = RefCell::new(vec![WriteStep::Keep, WriteStep::Keep, WriteStep::Done]);
        for round in 0..3 {
            subs.reclaim(|g| *g);
            settle_host_writes(
                &mut subs,
                false,
                |g| *g,
                |_, write| {
                    assert!(write);
                    steps.borrow_mut().remove(0)
                },
            );
            if round < 2 {
                assert!(subs.host_writes_due.contains(&1));
                assert_eq!(subs.state_of(1, |g| *g), CompletionState::Pending);
                assert!(subs.is_unfinished(1));
                assert_eq!(subs.wait_step(1), WaitStep::Wait);
            }
        }
        assert!(subs.host_writes_due.is_empty());
        assert_eq!(subs.state_of(1, |g| *g), CompletionState::Complete);
        assert_eq!(subs.wait_step(1), WaitStep::Done);
    }

    /// 転送が続いた後の失敗は、投入を失敗の集合へ移す。
    #[test]
    fn a_kept_write_can_turn_into_a_failure() {
        let mut subs = table(&[GroupState::Completed]);
        for step in [WriteStep::Keep, WriteStep::Failed] {
            subs.reclaim(|g| *g);
            settle_host_writes(&mut subs, false, |g| *g, |_, _| step);
        }
        assert!(subs.failed.contains(&1));
        assert!(subs.host_writes_due.is_empty());
        assert!(subs.is_unfinished(1));
        assert_eq!(subs.state_of(1, |g| *g), CompletionState::Lost);
    }

    /// 捨てる転送の終わりを確かめられなければ、番号は失敗の集合に残り、解放を保留し続ける。
    #[test]
    fn an_unconfirmed_abandon_keeps_the_sequence_unfinished() {
        let mut subs = table(&[GroupState::Completed]);
        subs.reclaim(|g| *g);
        settle_host_writes(
            &mut subs,
            true,
            |g| *g,
            |_, write| {
                assert!(!write);
                WriteStep::Failed
            },
        );
        assert!(subs.host_writes_due.is_empty());
        assert!(subs.failed.contains(&1));
        assert!(subs.is_unfinished(1));
    }
}
#[cfg(test)]
mod gpu_timing_tests {
    use super::*;
    use std::cell::Cell;

    fn classify(state: &GroupState) -> GroupState {
        *state
    }

    fn table(states: &[GroupState]) -> Submissions<GroupState> {
        let mut subs = Submissions::<GroupState>::new();
        for state in states {
            subs.issue(|| Ok(*state)).expect("issue");
        }
        subs
    }

    fn available(start_seconds: f64, end_seconds: f64) -> GpuTiming {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        }
    }

    #[test]
    fn gpu_timing_covers_the_four_returns() {
        use GroupState::{Completed, Failed, Pending};
        let mut subs = table(&[Completed, Pending, Failed, Completed]);
        subs.record_timing(1, 1.0, 2.5);
        assert_eq!(subs.timing_of(1, classify), available(1.0, 2.5));
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Pending);
        assert_eq!(subs.timing_of(3, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(4, classify), GpuTiming::Reclaimed);
    }

    #[test]
    fn gpu_timing_boundaries_follow_the_watermark_and_the_failed_set() {
        use GroupState::{Completed, Failed, Pending};
        let mut subs = table(&[Completed, Failed, Completed, Pending]);
        subs.reclaim(classify);
        assert_eq!(subs.timing_of(0, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(3, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(4, classify), GpuTiming::Pending);
        assert_eq!(subs.timing_of(5, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(u64::MAX, classify), GpuTiming::Unavailable);
    }

    #[test]
    fn wait_failures_and_pending_writes_decide_before_the_table() {
        use GroupState::Completed;
        let mut subs = table(&[Completed, Completed, Completed]);
        subs.mark_wait_failure(1, failed_wait_error());
        subs.host_writes_due.insert(2);
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Pending);
        subs.reclaim(classify);
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Pending);
    }

    #[test]
    fn a_recorded_time_survives_reclaiming() {
        let mut subs = table(&[GroupState::Completed]);
        subs.record_timing(1, 3.0, 4.0);
        subs.reclaim(classify);
        assert_eq!(subs.timing_of(1, classify), available(3.0, 4.0));
    }

    #[test]
    fn the_timing_table_drops_the_smallest_sequence_past_its_limit() {
        let mut subs = Submissions::<GroupState>::new();
        for sequence in 1..=(TIMING_TABLE_MAX as u64 + 1) {
            subs.pending.insert(sequence, GroupState::Completed);
            subs.next_sequence = sequence + 1;
            subs.record_timing(sequence, sequence as f64, sequence as f64 + 0.5);
            subs.reclaim(classify);
        }
        assert_eq!(subs.timings.len(), 1024);
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(2, classify), available(2.0, 2.5));
        assert_eq!(subs.timing_of(1025, classify), available(1025.0, 1025.5));
    }

    #[test]
    fn timing_of_does_not_change_the_table() {
        use GroupState::{Completed, Failed, Pending};
        let subs = table(&[Completed, Pending, Failed]);
        for _ in 0..3 {
            for sequence in 0..5 {
                let _ = subs.timing_of(sequence, classify);
            }
        }
        assert_eq!(subs.pending.len(), 3);
        assert_eq!(subs.watermark, 0);
        assert!(subs.failed.is_empty());
        assert!(subs.timings.is_empty());
    }

    #[test]
    fn only_an_untimed_ok_wait_records_a_time() {
        let ok: Result<(), ContractError> = Ok(());
        let err: Result<(), ContractError> = Err(failed_wait_error());
        assert!(records_timing(None, &ok));
        assert!(!records_timing(
            Some(std::time::Duration::from_millis(1)),
            &ok
        ));
        assert!(!records_timing(None, &err));
    }

    #[test]
    fn polling_reclaiming_and_settling_do_not_record_a_time() {
        use GroupState::Completed;
        let mut subs = table(&[Completed, Completed]);
        subs.host_writes_due.insert(2);
        let _ = subs.state_of(1, classify);
        subs.reclaim(classify);
        let _ = subs.take_ready(1, classify);
        settle_host_writes(&mut subs, false, classify, |_, _| WriteStep::Done);
        assert!(subs.timings.is_empty());
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
    }

    #[test]
    fn a_span_taken_before_reclaiming_can_still_be_recorded() {
        let mut subs = table(&[GroupState::Completed]);
        let taken = subs.pending.get(&1).copied();
        subs.reclaim(classify);
        assert!(taken.is_some() && subs.pending.is_empty());
        assert!(subs.complete_wait(1, Some((0.5, 1.5))));
        assert_eq!(subs.timing_of(1, classify), available(0.5, 1.5));
    }

    #[test]
    fn complete_wait_skips_bad_spans_and_failed_sequences() {
        use GroupState::Completed;
        let mut subs = table(&[Completed, Completed, Completed]);
        assert!(!subs.complete_wait(1, None));
        subs.failed.insert(2);
        assert!(!subs.complete_wait(2, Some((0.0, 1.0))));
        subs.mark_wait_failure(3, failed_wait_error());
        assert!(!subs.complete_wait(3, Some((0.0, 1.0))));
        assert!(subs.timings.is_empty());
    }

    #[test]
    fn span_seconds_converts_and_rejects_bad_values() {
        assert_eq!(span_seconds(1000.0, 2500.0), Some((1.0, 2.5)));
        assert_eq!(span_seconds(0.0, 0.0), Some((0.0, 0.0)));
        assert_eq!(span_seconds(-1.0, 1.0), None);
        assert_eq!(span_seconds(f32::NAN, 1.0), None);
        assert_eq!(span_seconds(0.0, f32::INFINITY), None);
        assert_eq!(span_seconds(f32::NEG_INFINITY, 1.0), None);
        assert_eq!(span_seconds(2.0, 1.0), None);
    }

    #[test]
    fn a_lost_device_or_a_foreign_token_is_unavailable() {
        let mut subs = table(&[GroupState::Completed]);
        subs.record_timing(1, 1.0, 2.0);
        assert_eq!(
            gpu_timing_of(false, true, &subs, 1, classify),
            available(1.0, 2.0)
        );
        assert_eq!(
            gpu_timing_of(true, true, &subs, 1, classify),
            GpuTiming::Unavailable
        );
        assert_eq!(
            gpu_timing_of(false, false, &subs, 1, classify),
            GpuTiming::Unavailable
        );
    }

    #[test]
    fn bracket_launch_runs_start_then_launch_then_end() {
        let log = std::cell::RefCell::new(Vec::new());
        let span = bracket_launch(
            || {
                log.borrow_mut().push("start");
                Ok(1u8)
            },
            || {
                log.borrow_mut().push("launch");
                Ok(())
            },
            || {
                log.borrow_mut().push("end");
                Ok(2u8)
            },
        )
        .expect("span");
        assert_eq!(*log.borrow(), ["start", "launch", "end"]);
        assert_eq!((*span.start, *span.end), (1, 2));
    }

    #[test]
    fn bracket_launch_failures_stop_the_later_steps_and_keep_the_sequence() {
        let fail = || ContractError::InvalidArgument("x".into());
        let calls = Cell::new(0u32);
        let mut subs = Submissions::<SubmissionSpan<u8>>::new();
        let start_failed = subs.issue(|| {
            bracket_launch(
                || Err::<u8, _>(fail()),
                || {
                    calls.set(calls.get() + 1);
                    Ok(())
                },
                || {
                    calls.set(calls.get() + 1);
                    Ok(0)
                },
            )
        });
        assert!(start_failed.is_err());
        let launch_failed = subs.issue(|| {
            bracket_launch(
                || Ok(0u8),
                || Err(fail()),
                || {
                    calls.set(calls.get() + 1);
                    Ok(0)
                },
            )
        });
        assert!(launch_failed.is_err());
        assert_eq!(calls.get(), 0);
        assert_eq!(subs.next_sequence, 1);
    }
}

/// CUDA の device に触る、sticky error の差し込みの後のバッファの操作の試験（TASK-564）。
/// device の無い環境では流さない。
#[cfg(all(test, feature = "fault-injection", feature = "native-blocking-wait"))]
mod sticky_buffer_device_tests {
    use super::*;
    use cudarc::driver::sys::CUresult as R;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(60);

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

    fn request() -> DeviceRequest {
        DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }
    }

    fn device() -> CudaDevice {
        open_device(request()).expect("CUDA device")
    }

    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 印の写しを返す。
    fn copy_of(t: &SubmitToken) -> SubmitToken {
        SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id())
    }

    /// ロストの通知が受けた理由の列。
    fn notices(d: &CudaDevice) -> Arc<Mutex<Vec<DeviceLostReason>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        d.set_lost_callback(Box::new(move |reason| {
            sink.lock().expect("notices").push(reason);
        }));
        seen
    }

    /// `record_event` に sticky error を差し込み、空の投入で device をロストへ移す。移した後の世代を返す。
    fn lose(d: &CudaDevice) -> u64 {
        d.injection
            .arm("record_event", R::CUDA_ERROR_ILLEGAL_ADDRESS);
        let lost = d.submit(d.create_encoder(), &[]);
        let generation = d.generation();
        assert_eq!(lost, Err(ContractError::DeviceLost { generation }));
        generation
    }

    /// 64 バイトを確保して決まった並びを書き、読み戻して同じことを確かめる。
    fn round_trip(d: &dyn Device) {
        let memory = d.memory();
        let h = memory.allocate(64, rw()).expect("allocate");
        let bytes: Vec<u8> = (0..64u8)
            .map(|i| i.wrapping_mul(7).wrapping_add(3))
            .collect();
        memory.upload(&h, 0, &bytes).expect("upload");
        assert_eq!(
            memory.download_blocking(&h, 0, 64).expect("download"),
            bytes
        );
    }

    // MEM-32
    /// 差し込みでロストした後の `free`（TASK-564）。完了を確かめていない投入が使ったバッファは解放が保留され、
    /// 投入に使っていないバッファは保留に入らない。門を開けた後の `poll` で保留が回収される。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_buffer_freed_after_a_sticky_error_is_held_until_its_submission_is_confirmed() {
        within(|| {
            let d = device();
            let seen = notices(&d);
            let a = d.allocate(64, rw()).expect("allocate a");
            let b = d.allocate(64, rw()).expect("allocate b");
            let unused = d.allocate(64, rw()).expect("allocate unused");
            d.upload(&a, 0, &[0x5A; 64]).expect("upload");
            assert_eq!(d.arm_gate(), Ok(()));
            let mut e = d.create_encoder();
            d.copy_buffer_to_buffer(&mut e, &a, 0, &b, 0, 64)
                .expect("copy");
            let t = d.submit(e, &[]).expect("submit");
            let before = d.generation();
            let generation = lose(&d);
            assert!(generation > before);
            assert_eq!(d.pending_release_count(), Some(0));
            d.free(unused);
            assert_eq!(d.pending_release_count(), Some(0));
            d.free(a);
            d.free(b);
            assert_eq!(d.pending_release_count(), Some(2));
            assert_eq!(d.poll(copy_of(&t)), CompletionState::Lost);
            assert_eq!(d.pending_release_count(), Some(2));
            assert_eq!(d.open_gate(), Ok(()));
            let started = Instant::now();
            loop {
                let state = d.poll(copy_of(&t));
                assert_eq!(state, CompletionState::Lost);
                if d.pending_release_count() == Some(0) {
                    break;
                }
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "held buffers were not released in time"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                *seen.lock().expect("notices"),
                vec![sticky_lost_reason(R::CUDA_ERROR_ILLEGAL_ADDRESS).expect("sticky")]
            );
        });
    }

    // MEM-32
    /// 差し込みでロストした後に `request` で作った device は、確保・`upload`・`download_blocking` の往復が通る（TASK-564）。
    /// 1 つ目を残した場合と、破棄した後の場合を流す。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_device_requested_after_a_sticky_error_round_trips_a_buffer() {
        within(|| {
            let d = device();
            let seen = notices(&d);
            let generation = lose(&d);

            let fresh = CudaDeviceProvider::request(request()).expect("request");
            let created = fresh.generation();
            assert!(created > generation);
            round_trip(fresh.as_ref());
            assert_eq!(fresh.generation(), created);
            assert_eq!(
                d.allocate(64, rw()).map(|_| ()),
                Err(ContractError::DeviceLost { generation })
            );
            assert_eq!(d.generation(), generation);
            assert_eq!(seen.lock().expect("notices").len(), 1);
            drop(fresh);

            let again = device();
            let lost_generation = lose(&again);
            drop(again);
            let fresh = CudaDeviceProvider::request(request()).expect("request");
            let created = fresh.generation();
            assert!(created > lost_generation);
            round_trip(fresh.as_ref());
            assert_eq!(fresh.generation(), created);
        });
    }
}

/// 配達待ちの読み戻しの登録簿の試験（device に触らない。TASK-344 のポインタ）。
#[cfg(test)]
mod readback_wait_tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn wait_of(
        buffer_id: u64,
        buffer_generation: u64,
        device_generation: u64,
        wait_sequence: u64,
        calls: &Arc<AtomicUsize>,
    ) -> ReadbackWait {
        let calls = Arc::clone(calls);
        ReadbackWait {
            buffer_id,
            buffer_generation,
            device_generation,
            src_offset: 4,
            byte_len: 8,
            wait_sequence,
            out: vec![0; 8],
            callback: Box::new(move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
            }),
        }
    }

    /// 外した 1 件の全欄を読み、callback を呼んで回数を数える。
    fn check_and_call(wait: ReadbackWait, expected: (u64, u64, u64, u64)) {
        assert_eq!(wait.buffer_id, expected.0);
        assert_eq!(wait.buffer_generation, expected.1);
        assert_eq!(wait.device_generation, expected.2);
        assert_eq!(wait.wait_sequence, expected.3);
        assert_eq!(wait.src_offset, 4);
        assert_eq!(wait.byte_len, 8);
        assert_eq!(wait.out.len(), 8);
        (wait.callback)(Ok(wait.out));
    }

    // MEM-6
    /// 直近の投入が無ければ待つ先も無い。
    #[test]
    fn a_wait_target_is_none_without_a_last_submission() {
        assert_eq!(wait_target(None, |_| CompletionState::Pending), None);
    }

    // MEM-6
    /// 完了・失敗で終端の投入は待たない。
    #[test]
    fn a_wait_target_is_none_for_a_completed_or_failed_sequence() {
        assert_eq!(wait_target(Some(3), |_| CompletionState::Complete), None);
        assert_eq!(wait_target(Some(3), |_| CompletionState::Lost), None);
    }

    // MEM-6
    /// 未完了の間は直近の通し番号が待つ先になる。
    #[test]
    fn a_wait_target_is_the_sequence_while_it_is_pending() {
        assert_eq!(wait_target(Some(3), |_| CompletionState::Pending), Some(3));
    }

    // MEM-6
    /// 待つ投入が未完了の間は表に残り、完了すると配達の対象になる。
    #[test]
    fn a_pending_wait_is_kept_until_its_sequence_completes() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Pending));
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        assert!(t.take_due_readbacks(1, |g| *g).is_empty());
        assert_eq!(t.readbacks.len(), 1);
        t.pending.insert(1, GroupState::Completed);
        let due = t.take_due_readbacks(1, |g| *g);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, ReadbackJudgement::Ready);
        assert!(t.readbacks.is_empty());
        for (wait, _) in due {
            check_and_call(wait, (7, 1, 1, 1));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    // MEM-6
    /// 待つ投入が完了していれば `Ready`。
    #[test]
    fn a_wait_whose_sequence_completed_is_due_ready() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Completed));
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        let due = t.take_due_readbacks(1, |g| *g);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, ReadbackJudgement::Ready);
        for (wait, _) in due {
            check_and_call(wait, (7, 1, 1, 1));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    // MEM-6
    /// 待つ投入が失敗していれば `Failed`。
    #[test]
    fn a_wait_whose_sequence_failed_is_due_failed() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        let _ = t.issue(|| Ok(GroupState::Failed));
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        let due = t.take_due_readbacks(1, |g| *g);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, ReadbackJudgement::Failed);
        for (wait, _) in due {
            check_and_call(wait, (7, 1, 1, 1));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    // MEM-6
    /// 登録の世代が小さければ列の状態に関わらず `Lost`、大きければ表に残す。
    #[test]
    fn a_wait_of_an_older_generation_is_due_lost() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        for _ in 0..2 {
            let _ = t.issue(|| Ok(GroupState::Completed));
        }
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        t.register_readback(wait_of(8, 1, 3, 2, &calls));
        let due = t.take_due_readbacks(2, |g| *g);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, ReadbackJudgement::Lost);
        assert_eq!(t.readbacks.len(), 1);
        assert_eq!(t.readbacks[0].device_generation, 3);
        for (wait, _) in due {
            check_and_call(wait, (7, 1, 1, 1));
        }
        for wait in t.take_all_readbacks() {
            check_and_call(wait, (8, 1, 3, 2));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    // MEM-6
    /// 識別子と世代が一致する読み戻しだけを外す。
    #[test]
    fn taking_for_a_buffer_removes_only_that_buffers_waits() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        t.register_readback(wait_of(7, 2, 1, 2, &calls));
        t.register_readback(wait_of(8, 1, 1, 3, &calls));
        let taken = t.take_readbacks_of(7, 1);
        assert_eq!(taken.len(), 1);
        for wait in taken {
            check_and_call(wait, (7, 1, 1, 1));
        }
        assert_eq!(t.readbacks.len(), 2);
        assert_eq!(t.readbacks[0].buffer_generation, 2);
        assert_eq!(t.readbacks[1].buffer_id, 8);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    // MEM-6
    /// 登録の世代が古いものだけを外し、残りは順を保つ。
    #[test]
    fn taking_stale_removes_only_older_generations() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        t.register_readback(wait_of(8, 1, 2, 2, &calls));
        let stale = t.take_stale_readbacks(2);
        assert_eq!(stale.len(), 1);
        assert_eq!(stale[0].buffer_id, 7);
        assert_eq!(t.readbacks.len(), 1);
        assert_eq!(t.readbacks[0].buffer_id, 8);
        assert!(t.take_stale_readbacks(2).is_empty());
    }

    // MEM-6
    /// 全部を一度だけ返し、2 回目は空。
    #[test]
    fn taking_all_returns_every_wait_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut t = Submissions::<GroupState>::new();
        t.register_readback(wait_of(7, 1, 1, 1, &calls));
        t.register_readback(wait_of(8, 1, 1, 2, &calls));
        let all = t.take_all_readbacks();
        assert_eq!(all.len(), 2);
        let mut expected = [(7, 1, 1, 1), (8, 1, 1, 2)].into_iter();
        for wait in all {
            check_and_call(wait, expected.next().unwrap());
        }
        assert!(t.take_all_readbacks().is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}

/// `FEATURE_SUBGROUP_VERTEX` の行の、device に触らない試験（TASK-1135）。
#[cfg(test)]
mod subgroup_vertex_feature_tests {
    use super::*;

    fn snapshot(cc: (i32, i32), map: Option<bool>) -> CapabilitySnapshot {
        CapabilitySnapshot {
            compute_capability: cc,
            can_map_host_memory: map,
        }
    }

    const BELOW: [(i32, i32); 4] = [(1, 0), (5, 3), (7, 0), (7, 4)];
    const ABOVE: [(i32, i32); 3] = [(7, 5), (9, 0), (99, 9)];
    const MAPS: [Option<bool>; 3] = [None, Some(false), Some(true)];

    /// 行はちょうど 1 つで、規則と資料の名前が `FEATURE_SUBGROUP` の行と等しい。
    // COVF-35
    #[test]
    fn the_subgroup_vertex_key_has_one_row_equal_to_the_subgroup_row() {
        let rows: Vec<_> = CUDA_FEATURE_TABLE
            .iter()
            .filter(|r| r.feature == FEATURE_SUBGROUP_VERTEX)
            .collect();
        assert_eq!(rows.len(), 1);
        let base = CUDA_FEATURE_TABLE
            .iter()
            .find(|r| r.feature == FEATURE_SUBGROUP)
            .expect("subgroup row");
        assert_eq!(rows[0].rule, base.rule);
        assert_eq!(rows[0].source, base.source);
    }

    /// 値は compute capability の床だけで決まり、ホストメモリの属性に依らない。
    // COVF-30
    #[test]
    fn the_subgroup_vertex_value_follows_the_compute_capability() {
        for map in MAPS {
            for cc in BELOW {
                assert_eq!(
                    cuda_capability_of(&snapshot(cc, map), FEATURE_SUBGROUP_VERTEX),
                    runtime_decided(false),
                    "cc {cc:?} map {map:?}"
                );
            }
            for cc in ABOVE {
                assert_eq!(
                    cuda_capability_of(&snapshot(cc, map), FEATURE_SUBGROUP_VERTEX),
                    runtime_decided(true),
                    "cc {cc:?} map {map:?}"
                );
            }
        }
    }

    /// どの捕捉の値でも `FEATURE_SUBGROUP` の値と等しい。
    // COVF-35
    #[test]
    fn the_subgroup_vertex_value_equals_the_subgroup_value_for_every_snapshot() {
        for map in MAPS {
            for cc in BELOW.into_iter().chain(ABOVE) {
                let s = snapshot(cc, map);
                assert_eq!(
                    cuda_capability_of(&s, FEATURE_SUBGROUP_VERTEX),
                    cuda_capability_of(&s, FEATURE_SUBGROUP),
                    "cc {cc:?} map {map:?}"
                );
            }
        }
    }

    /// probe の表に載せないので、probe が全部通っても `S2` のまま。
    // COVF-35
    #[test]
    fn the_subgroup_vertex_key_is_not_registered_in_the_probe_table() {
        let all = CudaProbeSnapshot::from_passed([true; CUDA_PROBE_TABLE.len()]);
        let s = snapshot((7, 5), Some(true));
        assert_eq!(
            cuda_capability_with_probe(&s, Some(&all), FEATURE_SUBGROUP_VERTEX),
            runtime_decided(true)
        );
        assert_eq!(
            cuda_capability_with_probe(&s, Some(&all), FEATURE_SUBGROUP),
            CUDA_PROBE_PASSED_QUERY
        );
        assert!(
            CUDA_PROBE_TABLE
                .iter()
                .all(|r| r.feature != FEATURE_SUBGROUP_VERTEX)
        );
    }
}
