//! device の要求・プロファイル・所有形態・ネイティブのハンドルの型。
//!
//! 上・下-2 が `DeviceRequest` を組み立て、下-1 の背後実装が受け取って device を作る。
//! 型の持ち主は TASK-136（ポインタ）。
//!
//! 加えて、背後実装が実装する device の口 `Device` と、それを得る入口 `DeviceProvider`、診断の値 `DeviceDiagnostics` を置く
//! （TASK-158 のポインタ）。`Device` は投入の窓口 `queue` と compute の口 `compute`（既定は `None`）を持ち、feature `graphics` のビルドでは描画の口 `graphics`（既定は `None`）も持つ。ロストの通知先の登録の口 `lost_notify`（既定は `None`）も持つ（TASK-2397 のポインタ）。テクスチャを作る操作の口 `textures`（既定は `None`）も持つ（TASK-150 のポインタ）。
//!
//! `Device::errors` は、エラーの範囲を開く・口を登録する・取り出すための部品 `ErrorRouter` を返す（TASK-140 のポインタ）。
//!
//! 試験用の device（`stub_device` module）は feature `test-support` の裏にある。
//! feature を有効にしない構成では `stub_device` が解決できず、下の例はコンパイルに失敗する。有効にした構成では通る
//! （TASK-156 のポインタ。新しい公開のアイテムを増やさずに、型の解決だけを確かめる）。
//!
#![cfg_attr(not(feature = "test-support"), doc = "```compile_fail")]
#![cfg_attr(feature = "test-support", doc = "```")]
#![doc = "use fandhe_silicon_core::stub_device::{StubDevice, StubDeviceProvider};"]
#![doc = "fn probe(_: &StubDevice, _: StubDeviceProvider) {}"]
#![doc = "```"]
//!
//! `DeviceProvider` は feature `sync-request` の裏にある。無効な構成では解決できず、下の例はコンパイルに失敗する。
//!
#![cfg_attr(not(feature = "sync-request"), doc = "```compile_fail")]
#![cfg_attr(feature = "sync-request", doc = "```")]
#![doc = "use fandhe_silicon_core::device::DeviceProvider;"]
#![doc = "fn probe<P: DeviceProvider>() {}"]
#![doc = "```"]

use core::any::Any;
use core::fmt;

use crate::adapter::{FeatureLevel, FeatureLevelSupport};
use crate::capability::{BackendKind, Capabilities};
use crate::error::{CompletionStateEx, ContractError};
use crate::execution::{CommandQueue, QueueDescriptor};
use crate::memory::MemoryOps;
use crate::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};

/// device の要求。背後実装・プロファイル・所有形態の 3 つだけを持つ。
#[derive(Debug)]
pub struct DeviceRequest {
    /// 要求する背後実装。
    pub backend: BackendKind,
    /// 要求するプロファイル。
    pub profile: Profile,
    /// device の所有形態。
    pub ownership: DeviceOwnership,
}

/// device のプロファイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Profile {
    /// CPU だけ。
    CpuOnly,
    /// compute だけ。
    ComputeOnly,
    /// グラフィックスを含む。
    Graphics,
}

/// device の所有形態。
#[derive(Debug)]
#[non_exhaustive]
pub enum DeviceOwnership {
    /// 製品が独立して持つ。
    ProductIndependent,
    /// 他と共有する。
    Shared,
    /// 外から取り込んだネイティブの device を使う。
    Imported {
        /// 取り込むネイティブのハンドル。
        native: NativeDeviceHandle,
    },
}

/// 背後実装のネイティブの device のハンドルを型を消して包む。
///
/// 作る口は safe な `new`。読む口は背後実装（下-1）だけが使う前提の隠した関数で、上・下-2 は使わない。
pub struct NativeDeviceHandle {
    inner: Box<dyn Any + Send + Sync>,
}

impl NativeDeviceHandle {
    /// 値を包んでハンドルを作る。`Send + Sync` の値だけを受け付ける。
    ///
    /// `Arc` のような `Send + Sync` の値は包める。
    ///
    /// ```
    /// use fandhe_silicon_core::device::NativeDeviceHandle;
    ///
    /// let _h = NativeDeviceHandle::new(std::sync::Arc::new(0u8));
    /// ```
    ///
    /// `Rc` のような `Send` でも `Sync` でもない値は包めない。
    ///
    /// ```compile_fail,E0277
    /// use fandhe_silicon_core::device::NativeDeviceHandle;
    ///
    /// let _h = NativeDeviceHandle::new(std::rc::Rc::new(0u8));
    /// ```
    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
        Self {
            inner: Box::new(value),
        }
    }

    /// 背後実装が中身を型を指定して取り出す。型が違えば `None`。
    #[doc(hidden)]
    pub fn __backend_downcast_ref<T: Any>(&self) -> Option<&T> {
        self.inner.downcast_ref::<T>()
    }
}

impl fmt::Debug for NativeDeviceHandle {
    /// 中身は出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NativeDeviceHandle(..)")
    }
}

/// device の診断の値。`Device::diagnostics` が返す。
///
/// 診断出力やログの見出しに使う読み取り専用の値で、背後実装が device を作るときの情報を文字列で持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDiagnostics {
    /// アダプタ（物理 device）の名前。
    pub adapter_name: String,
    /// 背後実装の名前。
    pub backend_name: &'static str,
}

/// 呼び出しの記録の状態。`Device::trace_status` が返す。
///
/// `Stopped` は、最初に失敗した書き込みの種類を持つ。
///
/// 外の crate の `match` は、残りを受ける腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::device::TraceStatus;
/// fn f(status: TraceStatus) {
///     match status {
///         TraceStatus::NotRecording | TraceStatus::Recording | TraceStatus::Stopped(_) => {}
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TraceStatus {
    /// 記録していない。
    NotRecording,
    /// 記録している。
    Recording,
    /// 書き込みが失敗して、記録が止まった。
    Stopped(std::io::ErrorKind),
}

/// device の登録の識別子。`u64` を 1 つ持つ。
///
/// 欄は非公開で、`from_u64` と `as_u64` で出し入れする。
///
/// ```
/// use fandhe_silicon_core::device::RegistryEntryId;
/// let id = RegistryEntryId::from_u64(7);
/// assert_eq!(id.as_u64(), 7);
/// ```
///
/// 外の crate から欄で作ることは拒まれる。
///
/// ```compile_fail,E0423
/// use fandhe_silicon_core::device::RegistryEntryId;
/// let _ = RegistryEntryId(3);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegistryEntryId(u64);

impl RegistryEntryId {
    /// `u64` の値から作る。失敗しない。
    #[must_use]
    pub const fn from_u64(value: u64) -> Self {
        Self(value)
    }

    /// 持っている `u64` の値を返す。
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// WGSL の言語機能の名前の表（唯一の定義）。`Device::wgsl_language_features` と、
/// feature `wgsl` の裏の `wgsl` module（`requires` の名前の照らし）が同じ表を引く。
pub(crate) mod language_features {
    /// 受け付ける `requires` の名前（3 件）。
    pub const REQUIRES_NAMES: [&str; 3] = [
        "readonly_and_readwrite_storage_textures",
        "packed_4x8_integer_dot_product",
        "pointer_composite_access",
    ];
}

/// 背後実装が実装する device の口。
///
/// 上と下-2 は `DeviceProvider::request` で `Box<dyn Device>` を得て、能力の問合せ（`Capabilities`）と
/// メモリ操作（`memory`）・投入の窓口（`queue`）・compute の口（`compute`。既定は `None`）・描画の口（`graphics`。feature `graphics` の裏・既定は `None`）を呼ぶ。ロストの通知先は
/// `lost_notify`（既定は `None`）の口へ登録する（TASK-2397 のポインタ）。ここに無い method を前提にしない。
///
/// 利用者も実装できる trait で、`core::any::Any` を supertrait に持つので、実装する型は `'static` である（TASK-2929 のポインタ）。
/// `&dyn Device` から実装した具体型へは `as_custom` で戻せる。
/// `errors` は範囲と口の部品を返す必須の method。
/// 対応する項目のポインタ: DEV-1・DEV-16。
pub trait Device: Capabilities + Any {
    /// この device の背後実装の種類。
    fn backend(&self) -> BackendKind;

    /// この device を作るときに指定された所有形態。
    fn ownership(&self) -> &DeviceOwnership;

    /// device の世代。背後実装ごとにプロセスの中で 1 から単調に増える値で、device を作るときに 1 つ取る。
    fn generation(&self) -> u64;

    /// device をロストへ移した後なら `Some`。値は呼んだ時点の [`Device::generation`] と同じ。
    ///
    /// `None` は、ロストと分かっていないことを表し、device が使えることは表さない。
    /// 下位の API を呼ばず、通知の関数を呼ばず、投入の完了を待たず、device をロストへ移すこともしない。
    /// そのため、まだ見つけていないロストは分からない。
    /// 既定の本体は `None`。ロストの状態を持つ実装が上書きし、ほかの device を包む型は中の device の値を返す。
    /// 対応するタスクのポインタ: TASK-920。
    fn lost_generation(&self) -> Option<u64> {
        None
    }

    /// この device が段階 `level` に対応するかを返す。
    /// 既定は、`backend()` を [`crate::adapter::feature_level_support`] に渡した値。
    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        crate::adapter::feature_level_support(self.backend(), level)
    }

    /// `create_pipeline` の種類の照らしを通る入力の種類の集合。中身の検査の成否は含まない。
    /// 既定は、`compute()` が `None` なら空、`Some` なら背後実装ごとの表の値。
    /// 上書きする実装は、生成の照らしと同じ値を返す。
    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        match self.compute() {
            Some(_) => crate::pipeline_input_kind::accepted_pipeline_inputs(self.backend()),
            None => PipelineInputKinds::new(),
        }
    }

    /// WGSL の `requires` で受け付ける言語機能の名前を返す。失敗しない。
    ///
    /// 既定は、`accepted_pipeline_inputs` に `Wgsl` が在れば 3 つの名前、無ければ空。
    /// `Wgsl` 以外の種類だけを含むときも空。名前は `wgsl::REQUIRES_NAMES`（feature `wgsl`）と同じ表で、
    /// この口の答えは feature `wgsl` の有無で変わらない。受け付けない名前の一覧は返さない。
    /// ほかの device を包む型は、中の device の値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    ///
    /// fn supports(device: &dyn Device, name: &str) -> bool {
    ///     device.wgsl_language_features().contains(&name)
    /// }
    /// ```
    fn wgsl_language_features(&self) -> &'static [&'static str] {
        if self
            .accepted_pipeline_inputs()
            .contains(PipelineInputKind::Wgsl)
        {
            &language_features::REQUIRES_NAMES
        } else {
            &[]
        }
    }

    /// この device のメモリ操作の口。
    fn memory(&self) -> &dyn MemoryOps;

    /// この device の投入の窓口。記録先の作成・投入・完了の確認はここから行う（CMD-1 のポインタ）。
    fn queue(&self) -> &dyn CommandQueue;

    /// 追加の列（queue）を作る。`queue` が返す既定の列は変わらない（TASK-326 のポインタ）。
    ///
    /// 既定の本体は `Unsupported { op: "create_queue", backend }` を返す。
    ///
    /// 返す値は device を借りる。値を手放した後は device を壊せる。
    ///
    /// Metal の背後実装では、別の列の投入の印を [`CommandQueue::submit_many`] の `after` に渡すと、その呼び出しは、
    /// 先の投入が終わるまで戻らない。この待ちに期限は無い。
    ///
    /// ```no_run
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::execution::QueueDescriptor;
    ///
    /// fn f(device: Box<dyn Device>) {
    ///     if let Ok(queue) = device.create_queue(&QueueDescriptor::default()) {
    ///         let _ = queue.create_encoder();
    ///     }
    ///     device.destroy();
    /// }
    /// ```
    ///
    /// 値がある間の `destroy` は拒まれる。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::execution::QueueDescriptor;
    ///
    /// fn f(device: Box<dyn Device>) {
    ///     let queue = device.create_queue(&QueueDescriptor::default());
    ///     device.destroy();
    ///     drop(queue);
    /// }
    /// ```
    fn create_queue(
        &self,
        descriptor: &QueueDescriptor,
    ) -> Result<Box<dyn CommandQueue + '_>, ContractError> {
        let _ = descriptor;
        Err(ContractError::Unsupported {
            op: "create_queue",
            backend: self.backend(),
        })
    }

    /// 診断の値。
    fn diagnostics(&self) -> DeviceDiagnostics;

    /// 範囲の開始・口の登録・取り出しの部品を返す（TASK-140 のポインタ）。
    ///
    /// 部品を返すだけで、操作が返したエラーを範囲へ写すのは実装する側。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
    ///
    /// fn f(device: &dyn Device) {
    ///     let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    ///     let error = ContractError::InvalidArgument("x".into());
    ///     device.errors().record_returned(ErrorFilter::of(&error), &error);
    ///     assert!(scope.pop().unwrap().is_some());
    /// }
    /// ```
    ///
    /// 範囲を開いたままの `destroy` は借用が残るため拒まれる。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
    ///
    /// fn f(device: Box<dyn Device>) {
    ///     let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    ///     device.destroy();
    ///     drop(scope);
    /// }
    /// ```
    fn errors(&self) -> &crate::error_scope::ErrorRouter;

    /// バッファの確保と解放の計数器の写しを返す（TASK-204 のポインタ）。
    ///
    /// 失敗せず、読むだけで回収も投入の駆動もしない。数えるのはバッファだけで、テクスチャ・描画先・問合せの組は数えない。
    /// 遅延解放の件数はバッファの分で、返せない実装では `None`。`MemoryOps::pending_release_count` と同じ値だが、
    /// Vulkan の背後実装では `pending_release_count` だけが解放を遅らせた描画先も足すので、そのような描画先がある間は値が異なる。
    /// Metal で呼び出し元から取り込んだバッファ（feature `native-handles`）は、作成と解放に数えない（使用中に解放すれば、遅延解放の件数には含まれる）。
    ///
    /// 実装する側は、数えた値だけを返す。数えていない値を 0 で返さない。ほかの device を包む型は、中の device の値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::allocator_report::ResourceKind;
    /// use fandhe_silicon_core::device::Device;
    ///
    /// fn live_buffers(device: &dyn Device) -> u64 {
    ///     device.internal_counters().core(ResourceKind::Buffer).live()
    /// }
    /// ```
    fn internal_counters(&self) -> crate::allocator_report::InternalCounters;

    /// 解放していないバッファと、下位に確保しているブロックの報告を返す（TASK-204 のポインタ）。
    ///
    /// 失敗せず、読むだけで回収も投入の駆動もしない。載せるのはバッファだけ。返す報告は `check_allocator_report` を通る。
    /// Metal で呼び出し元から取り込んだバッファ（feature `native-handles`）は、解放していなくても載らない。
    /// 解放したバッファの実体が残っていれば、割り当ての無いブロックとして載る。割り当てとブロックの並びの順は約束しない。
    ///
    /// 実装する側は、確かめられない値を空の一覧で返さない。ほかの device を包む型は、中の device の値を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::allocator_report::check_allocator_report;
    /// use fandhe_silicon_core::device::Device;
    ///
    /// fn held_bytes(device: &dyn Device) -> u128 {
    ///     let report = device.allocator_report();
    ///     assert_eq!(check_allocator_report(&report), Ok(()));
    ///     report.blocks().iter().map(|block| u128::from(block.size())).sum()
    /// }
    /// ```
    fn allocator_report(&self) -> crate::allocator_report::AllocatorReport;

    /// compute パイプラインの生成の口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。対応するタスクのポインタ: TASK-2956。
    fn compute(&self) -> Option<&dyn crate::execution::ComputeOps> {
        None
    }

    /// 描画の操作の口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。feature `graphics` のビルドにだけある。対応するタスクのポインタ: TASK-837。
    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn crate::graphics::GraphicsOps> {
        None
    }

    /// 相互運用の操作の口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。`None` のとき、この crate は別の経路への切り替えをしない。
    /// feature `ext-interop` の裏にある。
    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn crate::interop::ExternalInterop> {
        None
    }

    /// 物理 GPU の識別子。既定は `None`（取得できない）。
    ///
    /// `None` は同じ GPU であることの根拠にならない。呼び手は `None` を一致として扱わないこと（判定はこの crate に無い）。
    /// feature `ext-interop` の裏にある。
    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<crate::interop::PhysicalGpuId> {
        None
    }

    /// device の登録の識別子を返す。
    ///
    /// 既定の本体は `Unsupported` を返す。持つ実装だけが上書きする。対応するタスクのポインタ: TASK-1417。
    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        Err(ContractError::Unsupported {
            op: "registry_entry_id",
            backend: self.backend(),
        })
    }

    /// device の識別の値を返す。
    ///
    /// 既定の本体は `Unsupported` を返す。持つ実装だけが上書きする。対応するタスクのポインタ: TASK-1417。
    fn fingerprint(&self) -> Result<crate::device_fingerprint::DeviceFingerprint, ContractError> {
        Err(ContractError::Unsupported {
            op: "fingerprint",
            backend: self.backend(),
        })
    }

    /// 試験用の故障の差し込みの口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。`None` のとき `fault::inject` は `UnsupportedExtensionDefault { op: "fault_hooks" }` を返す。
    /// feature `fault-injection` のビルドにだけある。対応する項目のポインタ: DEV-80、TASK-271。
    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn crate::fault::FaultHooks> {
        None
    }

    /// ロストの通知先を登録する口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きし、ほかの device を包む型は中の device の口をそのまま返す。
    /// `None` の device には通知先を登録できない。登録と呼び出しの決まりは
    /// [`DeviceLostNotify`](crate::device_lost::DeviceLostNotify) を参照。対応するタスクのポインタ: TASK-2397。
    fn lost_notify(&self) -> Option<&dyn crate::device_lost::DeviceLostNotify> {
        None
    }

    /// テクスチャを作る操作の口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。対応する項目のポインタ: DEV-153、TASK-150。
    fn textures(&self) -> Option<&dyn crate::texture::TextureOps> {
        None
    }

    /// 問合せの組の操作の口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。対応するタスクのポインタ: TASK-609。
    fn query_sets(&self) -> Option<&dyn crate::query_set::QuerySetOps> {
        None
    }

    /// パイプラインのキャッシュの操作の口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。`Some` でも、入れ物を作れない背後実装の操作は `Unsupported` を返す。
    /// 対応するタスクのポインタ: TASK-506。
    fn pipeline_caches(&self) -> Option<&dyn crate::pipeline_cache::PipelineCacheOps> {
        None
    }

    /// 束縛の組と 2 つの配置を作る操作の口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。対応するタスクのポインタ: TASK-152。
    fn bindings(&self) -> Option<&dyn crate::binding::BindingOps> {
        None
    }

    /// 行列の操作を記録先に積む口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。対応するタスクのポインタ: TASK-2754。
    fn matrices(&self) -> Option<&dyn crate::matrix::MatrixOps> {
        None
    }

    /// 複素数の演算を記録先に積む口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。対応するタスクのポインタ: TASK-2803。
    fn complex(&self) -> Option<&dyn crate::complex::ComplexOps> {
        None
    }

    /// 診断メッセージの登録と取り出しの口。既定は `None`（持たない）。
    ///
    /// 持つ実装だけが上書きする。`None` の device は診断メッセージを届けず、溜めもしない。
    /// 対応するタスクのポインタ: TASK-1551・TASK-1567。
    fn diagnostic_messages(
        &self,
    ) -> Option<&dyn crate::diagnostic_message::DiagnosticMessageNotify> {
        None
    }

    /// 背後実装の側で捨てたログの件数の口。既定は `None`（持たない）。
    ///
    /// シェーダーのログを受け取る device だけが上書きする。`None` は、ログを受け取らないことを表し、0 件とは別の答え。
    /// 対応するタスクのポインタ: TASK-1552・TASK-1567。
    fn dropped_logs(&self) -> Option<&dyn crate::diagnostic_message::DroppedLogReport> {
        None
    }

    /// N・G のカーネルを走らせる口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。feature `native-blocking-wait` のビルドにだけある。対応するタスクのポインタ: TASK-933。
    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn crate::native_kernel::NativeKernelOps> {
        None
    }

    /// 成果物の検査の口。既定は `None`（持たない）。
    ///
    /// 持つ背後実装だけが上書きする。feature `artifact-inspection` のビルドにだけある。対応する項目のポインタ: DEV-80、TASK-492。
    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn crate::artifact::ArtifactHooks> {
        None
    }

    /// 呼び出しの記録の状態。既定は `NotRecording`（TASK-1423 のポインタ）。
    ///
    /// 読むだけで、記録の行は書かない。`Stopped` になった後も、操作の結果は変わらない。
    /// ほかの device を包む型は、中の device の値を返す（渡さなければ既定の `NotRecording` になる）。
    fn trace_status(&self) -> TraceStatus {
        TraceStatus::NotRecording
    }

    /// device が持つ投入の完了の確かめ。
    ///
    /// 既定の本体は `Unknown`（確かめていないものを完了と言わない）。確かめる実装だけが上書きする。対応するタスクのポインタ: TASK-1879。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     BackendKind, CapabilityLevel, Capabilities, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
    /// use fandhe_silicon_core::error::CompletionStateEx;
    /// use fandhe_silicon_core::execution::CommandQueue;
    /// use fandhe_silicon_core::memory::MemoryOps;
    ///
    /// struct Bare;
    /// impl Capabilities for Bare {
    ///     fn query(&self, _f: FeatureId) -> CapabilityLevel { unreachable!() }
    ///     fn limits(&self) -> &LimitsTable { unreachable!() }
    /// }
    /// impl Device for Bare {
    ///     fn backend(&self) -> BackendKind { unreachable!() }
    ///     fn ownership(&self) -> &DeviceOwnership { unreachable!() }
    ///     fn generation(&self) -> u64 { 0 }
    ///     fn memory(&self) -> &dyn MemoryOps { unreachable!() }
    ///     fn queue(&self) -> &dyn CommandQueue { unreachable!() }
    ///     fn diagnostics(&self) -> DeviceDiagnostics { unreachable!() }
    ///     fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter { unreachable!() }
    ///     fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters { unreachable!() }
    ///     fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport { unreachable!() }
    /// }
    /// assert_eq!(Bare.poll_device(), CompletionStateEx::Unknown);
    /// assert_eq!(Bare.lost_generation(), None);
    /// ```
    fn poll_device(&self) -> CompletionStateEx {
        CompletionStateEx::Unknown
    }

    /// device が持つ投入の完了までの待ち。feature `native-blocking-wait` のビルドにだけある。
    ///
    /// 既定の本体は `Unsupported` を返す。待てる実装だけが上書きする。対応するタスクのポインタ: TASK-1879。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<core::time::Duration>) -> Result<(), ContractError> {
        let _ = timeout;
        Err(ContractError::Unsupported {
            op: "wait_device",
            backend: self.backend(),
        })
    }

    /// device 全体の投入の捕捉を始める。終えるのは `DeviceCapture::stop_capture` か、値を捨てたとき。
    ///
    /// 既定の本体は引数を読まず、`Unsupported` を返す。捕捉できる実装だけが上書きする。対応するタスクのポインタ: TASK-1918。
    fn start_capture(
        &self,
        destination: &crate::capture::CaptureDestination,
    ) -> Result<crate::capture::DeviceCapture, ContractError> {
        let _ = destination;
        Err(ContractError::Unsupported {
            op: "start_capture",
            backend: self.backend(),
        })
    }

    /// device を明示に破棄する。値を消費する。
    ///
    /// 既定の本体は値を落とす（`Drop` と同じ）。背後実装が上書きする。対応する項目のポインタ: DEV-151。
    ///
    /// ```compile_fail,E0382
    /// fn twice(d: Box<dyn fandhe_silicon_core::device::Device>) {
    ///     d.destroy();
    ///     d.destroy();
    /// }
    /// ```
    fn destroy(self: Box<Self>) {
        drop(self);
    }
}

/// `device` の具体型が `T` なら `Some(&T)`、違えば `None` を返す。
///
/// 判定は `core::any::Any` の型の照合だけで行い、`unsafe` を使わない。
/// `Box<dyn Device>` は `&*boxed` で渡す（TASK-2929 のポインタ）。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::device::{as_custom, Device, DeviceDiagnostics, DeviceOwnership};
/// use fandhe_silicon_core::execution::CommandQueue;
/// use fandhe_silicon_core::memory::MemoryOps;
///
/// macro_rules! wrapper {
///     ($name:ident) => {
///         struct $name(Box<dyn Device>);
///         impl Capabilities for $name {
///             fn query(&self, f: FeatureId) -> CapabilityLevel { self.0.query(f) }
///             fn limits(&self) -> &LimitsTable { self.0.limits() }
///         }
///         impl Device for $name {
///             fn backend(&self) -> BackendKind { self.0.backend() }
///             fn ownership(&self) -> &DeviceOwnership { self.0.ownership() }
///             fn generation(&self) -> u64 { self.0.generation() }
///             fn memory(&self) -> &dyn MemoryOps { self.0.memory() }
///             fn queue(&self) -> &dyn CommandQueue { self.0.queue() }
///             fn diagnostics(&self) -> DeviceDiagnostics { self.0.diagnostics() }
///             fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter { self.0.errors() }
///             fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters { self.0.internal_counters() }
///             fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport { self.0.allocator_report() }
///         }
///     };
/// }
/// wrapper!(Mine);
/// wrapper!(Other);
///
/// fn check(inner: Box<dyn Device>) {
///     let mine = Mine(inner);
///     let device: &dyn Device = &mine;
///     assert!(as_custom::<Mine>(device).is_some());
///     assert!(as_custom::<Other>(device).is_none());
/// }
/// ```
pub fn as_custom<T: Device>(device: &dyn Device) -> Option<&T> {
    let any: &dyn Any = device;
    any.downcast_ref::<T>()
}

/// 型を消した借用 `native` を型 `T` として `read` に 1 回だけ渡し、`read` の戻り値を返す。
///
/// 背後実装が中身を型を消した借用で見せる口で、利用者が型を指定して読むのに使う（TASK-542 のポインタ）。
/// 中身の型が `T` でなければ、`read` を呼ばずに `None` を返す。
///
/// ```
/// use fandhe_silicon_core::device::read_native;
///
/// let native: &dyn std::any::Any = &7_u32;
/// assert_eq!(read_native(native, |n: &u32| n + 1), Some(8));
/// assert_eq!(read_native(native, |n: &u64| n + 1), None);
/// ```
pub fn read_native<T: Any, R>(native: &dyn Any, read: impl FnOnce(&T) -> R) -> Option<R> {
    native.downcast_ref::<T>().map(read)
}

/// `DeviceRequest` から device を作る入口。背後実装が実装する。
///
/// 上・下-2 が背後実装の型を選んで `request` を呼ぶ。対応する項目のポインタ: DEV-67・DEV-68、TASK-265。
#[cfg(feature = "sync-request")]
pub trait DeviceProvider {
    /// 要求から device を作る。
    ///
    /// - 要求の組み合わせの検査に当たると、device を作る前に `ContractError::InvalidCombination` を返す。
    /// - device を作り終えるまでの失敗は `ContractError::DeviceUnavailable` で返す。
    /// - 失敗しても別の背後実装へ切り替えない。要求した背後実装で作れなければエラーを返す。
    ///
    /// エラーに添える文字列の文言は契約にしない。試験は値の種類（`ContractError` の variant）で照らす。
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError>;

    /// 要求と記述子から device を作る（TASK-1423 のポインタ）。
    ///
    /// 既定の本体は、次の順に照らす。
    /// 1. 記述子の値の誤り（`DeviceDescriptor::check_values`）は `InvalidArgument`
    /// 2. 既定の記述子なら `request(req)` の結果
    /// 3. ほかは `request` を呼ばずに `Unsupported { op: "request(device descriptor)", .. }`（`backend` は要求の値）
    fn request_with_descriptor(
        req: DeviceRequest,
        descriptor: &crate::device_descriptor::DeviceDescriptor,
    ) -> Result<Box<dyn Device>, ContractError> {
        descriptor.check_values()?;
        if *descriptor == crate::device_descriptor::DeviceDescriptor::default() {
            return Self::request(req);
        }
        Err(ContractError::Unsupported {
            op: "request(device descriptor)",
            backend: req.backend,
        })
    }
}

/// device の識別子の源。背後実装をまたいで、プロセス全体で通し番号にする。0 は払い出さない。
static NEXT_DEVICE_ID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);

/// 背後実装向けの口。device の識別子を 1 つ払い出す。
///
/// プロセスの中で背後実装・device をまたいで重ならず、1 から増え、0 は返さない。尽きたら `None`（源は動かさない）。
/// 世代は背後実装ごとの源のままで、この口は払い出さない。
#[doc(hidden)]
pub fn __backend_next_device_id() -> Option<u64> {
    use core::sync::atomic::Ordering;
    let mut current = NEXT_DEVICE_ID.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match NEXT_DEVICE_ID.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Some(current),
            Err(actual) => current = actual,
        }
    }
}
