//! GL の device を開くときに作る物と落とすときの片付け（TASK-2607・TASK-2608 のポインタ）、バッファの確保と解放（TASK-2646 のポインタ）。
//! 束縛の組は子の `bind_groups`、テクスチャは子の `textures`、サンプラーは子の `samplers`、問合せの組は子の `query_sets`、
//! 組ごとに共有するプログラムは子の `programs`、計算のパイプラインは子の `compute_pipelines`、dispatch の記録と実行は子の `compute_dispatch`、間接の数の照らしは子の `indirect_dispatch`、
//! 投入は子の `submission`、CPU 側のメモリは子の `readback` にある。
//!
//! どれも、context の順番を取っている間にだけ GL を呼ぶ。作った物は 1 回だけ消す。
//! `GlDevice` が本体を持つ転送の `Result` の操作と、`dispatch_ex`・集合のある `submit_with_residency_sets` は、ロストの後は `DeviceLost`、
//! それまでは `Unsupported` と答える。
//!
//! 錠の順は「context の順番 → 表」。表の錠を持ったまま、順番もほかの表の錠も待たない。例外は、投入が使う物を照らす所
//! （バッファ → テクスチャ → サンプラー → 問合せの組）、問合せの命令を記録する所（記録中の表 → 問合せの組）、通知先を選ぶ所（通知先 → 投入）で、
//! この順に重ねて取る。対応付けでは、（バッファ → 対応付けの通知待ちの一覧）と、一覧を持ったまま投入の表を読む所がある。
//! 対応付けの台帳の錠は葉で、表や一覧を持ったまま取り、取っている間にほかの錠は取らない。
//! 対応付けの写しの読みと書き戻し（子の `map_copy`）は、順番を取ったままバッファの表の錠を持ち、その中で GL を呼ぶ。
//! そこでロストへ移すことがある。
//! 間接の dispatch の数の照らし（子の `indirect_dispatch`）では、（照らしのプログラム → バッファ）の順に重ねる。順番を
//! 取ったまま照らしのプログラムの錠を持ち、プログラムを作る間と照らしのシェーダーを走らせる間は、その中で GL を呼ぶ。
//! 作る間は、そこでロストへ移すことがある。走らせる間は、バッファの表の錠も持ち、読んだエラーは両方の錠を放してから扱う。
//! 照らしのプログラムが在るかを見るだけの所（`ensure_indirect_check` の先頭）は、順番を取らずにその錠だけを取って、すぐ放す。

// `unsafe` を持つ子は `compute_dispatch` と `indirect_dispatch` だけ。`forbid` は子で外せないので `deny` にし、ほかの子は各自が `forbid` する。
#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "bind group setting, query set, sampler, texture and object label operations have no caller in product code"
    )
)]

mod bind_groups;
mod compute_dispatch;
mod compute_pipelines;
mod compute_ranges;
mod compute_shaders;
mod indirect_dispatch;
mod map_copy;
mod map_ops;
mod programs;
mod query_sets;
mod readback;
mod samplers;
mod submission;
mod texture_copies;
mod textures;
mod transfers;
mod transitions;
mod views;

pub(super) use compute_ranges::CheckedRange;
pub(super) use texture_copies::TextureCopy;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::mem;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    API_INSTANCE_WGSL_LANGUAGE_FEATURES, BackendKind, CUSTOM_PORT_AVAILABLE, Capabilities,
    CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::debug_capability_key::LABEL_DELIVERY;
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, __backend_next_encoder_id, Binding, CommandEncoder, CommandQueue,
    ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferRequirements, BufferUsage,
    DedicatedRequirement, HeapDescriptor, HeapHandle, MapMode, MappedRange, MappedRangeMut,
    MemoryAdvice, MemoryEvents, MemoryLocation, MemoryOps, MemoryReport, PurgeableState,
    ResidencyPriority, ResidencySetHandle, StagingWrite,
};
use fandhe_silicon_core::query_set::{ResolveDestinationState, ResolveLedger};

use super::adapter::{GlPart, LIMITS, NOT_SUPPORTED};
use super::buffer::{self, Plan, Target};
use super::clear::{self, Dialect};
use super::context::{EnterError, Entered, SharedContext};
use super::debug::Labels;
use super::encoder::OpenEncoders;
use super::gl::{
    Buffer, Current, Framebuffer, IntegerName, MissingFunction, Named, PixelAlignment, Program,
    VertexArray,
};
use super::map_views::HostMemory;
use super::texture::Support;
use super::version::ContextVersion;
use crate::map_ledger::MapLedger;
use crate::resource_ledger::{BlockLedger, ResourceCounts};
use compute_pipelines::ComputePipelines;
use map_copy::HostCopy;
use map_ops::MapWait;
use programs::Programs;
use query_sets::QuerySets;
use samplers::Samplers;
use submission::{Callbacks, Submissions};
use textures::Textures;

const BACKEND: BackendKind = BackendKind::Gl;

/// 0 で埋めたバッファの大きさ。
const ZERO_BUFFER_SIZE: usize = 256 * 1024;

const GL_NO_ERROR: u32 = 0;
const GL_INVALID_OPERATION: u32 = 0x0502;
const GL_OUT_OF_MEMORY: u32 = 0x0505;
const GL_CONTEXT_LOST: u32 = 0x0507;

/// 溜まったエラーを読む回数の上限。同じエラーを返し続けるドライバーでも止まる。
const ERROR_READ_LIMIT: usize = 16;

/// device の世代の源。
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// バッファの識別子の源。
static NEXT_BUFFER_ID: AtomicU64 = AtomicU64::new(1);

/// `source` から値を 1 つ払い出す。尽きたら `None` で、源は動かさない。
fn take_next(source: &AtomicU64) -> Option<u64> {
    source
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
            next.checked_add(1)
        })
        .ok()
}

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::DeviceUnavailable(reason.into())
}

/// 表に無いハンドルのエラー。破棄した物・前の世代の物・知らない識別子を区別しない。
fn unknown(object: &str) -> ContractError {
    ContractError::InvalidArgument(format!("unknown {object} handle"))
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BACKEND,
    }
}

/// GL のエラーの名前。知らない番号は 16 進の 4 桁。
fn error_name(code: u32) -> String {
    let name = match code {
        0x0500 => "GL_INVALID_ENUM",
        0x0501 => "GL_INVALID_VALUE",
        0x0502 => "GL_INVALID_OPERATION",
        0x0503 => "GL_STACK_OVERFLOW",
        0x0504 => "GL_STACK_UNDERFLOW",
        GL_OUT_OF_MEMORY => "GL_OUT_OF_MEMORY",
        0x0506 => "GL_INVALID_FRAMEBUFFER_OPERATION",
        GL_CONTEXT_LOST => "GL_CONTEXT_LOST",
        _ => return format!("{code:#06X}"),
    };
    name.to_owned()
}

/// `error_name` を、読んだ順に並べる。
fn error_names(codes: &[u32]) -> String {
    let names: Vec<String> = codes.iter().map(|code| error_name(*code)).collect();
    names.join(", ")
}

/// `read_errors` が読んだエラーが、device を使い続けられないことを示すか。上限まで読んでも無くならなかったときも含む。
fn is_fatal(errors: &[u32]) -> bool {
    errors.len() >= ERROR_READ_LIMIT
        || errors
            .iter()
            .any(|code| matches!(*code, GL_OUT_OF_MEMORY | GL_CONTEXT_LOST))
}

/// GL を呼ぶ前に要求を照らす。プロファイル → 所有形態の順で、最初に当たったものを返す。
fn check_request(request: &DeviceRequest) -> Result<(), ContractError> {
    match request.profile {
        Profile::ComputeOnly => {}
        Profile::Graphics if cfg!(feature = "graphics") => {}
        profile => {
            return Err(ContractError::InvalidCombination(format!(
                "backend {BACKEND:?} does not serve profile {profile:?} in this build"
            )));
        }
    }
    match request.ownership {
        DeviceOwnership::ProductIndependent => Ok(()),
        DeviceOwnership::Shared => Err(unsupported("request(DeviceOwnership::Shared)")),
        DeviceOwnership::Imported { .. } => Err(unsupported("request(DeviceOwnership::Imported)")),
        _ => Err(ContractError::InvalidCombination(
            "unknown device ownership".to_owned(),
        )),
    }
}

/// 開く処理が途中で止まった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// 名前が返らなかった。中は物の名前。
    Missing(&'static str),
    /// 基盤が持つクリアのシェーダーを用意できなかった。中は失敗した処理。
    ClearShader(&'static str),
}

/// device が持つ GL の物。`None` は、作っていないか、もう消したことを表す。
///
/// 消すのは `delete` だけ。落としただけでは消えず、context が終わるまで残る。
#[derive(Default)]
struct Objects {
    vertex_array: Option<VertexArray>,
    zero_buffer: Option<Buffer>,
    draw_framebuffer: Option<Framebuffer>,
    copy_framebuffer: Option<Framebuffer>,
    /// sRGB のテクスチャをクリアするプログラム。GL の clear でよい context では作らない。
    clear_program: Option<Program>,
}

impl Objects {
    /// 全部を作る。クリアのプログラムは `srgb_clear` があるときだけ作る。失敗したら、作った物を消して理由を返す。
    ///
    /// 名前を作れないか、最後に読むエラーにメモリ不足があれば、`context` にも控える。
    fn open(
        gl: &Current<'_>,
        context: &SharedContext,
        srgb_clear: Option<Dialect>,
    ) -> Result<Self, String> {
        let mut objects = Self::default();
        let fault = objects.create(gl, srgb_clear).err();
        // 確保の失敗は、ここで読むまで分からない。
        let errors = read_errors(gl);
        if fault.is_none() && errors.is_empty() {
            return Ok(objects);
        }
        if matches!(fault, Some(Fault::Missing(_))) || errors.contains(&GL_OUT_OF_MEMORY) {
            context.set_out_of_memory();
        }
        objects.delete(gl);
        let errors: Vec<String> = errors.iter().map(|code| format!("{code:#06X}")).collect();
        let errors = errors.join(", ");
        Err(match fault {
            Some(Fault::Missing(object)) => {
                format!("out of memory: the {object} was not created (GL errors: [{errors}])")
            }
            Some(Fault::ClearShader(step)) => {
                format!("the built-in clear shader failed to {step} (GL errors: [{errors}])")
            }
            None => format!("GL errors while opening the device: [{errors}]"),
        })
    }

    /// 順に作り、作った物を `self` に入れる。作れなければ、そこで止めて理由を返す。
    fn create(&mut self, gl: &Current<'_>, srgb_clear: Option<Dialect>) -> Result<(), Fault> {
        gl.set_pixel_alignment(PixelAlignment::Unpack, 1);
        gl.set_pixel_alignment(PixelAlignment::Pack, 1);

        let vertex_array = gl
            .create_vertex_array()
            .ok_or(Fault::Missing("vertex array object"))?;
        gl.bind_vertex_array(self.vertex_array.insert(vertex_array));

        let zero_buffer = gl.create_buffer().ok_or(Fault::Missing("zero buffer"))?;
        let zeros = vec![0; ZERO_BUFFER_SIZE];
        gl.fill_buffer(self.zero_buffer.insert(zero_buffer), &zeros);

        self.draw_framebuffer = Some(
            gl.create_framebuffer()
                .ok_or(Fault::Missing("draw framebuffer"))?,
        );
        self.copy_framebuffer = Some(
            gl.create_framebuffer()
                .ok_or(Fault::Missing("copy framebuffer"))?,
        );

        if let Some(dialect) = srgb_clear {
            self.clear_program = Some(clear::create_program(gl, dialect)?);
        }
        Ok(())
    }

    /// 持っている物を、作ったのと逆の順に消す。
    fn delete(self, gl: &Current<'_>) {
        if let Some(program) = self.clear_program {
            gl.delete_program(program);
        }
        let framebuffers = [self.copy_framebuffer, self.draw_framebuffer];
        for framebuffer in framebuffers.into_iter().flatten() {
            gl.delete_framebuffer(framebuffer);
        }
        if let Some(buffer) = self.zero_buffer {
            gl.delete_buffer(buffer);
        }
        if let Some(vertex_array) = self.vertex_array {
            gl.delete_vertex_array(vertex_array);
        }
    }
}

/// 溜まったエラーを、無くなるか上限の回数になるまで読む。
fn read_errors(gl: &Current<'_>) -> Vec<u32> {
    (0..ERROR_READ_LIMIT)
        .map(|_| gl.error())
        .take_while(|code| *code != GL_NO_ERROR)
        .collect()
}

/// 発行済みのバッファ 1 つ。
struct LiveBuffer {
    /// ハンドルに載せた世代。ロストで device の世代が変わっても、解放できるように控える。
    generation: u64,
    byte_len: u64,
    /// 確保のときに申告された用途。記録の時点と対応付けの時の照らしと、束縛する target を決める。
    usage: BufferUsage,
    /// GL の buffer の名前。CPU 側のメモリだけのバッファには無い。
    name: Option<Buffer>,
    /// CPU 側のメモリ。`glBufferStorage` を使えない context の、map の read か write を含むバッファだけが持つ。
    memory: Option<HostMemory>,
    /// 対応付けの間だけ持つ、対応付けた範囲の写し。CPU 側のメモリを持たないバッファだけが使う。
    copy: Option<HostCopy>,
    /// 使う命令を送った最後の投入。無ければ 0。
    last_use: u64,
    /// 使う命令を送った投入のうち、次に使う投入を送った時点で完了を確かめていなかったもの。古い順で、末尾は `last_use`。
    uses: Vec<u64>,
}

impl LiveBuffer {
    /// 投入 `number` が使ったことを控える。`confirmed` までの番号は捨てる。
    fn note_use(&mut self, number: u64, confirmed: u64) {
        self.uses.retain(|&used| used > confirmed);
        if self.last_use != number {
            // 番号は順番を取った側が投入の順に増やすので、`uses` は昇順のまま。
            debug_assert!(self.uses.last().is_none_or(|&used| used < number));
            self.uses.push(number);
            self.last_use = number;
        }
    }
}

/// 解放を受け付けて、`glDeleteBuffers` を呼べていないバッファ 1 つ。
struct DoomedBuffer {
    id: u64,
    /// 解放の前の中身。`last_use` の投入の完了を確かめ、ビューが全部戻るまで、GL の名前も CPU 側のメモリも残す。
    buffer: LiveBuffer,
}

/// バッファの表。
#[derive(Default)]
struct Buffers {
    /// 発行済みのバッファ。鍵はハンドルの識別子で、台帳の番号と同じ。
    live: BTreeMap<u64, LiveBuffer>,
    doomed: Vec<DoomedBuffer>,
    blocks: BlockLedger,
    /// 問合せの解決先のうち、呼び出し側が完了を確かめていないもの。表の錠の中で見て、変える。
    resolves: ResolveLedger,
    /// `resolves` で確かめた状態になっていないバッファ。
    resolving: BTreeSet<u64>,
}

impl Buffers {
    /// `id` のバッファ。解放を受け付けていても、消すまでは在る。消した後と知らない識別子では `None`。
    fn find(&self, id: u64) -> Option<&LiveBuffer> {
        let doomed = || self.doomed.iter().find(|buffer| buffer.id == id);
        self.live
            .get(&id)
            .or_else(|| doomed().map(|buffer| &buffer.buffer))
    }

    /// `find` と同じで、無ければ panic する。
    fn held(&self, id: u64) -> &LiveBuffer {
        self.find(id)
            .expect("a checked buffer stays in the table while the turn is held")
    }

    /// `held` と同じバッファの、書き込める借用。
    fn held_mut(&mut self, id: u64) -> &mut LiveBuffer {
        let doomed = &mut self.doomed;
        self.live
            .get_mut(&id)
            .or_else(|| {
                let found = doomed.iter_mut().find(|buffer| buffer.id == id);
                found.map(|buffer| &mut buffer.buffer)
            })
            .expect("a checked buffer stays in the table while the turn is held")
    }

    /// `id` の GL の名前。GL の buffer を持たないバッファは `None`。扱いは `held` と同じ。
    fn name(&self, id: u64) -> Option<&Buffer> {
        self.held(id).name.as_ref()
    }
}

/// GL の device。
pub(super) struct GlDevice {
    objects: Objects,
    /// プロセスの中で重ならない device の識別子。
    id: u64,
    generation: AtomicU64,
    /// ロストしたら値が入る。
    lost: OnceLock<()>,
    /// `glBufferStorage` を使うか。最初の確保で 1 回だけ拡張を読む。
    buffer_storage: OnceLock<bool>,
    /// query の結果を buffer へ書かせるか。最初の解決の投入で 1 回だけ拡張を読む。
    query_result_buffer: OnceLock<bool>,
    buffers: Mutex<Buffers>,
    /// `Buffers` の `resolving` が空でないか。偽の間、状態の問合せはバッファの表の錠を取らない。
    unconfirmed_resolves: AtomicBool,
    /// 対応付けの状態。ビューは、この値だけを持って戻る。
    maps: Arc<MapLedger>,
    /// 通知していない対応付け。
    map_waits: Mutex<Vec<MapWait>>,
    /// `part` の context の版。
    context: ContextVersion,
    /// テクスチャの確保のために context が持つもの。
    texture_support: Support,
    textures: Mutex<Textures>,
    samplers: Mutex<Samplers>,
    /// 組ごとに共有するプログラムの表。
    programs: Mutex<Programs>,
    /// 計算のパイプラインの表。
    compute_pipelines: Mutex<ComputePipelines>,
    /// 間接の dispatch の数を照らすプログラム。最初の間接の記録で作る。
    indirect_check: Mutex<Option<indirect_dispatch::CheckProgram>>,
    query_sets: Mutex<QuerySets>,
    submissions: Mutex<Submissions>,
    /// `on_complete` で預かった通知先。
    callbacks: Mutex<Callbacks>,
    counts: ResourceCounts,
    /// 記録中の表。記録先が device より長く残っても、破棄の後始末ができるように共有する。
    encoders: Arc<OpenEncoders>,
    ownership: DeviceOwnership,
    adapter_name: String,
    /// 名前を GL へ送るか。
    pub(super) labels: Labels,
    /// 名前が GPU の側の道具から見えるか。開くときに決め、名前を捨てる旗では変わらない。
    label_delivery: bool,
    /// 名前を付けそこなった回数。
    naming_failures: AtomicU64,
    errors: ErrorRouter,
    /// 部品と、その context を生かす。
    part: Arc<GlPart>,
}

impl GlDevice {
    /// `part` の context に device の物を作る。失敗したときは、作った物を残さない。
    ///
    /// `srgb_clear` は、sRGB のテクスチャのクリアをシェーダーで行うときの言語の版。そのプログラムを作れなければ失敗する。
    /// `labels` は名前を GL へ送るかで、開く処理の GL の呼び出しは変わらない。`context` は、`part` の context の版。
    /// 前に開いたときにメモリ不足を見た context では、何も作らずに `DeviceUnavailable` を返す。
    pub(super) fn open(
        part: Arc<GlPart>,
        adapter_name: String,
        srgb_clear: Option<Dialect>,
        labels: Labels,
        context: ContextVersion,
        request: DeviceRequest,
    ) -> Result<Self, ContractError> {
        check_request(&request)?;
        let generation = take_next(&NEXT_GENERATION)
            .ok_or_else(|| unavailable("device generation space is exhausted"))?;
        let id = __backend_next_device_id()
            .ok_or_else(|| unavailable("device id space is exhausted"))?;
        let gl = part.context.enter().map_err(unavailable)?;
        if part.context.is_out_of_memory() {
            return Err(unavailable("the GL context ran out of memory earlier"));
        }
        // 前の device が残したエラーは、物を作る前に取っておき、この context の次の投入の失敗にする。
        if part.context.has_opened() {
            let earlier = read_errors(&gl);
            if is_fatal(&earlier) {
                if earlier.contains(&GL_OUT_OF_MEMORY) {
                    part.context.set_out_of_memory();
                }
                return Err(unavailable("an earlier GL error left the context unusable"));
            }
            part.context.keep_errors(&earlier);
        }
        let texture_support = textures::read_support(&gl, context);
        let objects = Objects::open(&gl, &part.context, srgb_clear).map_err(unavailable)?;
        let label_delivery = labels.functions_used() && gl.has_debug_groups();
        part.context.set_opened();
        drop(gl);
        Ok(Self {
            objects,
            id,
            generation: AtomicU64::new(generation),
            lost: OnceLock::new(),
            buffer_storage: OnceLock::new(),
            query_result_buffer: OnceLock::new(),
            buffers: Mutex::default(),
            unconfirmed_resolves: AtomicBool::new(false),
            maps: Arc::default(),
            map_waits: Mutex::default(),
            context,
            texture_support,
            textures: Mutex::default(),
            samplers: Mutex::default(),
            programs: Mutex::default(),
            compute_pipelines: Mutex::default(),
            indirect_check: Mutex::default(),
            query_sets: Mutex::default(),
            submissions: Mutex::default(),
            callbacks: Mutex::default(),
            counts: ResourceCounts::default(),
            encoders: Arc::default(),
            ownership: request.ownership,
            adapter_name,
            labels,
            label_delivery,
            naming_failures: AtomicU64::new(0),
            errors: ErrorRouter::new(),
            part,
        })
    }

    /// 記述子の名前を、GL へ送る形にする。物を作る GL の呼び出しより前に呼ぶ。扱いは `Labels::prepare` のとおり。
    fn prepare_label(&self, label: Option<&str>) -> Result<Option<CString>, ContractError> {
        label.map_or(Ok(None), |label| self.labels.prepare(label))
    }

    /// 作ったばかりの物に名前を付ける。名前を付けられなくても作成は失敗にせず、回数を数える。
    ///
    /// - 前提: 呼ぶ前の GL のエラーは読み切ってある。
    /// - `GL_MAX_LABEL_LENGTH` 以上のバイト数の名前は送らずに数える。送った呼び出しのエラーも数える。
    /// - 上限より短い名前は、関数が無い context では送らず、数えない。
    /// - 戻り値: `Err` は続けられない GL のエラー。呼び手は物を消して、確保の失敗にする。
    fn name_object(
        &self,
        gl: &Current<'_>,
        object: Named<'_>,
        label: &CStr,
    ) -> Result<(), Vec<u32>> {
        let limit = usize::try_from(gl.integer(IntegerName::MAX_LABEL_LENGTH)).unwrap_or(0);
        let fits = label.to_bytes().len() < limit;
        if fits {
            // 関数が無ければ送らないだけにする。
            let _ = gl.set_object_label(object, label);
        }
        let errors = read_errors(gl);
        if is_fatal(&errors) {
            return Err(errors);
        }
        if !fits || !errors.is_empty() {
            self.naming_failures.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// `label` を名前にした debug の組を始める。始めたら `true` で、呼び手が終える。順番を取っている間に呼ぶ。
    ///
    /// - 前提: `label` は `Labels::prepare` が返したもの。
    /// - `GL_MAX_DEBUG_MESSAGE_LENGTH` 以上のバイト数の名前と、いまの深さが `GL_MAX_DEBUG_GROUP_STACK_DEPTH` 以上の組は、
    ///   送らずに命名の失敗に数える。送った呼び出しを GL が断っても同じで、`false` を返す。関数が無い context では送らず、数えない。
    /// - 送る前に溜まっていたエラーは context に取っておく（`keep_earlier_errors`）。名前のエラーは、投入の失敗にしない。
    /// - エラー: 続けられない GL のエラーは、確保の失敗と同じ扱い。
    fn begin_group(
        &self,
        op: &'static str,
        gl: &Current<'_>,
        label: &CStr,
    ) -> Result<bool, ContractError> {
        if !gl.has_debug_groups() {
            return Ok(false);
        }
        let limit = gl.integer(IntegerName::MAX_DEBUG_MESSAGE_LENGTH);
        // 読めなかった値は 0 なので、送らない側になる。
        let fits = usize::try_from(limit).is_ok_and(|limit| label.to_bytes().len() < limit)
            && gl.integer(IntegerName::DEBUG_GROUP_STACK_DEPTH)
                < gl.integer(IntegerName::MAX_DEBUG_GROUP_STACK_DEPTH);
        if fits {
            self.keep_earlier_errors(op, gl)?;
            // 関数が在ることは上で確かめた。
            let _ = gl.push_debug_group(label);
            let errors = read_errors(gl);
            if is_fatal(&errors) {
                return Err(self.allocation_failure(op, &errors));
            }
            if errors.is_empty() {
                return Ok(true);
            }
        }
        self.naming_failures.fetch_add(1, Ordering::Relaxed);
        Ok(false)
    }

    /// 表の錠を取る。panic したスレッドが持っていても、中身はどの操作の間でも整っているので使う。
    fn lock_buffers(&self) -> MutexGuard<'_, Buffers> {
        self.buffers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// ロストへ移し、いまの世代を載せた `DeviceLost` を返す。世代を取り直すのは最初の 1 回だけ。
    ///
    /// ロストへ移すのはここだけ。世代の源が尽きていれば、世代は変えずに移す。
    fn lose(&self) -> ContractError {
        self.lost.get_or_init(|| {
            if let Some(next) = take_next(&NEXT_GENERATION) {
                self.generation.store(next, Ordering::Release);
            }
        });
        ContractError::DeviceLost {
            generation: self.generation(),
        }
    }

    /// ロストの後なら `DeviceLost`。
    fn check_not_lost(&self) -> Result<(), ContractError> {
        if self.lost.get().is_some() {
            return Err(self.lose());
        }
        Ok(())
    }

    /// 対応していない `Result` の操作の返し。ロストの後は `DeviceLost`。
    fn refuse(&self, op: &'static str) -> ContractError {
        self.check_not_lost()
            .err()
            .unwrap_or_else(|| unsupported(op))
    }

    /// `Result` の操作のために順番を取る。
    ///
    /// - 順番が来ないとき: `Timeout`。ロストにしない。
    /// - 印を作れないとき・この context でメモリ不足を見ていたとき: ロストへ移して `DeviceLost`。
    fn enter(&self) -> Result<Entered<'_>, ContractError> {
        self.entered(self.part.context.try_enter())
    }

    /// 順番を取った結果を、`enter` の値にする。
    fn entered<'c>(
        &self,
        result: Result<Entered<'c>, EnterError>,
    ) -> Result<Entered<'c>, ContractError> {
        let gl = result.map_err(|error| match error {
            EnterError::TimedOut(_) => ContractError::Timeout,
            EnterError::NoMark(_) => self.lose(),
        })?;
        // 待っている間に、ほかのスレッドがロストにしたかもしれない。
        self.check_not_lost()?;
        if self.part.context.is_out_of_memory() {
            return Err(self.lose());
        }
        Ok(gl)
    }

    /// `errors` を読んだ確保の失敗を、返す値にする。空は、名前を作れなかったのにエラーが無かったことを表す。
    ///
    /// メモリ不足（空のときを含む）は context にも控える。続けられないエラーならロストへ移す。
    fn allocation_failure(&self, op: &'static str, errors: &[u32]) -> ContractError {
        if errors.is_empty() || errors.contains(&GL_OUT_OF_MEMORY) {
            self.part.context.set_out_of_memory();
        }
        if errors.is_empty() || is_fatal(errors) {
            return self.lose();
        }
        ContractError::BackendFailure {
            op,
            backend: BACKEND,
            detail: error_names(errors),
        }
    }

    /// 確保の前に溜まっていたエラーを読み切り、context に取っておく。続けられないものなら、確保の失敗として返す。
    fn keep_earlier_errors(&self, op: &'static str, gl: &Current<'_>) -> Result<(), ContractError> {
        let earlier = read_errors(gl);
        if is_fatal(&earlier) {
            return Err(self.allocation_failure(op, &earlier));
        }
        self.part.context.keep_errors(&earlier);
        Ok(())
    }

    /// `name` に `size` バイトを確保し、全部を 0 で埋める。エラーがあれば、読んだ値を返す。
    ///
    /// 確保しただけの中身は決まっていないので、開くときに作った 0 で埋めたバッファから分けて写す。
    /// どちらの束縛も、同じ context の別の device が替えているかもしれないので、毎回やり直す。
    fn fill_with_zeros(
        &self,
        gl: &Current<'_>,
        plan: Plan,
        name: &Buffer,
        size: i32,
    ) -> Result<(), Vec<u32>> {
        const OPENED: &str = "an open device has its objects";
        let vertex_array = self.objects.vertex_array.as_ref().expect(OPENED);
        let zero_buffer = self.objects.zero_buffer.as_ref().expect(OPENED);

        // `GL_ELEMENT_ARRAY_BUFFER` の束縛は、束縛中の vertex array object に入る。
        gl.bind_vertex_array(vertex_array);
        gl.bind_buffer(plan.target, Some(name));
        // 方式は関数の有無を見て選んであるので、関数が無いとは答えない。答えたら、受けない呼び出しと同じ失敗にする。
        gl.allocate_buffer(plan.target, size, plan.allocation)
            .map_err(|MissingFunction| vec![GL_INVALID_OPERATION])?;
        // メモリ不足の後の GL の状態は決まっていないので、写す前に読む。
        check_errors(gl)?;

        self.copy_zeros(gl, zero_buffer, plan.target, 0, size);
        check_errors(gl)
    }

    /// `target` に束縛したバッファの `offset` から `size` バイトへ、0 で埋めたバッファを分けて写す。終わりに `target` の束縛を解く。
    ///
    /// 呼び手は、範囲がバッファに収まることを確かめてから呼ぶ。
    fn copy_zeros(
        &self,
        gl: &Current<'_>,
        zero_buffer: &Buffer,
        target: Target,
        offset: i32,
        size: i32,
    ) {
        gl.bind_buffer(Target::CopyRead, Some(zero_buffer));
        let chunk = i32::try_from(ZERO_BUFFER_SIZE).expect("the zero buffer size fits in i32");
        let mut done = 0;
        while done < size {
            let len = chunk.min(size - done);
            gl.copy_to_buffer(target, 0, offset + done, len);
            done += len;
        }
        gl.bind_buffer(target, None);
    }

    /// 投入の完了を確かめてから、解放を受け付けた物を GL から消す。順番を取っている間に呼ぶ。
    ///
    /// エラー: 確かめでロストが分かれば `DeviceLost`。それでも、使われていない物は消す。
    fn delete_doomed(&self, gl: &Current<'_>) -> Result<(), ContractError> {
        let confirmed = self.confirm(gl);
        self.delete_unused(gl);
        confirmed
    }

    /// 解放を受け付けたバッファ・テクスチャ・サンプラー・問合せの組のうち、GPU が使い終えた物を GL から消す。
    fn delete_unused(&self, gl: &Current<'_>) {
        let confirmed = self.confirmed_submission();
        let mut buffers = self.lock_buffers();
        let Buffers { doomed, blocks, .. } = &mut *buffers;
        // ビューを貸しているバッファは、GL の物も CPU 側のメモリも、戻るまで残す。
        let unused = |doomed: &mut DoomedBuffer| {
            doomed.buffer.last_use <= confirmed && !self.maps.is_lent(doomed.id)
        };
        for buffer in doomed.extract_if(.., unused) {
            if let Some(name) = buffer.buffer.name {
                gl.delete_buffer(name);
            }
            blocks.record_returned(&self.counts, buffer.id);
        }
        drop(buffers);
        self.lock_textures().delete_doomed(gl, confirmed);
        self.lock_samplers().delete_doomed(gl, confirmed);
        self.lock_query_sets().delete_doomed(gl, confirmed);
    }

    /// 順番が取れれば、解放を受け付けた物を GL から消す。取れなければ、次に順番を取ったときに消す。
    fn flush_doomed(&self) {
        match self.part.context.try_enter() {
            // 解放は失敗を返さない。ロストは、次の操作が返す。
            Ok(gl) => drop(self.delete_doomed(&gl)),
            Err(EnterError::TimedOut(_)) => {}
            Err(EnterError::NoMark(_)) => {
                self.lose();
            }
        }
    }

    /// 投入の状態を、解決先の台帳に当てる。確かめていない解決先が無ければ、バッファの表の錠を取らない。
    ///
    /// 解決の投入の印を持つ呼び手には、`submit` が立てた旗が見える。偽にするのは、台帳を書き終えた後。
    fn observe_resolves(&self, observe: impl FnOnce(&mut ResolveLedger)) {
        if !self.unconfirmed_resolves.load(Ordering::Acquire) {
            return;
        }
        let mut buffers = self.lock_buffers();
        let Buffers {
            resolves,
            resolving,
            ..
        } = &mut *buffers;
        observe(resolves);
        resolving.retain(|&id| {
            matches!(
                resolves.state(id),
                Some(ResolveDestinationState::Unconfirmed { .. })
            )
        });
        self.unconfirmed_resolves
            .store(!resolving.is_empty(), Ordering::Release);
    }

    /// `free` と `destroy` の本体。この device の表に無いハンドルでは何もしない。
    ///
    /// GPU の完了は待たない。送った命令が使っているバッファは、その投入の完了を確かめてから消す。順番が取れないときも残し、
    /// 次に順番を取った操作か device の片付けで消す。
    ///
    /// 待っている対応付けは取り消し、対応付け中のバッファは解除を兼ねる。
    fn release(&self, handle: &BufferHandle) {
        let cancelled = {
            let mut buffers = self.lock_buffers();
            let id = handle.__backend_id();
            let known = buffers.live.get(&id).is_some_and(|buffer| {
                handle.__backend_device_id() == self.id
                    && handle.__backend_generation() == buffer.generation
            });
            if !known {
                return;
            }
            if let Some(buffer) = buffers.live.remove(&id) {
                buffers.resolves.release(id);
                buffers.resolving.remove(&id);
                if buffers.resolving.is_empty() {
                    self.unconfirmed_resolves.store(false, Ordering::Release);
                }
                buffers.doomed.push(DoomedBuffer { id, buffer });
                self.counts.record_freed();
            }
            self.maps.discard(id);
            self.cancel_maps(id)
        };
        self.flush_doomed();
        map_ops::rethrow(map_ops::run_maps(cancelled));
    }
}

/// 溜まったエラーを読み切り、あれば返す。
fn check_errors(gl: &Current<'_>) -> Result<(), Vec<u32>> {
    let errors = read_errors(gl);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

impl Drop for GlDevice {
    fn drop(&mut self) {
        // 終わりを確かめられる通知は確かめた値で、残りは `Lost` で呼ぶ。呼ぶのは、GL の後始末の後。
        let maps = self.take_all_maps();
        let callbacks = self.take_all_callbacks();
        let objects = mem::take(&mut self.objects);
        let buffers = mem::take(&mut *self.lock_buffers());
        let textures = mem::take(&mut *self.lock_textures());
        let samplers = mem::take(&mut *self.lock_samplers());
        let query_sets = mem::take(&mut *self.lock_query_sets());
        let programs = mem::take(
            self.programs
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let submissions = mem::take(&mut *self.lock_submissions());
        let indirect_check = self
            .indirect_check
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // 順番も印も無しに GL は呼べない。得られなければ、物は context が終わるまで残る。
        if let Ok(gl) = self.part.context.enter() {
            submissions.finish(&gl);
            textures.delete_all(&gl);
            samplers.delete_all(&gl);
            query_sets.delete_all(&gl);
            programs.delete_all(&gl);
            if let Some(check) = indirect_check {
                check.delete(&gl);
            }
            let doomed = buffers.doomed.into_iter().filter_map(|d| d.buffer.name);
            let live = buffers.live.into_values().filter_map(|buffer| buffer.name);
            for name in doomed.chain(live) {
                gl.delete_buffer(name);
            }
            objects.delete(&gl);
        }
        submission::run_callbacks(map_ops::run_maps(maps), callbacks);
    }
}

impl Capabilities for GlDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        // 言語機能の名前の集合が空でも、尋ねる口は使える（TASK-153）。
        if feature == API_INSTANCE_WGSL_LANGUAGE_FEATURES {
            return CUSTOM_PORT_AVAILABLE;
        }
        if feature == LABEL_DELIVERY && self.label_delivery {
            return CUSTOM_PORT_AVAILABLE;
        }
        crate::binding_ops::create_query(true, feature).unwrap_or(NOT_SUPPORTED)
    }
}

impl Device for GlDevice {
    fn backend(&self) -> BackendKind {
        BACKEND
    }

    fn ownership(&self) -> &DeviceOwnership {
        &self.ownership
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// 記録済みのロストの状態だけを読み、GL を呼ばない。印を先に読み、世代を後に読む（移す側は世代を先に書く）。
    fn lost_generation(&self) -> Option<u64> {
        self.lost.get().is_some().then(|| self.generation())
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self
    }

    fn bindings(&self) -> Option<&dyn fandhe_silicon_core::binding::BindingOps> {
        Some(self)
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        DeviceDiagnostics {
            adapter_name: self.adapter_name.clone(),
            backend_name: "gl",
        }
    }

    fn errors(&self) -> &ErrorRouter {
        &self.errors
    }

    /// バッファの数え上げの写し。遅延解放の件数は `pending_release_count` と同じ。
    ///
    /// 開くときに作る 0 で埋めたバッファは、呼び出し元のバッファではないので数えない。
    fn internal_counters(&self) -> InternalCounters {
        let mut counters = self.counts.snapshot(self.pending_release_count());
        counters.set_naming_failures(self.naming_failures.load(Ordering::Relaxed));
        counters
    }

    /// 発行済みのバッファを割り当てに、GL から消していないバッファをブロックに載せる。
    fn allocator_report(&self) -> AllocatorReport {
        let buffers = self.lock_buffers();
        let live = buffers.live.iter();
        buffers
            .blocks
            .report(live.map(|(id, buffer)| (*id, buffer.byte_len)))
    }

    /// 完了を確かめていない投入の状態を 1 つにする。GPU の完了も順番も待たない。扱いは `device_state` のとおり。
    fn poll_device(&self) -> CompletionStateEx {
        self.device_state()
    }

    /// 完了を確かめていない投入を全部待つ。扱いは `wait_for_device` のとおり。
    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.wait_for_device(timeout)
    }
}

impl MemoryOps for GlDevice {
    /// 全部のバイトが 0 のバッファを確保する。用途の値では断らない。
    ///
    /// - `glBufferStorage` を使えない context では、map の read か write を含むバッファは CPU 側のメモリも持つ。
    ///   write を含むものは GL の buffer を作らない。CPU 側のメモリを取れなければ `AllocationFailed`。
    /// - 長さ 0 と `i32` に収まらない長さは `InvalidArgument`、順番が来なければ `Timeout`。どちらも GL を呼ばない。
    /// - GL の buffer を作る場合は、名前を作れてエラーも無いときだけ `Ok`。確保の前から溜まっていたエラーは、context に取っておく。
    /// - GL のメモリ不足・context のロスト・読み切れないエラー・名前もエラーも無いときは `DeviceLost` で、以後は使えない。
    /// - 確保を始めた後のほかのエラーは、作った物を消して `BackendFailure`。device は使い続けられる。
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        self.check_not_lost()?;
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "allocation length must not be zero".to_owned(),
            ));
        }
        let size = buffer::gl_size(byte_len).ok_or_else(|| {
            ContractError::InvalidArgument(format!(
                "allocation size ({byte_len}) exceeds the GL buffer size limit ({})",
                i32::MAX
            ))
        })?;
        let id = take_next(&NEXT_BUFFER_ID).ok_or_else(|| ContractError::BackendFailure {
            op: "allocate",
            backend: BACKEND,
            detail: "buffer id space is exhausted".to_owned(),
        })?;

        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        let storage = *self.buffer_storage.get_or_init(|| {
            gl.has_buffer_storage() && buffer::storage_offered(gl.extensions().as_deref())
        });
        // 用途は coherent を求めないので、断られない。
        let plan = buffer::choose(usage, storage, false).ok_or_else(|| unsupported("allocate"))?;

        // CPU 側のメモリは、GL の物を作る前に取る。取れなければ、GL の側には何も残らない。
        let mapped =
            usage.contains(BufferUsage::MAP_READ) || usage.contains(BufferUsage::MAP_WRITE);
        let memory = (!storage && mapped)
            .then(|| {
                let bytes = readback::zeroed(byte_len)?;
                Ok::<_, ContractError>(HostMemory::new(bytes, Arc::clone(&self.maps), id))
            })
            .transpose()?;
        // map の write を含むバッファは、中身を CPU 側だけに持つ。
        let name = if memory.is_some() && usage.contains(BufferUsage::MAP_WRITE) {
            None
        } else {
            self.keep_earlier_errors("allocate", &gl)?;
            let Some(name) = gl.create_buffer() else {
                return Err(self.allocation_failure("allocate", &read_errors(&gl)));
            };
            if let Err(errors) = self.fill_with_zeros(&gl, plan, &name, size) {
                gl.delete_buffer(name);
                return Err(self.allocation_failure("allocate", &errors));
            }
            Some(name)
        };

        let generation = self.generation();
        let mut buffers = self.lock_buffers();
        buffers
            .blocks
            .record_new(&self.counts, id, byte_len, byte_len);
        let live = LiveBuffer {
            generation,
            byte_len,
            usage,
            name,
            memory,
            copy: None,
            last_use: 0,
            uses: Vec::new(),
        };
        buffers.live.insert(id, live);
        self.counts.record_allocated();
        Ok(BufferHandle::__backend_new(
            generation, id, self.id, byte_len, usage,
        ))
    }

    fn allocate_transient(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        Err(self.refuse("allocate_transient"))
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        Err(self.refuse("upload"))
    }

    fn write_buffer_with<'a>(
        &'a self,
        _: &'a BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        Err(self.refuse("write_buffer_with"))
    }

    fn finish_buffer_write(
        &self,
        _: &BufferHandle,
        _: u64,
        _: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        Err(self.refuse("write_buffer_with"))
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        Err(self.refuse("download_blocking"))
    }

    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        callback(Err(self.refuse("download_async")));
    }

    fn free(&self, buffer: BufferHandle) {
        self.release(&buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.release(&buffer);
    }

    /// 解放を受け付けて、GL から消していないバッファの数。
    fn pending_release_count(&self) -> Option<u64> {
        u64::try_from(self.lock_buffers().doomed.len()).ok()
    }

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.record_copy(encoder, (src, src_offset), (dst, dst_offset), size)
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        self.record_clear(encoder, buffer, offset, size)
    }

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        Err(self.refuse("create_residency_set"))
    }

    fn residency_set_add(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(self.refuse("residency_set_add"))
    }

    fn residency_set_remove(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(self.refuse("residency_set_remove"))
    }

    fn residency_set_commit(&self, _: &ResidencySetHandle) -> Result<(), ContractError> {
        Err(self.refuse("residency_set_commit"))
    }

    fn release_residency_set(&self, _: ResidencySetHandle) {}

    fn create_heap(&self, _: &HeapDescriptor) -> Result<HeapHandle, ContractError> {
        Err(self.refuse("create_heap"))
    }

    fn place_buffer(
        &self,
        _: &HeapHandle,
        _: u64,
        _: u64,
        _: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        Err(self.refuse("place_buffer"))
    }

    fn release_heap(&self, _: HeapHandle) {}

    fn heap_max_available(&self, _: &HeapHandle, _: u64) -> Result<u64, ContractError> {
        Err(self.refuse("heap_max_available"))
    }

    fn heap_purgeable_state(&self, _: &HeapHandle) -> Result<PurgeableState, ContractError> {
        Err(self.refuse("heap_purgeable_state"))
    }

    fn buffer_requirements(
        &self,
        _: u64,
        _: BufferUsage,
    ) -> Result<BufferRequirements, ContractError> {
        Err(self.refuse("buffer_requirements"))
    }

    fn dedicated_requirement(
        &self,
        _: u64,
        _: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError> {
        Err(self.refuse("dedicated_requirement"))
    }

    fn set_residency_priority(
        &self,
        _: &BufferHandle,
        _: ResidencyPriority,
    ) -> Result<(), ContractError> {
        Err(self.refuse("set_residency_priority"))
    }

    fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        Err(self.refuse("set_residency_limit"))
    }

    /// heap の一覧は空。数えた量は、GL から消していないバッファの確保の長さの和で、再利用の空きは無い。
    /// ロストの後も同じ値を返す。
    fn memory_report(&self) -> MemoryReport {
        let held = self.lock_buffers().blocks.held_memory(0);
        MemoryReport::new(Vec::new(), held, LIMITS.max_buffer_bytes)
    }

    fn reset_peak_memory(&self) {
        self.lock_buffers().blocks.reset_peak();
    }

    /// 上限を扱わない。
    fn set_memory_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        Err(self.refuse("set_memory_limit"))
    }

    /// 手放しを扱わない。
    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        Err(self.refuse("release_cached_memory"))
    }

    /// 出来事を受けない。
    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        Err(unsupported("take_memory_events"))
    }

    fn allocate_placed(&self, _: &AllocationDescriptor) -> Result<BufferHandle, ContractError> {
        Err(self.refuse("allocate_placed"))
    }

    fn is_write_combined(&self, _: &BufferHandle) -> Result<bool, ContractError> {
        Err(self.refuse("is_write_combined"))
    }

    fn prefetch_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryLocation,
    ) -> Result<(), ContractError> {
        Err(self.refuse("prefetch_buffer"))
    }

    fn advise_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryAdvice,
    ) -> Result<(), ContractError> {
        Err(self.refuse("advise_buffer"))
    }

    fn discard_buffer(&self, _: &BufferHandle, _: u64, _: u64) -> Result<(), ContractError> {
        Err(self.refuse("discard_buffer"))
    }

    fn discard_and_prefetch_buffer(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        _: MemoryLocation,
    ) -> Result<(), ContractError> {
        Err(self.refuse("discard_and_prefetch_buffer"))
    }

    /// 能力の問合せの `FEATURE_MAPPABLE_PRIMARY_BUFFERS` は持たないと答えるが、対応付けと転送の用途だけでできた
    /// バッファは対応付ける。ほかの用途を含むバッファは、ここで `Unsupported`。
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        self.map_buffer_async(buffer, mode, offset, len, callback);
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        self.unmap_buffer(buffer)
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.lend_mapped_range(buffer, offset, len)
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.lend_mapped_range_mut(buffer, offset, len)
    }
}

/// 投入と待ちは子の `submission` が持つ。どの操作も、GL の完了を自分から知らせる手段が無いので、
/// `on_complete` の通知先は、この trait の操作と `poll_device`・`wait_device` の中、device の破棄で呼ぶ。
/// 呼ぶときは、錠も順番も持たない。
impl CommandQueue for GlDevice {
    /// 記録先を作り、記録中の表に入れる。GL は呼ばない。
    fn create_encoder(&self) -> CommandEncoder {
        let closer: Arc<dyn __BackendSharedEncoderCloser> = self.encoders.clone();
        // 識別子が尽きたときの 0 は表に入れないので、その記録先には何も記録できない。
        let id = __backend_next_encoder_id().inspect(|id| self.encoders.begin(*id));
        CommandEncoder::__backend_new_shared(id.unwrap_or(0), closer)
    }

    /// `submit_many` の、記録先が 1 つで `after` の無いもの。
    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.submit_many(vec![commands], &[], wait)
    }

    /// 記録先の命令を渡した順に実行する。GPU の完了は待たない。扱いは `submit_recorded` のとおり。
    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        let token = self.submit_recorded(commands, after, wait);
        self.drive_callbacks();
        token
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
        Err(self.refuse("submit_with_residency_sets"))
    }

    /// GPU の完了も順番も待たない。失敗した投入と、返していない番号は `Lost`。
    fn poll(&self, token: SubmitToken) -> CompletionState {
        let state = submission::completion(self.submission_state(token));
        self.observe_resolves(|resolves| resolves.observe_poll(token.sequence, state));
        self.drive_callbacks();
        state
    }

    /// `poll` の、失敗した投入を `RuntimeError`、返していない番号を `Unknown` と分けるもの。
    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        let state = self.submission_state(token);
        self.observe_resolves(|resolves| resolves.observe_poll_ex(token.sequence, state));
        self.drive_callbacks();
        state
    }

    /// 終わりを確かめてある投入は、この呼び出しの中で呼ぶ。ほかは預かり、後の操作で終わりを確かめたときに呼ぶ。
    /// `Pending` は渡さない。通知先が device を強く参照すると、呼ばれるまで device が落ちない。
    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.register_callback(token, callback);
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        let result = self.wait_to_the_end(token, timeout);
        self.observe_resolves(|resolves| {
            resolves.observe_completion_result(token.sequence, &result)
        });
        self.drive_callbacks();
        result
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
        Err(self.refuse("dispatch_ex"))
    }

    /// 記録先の名前を置き換える。投入のときに、その記録先の命令を、この名前の debug の組で囲む。GL は呼ばない。
    ///
    /// 照らす順は、ロスト（`DeviceLost`）、記録先（識別子が 0 なら `InvalidArgument`、別の device のものは
    /// `DeviceMismatch`）、名前の途中の NUL（`InvalidArgument`）。拒否は前の名前を変えない。空の名前は受ける。
    /// 名前を送らない device でも照らしは同じで、`Ok` を返す。
    fn set_encoder_label(
        &self,
        encoder: &mut CommandEncoder,
        label: &str,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.encoders
            .set_label(encoder.__backend_id(), || self.labels.prepare(label))
    }

    fn max_buffer_bytes(&self) -> u64 {
        LIMITS.max_buffer_bytes
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use fandhe_silicon_core::allocator_report::{ResourceKind, check_allocator_report};
    use fandhe_silicon_core::device::NativeDeviceHandle;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::memory::{HeldMemory, MapMode};
    use fandhe_silicon_core::memory::{MEMORY_HEAP, MemoryPlacement};

    use super::super::checks::{Row, assert_calls};
    use super::super::context::MarkSource;
    use super::super::debug::DebugChoice;
    use super::super::encoder::Command;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;

    const MAKE_CURRENT: Call = Call::Egl(EglCall::MakeCurrent);
    const GEN_VERTEX_ARRAYS: Call = Call::Gl(GlCall::GenVertexArrays);
    const GEN_BUFFERS: Call = Call::Gl(GlCall::GenBuffers);
    const GEN_FRAMEBUFFERS: Call = Call::Gl(GlCall::GenFramebuffers);
    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const CREATE_SHADER: Call = Call::Gl(GlCall::CreateShader);
    const COMPILED: Call = Call::Gl(GlCall::GetShaderiv);
    const CREATE_PROGRAM: Call = Call::Gl(GlCall::CreateProgram);
    const LINKED: Call = Call::Gl(GlCall::GetProgramiv);
    const DELETE_SHADER: Call = Call::Gl(GlCall::DeleteShader);
    const DELETE_PROGRAM: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteProgram), "53");

    const MARK: Row<'_> = Row::passes(MAKE_CURRENT, "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    /// 開くときの呼び出し。物の名前は順に 11・22・33・44。
    const OPENED: [Row<'_>; 10] = [
        MARK,
        Row::passes(Call::Gl(GlCall::PixelStorei), "Unpack=1"),
        Row::passes(Call::Gl(GlCall::PixelStorei), "Pack=1"),
        Row::passes(GEN_VERTEX_ARRAYS, ""),
        Row::passes(Call::Gl(GlCall::BindVertexArray), "11"),
        Row::passes(GEN_BUFFERS, ""),
        Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 22"),
        Row::passes(
            Call::Gl(GlCall::BufferData),
            "0x8F36 size=262144 zeros=true usage=0x88E4",
        ),
        Row::passes(GEN_FRAMEBUFFERS, ""),
        Row::passes(GEN_FRAMEBUFFERS, ""),
    ];
    /// 全部の物を消す呼び出し。後ろの n 個が、先に作った n 個に当たる。
    const DELETED: [Row<'_>; 4] = [
        Row::passes(Call::Gl(GlCall::DeleteFramebuffers), "44"),
        Row::passes(Call::Gl(GlCall::DeleteFramebuffers), "33"),
        Row::passes(Call::Gl(GlCall::DeleteBuffers), "22"),
        Row::passes(Call::Gl(GlCall::DeleteVertexArrays), "11"),
    ];

    /// `devices` 回分の名前を返す模擬。エラーの値は入れない。
    fn named(devices: usize) -> Simulation {
        (0..devices).fold(Simulation::new(), |simulation, _| {
            simulation
                .answering(GEN_VERTEX_ARRAYS, &[11])
                .answering(GEN_BUFFERS, &[22])
                .answering(GEN_FRAMEBUFFERS, &[33, 44])
        })
    }

    /// クリアのプログラムを作る呼び出しから、最後にシェーダーを消す 2 つを除いた列。名前は 51・52 と 53。
    fn clear_rows(dialect: Dialect) -> Vec<Row<'static>> {
        let [vertex, fragment] = dialect.sources();
        let source = |name, text| &*format!("{name} {text}").leak();
        vec![
            Row::passes(CREATE_SHADER, "Vertex"),
            Row::passes(Call::Gl(GlCall::ShaderSource), source(51, vertex)),
            Row::passes(Call::Gl(GlCall::CompileShader), "51"),
            Row::passes(COMPILED, "51"),
            Row::passes(CREATE_SHADER, "Fragment"),
            Row::passes(Call::Gl(GlCall::ShaderSource), source(52, fragment)),
            Row::passes(Call::Gl(GlCall::CompileShader), "52"),
            Row::passes(COMPILED, "52"),
            Row::passes(CREATE_PROGRAM, ""),
            Row::passes(Call::Gl(GlCall::AttachShader), "53 51"),
            Row::passes(Call::Gl(GlCall::AttachShader), "53 52"),
            Row::passes(Call::Gl(GlCall::LinkProgram), "53"),
            Row::passes(LINKED, "53"),
        ]
    }
    /// 2 つのシェーダーを消す呼び出し。
    const SHADERS_DELETED: [Row<'_>; 2] = [
        Row::passes(DELETE_SHADER, "52"),
        Row::passes(DELETE_SHADER, "51"),
    ];

    /// クリアのプログラムを 1 回作れる値を足す。
    fn with_clear(simulation: Simulation) -> Simulation {
        simulation
            .answering(CREATE_SHADER, &[51, 52])
            .answering(COMPILED, &[1, 1])
            .answering(CREATE_PROGRAM, &[53])
            .answering(LINKED, &[1])
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
        srgb_clear: Option<Dialect>,
    }

    impl Fixture {
        fn new(simulation: Simulation) -> Self {
            Self::with_values(simulation, SAMPLE.gl)
        }

        /// `glBufferStorage` の拡張を持つ context にする。
        fn storing(simulation: Simulation) -> Self {
            let extensions = &["GL_A", "GL_EXT_buffer_storage"];
            let values = GlValues {
                extensions,
                ..SAMPLE.gl
            };
            Self::with_values(simulation, values)
        }

        fn with_values(simulation: Simulation, values: GlValues) -> Self {
            let source = Arc::new(SimulatedMarks { simulation, values });
            let context = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(context.with_limit(Duration::from_millis(20))));
            Self {
                source,
                part,
                srgb_clear: None,
            }
        }

        /// sRGB のクリアをシェーダーで行う context にする。
        fn clearing_with(self, dialect: Dialect) -> Self {
            Self {
                srgb_clear: Some(dialect),
                ..self
            }
        }

        fn open_with(
            &self,
            profile: Profile,
            ownership: DeviceOwnership,
        ) -> Result<GlDevice, ContractError> {
            let request = DeviceRequest {
                backend: BACKEND,
                profile,
                ownership,
            };
            GlDevice::open(
                Arc::clone(&self.part),
                "name".to_owned(),
                self.srgb_clear,
                Labels::new(DebugChoice::Skip, InstanceFlags::empty()),
                ContextVersion::Es((3, 0)),
                request,
            )
        }

        fn open(&self) -> Result<GlDevice, ContractError> {
            self.open_with(Profile::ComputeOnly, DeviceOwnership::ProductIndependent)
        }

        /// 開いたことのある context に、残ったエラーの無い device を開く。
        fn open_next(&self) -> GlDevice {
            self.source.simulation.answer_next(GET_ERROR, 0);
            self.open().unwrap()
        }

        /// 同じ context に device を 2 つ開く。
        fn open_twice(&self) -> [GlDevice; 2] {
            [self.open().unwrap(), self.open_next()]
        }

        /// 開くのに失敗することを照らし、その間の呼び出しが `expected` と同じことを見る。
        #[track_caller]
        fn assert_fails(&self, expected: &[Row<'_>]) {
            let (result, calls) = self.source.simulation.during(|| self.open().map(|_| ()));
            assert!(
                matches!(result, Err(ContractError::DeviceUnavailable(_))),
                "{result:?}"
            );
            assert_calls(&calls, expected);
        }

        #[track_caller]
        fn assert_all_used(&self) {
            assert_eq!(self.source.simulation.unused_answers(), []);
            assert_eq!(self.source.simulation.unused_failures(), []);
        }
    }

    // TASK-153 のポインタ。
    #[test]
    fn the_language_features_port_is_available_while_the_names_are_empty() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open().unwrap();
        let key = API_INSTANCE_WGSL_LANGUAGE_FEATURES;
        assert_eq!(device.query_ex(key), CUSTOM_PORT_AVAILABLE);
        assert_eq!(device.query(key), CapabilityLevel::S2);
        assert!(device.wgsl_language_features().is_empty());
    }

    #[test]
    fn opening_makes_the_objects_and_dropping_deletes_each_once() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let simulation = &fixture.source.simulation;
        let (device, calls) = simulation.during(|| fixture.open().unwrap());
        assert_calls(&calls, &[&OPENED[..], &[READ_ERROR]].concat());
        let ((), calls) = simulation.during(|| drop(device));
        assert_calls(&calls, &[&[MARK][..], &DELETED].concat());
        fixture.assert_all_used();
    }

    #[test]
    fn each_failed_creation_deletes_what_was_made_and_ends_the_context() {
        // 失敗する呼び出し、その行の位置、それまでに作った物の数。
        for (call, nth, row, made) in [
            (GEN_VERTEX_ARRAYS, 1, 3, 0),
            (GEN_BUFFERS, 1, 5, 1),
            (GEN_FRAMEBUFFERS, 1, 8, 2),
            (GEN_FRAMEBUFFERS, 2, 9, 3),
        ] {
            let simulation =
                named(1)
                    .answering(GET_ERROR, &[0])
                    .failing(call, When::Nth(nth), 0x0505);
            let fixture = Fixture::new(simulation);
            let failed = [Row::fails(call, ""), READ_ERROR];
            let expected = [&OPENED[..row], &failed, &DELETED[DELETED.len() - made..]];
            fixture.assert_fails(&expected.concat());
            assert_eq!(fixture.source.simulation.unused_failures(), []);
            // 同じ context では、もう何も作らない。
            fixture.assert_fails(&[MARK]);
        }
    }

    // GL-57
    #[test]
    fn the_clear_program_is_made_last_and_deleted_first() {
        for dialect in [Dialect::Glsl330, Dialect::GlslEs300] {
            let simulation = with_clear(named(1)).answering(GET_ERROR, &[0]);
            let fixture = Fixture::new(simulation).clearing_with(dialect);
            let simulation = &fixture.source.simulation;
            let (device, calls) = simulation.during(|| fixture.open().unwrap());
            let made = clear_rows(dialect);
            assert_calls(
                &calls,
                &[&OPENED[..], &made, &SHADERS_DELETED, &[READ_ERROR]].concat(),
            );
            let ((), calls) = simulation.during(|| drop(device));
            assert_calls(&calls, &[&[MARK, DELETE_PROGRAM][..], &DELETED].concat());
            fixture.assert_all_used();
        }
    }

    // GL-58
    #[test]
    fn a_clear_shader_that_does_not_build_fails_the_opening_and_leaves_nothing() {
        /// 作る呼び出しが返す値（シェーダーの名前・コンパイルの成否・プログラムの名前・リンクの成否）。
        type Answers = [&'static [u64]; 4];
        let vertex_deleted = &SHADERS_DELETED[1..];
        let program_deleted = [&[DELETE_PROGRAM][..], &SHADERS_DELETED].concat();
        // 返す値、止まるまでの呼び出しの数、その後に消す呼び出し、理由に入る語、context を使えなくするか。
        let table: [(Answers, usize, &[Row<'_>], &str, bool); 6] = [
            ([&[0], &[], &[], &[]], 1, &[], "vertex shader", true),
            (
                [&[51], &[0], &[], &[]],
                4,
                vertex_deleted,
                "compile the vertex",
                false,
            ),
            (
                [&[51, 0], &[1], &[], &[]],
                5,
                vertex_deleted,
                "fragment shader",
                true,
            ),
            (
                [&[51, 52], &[1, 0], &[], &[]],
                8,
                &SHADERS_DELETED,
                "compile the fragment",
                false,
            ),
            (
                [&[51, 52], &[1, 1], &[0], &[]],
                9,
                &SHADERS_DELETED,
                "clear program",
                true,
            ),
            (
                [&[51, 52], &[1, 1], &[53], &[0]],
                13,
                &program_deleted,
                "link",
                false,
            ),
        ];
        for (answers, made, deleted, reason, ends_the_context) in table {
            // コンパイルとリンクの失敗は GL のエラーにならない。メモリ不足のエラーがあれば、どの失敗でも context を使えなくする。
            for (errors, out_of_memory) in [(&[0][..], false), (&[0x0505, 0], true)] {
                let calls = [CREATE_SHADER, COMPILED, CREATE_PROGRAM, LINKED];
                let simulation = calls.into_iter().zip(answers).fold(
                    named(1).answering(GET_ERROR, errors),
                    |simulation, (call, values)| simulation.answering(call, values),
                );
                let dialect = Dialect::Glsl330;
                let fixture = Fixture::new(simulation).clearing_with(dialect);
                let (result, calls) = fixture.source.simulation.during(|| fixture.open().err());
                let Some(ContractError::DeviceUnavailable(text)) = result else {
                    panic!("{result:?}");
                };
                assert!(text.contains("clear") && text.contains(reason), "{text}");
                let reads = vec![READ_ERROR; errors.len()];
                let expected = [
                    &OPENED[..],
                    &clear_rows(dialect)[..made],
                    deleted,
                    &reads,
                    &DELETED,
                ];
                assert_calls(&calls, &expected.concat());
                fixture.assert_all_used();
                assert_eq!(
                    fixture.part.context.is_out_of_memory(),
                    ends_the_context || out_of_memory,
                    "{reason}"
                );
            }
        }
    }

    // GL-58
    #[test]
    fn an_injected_failure_while_building_the_clear_program_leaves_nothing() {
        let program_deleted = [&[DELETE_PROGRAM][..], &SHADERS_DELETED].concat();
        // 失敗する呼び出し、何回目か、引数、その行の位置、その後に消す呼び出し。
        let table: [(Call, u32, &str, usize, &[Row<'_>]); 6] = [
            (CREATE_SHADER, 1, "Vertex", 0, &[]),
            (COMPILED, 1, "51", 3, &SHADERS_DELETED[1..]),
            (CREATE_SHADER, 2, "Fragment", 4, &SHADERS_DELETED[1..]),
            (COMPILED, 2, "52", 7, &SHADERS_DELETED),
            (CREATE_PROGRAM, 1, "", 8, &SHADERS_DELETED),
            (LINKED, 1, "53", 12, &program_deleted),
        ];
        for (call, nth, args, row, deleted) in table {
            let simulation = with_clear(named(1)).answering(GET_ERROR, &[0]);
            let simulation = simulation.failing(call, When::Nth(nth), 0x0502);
            let dialect = Dialect::GlslEs300;
            let fixture = Fixture::new(simulation).clearing_with(dialect);
            let before = &clear_rows(dialect)[..row];
            let failed = [Row::fails(call, args)];
            let expected = [
                &OPENED[..],
                before,
                &failed,
                deleted,
                &[READ_ERROR],
                &DELETED,
            ];
            fixture.assert_fails(&expected.concat());
            assert_eq!(fixture.source.simulation.unused_failures(), []);
        }
    }

    // GL-58
    #[test]
    fn a_context_whose_clear_shader_failed_opens_again() {
        let simulation = named(2)
            .answering(CREATE_SHADER, &[51])
            .answering(COMPILED, &[0]);
        let simulation = with_clear(simulation).answering(GET_ERROR, &[0, 0]);
        let fixture = Fixture::new(simulation).clearing_with(Dialect::GlslEs300);
        assert!(fixture.open().is_err());
        assert!(fixture.open().is_ok());
        fixture.assert_all_used();
    }

    // GL-57
    #[test]
    fn an_error_after_the_clear_program_deletes_it_too() {
        let simulation = with_clear(named(1)).answering(GET_ERROR, &[0x0502, 0]);
        let dialect = Dialect::Glsl330;
        let fixture = Fixture::new(simulation).clearing_with(dialect);
        let expected = [
            &OPENED[..],
            &clear_rows(dialect),
            &SHADERS_DELETED,
            &[READ_ERROR, READ_ERROR, DELETE_PROGRAM],
            &DELETED,
        ];
        fixture.assert_fails(&expected.concat());
        assert!(!fixture.part.context.is_out_of_memory());
    }

    #[test]
    fn an_error_at_the_end_deletes_everything() {
        for (codes, ends_the_context) in [
            (&[0x0502, 0][..], false),
            (&[0x0505, 0], true),
            // 後ろのエラーまで読み切る。
            (&[0x0500, 0x0502, 0x0505, 0], true),
        ] {
            let codes: Vec<u64> = codes.to_vec();
            let fixture = Fixture::new(named(2).answering(GET_ERROR, &codes));
            let reads = vec![READ_ERROR; codes.len()];
            fixture.assert_fails(&[&OPENED[..], &reads, &DELETED].concat());
            assert_eq!(fixture.part.context.is_out_of_memory(), ends_the_context);
            if ends_the_context {
                fixture.assert_fails(&[MARK]);
            }
        }
    }

    #[test]
    fn a_driver_that_repeats_an_error_does_not_hang_the_opening() {
        let fixture = Fixture::new(named(1).failing(GET_ERROR, When::Always, 0x0507));
        let reads = [Row::fails(GET_ERROR, ""); 16];
        fixture.assert_fails(&[&OPENED[..], &reads, &DELETED].concat());
    }

    #[test]
    fn a_context_that_failed_without_running_out_of_memory_opens_again() {
        let fixture = Fixture::new(named(2).answering(GET_ERROR, &[0x0502, 0, 0]));
        assert!(fixture.open().is_err());
        assert!(fixture.open().is_ok());
        fixture.assert_all_used();
    }

    #[test]
    fn an_error_left_by_an_earlier_device_is_kept_and_the_next_one_opens() {
        let answers = [0, 0x0502, 0, 0];
        let fixture = Fixture::new(named(2).answering(GET_ERROR, &answers));
        let first = fixture.open().unwrap();
        let second = fixture.open().unwrap();
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0502]);
        fixture.assert_all_used();
        drop((first, second));
    }

    #[test]
    fn a_fatal_error_left_by_an_earlier_device_stops_the_next_opening() {
        for (code, ends_the_context) in [(0x0505_u64, true), (0x0507, false)] {
            let answers = [0, code, 0];
            let fixture = Fixture::new(named(1).answering(GET_ERROR, &answers));
            let first = fixture.open().unwrap();
            fixture.assert_fails(&[MARK, READ_ERROR, READ_ERROR]);
            assert_eq!(fixture.part.context.is_out_of_memory(), ends_the_context);
            fixture.assert_all_used();
            drop(first);
        }
    }

    #[test]
    fn without_the_turn_nothing_is_called_and_the_objects_are_left() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open().unwrap();
        let entered = fixture.part.context.enter().unwrap();
        fixture.assert_fails(&[]);
        let ((), calls) = fixture.source.simulation.during(|| drop(device));
        assert_calls(&calls, &[]);
        // 順番が空いた後も、残した物には触らない。
        let ((), calls) = fixture.source.simulation.during(|| drop(entered));
        assert_calls(&calls, &[]);
    }

    #[test]
    fn a_missing_mark_calls_no_gl_function() {
        let simulation = named(1).answering(GET_ERROR, &[0]);
        let fixture = Fixture::new(simulation.failing(MAKE_CURRENT, When::Nth(2), 0x3009));
        let device = fixture.open().unwrap();
        let failed = [Row::fails(MAKE_CURRENT, "")];
        let ((), calls) = fixture.source.simulation.during(|| drop(device));
        assert_calls(&calls, &failed);

        let fixture = Fixture::new(Simulation::new().failing(MAKE_CURRENT, When::Always, 0x3009));
        fixture.assert_fails(&failed);
    }

    #[test]
    fn a_request_it_cannot_serve_is_rejected_before_any_call() {
        let fixture = Fixture::new(Simulation::new());
        let independent = || DeviceOwnership::ProductIndependent;
        let imported = DeviceOwnership::Imported {
            native: NativeDeviceHandle::new(0_u8),
        };
        let error = |profile, ownership| fixture.open_with(profile, ownership).err().unwrap();
        assert!(matches!(
            error(Profile::CpuOnly, independent()),
            ContractError::InvalidCombination(_)
        ));
        for (ownership, op) in [
            (DeviceOwnership::Shared, "request(DeviceOwnership::Shared)"),
            (imported, "request(DeviceOwnership::Imported)"),
        ] {
            assert_eq!(error(Profile::ComputeOnly, ownership), unsupported(op));
        }
        #[cfg(not(feature = "graphics"))]
        assert!(matches!(
            error(Profile::Graphics, independent()),
            ContractError::InvalidCombination(_)
        ));
        assert_eq!(fixture.source.simulation.log(), []);
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn a_graphics_request_opens_with_the_feature() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open_with(Profile::Graphics, DeviceOwnership::ProductIndependent);
        assert!(device.is_ok());
        drop(device);
        fixture.assert_all_used();
    }

    #[test]
    fn the_device_describes_itself_and_keeps_the_context_alive() {
        let fixture = Fixture::new(named(2).answering(GET_ERROR, &[0, 0]));
        let first = fixture.open().unwrap();
        let second = fixture.open_next();
        assert!(second.generation() > first.generation());
        assert_eq!(first.backend(), BackendKind::Gl);
        assert!(matches!(
            first.ownership(),
            DeviceOwnership::ProductIndependent
        ));
        let expected = DeviceDiagnostics {
            adapter_name: "name".to_owned(),
            backend_name: "gl",
        };
        assert_eq!(first.diagnostics(), expected);

        drop(second);
        let alive = Arc::downgrade(&fixture.source);
        drop(fixture);
        assert!(alive.upgrade().is_some());
        drop(first);
        assert!(alive.upgrade().is_none());
    }

    // GL-280
    #[test]
    fn encoders_are_counted_until_dropped_and_call_no_gl_function() {
        let fixture = Fixture::new(named(2).answering(GET_ERROR, &[0, 0]));
        let device = fixture.open().unwrap();
        let other = fixture.open_next();
        let ((), calls) = fixture.source.simulation.during(|| {
            let first = device.create_encoder();
            let second = device.create_encoder();
            assert_ne!(first.__backend_id(), second.__backend_id());
            for encoder in [&first, &second] {
                let command = Command::Numbered(0);
                assert_eq!(
                    device.encoders.record(encoder.__backend_id(), command),
                    Ok(())
                );
            }
            assert_eq!((device.encoders.count(), other.encoders.count()), (2, 0));

            // ほかの device の記録先は、記録も取り出しもできない。
            let id = first.__backend_id();
            assert!(other.encoders.record(id, Command::Numbered(1)).is_err());
            assert!(other.encoders.finish(&[id]).is_err());

            drop(first);
            assert_eq!(device.encoders.count(), 1);
            // 投入を断られた記録先も、消費されて消える。
            let foreign = SubmitToken::__backend_new(device.generation(), 1, other.id);
            assert!(device.submit_many(vec![second], &[foreign], &[]).is_err());
            assert_eq!(device.encoders.count(), 0);
        });
        assert_calls(&calls, &[]);
    }

    // GL-280
    #[test]
    fn an_encoder_may_outlive_its_device() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open().unwrap();
        let encoder = device.create_encoder();
        let encoders = Arc::clone(&device.encoders);
        drop(device);
        let ((), calls) = fixture.source.simulation.during(|| drop(encoder));
        assert_calls(&calls, &[]);
        assert_eq!(encoders.count(), 0);
    }

    #[test]
    fn every_other_operation_is_unsupported_and_calls_no_gl_function() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open().unwrap();
        let ((), calls) = fixture
            .source
            .simulation
            .during(|| check_operations(&device));
        assert_calls(&calls, &[]);
    }

    /// 確保の後のどの操作も `Unsupported` を返し、callback はその場で 1 回だけ呼ばれることを見る。
    fn check_operations(device: &GlDevice) {
        let buffer = || BufferHandle::__backend_new(1, 1, 1, 4, BufferUsage::DOWNLOAD);
        let token = SubmitToken::__backend_new(1, 1, 1);
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let set = || ResidencySetHandle::__backend_new(1, 1, 1);
        let heap = || HeapHandle::__backend_new(1, 1, 1);
        let priority = ResidencyPriority::new(0.5).unwrap();
        let (memory, queue) = (device.memory(), device.queue());
        let placed =
            AllocationDescriptor::new(4, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
        let mut encoder = queue.create_encoder();
        assert_ne!(encoder.__backend_id(), 0);

        let results = [
            (
                memory.allocate_transient(4, BufferUsage::UPLOAD).err(),
                "allocate_transient",
            ),
            (memory.upload(&buffer(), 0, &[0]).err(), "upload"),
            (
                memory.write_buffer_with(&buffer(), 0, 4).err(),
                "write_buffer_with",
            ),
            (
                memory
                    .finish_buffer_write(&buffer(), 0, __BackendStagingRegion::new(4).unwrap())
                    .err(),
                "write_buffer_with",
            ),
            (memory.create_residency_set().err(), "create_residency_set"),
            (
                memory.residency_set_add(&set(), &buffer()).err(),
                "residency_set_add",
            ),
            (
                memory.residency_set_remove(&set(), &buffer()).err(),
                "residency_set_remove",
            ),
            (
                memory.residency_set_commit(&set()).err(),
                "residency_set_commit",
            ),
            (
                memory.set_residency_priority(&buffer(), priority).err(),
                "set_residency_priority",
            ),
            (
                memory.set_residency_limit(None).err(),
                "set_residency_limit",
            ),
            (
                queue
                    .dispatch(&mut encoder, &pipeline, &[], [1, 1, 1])
                    .err(),
                "dispatch_ex",
            ),
            (memory.set_memory_limit(Some(1)).err(), "set_memory_limit"),
            (
                memory.release_cached_memory().err(),
                "release_cached_memory",
            ),
            (memory.take_memory_events().err(), "take_memory_events"),
            (memory.allocate_placed(&placed).err(), "allocate_placed"),
            (
                memory
                    .create_heap(&HeapDescriptor::new(64, BufferUsage::STORAGE))
                    .err(),
                "create_heap",
            ),
            (
                memory
                    .place_buffer(&heap(), 0, 4, BufferUsage::STORAGE)
                    .err(),
                "place_buffer",
            ),
            (
                memory.heap_max_available(&heap(), 16).err(),
                "heap_max_available",
            ),
            (
                memory.heap_purgeable_state(&heap()).err(),
                "heap_purgeable_state",
            ),
            (
                memory.buffer_requirements(4, BufferUsage::STORAGE).err(),
                "buffer_requirements",
            ),
            (
                memory.dedicated_requirement(4, BufferUsage::STORAGE).err(),
                "dedicated_requirement",
            ),
            (
                memory.is_write_combined(&buffer()).err(),
                "is_write_combined",
            ),
            (
                memory
                    .prefetch_buffer(&buffer(), 0, 4, MemoryLocation::Device)
                    .err(),
                "prefetch_buffer",
            ),
            (
                memory
                    .advise_buffer(&buffer(), 0, 4, MemoryAdvice::ReadMostly)
                    .err(),
                "advise_buffer",
            ),
            (
                memory.discard_buffer(&buffer(), 0, 4).err(),
                "discard_buffer",
            ),
            (
                memory
                    .discard_and_prefetch_buffer(&buffer(), 0, 4, MemoryLocation::Host)
                    .err(),
                "discard_and_prefetch_buffer",
            ),
            (
                queue
                    .submit_with_residency_sets(vec![], &[], &[], &[&set()])
                    .err(),
                "submit_with_residency_sets",
            ),
            #[cfg(feature = "native-blocking-wait")]
            (
                memory.download_blocking(&buffer(), 0, 4).err(),
                "download_blocking",
            ),
        ];
        for (error, op) in results {
            assert_eq!(error, Some(unsupported(op)));
        }

        let read = Arc::new(Mutex::new(vec![]));
        let sink = Arc::clone(&read);
        let callback = move |result| sink.lock().unwrap().push(result);
        memory.download_async(&buffer(), 0, 4, Box::new(callback));
        assert_eq!(*read.lock().unwrap(), [Err(unsupported("download_async"))]);

        let state = Arc::new(Mutex::new(vec![]));
        let sink = Arc::clone(&state);
        let callback = move |result| sink.lock().unwrap().push(result);
        queue.on_complete(token, Box::new(callback));
        assert_eq!(*state.lock().unwrap(), [CompletionState::Lost]);

        assert_eq!(queue.poll(token), CompletionState::Lost);
        assert_eq!(queue.max_buffer_bytes(), 0);
        memory.free(buffer());
        memory.destroy(buffer());
        memory.release_residency_set(set());
        memory.release_heap(heap());

        // 上の操作のどれも数えられていない。
        assert_counts(device, [0; 6], &[], &[]);
        memory.reset_peak_memory();
        let report = memory.memory_report();
        assert!(report.heaps().is_empty());
        assert_eq!(report.held(), HeldMemory::default());
        assert_eq!(report.max_buffer_bytes(), 0);

        let key = fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
        assert_eq!(device.query(key), CapabilityLevel::Unsupported);
        assert_eq!(device.query_ex(key), NOT_SUPPORTED);
        assert_eq!(device.query_ex(MEMORY_HEAP), NOT_SUPPORTED);
        assert_eq!(*device.limits(), LIMITS);
        assert!(device.compute().is_none());
        assert!(device.textures().is_none());
        assert!(device.query_sets().is_none());
    }

    const BIND_BUFFER: Call = Call::Gl(GlCall::BindBuffer);
    const BUFFER_DATA: Call = Call::Gl(GlCall::BufferData);
    const BUFFER_STORAGE: Call = Call::Gl(GlCall::BufferStorage);
    const COPY_BUFFER: Call = Call::Gl(GlCall::CopyBufferSubData);
    const DELETE_BUFFERS: Call = Call::Gl(GlCall::DeleteBuffers);
    const BIND_ARRAY: Row<'_> = Row::passes(Call::Gl(GlCall::BindVertexArray), "11");
    const BIND_ZEROS: Row<'_> = Row::passes(BIND_BUFFER, "0x8F36 22");
    /// 最初の確保だけが、拡張を読む。`SAMPLE` は 2 つ持つ。
    const READ_EXTENSIONS: [Row<'_>; 3] = [
        Row::passes(Call::Gl(GlCall::GetIntegerv), "0x821D"),
        Row::passes(Call::Gl(GlCall::GetStringi), "0"),
        Row::passes(Call::Gl(GlCall::GetStringi), "1"),
    ];
    /// 名前 61 で 4 バイトを確保し、写す前のエラーを読むまでの呼び出し。
    const MADE: [Row<'_>; 6] = [
        READ_ERROR,
        Row::passes(GEN_BUFFERS, ""),
        BIND_ARRAY,
        Row::passes(BIND_BUFFER, "0x8892 61"),
        Row::passes(BUFFER_DATA, "0x8892 size=4 undefined usage=0x88E8"),
        READ_ERROR,
    ];
    /// `MADE` の後の、0 を写して束縛を解き、エラーを読むまでの呼び出し。
    const ZEROED: [Row<'_>; 4] = [
        BIND_ZEROS,
        Row::passes(COPY_BUFFER, "0x8F36 -> 0x8892 offset=0 size=4"),
        Row::passes(BIND_BUFFER, "0x8892 0"),
        READ_ERROR,
    ];
    const DELETE_61: Row<'_> = Row::passes(DELETE_BUFFERS, "61");
    const PLAIN: BufferUsage = BufferUsage::STORAGE;

    /// 計数器を（作成, 解放, 遅延解放, 下位の確保, 下位の解放, 保持中の大きさ）の順で、報告を（割り当ての大きさ, ブロックの番号）と
    /// （ブロックの大きさ, 使用中）で照らす。
    #[track_caller]
    fn assert_counts(
        device: &GlDevice,
        totals: [u64; 6],
        allocations: &[(u64, usize)],
        blocks: &[(u64, u64)],
    ) {
        let counters = device.internal_counters();
        let core = counters.core(ResourceKind::Buffer);
        let backend = counters.backend(ResourceKind::Buffer);
        let pending = core.pending_release();
        assert_eq!(pending, device.pending_release_count());
        let read = [
            core.created(),
            core.released(),
            pending.unwrap(),
            backend.lower_allocations(),
            backend.lower_releases(),
            backend.held_bytes(),
        ];
        assert_eq!(read, totals);
        assert_eq!(counters.naming_failures(), 0);
        let report = device.allocator_report();
        assert_eq!(check_allocator_report(&report), Ok(()));
        let listed = report.allocations().iter();
        let listed: Vec<_> = listed.map(|a| (a.size(), a.block())).collect();
        assert_eq!(listed, allocations);
        let listed: Vec<_> = report
            .blocks()
            .iter()
            .map(|b| (b.size(), b.used()))
            .collect();
        assert_eq!(listed, blocks);
    }

    /// メモリの報告の、数えた量を照らす。
    fn assert_held(device: &GlDevice, in_use: u64, peak: u64) {
        let report = device.memory_report();
        assert!(report.heaps().is_empty());
        let held = report.held();
        assert_eq!((held.in_use_bytes(), held.peak_bytes()), (in_use, peak));
        assert_eq!((held.cached_bytes(), held.limit()), (0, None));
    }

    fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    /// 名前 61・62… と、エラーの無い `count` 回の確保の値を足す。開くときの 1 回も含む。
    fn allocating(count: u64) -> Simulation {
        let names: Vec<u64> = (61..61 + count).collect();
        named(1)
            .answering(GEN_BUFFERS, &names)
            .answering(GET_ERROR, &vec![0; usize::try_from(1 + 3 * count).unwrap()])
    }

    // TASK-920 のポインタ。
    #[test]
    fn the_lost_generation_is_given_after_the_loss_and_calls_no_gl() {
        // 開く 1 回の次の、確保の前の印だけが失敗する。
        let simulation = allocating(0).failing(MAKE_CURRENT, When::Nth(2), 0x3009);
        let fixture = Fixture::new(simulation);
        let device = fixture.open().unwrap();
        let (value, calls) = fixture
            .source
            .simulation
            .during(|| device.lost_generation());
        assert_eq!(value, None);
        assert_calls(&calls, &[]);

        let before = device.generation();
        assert_eq!(device.allocate(4, PLAIN).unwrap_err(), lost(&device));
        let (value, calls) = fixture
            .source
            .simulation
            .during(|| device.lost_generation());
        assert!(device.generation() > before);
        assert_eq!(value, Some(device.generation()));
        assert_calls(&calls, &[]);
    }

    // GL-174・GL-176・GL-181、MEM-2
    #[test]
    fn a_buffer_is_allocated_zeroed_counted_and_deleted_once() {
        for destroy in [false, true] {
            let fixture = Fixture::new(allocating(2));
            let simulation = &fixture.source.simulation;
            let device = fixture.open().unwrap();
            assert_counts(&device, [0; 6], &[], &[]);

            let (first, calls) = simulation.during(|| device.allocate(4, PLAIN).unwrap());
            let expected = [&[MARK][..], &READ_EXTENSIONS, &MADE, &ZEROED].concat();
            assert_calls(&calls, &expected);
            assert_eq!((first.size(), first.usage()), (4, PLAIN));
            assert_counts(&device, [1, 0, 0, 1, 0, 4], &[(4, 0)], &[(4, 4)]);

            // 2 回目は拡張を読まない。INDEX の用途は、束縛・確保・写しの全部が別の target になる。
            let usage = BufferUsage::INDEX | BufferUsage::MAP_READ;
            let (second, calls) = simulation.during(|| device.allocate(7, usage).unwrap());
            let expected = [
                MARK,
                READ_ERROR,
                Row::passes(GEN_BUFFERS, ""),
                BIND_ARRAY,
                Row::passes(BIND_BUFFER, "0x8893 62"),
                Row::passes(BUFFER_DATA, "0x8893 size=7 undefined usage=0x88E1"),
                READ_ERROR,
                BIND_ZEROS,
                Row::passes(COPY_BUFFER, "0x8F36 -> 0x8893 offset=0 size=7"),
                Row::passes(BIND_BUFFER, "0x8893 0"),
                READ_ERROR,
            ];
            assert_calls(&calls, &expected);
            let live = &[(4, 0), (7, 1)];
            assert_counts(&device, [2, 0, 0, 2, 0, 11], live, &[(4, 4), (7, 7)]);
            assert_held(&device, 11, 11);

            let release = |buffer| {
                if destroy {
                    device.destroy(buffer);
                } else {
                    device.free(buffer);
                }
            };
            let ((), calls) = simulation.during(|| release(first));
            assert_calls(&calls, &[MARK, DELETE_61]);
            assert_counts(&device, [2, 1, 0, 2, 1, 7], &[(7, 0)], &[(7, 7)]);
            assert_held(&device, 7, 11);
            device.reset_peak_memory();
            assert_held(&device, 7, 7);
            release(second);
            assert_counts(&device, [2, 2, 0, 2, 2, 0], &[], &[]);
            assert_held(&device, 0, 7);

            let ((), calls) = simulation.during(|| drop(device));
            assert_calls(&calls, &[&[MARK][..], &DELETED].concat());
            fixture.assert_all_used();
        }
    }

    // GL-175・GL-188
    #[test]
    fn the_storage_function_is_used_with_the_extension() {
        let fixture = Fixture::storing(allocating(1));
        let device = fixture.open().unwrap();
        let usage = BufferUsage::MAP_WRITE | BufferUsage::QUERY_RESOLVE;
        let (buffer, calls) = fixture
            .source
            .simulation
            .during(|| device.allocate(4, usage));
        assert!(buffer.is_ok());
        let stored = "0x8892 size=4 undefined flags=0x0142";
        let mut made = MADE;
        made[4] = Row::passes(BUFFER_STORAGE, stored);
        let expected = [&[MARK][..], &READ_EXTENSIONS, &made, &ZEROED].concat();
        assert_calls(&calls, &expected);
        fixture.assert_all_used();
    }

    // MEM-2
    #[test]
    fn every_byte_is_copied_from_the_zero_buffer_in_pieces() {
        const CHUNK: i64 = 262_144;
        for size in [1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK + 5, 0x7FFF_FFFF] {
            let fixture = Fixture::new(allocating(1));
            let device = fixture.open().unwrap();
            let len = u64::try_from(size).unwrap();
            let (buffer, calls) = fixture
                .source
                .simulation
                .during(|| device.allocate(len, PLAIN));
            assert!(buffer.is_ok());
            let copies: Vec<&str> = calls
                .iter()
                .filter(|logged| logged.call == COPY_BUFFER)
                .map(|logged| logged.args.as_str())
                .collect();
            let mut expected = vec![];
            let mut offset = 0;
            while offset < size {
                let piece = CHUNK.min(size - offset);
                expected.push(format!("0x8F36 -> 0x8892 offset={offset} size={piece}"));
                offset += piece;
            }
            assert_eq!(copies, expected, "{size}");
        }
    }

    // GL-177
    #[test]
    fn a_length_gl_cannot_hold_is_rejected_before_any_call() {
        let fixture = Fixture::new(allocating(1));
        let device = fixture.open().unwrap();
        let ((), calls) = fixture.source.simulation.during(|| {
            for len in [0, 0x8000_0000, 0x1_0000_0001, u64::MAX] {
                let error = device.allocate(len, PLAIN).unwrap_err();
                assert!(matches!(error, ContractError::InvalidArgument(_)), "{len}");
            }
        });
        assert_calls(&calls, &[]);
        assert_counts(&device, [0; 6], &[], &[]);
        assert!(device.allocate(4, PLAIN).is_ok());
    }

    #[test]
    fn earlier_errors_are_kept_and_do_not_fail_the_allocation() {
        let simulation = named(1)
            .answering(GEN_BUFFERS, &[61])
            .answering(GET_ERROR, &[0, 0x0502, 0x0500, 0, 0, 0]);
        let fixture = Fixture::new(simulation);
        let device = fixture.open().unwrap();
        assert!(device.allocate(4, PLAIN).is_ok());
        fixture.assert_all_used();
        let kept = fixture.part.context.take_kept_errors();
        assert_eq!(kept, [0x0502, 0x0500]);
    }

    #[test]
    fn a_fatal_earlier_error_makes_no_buffer_and_loses_the_device() {
        let repeated = [0x0502; 16];
        for (errors, out_of_memory) in [
            (&[0x0502, 0x0505, 0][..], true),
            (&[0x0507, 0], false),
            (&repeated, false),
        ] {
            let fixture = Fixture::new(named(1).answering(GET_ERROR, &[&[0], errors].concat()));
            let device = fixture.open().unwrap();
            let before = device.generation();
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.allocate(4, PLAIN));
            assert_eq!(result.err(), Some(lost(&device)));
            assert!(device.generation() > before);
            let reads = vec![READ_ERROR; errors.len()];
            assert_calls(&calls, &[&[MARK][..], &READ_EXTENSIONS, &reads].concat());
            assert_eq!(fixture.part.context.is_out_of_memory(), out_of_memory);
            assert_counts(&device, [0; 6], &[], &[]);
            fixture.assert_all_used();
        }
    }

    #[test]
    fn a_later_error_deletes_the_buffer_and_is_named() {
        for (errors, zeroed, detail) in [
            (&[0x0501, 0][..], false, "GL_INVALID_VALUE"),
            (&[0x0502, 0x1234, 0], false, "GL_INVALID_OPERATION, 0x1234"),
            (&[0, 0x0500, 0], true, "GL_INVALID_ENUM"),
        ] {
            let answers = [&[0, 0], errors, &[0, 0, 0]].concat();
            let simulation = named(1)
                .answering(GEN_BUFFERS, &[61, 62])
                .answering(GET_ERROR, &answers);
            let fixture = Fixture::new(simulation);
            let device = fixture.open().unwrap();
            let before = device.generation();
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.allocate(4, PLAIN));
            let expected = ContractError::BackendFailure {
                op: "allocate",
                backend: BACKEND,
                detail: detail.to_owned(),
            };
            assert_eq!(result.err(), Some(expected));
            let mut rows = [&[MARK][..], &READ_EXTENSIONS, &MADE].concat();
            if zeroed {
                rows.extend(ZEROED);
            }
            // 1 つ目の読みは `MADE` か `ZEROED` の末尾の行。
            let first = usize::from(zeroed);
            rows.extend(vec![READ_ERROR; errors.len() - first - 1]);
            rows.push(DELETE_61);
            assert_calls(&calls, &rows);
            assert_counts(&device, [0; 6], &[], &[]);
            assert_eq!(fixture.part.context.take_kept_errors(), []);
            // device は使い続けられる。
            assert!(device.allocate(4, PLAIN).is_ok());
            assert_eq!(device.generation(), before);
            fixture.assert_all_used();
        }
    }

    // GL-178
    #[test]
    fn running_out_of_memory_deletes_the_buffer_and_loses_the_device() {
        for (name, errors, kept) in [
            // 名前を作れない。エラーが読めなくても、メモリ不足とみなす。
            (0, &[0][..], false),
            (0, &[0x0505, 0], false),
            // 確保の後と、写した後。
            (61, &[0x0505, 0], true),
            (61, &[0x0501, 0x0505, 0], true),
            (61, &[0, 0x0505, 0], true),
        ] {
            let simulation = named(2)
                .answering(GEN_BUFFERS, &[name])
                .answering(GET_ERROR, &[&[0, 0, 0], errors].concat());
            let fixture = Fixture::new(simulation);
            let [device, other] = fixture.open_twice();
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.allocate(4, PLAIN));
            assert_eq!(result.err(), Some(lost(&device)));
            let deletions = calls.iter().filter(|l| l.call == DELETE_BUFFERS).count();
            assert_eq!(deletions, usize::from(kept));
            assert_counts(&device, [0; 6], &[], &[]);

            // 同じ context では、別の device も確保せず、新しい device も開けない。
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| other.allocate(4, PLAIN));
            assert_eq!(result.err(), Some(lost(&other)));
            assert_calls(&calls, &[MARK]);
            fixture.assert_fails(&[MARK]);
            fixture.assert_all_used();
        }
    }

    #[test]
    fn a_fatal_later_error_deletes_the_buffer_and_loses_the_device() {
        let repeated = [0x0502; 16];
        let after_copy = [&[0][..], &repeated].concat();
        for errors in [&[0x0507, 0][..], &[0, 0x0507, 0], &repeated, &after_copy] {
            let simulation = named(1)
                .answering(GEN_BUFFERS, &[61])
                .answering(GET_ERROR, &[&[0, 0], errors].concat());
            let fixture = Fixture::new(simulation);
            let device = fixture.open().unwrap();
            let before = device.generation();
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.allocate(4, PLAIN));
            assert_eq!(result.err(), Some(lost(&device)));
            assert!(device.generation() > before);
            let deletions = calls.iter().filter(|l| l.call == DELETE_BUFFERS).count();
            assert_eq!(deletions, 1);
            assert!(!fixture.part.context.is_out_of_memory());
            assert_counts(&device, [0; 6], &[], &[]);
            fixture.assert_all_used();
        }
    }

    // GL-178
    #[test]
    fn a_missing_name_with_another_error_is_that_error() {
        let simulation = named(1)
            .answering(GEN_BUFFERS, &[0])
            .answering(GET_ERROR, &[0, 0, 0x0502, 0]);
        let fixture = Fixture::new(simulation);
        let device = fixture.open().unwrap();
        let error = device.allocate(4, PLAIN).unwrap_err();
        assert!(matches!(error, ContractError::BackendFailure { .. }));
        assert!(!fixture.part.context.is_out_of_memory());
        assert_counts(&device, [0; 6], &[], &[]);
        fixture.assert_all_used();
    }

    // MEM-79・MEM-80
    #[test]
    fn releasing_a_handle_the_device_does_not_hold_changes_nothing() {
        let simulation = named(2)
            .answering(GEN_BUFFERS, &[61, 62])
            .answering(GET_ERROR, &[0; 8]);
        let fixture = Fixture::new(simulation);
        let [device, other] = fixture.open_twice();
        let buffer = device.allocate(4, PLAIN).unwrap();
        let foreign = other.allocate(4, PLAIN).unwrap();
        let (generation, id) = (buffer.__backend_generation(), buffer.__backend_id());
        let forged =
            |generation, id, owner| BufferHandle::__backend_new(generation, id, owner, 4, PLAIN);
        let ((), calls) = fixture.source.simulation.during(|| {
            device.free(foreign);
            for release in [MemoryOps::free, MemoryOps::destroy] {
                release(&device, forged(generation + 1, id, device.id));
                release(&device, forged(generation, id, other.id));
                release(&device, forged(generation, u64::MAX, device.id));
            }
        });
        assert_calls(&calls, &[]);
        assert_counts(&device, [1, 0, 0, 1, 0, 4], &[(4, 0)], &[(4, 4)]);

        device.free(buffer);
        let after = [1, 1, 0, 1, 1, 0];
        assert_counts(&device, after, &[], &[]);
        let again = forged(generation, id, device.id);
        let ((), calls) = fixture.source.simulation.during(|| device.free(again));
        assert_calls(&calls, &[]);
        assert_counts(&device, after, &[], &[]);
    }

    #[test]
    fn without_the_turn_an_allocation_times_out_and_a_release_waits_for_the_next_one() {
        let fixture = Fixture::new(allocating(3));
        let simulation = &fixture.source.simulation;
        let device = fixture.open().unwrap();
        let first = device.allocate(4, PLAIN).unwrap();
        let second = device.allocate(8, PLAIN).unwrap();

        let entered = fixture.part.context.enter().unwrap();
        let ((), calls) = simulation.during(|| {
            let error = device.allocate(4, PLAIN).unwrap_err();
            assert_eq!(error, ContractError::Timeout);
            device.free(first);
        });
        assert_calls(&calls, &[]);
        let waiting = [(4, 0), (8, 8)];
        assert_counts(&device, [2, 1, 1, 2, 0, 12], &[(8, 1)], &waiting);
        drop(entered);

        // 次に順番を取った確保が、先に消す。device はロストしていない。
        let (third, calls) = simulation.during(|| device.allocate(4, PLAIN).unwrap());
        assert_calls(&calls[..2], &[MARK, DELETE_61]);
        let live = [(8, 0), (4, 1)];
        assert_counts(&device, [3, 1, 0, 3, 1, 12], &live, &[(8, 8), (4, 4)]);

        // 残した物は、次の解放でも、device を落とすときにも消える。
        let entered = fixture.part.context.enter().unwrap();
        device.destroy(second);
        drop(entered);
        let ((), calls) = simulation.during(|| device.free(third));
        let deleted = |name| Row::passes(DELETE_BUFFERS, name);
        assert_calls(&calls, &[MARK, deleted("62"), deleted("63")]);
        assert_counts(&device, [3, 3, 0, 3, 3, 0], &[], &[]);
    }

    #[test]
    fn dropping_the_device_deletes_every_buffer_that_is_left() {
        let fixture = Fixture::new(allocating(2));
        let simulation = &fixture.source.simulation;
        let device = fixture.open().unwrap();
        let first = device.allocate(4, PLAIN).unwrap();
        let _second = device.allocate(4, PLAIN).unwrap();
        let entered = fixture.part.context.enter().unwrap();
        device.free(first);
        drop(entered);
        let ((), calls) = simulation.during(|| drop(device));
        let buffers = [MARK, DELETE_61, Row::passes(DELETE_BUFFERS, "62")];
        assert_calls(&calls, &[&buffers[..], &DELETED].concat());

        // 順番が来なければ、呼ばずに残す。
        let fixture = Fixture::new(allocating(1));
        let device = fixture.open().unwrap();
        let _buffer = device.allocate(4, PLAIN).unwrap();
        let entered = fixture.part.context.enter().unwrap();
        let ((), calls) = fixture.source.simulation.during(|| drop(device));
        assert_calls(&calls, &[]);
        drop(entered);
    }

    #[test]
    fn a_missing_mark_loses_the_device_and_a_release_still_deletes_later() {
        // 開く 1 回と確保 2 回の次の印だけが失敗する。
        for by_release in [false, true] {
            let simulation = allocating(2).failing(MAKE_CURRENT, When::Nth(4), 0x3009);
            let fixture = Fixture::new(simulation);
            let device = fixture.open().unwrap();
            let first = device.allocate(4, PLAIN).unwrap();
            let second = device.allocate(8, PLAIN).unwrap();
            let before = device.generation();
            let ((), calls) = fixture.source.simulation.during(|| {
                if by_release {
                    device.free(first);
                } else {
                    let error = device.allocate(4, PLAIN).unwrap_err();
                    assert_eq!(error, lost(&device));
                }
            });
            assert_calls(&calls, &[Row::fails(MAKE_CURRENT, "")]);
            let now = device.generation();
            assert!(now > before);

            // ロストの後は、GL を呼ばずに `DeviceLost`。世代はもう変わらない。
            let ((), calls) = fixture.source.simulation.during(|| {
                let encoder = || device.create_encoder();
                let expected = Some(ContractError::DeviceLost { generation: now });
                assert_eq!(device.allocate(4, PLAIN).err(), expected);
                assert_eq!(device.allocate(0, PLAIN).err(), expected);
                assert_eq!(device.upload(&second, 0, &[0]).err(), expected);
                assert_eq!(device.submit(encoder(), &[]).err(), expected);
                let cleared = device.clear_buffer(&mut encoder(), &second, 0, 4);
                assert_eq!(cleared.err(), expected);
                let set = || ResidencySetHandle::__backend_new(1, 1, 1);
                let priority = ResidencyPriority::new(0.5).unwrap();
                let placed =
                    AllocationDescriptor::new(4, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
                let refused = [
                    device.allocate_transient(4, PLAIN).err(),
                    device.write_buffer_with(&second, 0, 4).err(),
                    device
                        .finish_buffer_write(&second, 0, __BackendStagingRegion::new(4).unwrap())
                        .err(),
                    device.create_residency_set().err(),
                    device.residency_set_add(&set(), &second).err(),
                    device.residency_set_remove(&set(), &second).err(),
                    device.residency_set_commit(&set()).err(),
                    device.set_residency_priority(&second, priority).err(),
                    device.set_residency_limit(None).err(),
                    device.set_memory_limit(None).err(),
                    device.release_cached_memory().err(),
                    device.allocate_placed(&placed).err(),
                    device.is_write_combined(&second).err(),
                    device
                        .create_heap(&HeapDescriptor::new(4, BufferUsage::STORAGE))
                        .err(),
                    device
                        .place_buffer(&HeapHandle::__backend_new(1, 1, 1), 0, 4, PLAIN)
                        .err(),
                    device
                        .heap_max_available(&HeapHandle::__backend_new(1, 1, 1), 16)
                        .err(),
                    device
                        .heap_purgeable_state(&HeapHandle::__backend_new(1, 1, 1))
                        .err(),
                    device.buffer_requirements(4, PLAIN).err(),
                    device.dedicated_requirement(4, PLAIN).err(),
                    device
                        .prefetch_buffer(&second, 0, 4, MemoryLocation::Device)
                        .err(),
                    device
                        .advise_buffer(&second, 0, 4, MemoryAdvice::ReadMostly)
                        .err(),
                    device.discard_buffer(&second, 0, 4).err(),
                    device
                        .discard_and_prefetch_buffer(&second, 0, 4, MemoryLocation::Host)
                        .err(),
                    device
                        .submit_with_residency_sets(vec![], &[], &[], &[&set()])
                        .err(),
                    device
                        .copy_buffer_to_buffer(&mut encoder(), &second, 0, &second, 4, 4)
                        .err(),
                    device.submit_many(vec![encoder()], &[], &[]).err(),
                    device
                        .submit_with_residency_sets(vec![encoder()], &[], &[], &[])
                        .err(),
                    device
                        .dispatch(
                            &mut encoder(),
                            &PipelineHandle::__backend_new(1, 1),
                            &[],
                            [1, 1, 1],
                        )
                        .err(),
                    #[cfg(feature = "native-blocking-wait")]
                    device.download_blocking(&second, 0, 4).err(),
                    #[cfg(feature = "native-blocking-wait")]
                    device
                        .wait_blocking(SubmitToken::__backend_new(1, 1, 1), None)
                        .err(),
                ];
                for error in refused {
                    assert_eq!(error, expected);
                }
                let read = Arc::new(Mutex::new(vec![]));
                let sink = Arc::clone(&read);
                let callback = move |result| sink.lock().unwrap().push(result);
                device.download_async(&second, 0, 4, Box::new(callback));
                let lost_read = Err(ContractError::DeviceLost { generation: now });
                assert_eq!(*read.lock().unwrap(), [lost_read]);
                let mapped = Arc::new(Mutex::new(vec![]));
                let sink = Arc::clone(&mapped);
                let callback = move |result| sink.lock().unwrap().push(result);
                device.map_async(&second, MapMode::Read, 0, 4, Box::new(callback));
                let lost_map = Err(ContractError::DeviceLost { generation: now });
                assert_eq!(*mapped.lock().unwrap(), [lost_map]);
                let mut held = BufferHandle::__backend_new(1, 1, 1, 4, BufferUsage::MAP_READ);
                assert_eq!(device.unmap(&mut held).err(), expected);
                assert_eq!(device.mapped_range(&held, 0, 4).err(), expected);
                assert_eq!(device.mapped_range_mut(&mut held, 0, 4).err(), expected);
                // 出来事を受けない device なので、ロストの後も `Unsupported`。
                let events = device.take_memory_events().err();
                assert_eq!(events, Some(unsupported("take_memory_events")));
                // 解放を受け付けて消せていないバッファも、数えた量に残る。
                assert_held(&device, 12, 12);
                let token = SubmitToken::__backend_new(1, 1, 1);
                assert_eq!(device.poll(token), CompletionState::Lost);
            });
            assert_calls(&calls, &[]);

            // ロストの前の世代のハンドルも解放できる。
            let ((), calls) = fixture.source.simulation.during(|| device.free(second));
            let mut expected = vec![MARK];
            if by_release {
                expected.push(DELETE_61);
            }
            expected.push(Row::passes(DELETE_BUFFERS, "62"));
            assert_calls(&calls, &expected);
            assert_eq!(device.generation(), now);
        }
    }

    /// 公開の `copy_buffer_to_buffer`・`clear_buffer` と内側の `set_bind_group` が記録する命令はバッファの識別子を持つが、解放を遅らせず、解放した後の投入は `InvalidArgument` になる。このため、記録中の記録先があっても、解放はすぐに消してよい。
    #[test]
    fn a_release_does_not_wait_for_an_open_recording() {
        let fixture = Fixture::new(allocating(2));
        let device = fixture.open().unwrap();
        let first = device.allocate(4, PLAIN | BufferUsage::UPLOAD).unwrap();
        let second = device.allocate(4, PLAIN | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD);
        let second = second.unwrap();
        let (id, source) = (first.__backend_id(), second.__backend_id());
        let mut encoder = device.create_encoder();
        let copied = device.copy_buffer_to_buffer(&mut encoder, &second, 0, &first, 0, 4);
        assert_eq!(copied, Ok(()));
        let cleared = device.clear_buffer(&mut encoder, &first, 0, 4);
        assert_eq!(cleared, Ok(()));
        let ((), calls) = fixture.source.simulation.during(|| device.free(first));
        assert_calls(&calls, &[MARK, DELETE_61]);
        // 記録の列に載るのは、受け付けた命令だけ。
        let recorded = device.encoders.finish(&[encoder.__backend_id()]);
        let clear = Command::ClearBuffer {
            buffer: id,
            offset: 0,
            size: 4,
        };
        let copy = Command::CopyBuffer {
            src: source,
            src_offset: 0,
            dst: id,
            dst_offset: 0,
            size: 4,
        };
        assert_eq!(recorded, Ok(vec![vec![copy, clear]]));
    }

    #[test]
    fn known_errors_have_their_gl_names() {
        for (code, name) in [
            (0x0500, "GL_INVALID_ENUM"),
            (0x0501, "GL_INVALID_VALUE"),
            (0x0502, "GL_INVALID_OPERATION"),
            (0x0503, "GL_STACK_OVERFLOW"),
            (0x0504, "GL_STACK_UNDERFLOW"),
            (0x0505, "GL_OUT_OF_MEMORY"),
            (0x0506, "GL_INVALID_FRAMEBUFFER_OPERATION"),
            (0x0507, "GL_CONTEXT_LOST"),
            (0x0508, "0x0508"),
        ] {
            assert_eq!(error_name(code), name);
        }
    }
}
