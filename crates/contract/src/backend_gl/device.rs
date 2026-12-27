//! GL の device を開くときに作る物と、落とすときの片付け（TASK-2607・TASK-2608 のポインタ）。
//!
//! 開く処理も片付けも、context の順番を取っている間にだけ GL を呼ぶ。作った物は 1 回だけ消す。
//! 操作の口（メモリ・投入）は、どの操作にも `Unsupported` と答える。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::mem;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, __backend_next_encoder_id, Binding, CommandEncoder, CommandQueue,
    ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, HeldMemory, MemoryEvents, MemoryOps, MemoryReport,
    ResidencyPriority, ResidencySetHandle,
};

use super::adapter::{GlPart, LIMITS, NOT_SUPPORTED};
use super::clear::{self, Dialect};
use super::context::SharedContext;
use super::debug::Labels;
use super::encoder::OpenEncoders;
use super::gl::{Buffer, Current, Framebuffer, PixelAlignment, Program, VertexArray};

const BACKEND: BackendKind = BackendKind::Gl;

/// 0 で埋めたバッファの大きさ。
const ZERO_BUFFER_SIZE: usize = 256 * 1024;

const GL_NO_ERROR: u32 = 0;
const GL_OUT_OF_MEMORY: u32 = 0x0505;

/// 溜まったエラーを読む回数の上限。同じエラーを返し続けるドライバーでも止まる。
const ERROR_READ_LIMIT: u32 = 16;

/// device の世代の源。
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::DeviceUnavailable(reason.into())
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BACKEND,
    }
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

/// GL の device。
pub(super) struct GlDevice {
    objects: Objects,
    generation: u64,
    /// 記録中の表。記録先が device より長く残っても、破棄の後始末ができるように共有する。
    encoders: Arc<OpenEncoders>,
    ownership: DeviceOwnership,
    adapter_name: String,
    /// 名前を GL へ送るか。
    pub(super) labels: Labels,
    errors: ErrorRouter,
    /// 部品と、その context を生かす。
    part: Arc<GlPart>,
}

impl GlDevice {
    /// `part` の context に device の物を作る。失敗したときは、作った物を残さない。
    ///
    /// `srgb_clear` は、sRGB のテクスチャのクリアをシェーダーで行うときの言語の版。そのプログラムを作れなければ失敗する。
    /// `labels` は名前を GL へ送るかで、開く処理の GL の呼び出しは変わらない。
    /// 前に開いたときにメモリ不足を見た context では、何も作らずに `DeviceUnavailable` を返す。
    pub(super) fn open(
        part: Arc<GlPart>,
        adapter_name: String,
        srgb_clear: Option<Dialect>,
        labels: Labels,
        request: DeviceRequest,
    ) -> Result<Self, ContractError> {
        check_request(&request)?;
        let generation = NEXT_GENERATION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .map_err(|_| unavailable("device generation space is exhausted"))?;
        let gl = part.context.enter().map_err(unavailable)?;
        if part.context.is_out_of_memory() {
            return Err(unavailable("the GL context ran out of memory earlier"));
        }
        let objects = Objects::open(&gl, &part.context, srgb_clear).map_err(unavailable)?;
        drop(gl);
        Ok(Self {
            objects,
            generation,
            encoders: Arc::default(),
            ownership: request.ownership,
            adapter_name,
            labels,
            errors: ErrorRouter::new(),
            part,
        })
    }
}

impl Drop for GlDevice {
    fn drop(&mut self) {
        let objects = mem::take(&mut self.objects);
        // 順番も印も無しに GL は呼べない。得られなければ、物は context が終わるまで残る。
        if let Ok(gl) = self.part.context.enter() {
            objects.delete(&gl);
        }
    }
}

impl Capabilities for GlDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        NOT_SUPPORTED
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
            backend_name: "gl",
        }
    }

    fn errors(&self) -> &ErrorRouter {
        &self.errors
    }

    /// `allocate` が `Ok` を返さないので、作成と解放も下位の確保も 0。遅延解放の件数は `pending_release_count` と同じ `None`。
    ///
    /// 開くときに作る 0 で埋めたバッファは、呼び出し元のバッファではないので数えない。
    fn internal_counters(&self) -> InternalCounters {
        InternalCounters::new()
    }

    /// 呼び出し元のバッファが無いので、割り当てもブロックも空。
    fn allocator_report(&self) -> AllocatorReport {
        AllocatorReport::default()
    }
}

/// バッファを確保できないので、この device の `BufferHandle` は無い。
impl MemoryOps for GlDevice {
    fn allocate(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        Err(unsupported("allocate"))
    }

    fn allocate_transient(&self, _: u64, _: BufferUsage) -> Result<BufferHandle, ContractError> {
        Err(unsupported("allocate_transient"))
    }

    fn upload(&self, _: &BufferHandle, _: u64, _: &[u8]) -> Result<(), ContractError> {
        Err(unsupported("upload"))
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<Vec<u8>, ContractError> {
        Err(unsupported("download_blocking"))
    }

    fn download_async(
        &self,
        _: &BufferHandle,
        _: u64,
        _: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        callback(Err(unsupported("download_async")));
    }

    fn free(&self, _: BufferHandle) {}

    fn destroy(&self, _: BufferHandle) {}

    fn copy_buffer_to_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("copy_buffer_to_buffer"))
    }

    fn clear_buffer(
        &self,
        _: &mut CommandEncoder,
        _: &BufferHandle,
        _: u64,
        _: u64,
    ) -> Result<(), ContractError> {
        Err(unsupported("clear_buffer"))
    }

    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError> {
        Err(unsupported("create_residency_set"))
    }

    fn residency_set_add(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(unsupported("residency_set_add"))
    }

    fn residency_set_remove(
        &self,
        _: &ResidencySetHandle,
        _: &BufferHandle,
    ) -> Result<(), ContractError> {
        Err(unsupported("residency_set_remove"))
    }

    fn residency_set_commit(&self, _: &ResidencySetHandle) -> Result<(), ContractError> {
        Err(unsupported("residency_set_commit"))
    }

    fn release_residency_set(&self, _: ResidencySetHandle) {}

    fn set_residency_priority(
        &self,
        _: &BufferHandle,
        _: ResidencyPriority,
    ) -> Result<(), ContractError> {
        Err(unsupported("set_residency_priority"))
    }

    fn set_residency_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        Err(unsupported("set_residency_limit"))
    }

    /// バッファを確保しないので、量はどれも 0。heap の一覧は空。
    fn memory_report(&self) -> MemoryReport {
        MemoryReport::new(Vec::new(), HeldMemory::default(), LIMITS.max_buffer_bytes)
    }

    fn reset_peak_memory(&self) {}

    /// 上限を扱わない。
    fn set_memory_limit(&self, _: Option<u64>) -> Result<(), ContractError> {
        Err(unsupported("set_memory_limit"))
    }

    /// 手放しを扱わない。
    fn release_cached_memory(&self) -> Result<u64, ContractError> {
        Err(unsupported("release_cached_memory"))
    }

    /// 出来事を受けない。
    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError> {
        Err(unsupported("take_memory_events"))
    }
}

/// 投入できないので、この device の `SubmitToken` は無い。どの印にも `Lost` と答える。
impl CommandQueue for GlDevice {
    /// 記録先を作り、記録中の表に入れる。GL は呼ばない。
    fn create_encoder(&self) -> CommandEncoder {
        let closer: Arc<dyn __BackendSharedEncoderCloser> = self.encoders.clone();
        // 識別子が尽きたときの 0 は表に入れないので、その記録先には何も記録できない。
        let id = __backend_next_encoder_id().inspect(|id| self.encoders.begin(*id));
        CommandEncoder::__backend_new_shared(id.unwrap_or(0), closer)
    }

    fn submit(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit"))
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        Err(unsupported("submit_many"))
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
        Err(unsupported("submit_with_residency_sets"))
    }

    fn poll(&self, _: SubmitToken) -> CompletionState {
        CompletionState::Lost
    }

    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        callback(self.poll(token));
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        Err(unsupported("wait_blocking"))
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
        Err(unsupported("dispatch_ex"))
    }

    fn max_buffer_bytes(&self) -> u64 {
        LIMITS.max_buffer_bytes
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use fandhe_silicon_core::allocator_report::ResourceKind;
    use fandhe_silicon_core::device::NativeDeviceHandle;
    use fandhe_silicon_core::instance_flags::InstanceFlags;

    use super::super::checks::{Row, assert_calls};
    use super::super::context::MarkSource;
    use super::super::debug::DebugChoice;
    use super::super::encoder::Command;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::SAMPLE;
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
            let source = Arc::new(SimulatedMarks {
                simulation,
                values: SAMPLE.gl,
            });
            let context = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: context.with_limit(Duration::from_millis(20)),
            });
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
                request,
            )
        }

        fn open(&self) -> Result<GlDevice, ContractError> {
            self.open_with(Profile::ComputeOnly, DeviceOwnership::ProductIndependent)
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
        let second = fixture.open().unwrap();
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
        let other = fixture.open().unwrap();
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
            assert!(device.submit(second, &[]).is_err());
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
    fn every_operation_is_unsupported_and_calls_no_gl_function() {
        let fixture = Fixture::new(named(1).answering(GET_ERROR, &[0]));
        let device = fixture.open().unwrap();
        let ((), calls) = fixture
            .source
            .simulation
            .during(|| check_operations(&device));
        assert_calls(&calls, &[]);
    }

    /// どの操作も `Unsupported` を返し、callback はその場で 1 回だけ呼ばれることを見る。
    fn check_operations(device: &GlDevice) {
        let buffer = || BufferHandle::__backend_new(1, 1, 1, 4, BufferUsage::DOWNLOAD);
        let token = SubmitToken::__backend_new(1, 1, 1);
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let set = || ResidencySetHandle::__backend_new(1, 1, 1);
        let priority = ResidencyPriority::new(0.5).unwrap();
        let (memory, queue) = (device.memory(), device.queue());
        let mut encoder = queue.create_encoder();
        assert_ne!(encoder.__backend_id(), 0);

        let results = [
            (memory.allocate(4, BufferUsage::UPLOAD).err(), "allocate"),
            (
                memory.allocate_transient(4, BufferUsage::UPLOAD).err(),
                "allocate_transient",
            ),
            (memory.upload(&buffer(), 0, &[0]).err(), "upload"),
            (
                memory
                    .copy_buffer_to_buffer(&mut encoder, &buffer(), 0, &buffer(), 0, 4)
                    .err(),
                "copy_buffer_to_buffer",
            ),
            (
                memory.clear_buffer(&mut encoder, &buffer(), 0, 4).err(),
                "clear_buffer",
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
            (queue.submit(encoder, &[]).err(), "submit"),
            (queue.submit_many(vec![], &[], &[]).err(), "submit_many"),
            (
                queue
                    .submit_with_residency_sets(vec![], &[], &[], &[])
                    .err(),
                "submit_many",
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
            #[cfg(feature = "native-blocking-wait")]
            (queue.wait_blocking(token, None).err(), "wait_blocking"),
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

        // 上の操作のどれも数えられていない。
        let counters = device.internal_counters();
        let core = counters.core(ResourceKind::Buffer);
        assert_eq!((core.created(), core.released()), (0, 0));
        assert_eq!(core.pending_release(), memory.pending_release_count());
        let backend = counters.backend(ResourceKind::Buffer);
        assert_eq!(
            (backend.lower_allocations(), backend.lower_releases()),
            (0, 0)
        );
        assert_eq!(backend.held_bytes(), 0);
        assert_eq!(counters.naming_failures(), 0);
        let report = device.allocator_report();
        assert!(report.allocations().is_empty() && report.blocks().is_empty());
        memory.reset_peak_memory();
        let report = memory.memory_report();
        assert!(report.heaps().is_empty());
        assert_eq!(report.held(), HeldMemory::default());
        assert_eq!(report.max_buffer_bytes(), 0);

        let key = fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
        assert_eq!(device.query(key), CapabilityLevel::Unsupported);
        assert_eq!(device.query_ex(key), NOT_SUPPORTED);
        assert_eq!(*device.limits(), LIMITS);
        assert!(device.compute().is_none());
        assert!(device.textures().is_none());
        assert!(device.query_sets().is_none());
    }
}
