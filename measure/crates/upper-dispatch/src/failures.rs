//! 失敗の値が、下-1 を直接呼ぶ道と上の層を通す道で同じになるかを見る手順（TASK-2426）。
//!
//! 引数は共通の crate の `Device` だけで、背後実装の名前を持たない。各背後実装の試験（`tests/`）が device と
//! カーネルの入力を渡して呼び、返った組を [`compare`] と期待の値に照らす。投入の前で止まる dispatch は
//! 記録までで、device の破棄の手順だけが空の記録先を投入する。
//!
//! 手順が `Err` を返したときは、確保したバッファを解放しない。読み戻しの知らせが届かないまま返ると、そのバッファが
//! まだ使われていることがある。呼ぶ側は、`Err` を受けたら渡した device を使い続けずに破棄する。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::dispatch_inputs::{DISPATCH_INPUTS, DispatchInput};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::{Binding, PipelineHandle, PipelineInput};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
use fandhe_silicon_upper::{
    BindGroup, BindGroupConst, BindGroupEntry, Buffer, ComputePipeline, QuerySet, UpperDevice,
};

use crate::THREADS_PER_THREADGROUP;

/// 手順が確保するバッファの長さ。
pub const BUFFER_LEN: u64 = 16;

/// 非同期の知らせを待つ上限の時間。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 束縛して dispatch するときに元にする、照らしを通る入力の名前。
const BASE_INPUT: &str = "pass_base";

/// 手順が使うカーネルの入力を作る関数。入力は複製できないので、道ごとに作る。
pub type Kernel<'k> = &'k dyn Fn() -> PipelineInput<'k>;

/// 片方の道が観測した値。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// 成否だけを持つ操作の結果。
    Done(Result<(), ContractError>),
    /// 読み戻しの結果。
    Bytes(Result<Vec<u8>, ContractError>),
    /// `poll` の結果。
    State(CompletionState),
    /// `poll_ex` の結果。
    StateEx(CompletionStateEx),
    /// 完了の知らせが届いた回数。
    Notices(usize),
}

/// 1 つの操作を 2 つの道で流した値の組。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// 渡した物の種類。
    pub case: &'static str,
    /// 操作の名前。
    pub op: &'static str,
    /// 下-1 を直接呼んだ値。
    pub direct: Value,
    /// 上の層を通した値。
    pub via_upper: Value,
}

/// 比べる対象ではない準備の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcedureError {
    /// device が compute の口を持たない。
    NoCompute,
    /// device が問合せの組の口を持たない。
    NoQuerySets,
    /// 元にする dispatch の入力が無い、または dispatch_dims を作れない。
    NoBaseInput,
    /// バッファの確保または書き込みに失敗した。
    Buffer(ContractError),
    /// パイプラインの作成に失敗した。
    Pipeline(ContractError),
    /// 空の記録先の投入に失敗した。
    Submit(ContractError),
    /// 確保の上限を設定できなかった。
    Limit(ContractError),
    /// 非同期の知らせが上限の時間内に届かなかった。
    NoCompletion,
}

/// 2 つの道の値が全部同じかを見る。
///
/// - 前提: `observations` は手順が返した組。
/// - 戻り値: 全部同じなら `Ok(())`。
/// - エラー: 値が違う組の一覧。組が 1 つも無いときも失敗にする（空の一覧）。
pub fn compare(observations: &[Observation]) -> Result<(), Vec<&Observation>> {
    let differing: Vec<&Observation> = observations
        .iter()
        .filter(|o| o.direct != o.via_upper)
        .collect();
    if observations.is_empty() || !differing.is_empty() {
        return Err(differing);
    }
    Ok(())
}

/// 別の device（`other`）が払い出したバッファを、`device` の各操作に渡す。
///
/// - 前提: `device` と `other` は別の device。`device` は compute の口を持つ。`kernel` は `device` が受け付ける入力を返す。
/// - 戻り値: 操作ごとの値の組と、`device` 自身のバッファの中身の組。
/// - エラー: 準備の失敗と、非同期の知らせが上限の時間内に届かないとき。
pub fn foreign_buffer(
    device: &dyn Device,
    other: &dyn Device,
    kernel: Kernel<'_>,
) -> Result<Vec<Observation>, ProcedureError> {
    let mut probe = Probe::new(device, kernel)?;
    let foreign = allocate(other)?;
    probe.buffer_ops("foreign_buffer", &foreign)?;
    other.memory().free(foreign.into_handle());
    probe.finish()
}

/// `device` が払い出していないハンドル（知らない番号・違う世代・破棄の後の写し）を各操作に渡す。
///
/// - 前提: `device` は compute の口を持つ。`kernel` は `device` が受け付ける入力。
/// - 戻り値: 操作ごとの値の組と、`device` 自身のバッファの中身の組。
/// - エラー: 準備の失敗と、非同期の知らせが上限の時間内に届かないとき。
pub fn unusable_handles(
    device: &dyn Device,
    kernel: Kernel<'_>,
) -> Result<Vec<Observation>, ProcedureError> {
    let mut probe = Probe::new(device, kernel)?;
    let own = probe.own.handle();
    let generation = own.__backend_generation();
    let id = own.__backend_id();
    let unknown = forged(own, generation, u64::MAX);
    let stale = forged(own, generation ^ 1, id);

    let destroyed = allocate(device)?;
    let copy = forged(
        destroyed.handle(),
        destroyed.handle().__backend_generation(),
        destroyed.handle().__backend_id(),
    );
    device.memory().destroy(destroyed.into_handle());

    probe.buffer_ops("unknown_id", &unknown)?;
    probe.buffer_ops("stale_generation", &stale)?;
    probe.buffer_ops("destroyed", &Buffer::from_handle(copy.into_handle()))?;
    probe.finish()
}

/// 確保の上限を下げて確保を断らせ、上限を戻すとまた作れて使えることを見る。
///
/// - 前提: `device` はロストしていない。確保の上限は呼ぶ前の値へ戻す。
/// - 戻り値: 断られた確保・戻した後の確保・読み書きの組。
/// - エラー: 上限を設定できないとき、読み戻しの知らせが上限の時間内に届かないとき。
pub fn allocation_limit(device: &dyn Device) -> Result<Vec<Observation>, ProcedureError> {
    let before = device.memory().memory_report().held().limit();
    let direct = limited_allocation(device, before, false)?;
    let via_upper = limited_allocation(device, before, true)?;
    Ok(["refused", "restored", "usable"]
        .into_iter()
        .zip(direct.into_iter().zip(via_upper))
        .map(|(op, (direct, via_upper))| Observation {
            case: "allocation_limit",
            op,
            direct,
            via_upper,
        })
        .collect())
}

/// 片方の道で、上限 0 の確保、上限を `before` に戻した確保、読み書きを順に流す。
fn limited_allocation(
    device: &dyn Device,
    before: Option<u64>,
    via_upper: bool,
) -> Result<[Value; 3], ProcedureError> {
    let memory = device.memory();
    let create = || {
        if via_upper {
            UpperDevice::new(device).create_buffer(BUFFER_LEN, usage())
        } else {
            memory
                .allocate(BUFFER_LEN, usage())
                .map(Buffer::from_handle)
        }
    };
    memory
        .set_memory_limit(Some(0))
        .map_err(ProcedureError::Limit)?;
    let refused = create().map(|b| memory.free(b.into_handle()));
    memory
        .set_memory_limit(before)
        .map_err(ProcedureError::Limit)?;
    let (restored, contents) = match create() {
        Ok(buffer) => {
            let contents = round_trip(device, &buffer, via_upper)?;
            memory.free(buffer.into_handle());
            (Ok(()), contents)
        }
        Err(e) => (Err(e.clone()), Err(e)),
    };
    Ok([
        Value::Done(refused),
        Value::Done(restored),
        Value::Bytes(contents),
    ])
}

/// 背後実装が断りうる種類（描画の印）の問合せの組を作る。作れた場合はすぐ破棄する。
///
/// - 前提: `device` は問合せの組の口を持つ。
/// - 戻り値: 作成の結果の組。
/// - エラー: 問合せの組の口が無いとき。
pub fn occlusion_query_set(device: &dyn Device) -> Result<Vec<Observation>, ProcedureError> {
    let query_sets = device.query_sets().ok_or(ProcedureError::NoQuerySets)?;
    let desc = QuerySetDescriptor::new(QueryType::Occlusion, 1);
    let direct = query_sets
        .create_query_set(&desc)
        .map(|handle| query_sets.destroy(handle));
    let via_upper = QuerySet::create(query_sets, &desc).map(|set| set.destroy(query_sets));
    Ok(vec![Observation {
        case: "occlusion_query_set",
        op: "create",
        direct: Value::Done(direct),
        via_upper: Value::Done(via_upper),
    }])
}

/// 2 つの道で別々の device を 1 つずつ破棄し、残った `survivor` から破棄した device の物を使う。
///
/// - 前提: 3 つは別の device。`survivor` は compute の口を持ち、`kernel` はそれが受け付ける入力。
///   `direct_victim` は契約の `destroy`、`upper_victim` は `UpperDevice::destroy` で破棄する。
/// - 戻り値: 完了の知らせの回数、投入の印の `poll`・`poll_ex`、破棄した device のバッファを渡した操作、
///   `survivor` 自身のバッファの中身の組。
/// - エラー: 準備の失敗と、知らせが上限の時間内に届かないとき。
pub fn destroyed_device(
    survivor: &dyn Device,
    direct_victim: Box<dyn Device>,
    upper_victim: Box<dyn Device>,
    kernel: Kernel<'_>,
) -> Result<Vec<Observation>, ProcedureError> {
    let mut probe = Probe::new(survivor, kernel)?;

    let direct_buffer = allocate(direct_victim.as_ref())?;
    let direct_count = Arc::new(AtomicUsize::new(0));
    let direct_token = {
        let queue = direct_victim.queue();
        let token = queue
            .submit(queue.create_encoder(), &[])
            .map_err(ProcedureError::Submit)?;
        let count = Arc::clone(&direct_count);
        queue.on_complete(
            token,
            Box::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }),
        );
        token
    };
    direct_victim.destroy();

    let upper_buffer = allocate(upper_victim.as_ref())?;
    let upper_count = Arc::new(AtomicUsize::new(0));
    let upper_id = {
        let queue = UpperDevice::new(upper_victim.as_ref()).queue();
        let id = queue
            .submit(queue.create_command_encoder().finish())
            .map_err(ProcedureError::Submit)?;
        let count = Arc::clone(&upper_count);
        queue.on_submitted_work_done(
            id,
            Box::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }),
        );
        id
    };
    UpperDevice::destroy(upper_victim);

    // 知らせは別のスレッドから届きうるので、両方が 1 回以上になるまで上限の時間だけ待ってから数える。
    let deadline = Instant::now() + WAIT_LIMIT;
    while (direct_count.load(Ordering::SeqCst) == 0 || upper_count.load(Ordering::SeqCst) == 0)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(1));
    }
    let notices = (
        direct_count.load(Ordering::SeqCst),
        upper_count.load(Ordering::SeqCst),
    );
    if notices.0 == 0 || notices.1 == 0 {
        return Err(ProcedureError::NoCompletion);
    }

    let direct_queue = survivor.queue();
    let upper_queue = UpperDevice::new(survivor).queue();
    probe.push(
        "destroyed_device",
        "work_done_notices",
        Value::Notices(notices.0),
        Value::Notices(notices.1),
    );
    probe.push(
        "destroyed_device",
        "poll",
        Value::State(direct_queue.poll(direct_token)),
        Value::State(upper_queue.poll(upper_id)),
    );
    probe.push(
        "destroyed_device",
        "poll_ex",
        Value::StateEx(direct_queue.poll_ex(direct_token)),
        Value::StateEx(upper_queue.poll_ex(upper_id)),
    );
    probe.buffer_ops_each("destroyed_device_buffer", &direct_buffer, &upper_buffer)?;
    probe.finish()
}

/// 直接の道と上の層の道の結果の組。
type Pair = (Result<(), ContractError>, Result<(), ContractError>);

/// 1 つの device に対する、バッファの操作の流し。各手順が作り、最後に `finish` で組を受け取る。
struct Probe<'d> {
    device: &'d dyn Device,
    input: &'static DispatchInput,
    direct_pipeline: PipelineHandle,
    upper_pipeline: ComputePipeline<'d>,
    /// コピーの相手と、中身が変わらないことの確かめに使う `device` 自身のバッファ。
    own: Buffer,
    observations: Vec<Observation>,
}

/// `Probe::own` に先に書く中身。
const PATTERN: [u8; BUFFER_LEN as usize] = [0x3C; BUFFER_LEN as usize];

impl<'d> Probe<'d> {
    fn new(device: &'d dyn Device, kernel: Kernel<'_>) -> Result<Self, ProcedureError> {
        let compute = device.compute().ok_or(ProcedureError::NoCompute)?;
        let input = DISPATCH_INPUTS
            .iter()
            .find(|i| i.name == BASE_INPUT)
            .ok_or(ProcedureError::NoBaseInput)?;
        let layout = input.layout();
        let direct_pipeline = compute
            .create_pipeline_checked(kernel(), &layout, input.declared)
            .map_err(ProcedureError::Pipeline)?;
        let upper_pipeline = ComputePipeline::create_checked(
            compute,
            kernel(),
            &layout,
            input.declared,
            THREADS_PER_THREADGROUP,
            Vec::new(),
        )
        .map_err(ProcedureError::Pipeline)?;
        let own = allocate(device)?;
        device
            .memory()
            .upload(own.handle(), 0, &PATTERN)
            .map_err(ProcedureError::Buffer)?;
        Ok(Self {
            device,
            input,
            direct_pipeline,
            upper_pipeline,
            own,
            observations: Vec::new(),
        })
    }

    fn push(&mut self, case: &'static str, op: &'static str, direct: Value, via_upper: Value) {
        self.observations.push(Observation {
            case,
            op,
            direct,
            via_upper,
        });
    }

    /// `own` の中身を 2 つの道で読んで足し、集めた組を返す。
    fn finish(mut self) -> Result<Vec<Observation>, ProcedureError> {
        let direct = read(self.device, &self.own, false)?;
        let via_upper = read(self.device, &self.own, true)?;
        self.push(
            "own_buffer",
            "contents",
            Value::Bytes(direct),
            Value::Bytes(via_upper),
        );
        self.device.memory().free(self.own.into_handle());
        Ok(self.observations)
    }

    /// 2 つの道に同じ `bad` を渡す。
    fn buffer_ops(&mut self, case: &'static str, bad: &Buffer) -> Result<(), ProcedureError> {
        self.buffer_ops_each(case, bad, bad)
    }

    /// 直接の道に `direct_bad`、上の層の道に `upper_bad` を渡して、バッファの各操作を流す。
    fn buffer_ops_each(
        &mut self,
        case: &'static str,
        direct_bad: &Buffer,
        upper_bad: &Buffer,
    ) -> Result<(), ProcedureError> {
        let device = self.device;
        let memory = device.memory();
        let upper = UpperDevice::new(device);
        let bytes = [0xEE_u8; BUFFER_LEN as usize];

        let direct = memory.upload(direct_bad.handle(), 0, &bytes);
        let via = upper.queue().write_buffer(upper_bad, 0, &bytes);
        self.push(case, "write", Value::Done(direct), Value::Done(via));

        let direct = memory
            .write_buffer_with(direct_bad.handle(), 0, BUFFER_LEN)
            .map(drop);
        let via = upper
            .queue()
            .write_buffer_with(upper_bad, 0, BUFFER_LEN)
            .map(drop);
        self.push(case, "write_with", Value::Done(direct), Value::Done(via));

        let direct = read(device, direct_bad, false)?;
        let via = read(device, upper_bad, true)?;
        self.push(case, "read", Value::Bytes(direct), Value::Bytes(via));

        let (sender, receiver) = mpsc::channel();
        memory.map_async(
            direct_bad.handle(),
            MapMode::Write,
            0,
            BUFFER_LEN,
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        );
        let direct = wait(device, &receiver)?;
        let (sender, receiver) = mpsc::channel();
        upper_bad.map_write_async(
            &upper,
            0,
            BUFFER_LEN,
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        );
        let via = wait(device, &receiver)?;
        self.push(case, "map_write", Value::Done(direct), Value::Done(via));

        for (op, bad_is_source) in [("copy_from", true), ("copy_to", false)] {
            let own = &self.own;
            let mut encoder = device.queue().create_encoder();
            let (src, dst) = if bad_is_source {
                (direct_bad, own)
            } else {
                (own, direct_bad)
            };
            let direct = memory.copy_buffer_to_buffer(
                &mut encoder,
                src.handle(),
                0,
                dst.handle(),
                0,
                BUFFER_LEN,
            );
            let mut encoder = upper.queue().create_command_encoder();
            let (src, dst) = if bad_is_source {
                (upper_bad, own)
            } else {
                (own, upper_bad)
            };
            let via = encoder.copy_buffer_to_buffer(src, 0, dst, 0, BUFFER_LEN);
            self.push(case, op, Value::Done(direct), Value::Done(via));
        }

        let mut encoder = device.queue().create_encoder();
        let direct = memory.clear_buffer(&mut encoder, direct_bad.handle(), 0, BUFFER_LEN);
        let mut encoder = upper.queue().create_command_encoder();
        let via = encoder.clear_buffer(upper_bad, 0, BUFFER_LEN);
        self.push(case, "clear", Value::Done(direct), Value::Done(via));

        let (direct, via) = self.dispatch(direct_bad, upper_bad)?;
        self.push(case, "dispatch", Value::Done(direct), Value::Done(via));
        Ok(())
    }

    /// `BASE_INPUT` の束縛のバッファを差し替えて、dispatch を記録する（投入しない）。
    fn dispatch(&self, direct_bad: &Buffer, upper_bad: &Buffer) -> Result<Pair, ProcedureError> {
        let device = self.device;
        let input = self.input;
        let dims = input
            .dispatch_dims(device.limits().max_dispatch_dims)
            .ok_or(ProcedureError::NoBaseInput)?;
        let bindings: Vec<Binding<'_>> = input
            .buffers
            .iter()
            .map(|spec| Binding::new(spec.slot, direct_bad.handle(), spec.offset))
            .collect();
        let constants = input.constants();
        let mut encoder = device.queue().create_encoder();
        let direct = device.queue().dispatch_checked(
            &mut encoder,
            &self.direct_pipeline,
            &bindings,
            &constants,
            input.declared,
            dims,
            THREADS_PER_THREADGROUP,
            &[],
        );
        let entries: Vec<BindGroupEntry<'_>> = input
            .buffers
            .iter()
            .map(|spec| BindGroupEntry {
                slot: spec.slot,
                buffer: upper_bad,
                offset: spec.offset,
            })
            .collect();
        let constants: Vec<BindGroupConst<'_>> = input
            .constants
            .iter()
            .map(|c| BindGroupConst {
                slot: c.slot,
                bytes: c.bytes,
            })
            .collect();
        let group = BindGroup::new(&entries, &constants);
        let mut pass = UpperDevice::new(device)
            .queue()
            .create_command_encoder()
            .begin_compute_pass()
            .set_pipeline(&self.upper_pipeline)
            .set_bind_group(&group);
        let via = pass.dispatch_workgroups(dims);
        drop(pass.end());
        Ok((direct, via))
    }
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

fn allocate(device: &dyn Device) -> Result<Buffer, ProcedureError> {
    device
        .memory()
        .allocate(BUFFER_LEN, usage())
        .map(Buffer::from_handle)
        .map_err(ProcedureError::Buffer)
}

/// `of` の device の識別子・長さ・用途を保ち、世代と番号を差し替えた、どこも払い出していないハンドルを作る。
/// 試験の入力を作るための背後実装向けの口で、製品のコードは使わない。
fn forged(of: &BufferHandle, generation: u64, id: u64) -> Buffer {
    Buffer::from_handle(BufferHandle::__backend_new(
        generation,
        id,
        of.__backend_device_id(),
        of.size(),
        of.usage(),
    ))
}

/// 非同期の知らせを、`device` を poll しながら上限の時間まで待つ。
fn wait<T>(device: &dyn Device, receiver: &Receiver<T>) -> Result<T, ProcedureError> {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match receiver.try_recv() {
            Ok(value) => return Ok(value),
            Err(TryRecvError::Disconnected) => return Err(ProcedureError::NoCompletion),
            Err(TryRecvError::Empty) if Instant::now() >= deadline => {
                return Err(ProcedureError::NoCompletion);
            }
            Err(TryRecvError::Empty) => {
                let _ = device.poll_device();
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// バッファの先頭から `BUFFER_LEN` バイトを、指定の道で読み戻す。
fn read(
    device: &dyn Device,
    buffer: &Buffer,
    via_upper: bool,
) -> Result<Result<Vec<u8>, ContractError>, ProcedureError> {
    let (sender, receiver) = mpsc::channel();
    let callback = Box::new(move |result| {
        let _ = sender.send(result);
    });
    if via_upper {
        buffer.read_async(&UpperDevice::new(device), 0, BUFFER_LEN, callback);
    } else {
        device
            .memory()
            .download_async(buffer.handle(), 0, BUFFER_LEN, callback);
    }
    wait(device, &receiver)
}

/// 指定の道で書いて読み戻す。
fn round_trip(
    device: &dyn Device,
    buffer: &Buffer,
    via_upper: bool,
) -> Result<Result<Vec<u8>, ContractError>, ProcedureError> {
    let written = if via_upper {
        UpperDevice::new(device)
            .queue()
            .write_buffer(buffer, 0, &PATTERN)
    } else {
        device.memory().upload(buffer.handle(), 0, &PATTERN)
    };
    match written {
        Ok(()) => read(device, buffer, via_upper),
        Err(e) => Ok(Err(e)),
    }
}
