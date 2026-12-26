//! GL の device を開くときに作る物と、落とすときの片付け（TASK-2607 のポインタ）。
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
    __backend_next_encoder_id, Binding, CommandEncoder, CommandQueue, ConstantBinding,
    ImportedSemaphoreHandle, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, MemoryOps, ResidencyPriority, ResidencySetHandle,
};

use super::adapter::{GlPart, LIMITS, NOT_SUPPORTED};
use super::context::SharedContext;
use super::gl::{Buffer, Current, Framebuffer, PixelAlignment, VertexArray};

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

/// device が持つ GL の物。`None` は、作っていないか、もう消したことを表す。
///
/// 消すのは `delete` だけ。落としただけでは消えず、context が終わるまで残る。
#[derive(Default)]
struct Objects {
    vertex_array: Option<VertexArray>,
    zero_buffer: Option<Buffer>,
    draw_framebuffer: Option<Framebuffer>,
    copy_framebuffer: Option<Framebuffer>,
}

impl Objects {
    /// 全部を作る。失敗したら、作った物を消して理由を返す。
    ///
    /// 名前を作れないか、最後に読むエラーにメモリ不足があれば、`context` にも控える。
    fn open(gl: &Current<'_>, context: &SharedContext) -> Result<Self, String> {
        let mut objects = Self::default();
        let missing = objects.create(gl).err();
        // 確保の失敗は、ここで読むまで分からない。
        let errors = read_errors(gl);
        if missing.is_none() && errors.is_empty() {
            return Ok(objects);
        }
        if missing.is_some() || errors.contains(&GL_OUT_OF_MEMORY) {
            context.set_out_of_memory();
        }
        objects.delete(gl);
        let errors: Vec<String> = errors.iter().map(|code| format!("{code:#06X}")).collect();
        let errors = errors.join(", ");
        Err(match missing {
            Some(object) => {
                format!("out of memory: the {object} was not created (GL errors: [{errors}])")
            }
            None => format!("GL errors while opening the device: [{errors}]"),
        })
    }

    /// 順に作り、作った物を `self` に入れる。作れなければ、そこで止めて物の名前を返す。
    fn create(&mut self, gl: &Current<'_>) -> Result<(), &'static str> {
        gl.set_pixel_alignment(PixelAlignment::Unpack, 1);
        gl.set_pixel_alignment(PixelAlignment::Pack, 1);

        let vertex_array = gl.create_vertex_array().ok_or("vertex array object")?;
        gl.bind_vertex_array(self.vertex_array.insert(vertex_array));

        let zero_buffer = gl.create_buffer().ok_or("zero buffer")?;
        let zeros = vec![0; ZERO_BUFFER_SIZE];
        gl.fill_buffer(self.zero_buffer.insert(zero_buffer), &zeros);

        self.draw_framebuffer = Some(gl.create_framebuffer().ok_or("draw framebuffer")?);
        self.copy_framebuffer = Some(gl.create_framebuffer().ok_or("copy framebuffer")?);
        Ok(())
    }

    /// 持っている物を、作ったのと逆の順に消す。
    fn delete(self, gl: &Current<'_>) {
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
    ownership: DeviceOwnership,
    adapter_name: String,
    errors: ErrorRouter,
    /// 部品と、その context を生かす。
    part: Arc<GlPart>,
}

impl GlDevice {
    /// `part` の context に device の物を作る。失敗したときは、作った物を残さない。
    ///
    /// 前に開いたときにメモリ不足を見た context では、何も作らずに `DeviceUnavailable` を返す。
    pub(super) fn open(
        part: Arc<GlPart>,
        adapter_name: String,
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
        let objects = Objects::open(&gl, &part.context).map_err(unavailable)?;
        drop(gl);
        Ok(Self {
            objects,
            generation,
            ownership: request.ownership,
            adapter_name,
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
}

/// 投入できないので、この device の `SubmitToken` は無い。どの印にも `Lost` と答える。
impl CommandQueue for GlDevice {
    fn create_encoder(&self) -> CommandEncoder {
        CommandEncoder::__backend_new(__backend_next_encoder_id().unwrap_or(0), None)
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

    use super::super::checks::{Row, assert_calls};
    use super::super::context::MarkSource;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::SAMPLE;
    use super::*;

    const MAKE_CURRENT: Call = Call::Egl(EglCall::MakeCurrent);
    const GEN_VERTEX_ARRAYS: Call = Call::Gl(GlCall::GenVertexArrays);
    const GEN_BUFFERS: Call = Call::Gl(GlCall::GenBuffers);
    const GEN_FRAMEBUFFERS: Call = Call::Gl(GlCall::GenFramebuffers);
    const GET_ERROR: Call = Call::Gl(GlCall::GetError);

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

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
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
            Self { source, part }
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
            GlDevice::open(Arc::clone(&self.part), "name".to_owned(), request)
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

        let key = fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
        assert_eq!(device.query(key), CapabilityLevel::Unsupported);
        assert_eq!(device.query_ex(key), NOT_SUPPORTED);
        assert_eq!(*device.limits(), LIMITS);
        assert!(device.compute().is_none());
        assert!(device.textures().is_none());
        assert!(device.query_sets().is_none());
    }
}
