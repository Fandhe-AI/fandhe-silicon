//! 投入まわりの公開の型と `CommandQueue` の trait（TASK-588 のポインタ）。
//!
//! 上（`fandhe-silicon-upper`）や下-2（`fandhe-silicon-exec`）が記録先を作って投入し、
//! 下-1（`fandhe-silicon-contract`）の背後実装が `CommandQueue` を実装して受け取る。
//! ここには型と trait の形だけを置き、チップ固有の型・unsafe は持たない。
//! `dispatch` 系・束縛の検査などは本モジュールの範囲の外。

use super::{
    Binding, CheckedBindings, ConstantBinding, DispatchOptions, ImportedSemaphoreHandle,
    PipelineHandle, ThreadgroupMemory,
};
use crate::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use crate::launch_attributes::LaunchAttributes;
use crate::memory::ResidencySetHandle;

/// 記録先の識別子の源。背後実装をまたいで、プロセス全体で通し番号にする。0 は払い出さない。
static NEXT_ENCODER_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 背後実装向けの口。記録先の識別子を 1 つ払い出す。
///
/// プロセスの中で背後実装・device をまたいで重ならず、1 から増え、0 は返さない。尽きたら `None`（源は動かさない）。
#[doc(hidden)]
pub fn __backend_next_encoder_id() -> Option<u64> {
    use std::sync::atomic::Ordering;
    let mut current = NEXT_ENCODER_ID.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match NEXT_ENCODER_ID.compare_exchange_weak(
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

/// 投入の結果を指す印。`CommandQueue::submit` が返し、`poll`・`on_complete`・`gpu_timing` などに渡す。
///
/// `#[non_exhaustive]` なので、crate の外からは構造体式で作れない。
/// 背後実装は `__backend_new` で device の識別子付きで作る。
///
/// ```compile_fail
/// use fandhe_silicon_core::execution::SubmitToken;
/// let _ = SubmitToken { generation: 0, sequence: 0 };
/// ```
///
/// 構造体式のほか `Default` でも作れない（`Default` の impl が無い）。
///
/// ```compile_fail
/// use fandhe_silicon_core::execution::SubmitToken;
/// let _: SubmitToken = Default::default();
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmitToken {
    /// 世代。
    pub generation: u64,
    /// 投入の通し番号。
    pub sequence: u64,
    device_id: u64,
}

impl SubmitToken {
    /// 背後実装向けの組み立ての口。契約の利用側は使わない。
    #[doc(hidden)]
    pub fn __backend_new(generation: u64, sequence: u64, device_id: u64) -> Self {
        Self {
            generation,
            sequence,
            device_id,
        }
    }

    /// 背後実装向けの読み出しの口。印を作った device の識別子を返す。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }
}

/// 投入した処理の GPU 側の開始・終了時刻の問合せ結果。`CommandQueue::gpu_timing` が返す。
///
/// 問合せは読み取り専用で、回収を起こさない。時刻を残すかどうか、どの待ち方で残すか、
/// 回収の後も残すかは背後実装による（Metal は `docs/metal-device-request.md`）。
/// 正常に完了し、時刻が残っていない投入（回収済みを含む）は `Reclaimed` になる。
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GpuTiming {
    /// 完了済みで時刻を読めた。秒単位で、基準の時刻は背後実装による。差を取るのは呼び出し側。
    Available {
        /// 開始時刻（秒）。
        start_seconds: f64,
        /// 終了時刻（秒）。
        end_seconds: f64,
    },
    /// まだ完了していない。
    Pending,
    /// 正常に完了したが、時刻が残っていない（回収済みを含む）。
    Reclaimed,
    /// 観測できない。既定の実装はこれを返す。
    Unavailable,
}

/// 背後実装が `CommandEncoder` の破棄時に呼ぶ後始末の hook（1 つの記録先ごとに持つ版）。
///
/// 共通の crate は `CommandEncoder` の `Drop` で高々 1 回だけ `close` を呼ぶ。
/// 実装する背後実装は、投入の内部で記録先を先に片付けていても `close` が無害であるようにする（二重の後始末にならない）。
/// `Send + Sync` を要求するのは `CommandEncoder` の `Send + Sync` を保つため。
///
/// `Arc` を持つ型は実装できる。
///
/// ```
/// use fandhe_silicon_core::execution::__BackendEncoderCloser;
///
/// struct Closer(std::sync::Arc<()>);
/// impl __BackendEncoderCloser for Closer {
///     fn close(&mut self) {}
/// }
/// ```
///
/// `Rc` を持つ型は `Send` でも `Sync` でもないので実装できない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::execution::__BackendEncoderCloser;
///
/// struct Closer(std::rc::Rc<()>);
/// impl __BackendEncoderCloser for Closer {
///     fn close(&mut self) {}
/// }
/// ```
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendEncoderCloser: Send + Sync {
    /// 記録先を閉じる。2 回目以降は何もしない。
    fn close(&mut self);
}

/// 背後実装が `CommandEncoder` と、feature `graphics` の `RenderEncoder` の破棄時に呼ぶ後始末の hook（device で 1 つを共有する版）。
///
/// `Arc` の複製で各記録先に渡すので、記録先ごとの確保が起きない。共通の crate が呼ぶ回数と
/// 実装側に求める条件は `__BackendEncoderCloser` と同じ。
/// 渡るのは識別子だけなので、2 つの型の記録先に同じ値の識別子が出る背後実装は、型ごとに別の hook を渡す。
///
/// `Mutex` を持つ型は実装できる。
///
/// ```
/// use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;
///
/// struct Closer(std::sync::Mutex<u32>);
/// impl __BackendSharedEncoderCloser for Closer {
///     fn close(&self, _id: u64) {}
/// }
/// ```
///
/// `Cell` を持つ型は `Sync` でないので実装できない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;
///
/// struct Closer(std::cell::Cell<u32>);
/// impl __BackendSharedEncoderCloser for Closer {
///     fn close(&self, _id: u64) {}
/// }
/// ```
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendSharedEncoderCloser: Send + Sync {
    /// 識別子 `id` の記録先を閉じる。対象がすでに無ければ何もしない。
    fn close(&self, id: u64);
}

/// 記録先（`CommandEncoder` と、feature `graphics` の `RenderEncoder`）が `Drop` で呼ぶ hook の持ち方。
pub(crate) enum EncoderCloser {
    None,
    Boxed(Box<dyn __BackendEncoderCloser>),
    Shared(std::sync::Arc<dyn __BackendSharedEncoderCloser>),
}

impl EncoderCloser {
    /// hook を外してから、識別子 `id` で `close` を呼ぶ。2 回目以降と、hook が無いときは何もしない。
    pub(crate) fn close(&mut self, id: u64) {
        match std::mem::replace(self, Self::None) {
            Self::None => {}
            Self::Boxed(mut closer) => closer.close(),
            Self::Shared(closer) => closer.close(id),
        }
    }
}

/// 処理の記録先。`CommandQueue::create_encoder` が返し、`submit` が値で消費する。
///
/// `Clone`・`Copy` を持たない。`submit` を呼ばずに破棄すると、`Drop` で背後実装の hook の `close` が呼ばれる。
/// フィールドは非公開で、背後実装は `__backend_` で始まる口から組み立てる（CMD-1）。
///
/// ```compile_fail
/// use fandhe_silicon_core::execution::CommandEncoder;
/// fn needs_clone<T: Clone>() {}
/// needs_clone::<CommandEncoder>();
/// ```
///
/// `Send + Sync` を満たす（CMD-9）。満たさない型が同じ境界で拒まれることの陽性対照:
///
/// ```compile_fail
/// fn needs_send_sync<T: Send + Sync>() {}
/// needs_send_sync::<std::rc::Rc<()>>();
/// ```
///
/// 寿命の引数を持たないので、ほかの所有値と同じく寿命の指定の無い構造体の欄に置ける。
/// 寿命の引数を持つ型は、寿命の指定の無い欄に置くと拒まれる（対照）:
///
/// ```compile_fail,E0106
/// use fandhe_silicon_core::execution::ConstantBinding;
/// struct Holder {
///     c: ConstantBinding,
/// }
/// ```
pub struct CommandEncoder {
    recorded: u32,
    id: u64,
    closer: EncoderCloser,
}

impl CommandEncoder {
    /// 背後実装向けの組み立ての口。`closer` は破棄時に呼ばれる hook（無ければ `None`）。
    #[doc(hidden)]
    pub fn __backend_new(id: u64, closer: Option<Box<dyn __BackendEncoderCloser>>) -> Self {
        Self {
            recorded: 0,
            id,
            closer: closer.map_or(EncoderCloser::None, EncoderCloser::Boxed),
        }
    }

    /// 背後実装向けの組み立ての口。device が持つ共有の hook を `Arc` の複製で渡す。
    #[doc(hidden)]
    pub fn __backend_new_shared(
        id: u64,
        closer: std::sync::Arc<dyn __BackendSharedEncoderCloser>,
    ) -> Self {
        Self {
            recorded: 0,
            id,
            closer: EncoderCloser::Shared(closer),
        }
    }

    /// 背後実装向けの読み出しの口。組み立て時の識別子を返す。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの口。記録した件数を 1 つ増やす。
    #[doc(hidden)]
    pub fn __backend_record(&mut self) {
        self.recorded = self.recorded.saturating_add(1);
    }

    /// 背後実装向けの口。`Drop` で呼ぶ hook を外す。呼ぶ側が記録先を先に片付けていること。
    #[doc(hidden)]
    pub fn __backend_disarm_closer(&mut self) {
        self.closer = EncoderCloser::None;
    }
}

impl std::fmt::Debug for CommandEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommandEncoder")
            .field("recorded", &self.recorded)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for CommandEncoder {
    fn drop(&mut self) {
        self.closer.close(self.id);
    }
}

/// 追加の列を作るときの指定。欄は持たないので、`Default` で作る。
///
/// 欄は後から足すので、外の crate からは構造体式で作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::QueueDescriptor;
/// let descriptor = QueueDescriptor {};
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct QueueDescriptor {}

/// 投入の窓口。背後実装が実装し、上や下-2 が `dyn CommandQueue` としても使う。
///
/// `create_encoder` は `Result` を返さず、その時点では何も投入しない（CMD-1）。
/// 既定の本体を持つメソッドは、背後実装が上書きしなければ次のように振る舞う:
/// `dispatch_indirect_ex` は `UnsupportedExtensionDefault` を返し、
/// `set_encoder_label`・`begin_capture` は `UnsupportedExtensionDefault` を返し、
/// `dispatch_with_options`・`dispatch_checked_with_options`・`dispatch_prechecked_with_options` は `UnsupportedExtensionDefault` を返し、
/// `poll_ex` は `poll` の 4 値を写し、`submit_ex`・`submit_exportable` は `submit` に委ね、`dispatch_checked` は引数の宣言を照らしてから `dispatch_ex` に委ね、
/// `check_bindings` は同じ照らしを通った組を返し、`dispatch_prechecked` はその組を照らさずに `dispatch_ex` に委ね、`gpu_timing` は `Unavailable`。
/// `submit_many`・`submit_with_residency_sets`・`max_buffer_bytes` は既定の本体を持たず、背後実装が必ず実装する。
pub trait CommandQueue {
    /// 記録先を作る。何も投入しない。
    fn create_encoder(&self) -> CommandEncoder;

    /// 記録先を値で消費して投入し、結果を指す印を返す。`wait` は先に待つ取り込み済みセマフォ。
    ///
    /// `commands` は値で渡るので、投入後に同じ変数をもう一度使うと所有権の移動のエラーになる（CMD-5）:
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::execution::CommandQueue;
    /// fn f(queue: &dyn CommandQueue) {
    ///     let encoder = queue.create_encoder();
    ///     let _ = queue.submit(encoder, &[]);
    ///     let _ = queue.submit(encoder, &[]);
    /// }
    /// ```
    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError>;

    /// 複数の記録先を値で消費して 1 回で投入し、結果を指す印を 1 つ返す（CMD-67）。
    /// `after` は先に完了を待つ投入の印、`wait` は `submit` と同じく先に待つ取り込み済みセマフォ。
    ///
    /// Metal の背後実装は、別の列（`Device::create_queue`）の印を渡されると、この呼び出しの中で、先の投入が終わるまで待つ。
    /// 期限は無い。先の投入が失敗していれば、この投入も、自分の仕事が終わった後に失敗と答える。
    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError>;

    /// `submit_many` と同じ投入に、常駐の集合を付ける。
    ///
    /// `residency_sets` が空なら、`submit_many` と同じ結果になる。集合を提供しない背後実装は、空でない列に
    /// `Unsupported { op: "submit_with_residency_sets", backend }` を返し、何も投入しない。`commands` はどちらでも消費する。
    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError>;

    /// 投入の完了状態を返す。
    fn poll(&self, token: SubmitToken) -> CompletionState;

    /// 完了したら `callback` に状態を渡す。
    ///
    /// native では callback が `Send` でなければならない（BUILD-28 のポインタ）。`Send` でない値を持つ callback は渡せない:
    ///
    /// ```compile_fail
    /// use fandhe_silicon_core::error::CompletionState;
    /// use fandhe_silicon_core::execution::{CommandQueue, SubmitToken};
    /// fn f(queue: &dyn CommandQueue, token: SubmitToken) {
    ///     let not_send = std::rc::Rc::new(0);
    ///     queue.on_complete(token, Box::new(move |_: CompletionState| drop(not_send)));
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>);

    /// `on_complete` の wasm32 版。単一スレッドなので `Send` を要求しない。
    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>);

    /// 完了まで呼び出し元のスレッドで待つ。native 向けで、feature `native-blocking-wait` の裏にある。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError>;

    /// `poll` の詳しい版。既定は `poll` の 4 値を対応する `CompletionStateEx` に写す。`Cancelled` は `Lost` に写る。
    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        match self.poll(token) {
            CompletionState::Pending => CompletionStateEx::Pending,
            CompletionState::Complete => CompletionStateEx::Complete,
            CompletionState::Lost => CompletionStateEx::Lost,
            CompletionState::Cancelled => CompletionStateEx::Lost,
        }
    }

    /// 再試行可否の宣言付きの投入。既定は `retry` を見ずに `submit` を 1 回呼ぶ。再試行はしない。
    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        _retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.submit(commands, wait)
    }

    /// セマフォを export する意図の宣言付きの投入。既定は `exportable` を見ずに `submit` を呼ぶ。
    /// `exportable` は宣言であり、この既定の実装は export できるセマフォを作らない。
    /// feature `ext-interop` の裏にある。
    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        _exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.submit(commands, wait)
    }

    /// 投入の GPU 側の時刻を読む。読み取り専用で回収を起こさない。既定は `Unavailable`。
    fn gpu_timing(&self, _token: SubmitToken) -> GpuTiming {
        GpuTiming::Unavailable
    }

    /// compute の dispatch を記録先へ記録する。記録の中身・検査は背後実装が決める。既定の本体は無く、必ず実装する。
    ///
    /// 既定の `dispatch` はこのメソッドへ委ねる。
    ///
    /// `dispatch_ex` を持たない実装は拒まれる。
    ///
    /// ```compile_fail,E0046
    /// use fandhe_silicon_core::error::{CompletionState, ContractError};
    /// use fandhe_silicon_core::execution::{
    ///     CommandEncoder, CommandQueue, ImportedSemaphoreHandle, SubmitToken,
    /// };
    /// struct Q;
    /// impl CommandQueue for Q {
    ///     fn create_encoder(&self) -> CommandEncoder { CommandEncoder::__backend_new(1, None) }
    ///     fn submit(&self, _c: CommandEncoder, _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_many(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken], _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_with_residency_sets(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken],
    ///         _w: &[ImportedSemaphoreHandle], _s: &[&fandhe_silicon_core::memory::ResidencySetHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn poll(&self, _t: SubmitToken) -> CompletionState { CompletionState::Complete }
    ///     fn on_complete(&self, _t: SubmitToken, cb: Box<dyn FnOnce(CompletionState) + Send>) {
    ///         cb(CompletionState::Complete);
    ///     }
    ///     #[cfg(feature = "native-blocking-wait")]
    ///     fn wait_blocking(&self, _t: SubmitToken, _o: Option<std::time::Duration>)
    ///         -> Result<(), ContractError> { Ok(()) }
    ///     fn max_buffer_bytes(&self) -> u64 { 0 }
    /// }
    /// ```
    ///
    /// 陽性対照: `dispatch_ex` を持てば通る。
    ///
    /// ```
    /// use fandhe_silicon_core::error::{CompletionState, ContractError};
    /// use fandhe_silicon_core::execution::{
    ///     Binding, CommandEncoder, CommandQueue, ConstantBinding, ImportedSemaphoreHandle,
    ///     PipelineHandle, SubmitToken, ThreadgroupMemory,
    /// };
    /// struct Q;
    /// impl CommandQueue for Q {
    ///     fn create_encoder(&self) -> CommandEncoder { CommandEncoder::__backend_new(1, None) }
    ///     fn submit(&self, _c: CommandEncoder, _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_many(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken], _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_with_residency_sets(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken],
    ///         _w: &[ImportedSemaphoreHandle], _s: &[&fandhe_silicon_core::memory::ResidencySetHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn poll(&self, _t: SubmitToken) -> CompletionState { CompletionState::Complete }
    ///     fn on_complete(&self, _t: SubmitToken, cb: Box<dyn FnOnce(CompletionState) + Send>) {
    ///         cb(CompletionState::Complete);
    ///     }
    ///     #[cfg(feature = "native-blocking-wait")]
    ///     fn wait_blocking(&self, _t: SubmitToken, _o: Option<std::time::Duration>)
    ///         -> Result<(), ContractError> { Ok(()) }
    ///     fn dispatch_ex(
    ///         &self,
    ///         _e: &mut CommandEncoder,
    ///         _p: &PipelineHandle,
    ///         _b: &[Binding<'_>],
    ///         _c: &[ConstantBinding<'_>],
    ///         _d: [u32; 3],
    ///         _t: [u32; 3],
    ///         _m: &[ThreadgroupMemory],
    ///     ) -> Result<(), ContractError> { Ok(()) }
    ///     fn max_buffer_bytes(&self) -> u64 { 0 }
    /// }
    /// ```
    /// 投入した記録先は値で移っているので、その後に `dispatch` へ渡すと所有権の移動のエラーになる（CMD-5）。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::execution::{CommandQueue, PipelineHandle};
    /// fn f(queue: &dyn CommandQueue) {
    ///     let mut encoder = queue.create_encoder();
    ///     let pipeline = PipelineHandle::__backend_new(1, 1);
    ///     let _ = queue.submit(encoder, &[]);
    ///     let _ = queue.dispatch(&mut encoder, &pipeline, &[], [1, 1, 1]);
    /// }
    /// ```
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError>;

    /// 簡易版の dispatch。定数なし・`[1, 1, 1]` のスレッド数・共有メモリなしで `dispatch_ex` を呼び、結果をそのまま返す。
    /// 自分では検査しない。
    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        self.dispatch_ex(
            encoder,
            pipeline,
            bindings,
            &[],
            dispatch_dims,
            [1, 1, 1],
            &[],
        )
    }

    /// グループの数をバッファから読む dispatch を記録先へ記録する。
    ///
    /// 引数は `dispatch_ex` と同じ並びで、`dispatch_dims` の代わりに、グループの数を置いたバッファ `indirect` と、
    /// その中の開始位置 `indirect_offset`（バイト）を取る。置く値は `DispatchIndirectArgs::to_bytes` の 12 バイト。
    /// `indirect` は `bindings` とは別の引数で渡し、`bindings` の並びには数えない。
    ///
    /// 既定の本体は引数を読まず、何も記録しない。提供する背後実装だけが上書きする。
    ///
    /// # Errors
    ///
    /// 既定の本体は常に `UnsupportedExtensionDefault { op: "dispatch_indirect_ex" }` を返す。
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_indirect_ex(
        &self,
        _encoder: &mut CommandEncoder,
        _pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _indirect: &crate::memory::BufferHandle,
        _indirect_offset: u64,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_indirect_ex",
        })
    }

    /// 記録先に名前を付ける。何も記録しない。
    ///
    /// 既定の本体は引数を読まない。提供する背後実装だけが上書きする。
    ///
    /// # Errors
    ///
    /// 既定の本体は常に `UnsupportedExtensionDefault { op: "set_encoder_label" }` を返す。
    fn set_encoder_label(
        &self,
        _encoder: &mut CommandEncoder,
        _label: &str,
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "set_encoder_label",
        })
    }

    /// 投入の捕捉の区間を開く。区間を終えるのは `CaptureRegion::end_capture` か、値を捨てたとき。
    ///
    /// 既定の本体は引数を読まない。提供する背後実装だけが上書きする。
    ///
    /// # Errors
    ///
    /// 既定の本体は常に `UnsupportedExtensionDefault { op: "begin_capture" }` を返す。
    fn begin_capture(
        &self,
        _destination: &crate::capture::CaptureDestination,
    ) -> Result<crate::capture::CaptureRegion, ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "begin_capture",
        })
    }

    /// 投入の前の検査が C8 の上限に使う値（バイト）を返す。既定の本体は無く、必ず実装する。
    ///
    /// `max_buffer_bytes` を持たない実装は拒まれる。
    ///
    /// ```compile_fail,E0046
    /// use fandhe_silicon_core::error::{CompletionState, ContractError};
    /// use fandhe_silicon_core::execution::{
    ///     Binding, CommandEncoder, CommandQueue, ConstantBinding, ImportedSemaphoreHandle,
    ///     PipelineHandle, SubmitToken, ThreadgroupMemory,
    /// };
    /// struct Q;
    /// impl CommandQueue for Q {
    ///     fn create_encoder(&self) -> CommandEncoder { CommandEncoder::__backend_new(1, None) }
    ///     fn submit(&self, _c: CommandEncoder, _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_many(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken], _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_with_residency_sets(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken],
    ///         _w: &[ImportedSemaphoreHandle], _s: &[&fandhe_silicon_core::memory::ResidencySetHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn poll(&self, _t: SubmitToken) -> CompletionState { CompletionState::Complete }
    ///     fn on_complete(&self, _t: SubmitToken, cb: Box<dyn FnOnce(CompletionState) + Send>) {
    ///         cb(CompletionState::Complete);
    ///     }
    ///     #[cfg(feature = "native-blocking-wait")]
    ///     fn wait_blocking(&self, _t: SubmitToken, _o: Option<std::time::Duration>)
    ///         -> Result<(), ContractError> { Ok(()) }
    ///     fn dispatch_ex(
    ///         &self,
    ///         _e: &mut CommandEncoder,
    ///         _p: &PipelineHandle,
    ///         _b: &[Binding<'_>],
    ///         _c: &[ConstantBinding<'_>],
    ///         _d: [u32; 3],
    ///         _t: [u32; 3],
    ///         _m: &[ThreadgroupMemory],
    ///     ) -> Result<(), ContractError> { Ok(()) }
    /// }
    /// ```
    fn max_buffer_bytes(&self) -> u64;

    /// 引数の宣言を照らしてから `dispatch_ex` を呼ぶ。
    ///
    /// 既定の本体は、束縛ごとの容量に束縛のハンドルの `size()` を、上限に `max_buffer_bytes()` を渡して
    /// C8・C7・C4・C5・C6 の順に照らす（BIND-53）。違反は `dispatch_ex` を呼ばずに
    /// `InvalidArgument`（文言の先頭は `C8:`・`C7:`・`C4:`・`C5:`・`C6:`）で返す。
    /// 通れば `dispatch_ex` を 1 回呼び、結果をそのまま返す。
    /// 既定の本体は束縛のハンドルを照らさず、受けた引数をそのまま `dispatch_ex` に渡す。
    ///
    /// # Errors
    ///
    /// 宣言の照らしに違反があれば `ContractError::InvalidArgument`。通ったときは `dispatch_ex` の結果。
    ///
    /// ```
    /// use std::cell::Cell;
    /// use fandhe_silicon_core::error::{CompletionState, ContractError};
    /// use fandhe_silicon_core::execution::{
    ///     Binding, CommandEncoder, CommandQueue, ConstantBinding, DType, ImportedSemaphoreHandle,
    ///     OperandSpec, PipelineHandle, SubmitToken, ThreadgroupMemory,
    /// };
    /// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    /// struct Q { calls: Cell<u32> }
    /// impl CommandQueue for Q {
    ///     fn create_encoder(&self) -> CommandEncoder { CommandEncoder::__backend_new(1, None) }
    ///     fn submit(&self, _c: CommandEncoder, _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_many(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken], _w: &[ImportedSemaphoreHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn submit_with_residency_sets(&self, _c: Vec<CommandEncoder>, _a: &[SubmitToken],
    ///         _w: &[ImportedSemaphoreHandle], _s: &[&fandhe_silicon_core::memory::ResidencySetHandle])
    ///         -> Result<SubmitToken, ContractError> { Ok(SubmitToken::__backend_new(0, 0, 0)) }
    ///     fn poll(&self, _t: SubmitToken) -> CompletionState { CompletionState::Complete }
    ///     fn on_complete(&self, _t: SubmitToken, cb: Box<dyn FnOnce(CompletionState) + Send>) {
    ///         cb(CompletionState::Complete);
    ///     }
    ///     #[cfg(feature = "native-blocking-wait")]
    ///     fn wait_blocking(&self, _t: SubmitToken, _o: Option<std::time::Duration>)
    ///         -> Result<(), ContractError> { Ok(()) }
    ///     fn dispatch_ex(
    ///         &self,
    ///         _e: &mut CommandEncoder,
    ///         _p: &PipelineHandle,
    ///         _b: &[Binding<'_>],
    ///         _c: &[ConstantBinding<'_>],
    ///         _d: [u32; 3],
    ///         _t: [u32; 3],
    ///         _m: &[ThreadgroupMemory],
    ///     ) -> Result<(), ContractError> {
    ///         self.calls.set(self.calls.get() + 1);
    ///         Ok(())
    ///     }
    ///     fn max_buffer_bytes(&self) -> u64 { 4000 }
    /// }
    /// let queue = Q { calls: Cell::new(0) };
    /// let mut encoder = queue.create_encoder();
    /// let pipeline = PipelineHandle::__backend_new(1, 1);
    /// let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::STORAGE);
    /// let bindings = [Binding::new(0, &buffer, 0)];
    ///
    /// let too_big = [OperandSpec { slot: 0, dtype: DType::F32, shape: &[100], stride: &[1], alignment: 0 }];
    /// let result = queue.dispatch_checked(
    ///     &mut encoder, &pipeline, &bindings, &[], &too_big, [1, 1, 1], [1, 1, 1], &[],
    /// );
    /// match result {
    ///     Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with("C4:")),
    ///     other => panic!("unexpected: {other:?}"),
    /// }
    /// assert_eq!(queue.calls.get(), 0);
    ///
    /// let fits = [OperandSpec { slot: 0, dtype: DType::F32, shape: &[4], stride: &[1], alignment: 0 }];
    /// let result = queue.dispatch_checked(
    ///     &mut encoder, &pipeline, &bindings, &[], &fits, [1, 1, 1], [1, 1, 1], &[],
    /// );
    /// assert!(result.is_ok());
    /// assert_eq!(queue.calls.get(), 1);
    /// ```
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_checked(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        declared: &[super::OperandSpec<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        let operand_bindings: Vec<super::OperandBinding> = bindings
            .iter()
            .map(|b| super::OperandBinding {
                slot: b.slot,
                offset: b.offset,
            })
            .collect();
        let operand_consts: Vec<super::OperandConstant<'_>> = consts
            .iter()
            .map(|c| super::OperandConstant {
                slot: c.slot,
                bytes: c.bytes,
            })
            .collect();
        super::validate_dispatch_operands(
            declared,
            &operand_bindings,
            &operand_consts,
            |b| {
                bindings
                    .iter()
                    .find(|x| x.slot == b.slot)
                    .map(|x| x.buffer.size())
            },
            self.max_buffer_bytes(),
        )?;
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

    /// 引数の宣言を 1 回照らし、通ったパイプライン・束縛・定数の組を返す。`dispatch_prechecked` が受ける。
    ///
    /// 既定の本体は `dispatch_checked` と同じ容量（束縛のハンドルの `size()`）・上限（`max_buffer_bytes()`）・順で
    /// 照らす（BIND-53）。`dispatch_ex` は呼ばない。
    ///
    /// # Errors
    ///
    /// 宣言の照らしに違反があれば `ContractError::InvalidArgument`（文言の先頭は `C8:`・`C7:`・`C4:`・`C5:`・`C6:`）。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{
    ///     Binding, CommandEncoder, CommandQueue, OperandSpec, PipelineHandle,
    /// };
    /// fn record_twice(
    ///     queue: &dyn CommandQueue,
    ///     encoder: &mut CommandEncoder,
    ///     pipeline: &PipelineHandle,
    ///     bindings: &[Binding<'_>],
    ///     declared: &[OperandSpec<'_>],
    /// ) -> Result<(), ContractError> {
    ///     let checked = queue.check_bindings(pipeline, bindings, &[], declared)?;
    ///     for x in [1, 2] {
    ///         queue.dispatch_prechecked(encoder, &checked, [x, 1, 1], [1, 1, 1], &[])?;
    ///     }
    ///     Ok(())
    /// }
    /// ```
    fn check_bindings<'a>(
        &self,
        pipeline: &'a PipelineHandle,
        bindings: &'a [Binding<'a>],
        consts: &'a [ConstantBinding<'a>],
        declared: &[super::OperandSpec<'_>],
    ) -> Result<CheckedBindings<'a>, ContractError> {
        CheckedBindings::__backend_check(
            pipeline,
            bindings,
            consts,
            declared,
            |b| Ok(b.buffer.size()),
            self.max_buffer_bytes(),
        )
    }

    /// `check_bindings` が返した組で dispatch を記録する。同じ組を何回でも渡せる。
    ///
    /// 既定の本体は、宣言も、組を作った時点の値も照らさず、組の中身と残りの引数をそのまま `dispatch_ex` に渡して 1 回呼ぶ。
    ///
    /// # Errors
    ///
    /// 既定の本体では `dispatch_ex` の結果。
    fn dispatch_prechecked(
        &self,
        encoder: &mut CommandEncoder,
        checked: &CheckedBindings<'_>,
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.dispatch_ex(
            encoder,
            checked.pipeline(),
            checked.bindings(),
            checked.constants(),
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    /// 起動の属性の組を付けて dispatch を記録する。引数は `dispatch_ex` と同じ並びで、最後に組を取る。
    ///
    /// 何も指定しない組では `dispatch_ex` を 1 回呼び、結果をそのまま返す。既定の本体は、何かを指定した組では引数を読まずに
    /// `UnsupportedExtensionDefault { op: "dispatch_with_attributes" }` を返す。属性を受ける実装は、記録先を変える前に、
    /// 使えない属性と値の誤りを断り、残りは `dispatch_ex` と同じ照らしに通す。
    ///
    /// # Errors
    ///
    /// 使えない属性は `CapabilityInsufficient` か `Unsupported`（`check_launch_attribute_kinds`）、値の誤りは `InvalidArgument`。
    /// ほかは `dispatch_ex` と同じ。
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_with_attributes(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
        attributes: &LaunchAttributes,
    ) -> Result<(), ContractError> {
        if !attributes.kinds().is_empty() {
            return Err(ContractError::UnsupportedExtensionDefault {
                op: "dispatch_with_attributes",
            });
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

    /// スレッドの総数を渡して dispatch を記録する。引数は `dispatch_ex` と同じ並びで、`dispatch_dims` の所に
    /// グループの数ではなくスレッドの総数を取る。
    ///
    /// 既定の本体は引数を読まずに `UnsupportedExtensionDefault { op: "dispatch_threads_ex" }` を返す。記録先は変わらない。
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_threads_ex(
        &self,
        _encoder: &mut CommandEncoder,
        _pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _threads_per_grid: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_threads_ex",
        })
    }

    /// 指定を添えて dispatch を記録する。引数は `dispatch_ex` と同じ並びで、最後に指定を取る。
    ///
    /// 既定の本体は、何も添えない指定でも、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "dispatch_with_options" }` を返す。`dispatch_ex` へは渡さず、記録先は変わらない。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{CommandEncoder, CommandQueue, DispatchOptions, PipelineHandle};
    /// fn record(queue: &dyn CommandQueue, encoder: &mut CommandEncoder, pipeline: &PipelineHandle)
    ///     -> Result<(), ContractError> {
    ///     let options = DispatchOptions::new();
    ///     queue.dispatch_with_options(encoder, pipeline, &[], &[], [1, 1, 1], [1, 1, 1], &[], &options)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_with_options(
        &self,
        _encoder: &mut CommandEncoder,
        _pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
        _options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_with_options",
        })
    }

    /// 指定を添えた `dispatch_checked`。引数は `dispatch_checked` と同じ並びで、最後に指定を取る。
    ///
    /// 既定の本体は、何も添えない指定でも、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "dispatch_checked_with_options" }` を返す。`dispatch_checked` へは渡さず、記録先は変わらない。
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
    #[allow(clippy::too_many_arguments)]
    fn dispatch_checked_with_options(
        &self,
        _encoder: &mut CommandEncoder,
        _pipeline: &PipelineHandle,
        _bindings: &[Binding<'_>],
        _consts: &[ConstantBinding<'_>],
        _declared: &[super::OperandSpec<'_>],
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
        _options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_checked_with_options",
        })
    }

    /// 指定を添えた `dispatch_prechecked`。引数は `dispatch_prechecked` と同じ並びで、最後に指定を取る。
    ///
    /// 既定の本体は、何も添えない指定でも、引数を読まずに
    /// `UnsupportedExtensionDefault { op: "dispatch_prechecked_with_options" }` を返す。`dispatch_prechecked` へは渡さず、記録先は変わらない。
    ///
    /// # Errors
    ///
    /// 既定の本体では、いつも `UnsupportedExtensionDefault`。
    fn dispatch_prechecked_with_options(
        &self,
        _encoder: &mut CommandEncoder,
        _checked: &CheckedBindings<'_>,
        _dispatch_dims: [u32; 3],
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
        _options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        Err(ContractError::UnsupportedExtensionDefault {
            op: "dispatch_prechecked_with_options",
        })
    }
}
