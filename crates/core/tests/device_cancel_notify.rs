//! device の破棄のときに、登録してある完了通知へ渡る値を確かめる公開テスト（TASK-1558）。
//!
//! 試験用の device はこのファイルの中だけにあり、公開 API ではない。
//! 門とロストの記録は `FaultStub` に委ね、完了通知の表と破棄の本体だけをここに持つ。

#[macro_use]
#[path = "common/residency_ops_stub.rs"]
mod residency_ops_stub;
#[macro_use]
#[path = "common/residency_submit_stub.rs"]
mod residency_submit_stub;

#[macro_use]
#[path = "common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "common/placement_ops.rs"]
mod placement_ops;

#[cfg(feature = "sync-request")]
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
#[cfg(feature = "sync-request")]
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread::{self, ThreadId};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::device::{DeviceProvider, DeviceRequest, Profile, as_custom};
use fandhe_silicon_core::device_lost::{DeviceLostNotify, LostCallback};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::error::FailureClass;
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason,
};
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, ImportedSemaphoreHandle,
    PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::fault::stub::FaultStub;
use fandhe_silicon_core::fault::{FaultHooks, HookFault, inject};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut, MemoryOps,
};

const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1 << 20,
    max_dispatch_dims: [64, 64, 64],
    max_texture_size: 2048,
};

/// 完了を受ける関数。`on_complete` の引数と同じ型。
#[cfg(not(target_arch = "wasm32"))]
type CompletionCallback = Box<dyn FnOnce(CompletionState) + Send>;
/// `CompletionCallback` の wasm32 版。
#[cfg(target_arch = "wasm32")]
type CompletionCallback = Box<dyn FnOnce(CompletionState)>;

/// 記憶域を確保しない最小のメモリ操作。
struct NoMemory;

/// 対応付けを持たない試験用の型が返す `Unsupported`。
fn map_unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    }
}

impl MemoryOps for NoMemory {
    fn copy_buffer_to_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _src: &BufferHandle,
        _src_offset: u64,
        _dst: &BufferHandle,
        _dst_offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Ok(())
    }

    fn clear_buffer(
        &self,
        _encoder: &mut fandhe_silicon_core::execution::CommandEncoder,
        _buffer: &BufferHandle,
        _offset: u64,
        _size: u64,
    ) -> Result<(), ContractError> {
        Ok(())
    }

    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        Ok(BufferHandle::__backend_new(0, 1, 1, byte_len, usage))
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        self.allocate(byte_len, usage)
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        Ok(())
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        Ok(Vec::new())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        callback(Ok(Vec::new()));
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        callback(Ok(Vec::new()));
    }

    fn free(&self, _: BufferHandle) {}

    fn destroy(&self, _: BufferHandle) {}

    residency_ops_stub!();

    memory_report_ops_stub!();

    placement_ops_stub!();

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        callback(Err(map_unsupported("map_async")));
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        _: &BufferHandle,
        _: MapMode,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        callback(Err(map_unsupported("map_async")));
    }

    fn unmap(&self, _: &mut BufferHandle) -> Result<(), ContractError> {
        Err(map_unsupported("unmap"))
    }

    fn mapped_range<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        Err(map_unsupported("mapped_range"))
    }

    fn mapped_range_mut<'a>(
        &'a self,
        _: &'a mut BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        Err(map_unsupported("mapped_range_mut"))
    }
}

#[derive(Default)]
struct State {
    last_sequence: u64,
    /// 門が仕込まれている間に作った投入。
    gated: BTreeSet<u64>,
    /// 未配達の完了通知。登録の順。
    callbacks: Vec<(u64, CompletionCallback)>,
    destroyed: bool,
}

/// 投入の窓口。device と試験の両方が `Arc` で持ち、device の破棄の後も呼べる。
#[derive(Default)]
struct TestQueue {
    stub: FaultStub,
    state: Mutex<State>,
}

impl TestQueue {
    /// 待たずに錠を取る。錠を持ったまま渡された関数を呼ぶと、止まらずにここで落ちる。
    fn lock(&self) -> MutexGuard<'_, State> {
        match self.state.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => panic!("the state lock is held during a callback"),
        }
    }

    fn judge(&self, state: &State, sequence: u64) -> CompletionState {
        if state.destroyed || self.stub.is_lost() {
            CompletionState::Lost
        } else if self.stub.gate_armed() && state.gated.contains(&sequence) {
            CompletionState::Pending
        } else {
            CompletionState::Complete
        }
    }

    /// 終端なら錠を手放してその場で渡し、未完了なら表に置く。
    fn register(&self, token: SubmitToken, callback: CompletionCallback) {
        let terminal = {
            let mut state = self.lock();
            match self.judge(&state, token.sequence) {
                CompletionState::Pending => {
                    state.callbacks.push((token.sequence, callback));
                    return;
                }
                terminal => terminal,
            }
        };
        callback(terminal);
    }

    /// 終端に達した登録を表から外し、錠を手放してから判定の値を渡す。
    fn deliver_due(&self) {
        let mut due = Vec::new();
        {
            let mut state = self.lock();
            for (sequence, callback) in std::mem::take(&mut state.callbacks) {
                match self.judge(&state, sequence) {
                    CompletionState::Pending => state.callbacks.push((sequence, callback)),
                    terminal => due.push((terminal, callback)),
                }
            }
        }
        for (terminal, callback) in due {
            callback(terminal);
        }
    }

    /// 明示の破棄の本体。未配達の登録へ 1 回ずつ渡してから、ロストを記録する。
    fn destroy(&self) {
        let (value, callbacks) = {
            let mut state = self.lock();
            let value = if self.stub.is_lost() {
                CompletionState::Lost
            } else {
                CompletionState::Cancelled
            };
            state.destroyed = true;
            (value, std::mem::take(&mut state.callbacks))
        };
        for (_, callback) in callbacks {
            callback(value);
        }
        // 先にロストしていれば、スタブが 2 回目として無視する。
        self.stub
            .simulate_device_lost(DeviceLostReason::Destroyed)
            .expect("the stub accepts a loss");
    }
}

impl CommandQueue for TestQueue {
    fn create_encoder(&self) -> CommandEncoder {
        CommandEncoder::__backend_new(1, None)
    }

    fn submit(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let mut state = self.lock();
        state.last_sequence += 1;
        let sequence = state.last_sequence;
        if self.stub.gate_armed() {
            state.gated.insert(sequence);
        }
        Ok(SubmitToken::__backend_new(1, sequence, 1))
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.submit(self.create_encoder(), wait)
    }

    residency_submit_stub!();

    fn poll(&self, token: SubmitToken) -> CompletionState {
        let current = self.judge(&self.lock(), token.sequence);
        self.deliver_due();
        current
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.register(token, callback);
    }

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState)>) {
        self.register(token, callback);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        match self.poll(token) {
            CompletionState::Complete => Ok(()),
            CompletionState::Pending => Err(ContractError::Timeout),
            CompletionState::Lost | CompletionState::Cancelled => {
                Err(ContractError::DeviceLost { generation: 1 })
            }
        }
    }

    fn dispatch_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        _: &[Binding<'_>],
        _: &[ConstantBinding<'_>],
        _: [u32; 3],
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        Err(ContractError::Unsupported {
            op: "dispatch_ex",
            backend: BackendKind::Metal,
        })
    }

    fn max_buffer_bytes(&self) -> u64 {
        LIMITS.max_buffer_bytes
    }
}

/// `destroy` を上書きし、`Drop` では完了を待ってから残りを渡す device。
struct TestDevice {
    errors: fandhe_silicon_core::error_scope::ErrorRouter,
    ownership: DeviceOwnership,
    memory: NoMemory,
    queue: Arc<TestQueue>,
}

impl Capabilities for TestDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S1
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Device for TestDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        &self.errors
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        unreachable!()
    }

    fn backend(&self) -> BackendKind {
        BackendKind::Metal
    }

    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }

    fn generation(&self) -> u64 {
        1
    }

    fn memory(&self) -> &dyn MemoryOps {
        &self.memory
    }

    fn queue(&self) -> &dyn CommandQueue {
        &*self.queue
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: "test-adapter".to_string(),
            backend_name: "test-backend",
        }
    }

    fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
        Some(&self.queue.stub)
    }

    fn destroy(self: Box<Self>) {
        self.queue.destroy();
    }
}

impl DeviceLostNotify for TestDevice {
    fn set_lost_callback(&self, callback: LostCallback) {
        self.queue.stub.set_lost_callback(callback);
    }
}

impl Drop for TestDevice {
    fn drop(&mut self) {
        // `destroy` の後は表が空で、ここでは何も渡らない。
        self.queue.stub.open_gate().expect("the stub has a gate");
        self.queue.deliver_due();
    }
}

/// 受けた値と、受けたスレッドの列。
type Log = Arc<Mutex<Vec<(CompletionState, ThreadId)>>>;

/// 受けた値を `log` に足す関数を作る。
fn recorder(log: &Log) -> CompletionCallback {
    let log = Arc::clone(log);
    Box::new(move |state| log.lock().unwrap().push((state, thread::current().id())))
}

fn states(log: &Log) -> Vec<CompletionState> {
    log.lock()
        .unwrap()
        .iter()
        .map(|(state, _)| *state)
        .collect()
}

/// device と、破棄の後も呼べる queue。
fn open() -> (Box<dyn Device>, Arc<TestQueue>) {
    let queue = Arc::new(TestQueue::default());
    let device = Box::new(TestDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        ownership: DeviceOwnership::ProductIndependent,
        memory: NoMemory,
        queue: Arc::clone(&queue),
    });
    (device, queue)
}

/// 門を仕込んでから投入し、未完了であることを確かめた印を返す。
fn submit_pending(device: &dyn Device) -> SubmitToken {
    inject(device.fault_hooks(), HookFault::ArmGate).unwrap();
    let queue = device.queue();
    let token = queue.submit(queue.create_encoder(), &[]).unwrap();
    assert_eq!(queue.poll(token), CompletionState::Pending);
    token
}

// ERR-64
#[test]
fn destroy_delivers_cancelled_once_before_it_returns() {
    let (device, _queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    assert!(log.lock().unwrap().is_empty());
    device.destroy();
    assert_eq!(
        *log.lock().unwrap(),
        [(CompletionState::Cancelled, thread::current().id())]
    );
}

// ERR-64
#[test]
fn nothing_is_delivered_again_after_destroy() {
    let (device, queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    device.destroy();
    queue.stub.open_gate().unwrap();
    for _ in 0..3 {
        assert_eq!(queue.poll(token), CompletionState::Lost);
    }
    drop(queue);
    assert_eq!(states(&log), [CompletionState::Cancelled]);
}

// ERR-64
#[test]
fn destroy_delivers_cancelled_to_every_registration() {
    let (device, _queue) = open();
    let first = submit_pending(&*device);
    let second = submit_pending(&*device);
    assert_ne!(first, second);
    let logs = [Log::default(), Log::default(), Log::default()];
    for (token, log) in [first, second, second].into_iter().zip(&logs) {
        device.queue().on_complete(token, recorder(log));
    }
    device.destroy();
    for log in &logs {
        assert_eq!(states(log), [CompletionState::Cancelled]);
    }
}

// ERR-64
#[test]
fn destroy_delivers_cancelled_to_a_completed_but_undelivered_registration() {
    let (device, _queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    inject(device.fault_hooks(), HookFault::OpenGate).unwrap();
    assert!(log.lock().unwrap().is_empty());
    device.destroy();
    assert_eq!(states(&log), [CompletionState::Cancelled]);
}

// ERR-64
#[test]
fn destroy_does_not_touch_a_delivered_registration() {
    let (device, _queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    inject(device.fault_hooks(), HookFault::OpenGate).unwrap();
    assert_eq!(device.queue().poll(token), CompletionState::Complete);
    assert_eq!(states(&log), [CompletionState::Complete]);
    device.destroy();
    assert_eq!(states(&log), [CompletionState::Complete]);
}

// ERR-64
#[test]
fn poll_after_destroy_is_lost() {
    let (device, queue) = open();
    let token = submit_pending(&*device);
    device.destroy();
    assert_eq!(queue.poll(token), CompletionState::Lost);
    assert_eq!(queue.poll_ex(token), CompletionStateEx::Lost);
}

// ERR-64
#[test]
fn registration_after_destroy_delivers_lost_once() {
    let (device, queue) = open();
    let token = submit_pending(&*device);
    device.destroy();
    let log = Log::default();
    queue.on_complete(token, recorder(&log));
    assert_eq!(
        *log.lock().unwrap(),
        [(CompletionState::Lost, thread::current().id())]
    );
    assert_eq!(queue.poll(token), CompletionState::Lost);
    assert_eq!(states(&log), [CompletionState::Lost]);
}

// ERR-64
#[test]
fn destroy_after_a_loss_delivers_lost() {
    let (device, _queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .unwrap();
    assert!(log.lock().unwrap().is_empty());
    device.destroy();
    assert_eq!(states(&log), [CompletionState::Lost]);
}

// ERR-64
#[test]
fn drop_delivers_complete_and_never_cancelled() {
    let (device, queue) = open();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    drop(device);
    assert_eq!(states(&log), [CompletionState::Complete]);
    drop(queue);
    assert_eq!(states(&log), [CompletionState::Complete]);
}

// ERR-64
#[test]
fn a_callback_may_call_the_queue_during_destroy() {
    let (device, queue) = open();
    let token = submit_pending(&*device);
    let outer = Log::default();
    let inner = Log::default();
    let polled = Log::default();
    let record_outer = recorder(&outer);
    let record_inner = recorder(&inner);
    let record_polled = recorder(&polled);
    let reentered = Arc::clone(&queue);
    device.queue().on_complete(
        token,
        Box::new(move |state| {
            record_polled(reentered.poll(token));
            reentered.on_complete(token, record_inner);
            record_outer(state);
        }),
    );
    device.destroy();
    assert_eq!(states(&polled), [CompletionState::Lost]);
    assert_eq!(states(&inner), [CompletionState::Lost]);
    assert_eq!(states(&outer), [CompletionState::Cancelled]);
}

/// 受けたロストの理由の列。
type LostLog = Arc<Mutex<Vec<DeviceLostReason>>>;

/// 受けた理由を `log` に足す関数を作る。
fn lost_recorder(log: &LostLog) -> LostCallback {
    let log = Arc::clone(log);
    Box::new(move |reason| log.lock().unwrap().push(reason))
}

/// ロストの通知先を登録した device と、破棄の後も呼べる queue と、受けた理由の列。
fn open_with_lost_log() -> (Box<TestDevice>, Arc<TestQueue>, LostLog) {
    let queue = Arc::new(TestQueue::default());
    let device = Box::new(TestDevice {
        errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
        ownership: DeviceOwnership::ProductIndependent,
        memory: NoMemory,
        queue: Arc::clone(&queue),
    });
    let log = LostLog::default();
    device.set_lost_callback(lost_recorder(&log));
    (device, queue, log)
}

// ERR-65
#[test]
fn destroy_notifies_destroyed_once() {
    let (device, queue, lost) = open_with_lost_log();
    assert!(lost.lock().unwrap().is_empty());
    device.destroy();
    assert_eq!(*lost.lock().unwrap(), [DeviceLostReason::Destroyed]);
    assert_eq!(queue.stub.lost_callback_count(), 1);
    assert_eq!(queue.stub.lost_reason(), Some(DeviceLostReason::Destroyed));
}

// ERR-65
#[test]
fn drop_does_not_notify_a_loss() {
    let (device, queue, lost) = open_with_lost_log();
    assert_eq!(Arc::strong_count(&lost), 2);
    drop(device);
    assert!(lost.lock().unwrap().is_empty());
    assert_eq!(queue.stub.lost_callback_count(), 0);
    assert_eq!(queue.stub.lost_reason(), None);
    // 通知先は queue の中のスタブが持つので、queue も落とすと捕まえた値が落ちる。
    drop(queue);
    assert_eq!(Arc::strong_count(&lost), 1);
    assert!(lost.lock().unwrap().is_empty());
}

// ERR-65
#[test]
fn destroy_after_a_loss_notifies_only_the_first_reason() {
    let reasons = [
        DeviceLostReason::Unknown,
        DeviceLostReason::ValidationError("v".to_string()),
        DeviceLostReason::Unrecoverable("u".to_string()),
    ];
    for reason in reasons {
        let (device, queue, lost) = open_with_lost_log();
        inject(device.fault_hooks(), HookFault::DeviceLost(reason.clone())).unwrap();
        assert_eq!(*lost.lock().unwrap(), std::slice::from_ref(&reason));
        device.destroy();
        assert_eq!(*lost.lock().unwrap(), std::slice::from_ref(&reason));
        assert_eq!(queue.stub.lost_callback_count(), 1);
        assert_eq!(queue.stub.lost_reason(), Some(reason));
    }
}

// ERR-65
#[test]
fn destroy_delivers_cancelled_and_notifies_destroyed_once_each() {
    let (device, queue, lost) = open_with_lost_log();
    let token = submit_pending(&*device);
    let log = Log::default();
    device.queue().on_complete(token, recorder(&log));
    device.destroy();
    assert_eq!(states(&log), [CompletionState::Cancelled]);
    assert_eq!(*lost.lock().unwrap(), [DeviceLostReason::Destroyed]);
    assert_eq!(queue.stub.lost_callback_count(), 1);
}

/// 生成を失敗させる段。
#[cfg(feature = "sync-request")]
#[derive(Clone, Copy)]
enum FailAt {
    /// 何も作らないうち。
    Start,
    /// queue を作り終えた後。
    AfterQueue,
}

/// 生成の途中で持つ部分。落ちた回数を数える。
#[cfg(feature = "sync-request")]
struct Part {
    queue: Arc<TestQueue>,
    drops: Rc<Cell<u32>>,
}

#[cfg(feature = "sync-request")]
impl Drop for Part {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

/// 生成が作った部分を、`request` が戻った後に試験から見る控え。
#[cfg(feature = "sync-request")]
struct PartTrace {
    queue: Arc<TestQueue>,
    drops: Rc<Cell<u32>>,
}

#[cfg(feature = "sync-request")]
thread_local! {
    // `request` は関連関数で値を渡す口が無いので、失敗の段と控えをスレッドごとに受け渡す。
    static FAIL_AT: Cell<Option<FailAt>> = const { Cell::new(None) };
    static TRACE: RefCell<Option<PartTrace>> = const { RefCell::new(None) };
}

/// `FAIL_AT` の段で失敗する生成の入口。
#[cfg(feature = "sync-request")]
struct StagedProvider;

#[cfg(feature = "sync-request")]
impl DeviceProvider for StagedProvider {
    fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
        let fail_at = FAIL_AT.get();
        if matches!(fail_at, Some(FailAt::Start)) {
            return Err(ContractError::DeviceUnavailable("synthetic".to_string()));
        }
        let part = Part {
            queue: Arc::new(TestQueue::default()),
            drops: Rc::default(),
        };
        TRACE.set(Some(PartTrace {
            queue: Arc::clone(&part.queue),
            drops: Rc::clone(&part.drops),
        }));
        if matches!(fail_at, Some(FailAt::AfterQueue)) {
            return Err(ContractError::DeviceUnavailable("synthetic".to_string()));
        }
        Ok(Box::new(TestDevice {
            errors: fandhe_silicon_core::error_scope::ErrorRouter::new(),
            ownership: req.ownership,
            memory: NoMemory,
            queue: Arc::clone(&part.queue),
        }))
    }
}

/// 失敗の段を指定して同じ要求を出し、結果と作られた部分の控えを返す。
///
/// 段と控えは呼ぶたびに置き直すので、同じスレッドで続けて走る試験へ残らない。
#[cfg(feature = "sync-request")]
fn request(fail_at: Option<FailAt>) -> (Result<Box<dyn Device>, ContractError>, Option<PartTrace>) {
    FAIL_AT.set(fail_at);
    TRACE.set(None);
    let result = StagedProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    });
    (result, TRACE.take())
}

// ERR-66
#[cfg(feature = "sync-request")]
#[test]
fn request_failing_at_the_start_is_device_unavailable() {
    let (result, trace) = request(Some(FailAt::Start));
    assert!(matches!(result, Err(ContractError::DeviceUnavailable(_))));
    assert!(trace.is_none());
}

// ERR-66
#[cfg(feature = "sync-request")]
#[test]
fn request_failing_midway_drops_the_part_without_a_loss() {
    let (result, trace) = request(Some(FailAt::AfterQueue));
    assert!(matches!(result, Err(ContractError::DeviceUnavailable(_))));
    let trace = trace.expect("the queue was built before the failure");
    assert_eq!(trace.drops.get(), 1);
    // 残る持ち主は控えだけ。
    assert_eq!(Arc::strong_count(&trace.queue), 1);
    assert_eq!(trace.queue.stub.lost_reason(), None);
    assert_eq!(trace.queue.stub.lost_callback_count(), 0);
}

// ERR-66
#[cfg(feature = "sync-request")]
#[test]
fn request_failure_is_an_initialization_failure() {
    for fail_at in [FailAt::Start, FailAt::AfterQueue] {
        let (Err(error), _) = request(Some(fail_at)) else {
            panic!("the request must fail");
        };
        assert_eq!(error.failure_class(), FailureClass::Initialization);
    }
}

// ERR-66
#[cfg(feature = "sync-request")]
#[test]
fn request_after_a_failure_gives_a_device_without_an_earlier_loss() {
    let (failed, failed_trace) = request(Some(FailAt::AfterQueue));
    assert!(failed.is_err());
    let failed_queue = failed_trace.expect("the queue was built").queue;

    let (device, _) = request(None);
    let device = device.unwrap();
    let test_device = as_custom::<TestDevice>(&*device).expect("the provider gives a TestDevice");
    assert!(!Arc::ptr_eq(&failed_queue, &test_device.queue));
    let lost = LostLog::default();
    test_device.set_lost_callback(lost_recorder(&lost));
    assert!(lost.lock().unwrap().is_empty());

    // 通知先が効いていることを、この device 自身のロストで確かめる。
    inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .unwrap();
    assert_eq!(*lost.lock().unwrap(), [DeviceLostReason::Unknown]);
    assert_eq!(failed_queue.stub.lost_reason(), None);
}
