//! シェーダーのログの状態を作り、届いたログを受け皿の表へ積む（TASK-1567 のポインタ）。
//!
//! Metal が呼ぶ関数は枠の番号と世代だけを持ち、device にも利用者の関数にも触らない。どのスレッドから、いつ呼ばれてもよい。

use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicUsize;

use block2::RcBlock;
use fandhe_silicon_core::diagnostic_message::{
    DiagnosticMessage, DiagnosticMessageRouter, DroppedLogCounter,
};
use objc2_metal::{MTLCommandQueueDescriptor, MTLLogLevel, MTLLogState, MTLLogStateDescriptor};

use super::super::shader_log::{
    SINK_LIMIT, SinkKey, SinkTable, log_kind_of, text_of, units_to_read, unsupported,
};
use super::*;

/// プロセスの全部の device のログの受け皿。
static SINKS: SinkTable<SINK_LIMIT> = SinkTable::new();

/// プロセスの中で作るログの状態の数の上限。
///
/// ログの状態は作ったら手放さないので、作り直しを繰り返しても、残る量がこの数で止まる。
const STATE_LIMIT: usize = 16;

/// これまでに作ったログの状態の数。減らない。
static STATES: AtomicUsize = AtomicUsize::new(0);

/// Metal が渡す subsystem・category。使わない。null のことがある。
type Tag = *mut NSString;

/// Metal が渡す本文。
type Body = NonNull<NSString>;

/// device 1 つ分のログの受け取り。
///
/// 落とすと枠を手放し、以後に届いたログは捨てる。ログの状態の参照は 1 つ残し、プロセスの終わりまで解放しない。
pub(super) struct ShaderLog {
    router: Arc<DiagnosticMessageRouter>,
    /// Metal は捨てた件数を返さない。
    dropped: DroppedLogCounter,
    sink: SinkKey,
    state: ManuallyDrop<Retained<ProtocolObject<dyn MTLLogState>>>,
}

impl ShaderLog {
    /// `buffer_size` バイトのログの状態を作り、受ける関数を登録する。`buffer_size` は `log_buffer_of` の値。
    pub(super) fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        buffer_size: isize,
    ) -> Result<Self, ContractError> {
        let unavailable = |what: String| ContractError::DeviceUnavailable(what);
        if !device.respondsToSelector(sel!(newLogStateWithDescriptor:error:)) {
            return Err(unsupported());
        }
        let descriptor = MTLLogStateDescriptor::new();
        descriptor.setLevel(MTLLogLevel::Debug);
        // SAFETY: `buffer_size` は `log_buffer_of` を通った 1024 以上 64 MiB 以下の値で、
        // Metal の文書の範囲（1 KB 以上 1 GB 以下）に入る。値は整数で、Metal が読むメモリを指さない。
        unsafe { descriptor.setBufferSize(buffer_size) };
        let state = device
            .newLogStateWithDescriptor_error(&descriptor)
            .map_err(|e| {
                unavailable(format!(
                    "shader log state creation failed: {}",
                    describe(&e)
                ))
            })?;
        // 上限を超えた回は、キューにも関数にも渡す前の `state` を落として断る。
        STATES
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |made| {
                (made < STATE_LIMIT).then_some(made + 1)
            })
            .map_err(|_| {
                unavailable(format!(
                    "no more than {STATE_LIMIT} shader log states can be created in a process"
                ))
            })?;
        let router = Arc::new(DiagnosticMessageRouter::new());
        let sink = SINKS.claim(Arc::clone(&router)).ok_or_else(|| {
            unavailable(format!(
                "no more than {SINK_LIMIT} devices can receive shader logs at the same time"
            ))
        })?;
        let log = Self {
            router,
            dropped: DroppedLogCounter::unavailable(),
            sink,
            state: ManuallyDrop::new(state),
        };
        let handler = RcBlock::new(move |_: Tag, _: Tag, level: MTLLogLevel, body: Body| {
            // SAFETY: `body` は Metal がこの呼び出しの引数として渡す `NSString` で、呼び出しの間だけ生きる。
            // 参照はこの関数の外へ出さず、`receive` は中身を Rust の文字列に写してから戻る。
            receive(sink, level, unsafe { body.as_ref() });
        });
        // SAFETY: 関数が捕捉するのは整数だけの `SinkKey` で、どのスレッドから、いつ、同時に呼ばれてもよい。
        // 触るのは `'static` の表だけで、device やログの状態の寿命に依らない。関数は Metal が複製して持ち、
        // panic は `receive` が止めるので Objective-C の側へ巻き戻さない。
        unsafe { log.state.addLogHandler(&handler) };
        Ok(log)
    }

    pub(super) fn router(&self) -> &DiagnosticMessageRouter {
        &self.router
    }

    pub(super) fn dropped(&self) -> &DroppedLogCounter {
        &self.dropped
    }
}

impl Drop for ShaderLog {
    fn drop(&mut self) {
        SINKS.release(self.sink);
    }
}

/// コマンドキューを作る。`log` があれば、そのログの状態を使うキューにする。製品のキューは全部ここで作る。
pub(super) fn new_queue(
    device: &ProtocolObject<dyn MTLDevice>,
    log: Option<&ShaderLog>,
) -> Option<Retained<ProtocolObject<dyn MTLCommandQueue>>> {
    let Some(log) = log else {
        return device.newCommandQueue();
    };
    let descriptor = MTLCommandQueueDescriptor::new();
    descriptor.setLogState(Some(&log.state));
    device.newCommandQueueWithDescriptor(&descriptor)
}

/// ログ 1 件を受け皿へ積む。Metal が呼ぶ関数の本体で、panic を外へ出さない。
fn receive(sink: SinkKey, level: MTLLogLevel, body: &NSString) {
    let received = catch_unwind(AssertUnwindSafe(|| {
        SINKS.accept(sink, || {
            let units = (0..units_to_read(body.length())).map(|i| body.characterAtIndex(i));
            DiagnosticMessage::from_log(BACKEND, log_kind_of(level.0), &text_of(units))
        })
    }));
    if let Err(payload) = received {
        discard_panic(payload);
    }
}
