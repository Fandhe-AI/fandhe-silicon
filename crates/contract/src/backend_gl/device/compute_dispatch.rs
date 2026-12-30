//! GL の device の、直接の dispatch の記録と実行（TASK-2665）。
//!
//! 記録を呼ぶのは試験だけで、公開の `dispatch_ex` は断ったまま。実行は投入の中で、順番を持って行う。
//! 範囲は `check_storage_ranges` を通ったものだけを命令に持つ。dispatch と後ろの barrier は、まとめて記録する。

#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code records a GL dispatch yet")
)]

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, ConstantBinding, DispatchOptions, PipelineHandle, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{UsageRole, validate_usage_for_role};

use super::super::encoder::{Command, Used};
use super::super::gl::Current;
use super::super::transition::declared_buffer_uses;
use super::compute_pipelines::ComputePipeline;
use super::compute_ranges::{CheckedRange, check_storage_ranges};
use super::transfers::check_operand;
use super::*;

/// 記録の失敗に載せる操作の名前。
const RECORD_OP: &str = "dispatch_ex";

/// 実行しなかったときに `run` が返し、投入の失敗に載る名前。
const RUN_OP: &str = "dispatch";

impl GlDevice {
    /// `encoder` の記録に、`dims` の数の workgroup の dispatch と、束縛したバッファの barrier を足す。
    ///
    /// - 戻り値: `Err` のときと、`dims` に 0 があるときの `Ok` は、記録を変えない。
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments are those of the contract dispatch operation"
    )]
    pub(super) fn record_compute_dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        constants: &[ConstantBinding<'_>],
        dims: [u32; 3],
        threads: [u32; 3],
        memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        let invalid = |msg: String| ContractError::InvalidArgument(msg);
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        let pipeline_id = pipeline.__backend_id();
        let pipeline = self.compute_pipeline(pipeline)?;
        if threads != pipeline.workgroup_size {
            return Err(invalid(
                "threads_per_threadgroup does not match the workgroup size of the WGSL source"
                    .to_owned(),
            ));
        }
        if !memory.is_empty() {
            return Err(invalid(
                "threadgroup memory is not accepted by a WGSL pipeline".to_owned(),
            ));
        }
        if !constants.is_empty() {
            return Err(unsupported(RECORD_OP));
        }
        check_slots(&pipeline.slots, bindings)?;

        // （slot、バッファの識別子、長さ、offset）と、同じ順の barrier の先の用途。
        let mut bound = Vec::with_capacity(bindings.len());
        let mut uses = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let operand = self.operand(&self.lock_buffers(), binding.buffer);
            let entry = check_operand(operand)?;
            validate_usage_for_role(entry.usage, UsageRole::StorageBinding)?;
            self.require_gl_buffer(binding.buffer, RECORD_OP)?;
            if binding.offset > entry.byte_len {
                return Err(invalid(format!(
                    "binding slot {} offset exceeds the buffer length",
                    binding.slot
                )));
            }
            bound.push((binding.slot, entry.id, entry.byte_len, binding.offset));
            uses.push((entry.id, declared_buffer_uses(entry.usage)));
        }
        let ranges = check_storage_ranges(&pipeline.buffers, &bound)?;
        // `timestamp_writes` のある指定は受けない。
        if options.timestamp_writes.is_some() {
            return Err(unsupported(RECORD_OP));
        }
        if dims.contains(&0) {
            return Ok(());
        }

        let mut commands: Vec<Command> = uses
            .iter()
            .map(|&(id, _)| Command::Use(Used::Buffer(id)))
            .collect();
        commands.push(Command::Dispatch {
            pipeline: pipeline_id,
            ranges,
            groups: dims,
        });
        // barrier は、束縛の全部に足す。
        commands.extend(
            uses.into_iter()
                .map(|(buffer, to)| Command::BufferBarrier { buffer, to }),
        );
        self.encoders.record_all(encoder.__backend_id(), commands)?;
        encoder.__backend_record();
        Ok(())
    }

    /// `Dispatch` の実行。`Err` は、dispatch を呼ばなかったときの操作の名前。
    ///
    /// 戻った後も、storage の番号の束縛は残る。
    #[allow(unsafe_code)]
    pub(super) fn run_dispatch(
        &self,
        gl: &Current<'_>,
        pipeline: u64,
        ranges: &[CheckedRange],
        groups: [u32; 3],
    ) -> Result<(), &'static str> {
        // 同じ投入の前の命令でロストしていれば、呼ばない。
        self.check_not_lost().map_err(|_| RUN_OP)?;
        // 記録の後に解放したパイプラインは走らせない。
        let pipeline = self.compute_pipeline_by_id(pipeline).ok_or(RUN_OP)?;
        // プログラムとバッファの名前は、この context の中だけで意味を持つ。違う印では GL を呼ばない。
        if gl.context_id() != pipeline.context {
            return Err(RUN_OP);
        }
        // 前から溜まっていたエラーを、下の読みから分ける。
        self.keep_earlier_errors(RUN_OP, gl).map_err(|_| RUN_OP)?;
        self.with_program(RUN_OP, gl, pipeline.program, |program| {
            gl.use_program(Some(program));
        })
        .map_err(|_| RUN_OP)?;
        let bound = self.bind_ranges(gl, &pipeline, ranges);
        let errors = read_errors(gl);
        let dispatched = if bound.is_ok() && errors.is_empty() {
            // SAFETY: `dispatch_compute` の条件を、順に次が満たす。`gl` は、上で `context_id` を照らした、
            // パイプラインを作った context の印。印が在る間は、この context の順番を持つ。
            // 1. 範囲の内だけの読み書き: プログラムは `create_compute_pipeline` が WGSL の変換の出力から作ったもの
            //    だけで、変換は実行時の添字を長さの uniform と比べる検査をいつも入れる。固定の位置は block の最小の
            //    大きさに収まる（範囲がそれ以上なのは 3）。
            // 2. ほかの資源を使わない: 変換は storage 以外のモジュールの資源を断り、出す宣言は storage block と
            //    長さの uniform だけ。
            // 3. 番号ごとの束縛: `bind_ranges` は、束縛の前に表の錠の中で、`ranges` が `pipeline.buffers` と 1 対 1 で、
            //    どれも block の最小の大きさ以上、終わりが今のバッファの長さ以下、バッファが表にあることを照らし、
            //    `Ok` なら全部を番号に束縛した。順番を持つ間、そのバッファは GL から消されない。番号は、GLES では
            //    ソースに書き、デスクトップでは `set_block_numbers` が block の名前で引いて設定した。GL が番号を
            //    返さない名前の block は、プログラムが使わないものとする。
            // 4. 長さの uniform: `bind_ranges` が、位置のある全部に `length` を入れた。`CheckedRange` を作るのは
            //    `check_storage_ranges` だけで、`length` は束縛した範囲のバイト数と同じ。
            // 5. 対応付け: この crate の `glMapBufferRange` は、同じ順番の中で外してから戻る。
            // 6. エラーが無い: `use_program` の前に溜まっていた分を読み切り、束縛と uniform の後に読んで 0 件。
            unsafe { gl.dispatch_compute(groups) }.map_err(|MissingFunction| RUN_OP)
        } else {
            // 読んだエラーは捨てない。続けられないものはロストにし、ほかは投入の失敗に載せる。
            if is_fatal(&errors) {
                let _ = self.allocation_failure(RUN_OP, &errors);
            } else {
                self.part.context.keep_errors(&errors);
            }
            Err(RUN_OP)
        };
        gl.use_program(None);
        dispatched
    }

    /// `ranges` を `pipeline` の宣言と今のバッファに照らし、全部が通れば番号に束縛して長さの uniform を入れる。
    /// GL のエラーは読まない。
    ///
    /// `Err` は照らしに外れたときで、1 つも束縛しない。
    fn bind_ranges(
        &self,
        gl: &Current<'_>,
        pipeline: &ComputePipeline,
        ranges: &[CheckedRange],
    ) -> Result<(), ()> {
        // `pipeline.buffers` の `@binding` は重ならないので、数が同じで全部が見つかれば 1 対 1。
        if ranges.len() != pipeline.buffers.len() {
            return Err(());
        }
        // 照らしから束縛の終わりまで、表の錠を放さない。
        let buffers = self.lock_buffers();
        let planned = pipeline
            .buffers
            .iter()
            .map(|declared| {
                let binding = declared.binding;
                let range = ranges.iter().find(|range| range.binding() == binding);
                let range = range.ok_or(())?;
                if range.size() < declared.min_size {
                    return Err(());
                }
                let buffer = buffers.find(range.buffer()).ok_or(())?;
                let end = range.offset().checked_add(range.size()).ok_or(())?;
                if end > buffer.byte_len {
                    return Err(());
                }
                let mut numbers = pipeline.numbers.iter();
                let (_, number) = *numbers.find(|(b, _)| *b == binding).ok_or(())?;
                let mut locations = pipeline.length_locations.iter();
                let (_, location) = *locations.find(|(b, _)| *b == binding).ok_or(())?;
                let name = buffer.name.as_ref().ok_or(())?;
                let offset = isize::try_from(range.offset()).map_err(|_| ())?;
                let size = isize::try_from(range.size()).map_err(|_| ())?;
                Ok((number, name, offset, size, location, range.length()))
            })
            .collect::<Result<Vec<_>, ()>>()?;
        for (number, name, offset, size, location, length) in planned {
            gl.bind_storage_range(number, name, offset, size);
            if let Some(location) = location {
                gl.set_uniform_u32(location, length);
            }
        }
        Ok(())
    }
}

/// slot の重なり、`slots` に無い slot、`slots` の欠けを `InvalidArgument` にする。
fn check_slots(slots: &[u32], bindings: &[Binding<'_>]) -> Result<(), ContractError> {
    let invalid = |msg: String| Err(ContractError::InvalidArgument(msg));
    let mut given = BTreeSet::new();
    for binding in bindings {
        let slot = binding.slot;
        if !given.insert(slot) {
            return invalid(format!("duplicate slot in dispatch: {slot}"));
        }
        if !slots.contains(&slot) {
            return invalid(format!("slot {slot} is not in the binding layout"));
        }
    }
    if let Some(slot) = slots.iter().find(|slot| !given.contains(slot)) {
        return invalid(format!("slot {slot} of the binding layout is not provided"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::execution::{BindingLayout, DispatchTimestampWrites, PipelineInput};
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::limit_value::{
        LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    };
    use fandhe_silicon_core::memory::{MapMode, MemoryOps};
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
    use fandhe_silicon_core::value_key::ValueKey;

    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::compute_pipelines::ComputeRequest;
    use super::super::compute_shaders::TranslatedBuffer;
    use super::*;

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GET_SYNC: Call = Call::Gl(GlCall::GetSynciv);
    const SIGNALED: u64 = 0x9119;
    const PENDING: u64 = 0x9118;
    const INVALID_VALUE: u64 = 0x0501;
    const OUT_OF_MEMORY: u64 = 0x0505;

    /// binding 2（番号 0、最小 4 バイト）と binding 7（番号 1、最小 16 バイト）を使う。slot 9 は使わない。
    const SOURCE: &str = "@group(0) @binding(2) var<storage, read_write> a: array<u32>;
@group(0) @binding(7) var<storage, read_write> b: array<u32, 4>;
@compute @workgroup_size(2, 3, 4) fn main() { a[0] = b[0]; }";
    const THREADS: [u32; 3] = [2, 3, 4];

    /// 計算に対応し、計算の上限に答える能力。
    struct Caps;

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn query_value(&self, _: ValueKey) -> LimitValueQuery {
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        device: GlDevice,
        pipeline: PipelineHandle,
    }

    impl Fixture {
        fn new() -> Self {
            Self::with(Simulation::new(), &[SIGNALED; 32])
        }

        /// GLES 3.1 の device に、バッファの名前 61 からと、パイプライン 1 つを用意する。
        fn with(simulation: Simulation, syncs: &[u64]) -> Self {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(
                    Call::Gl(GlCall::GenBuffers),
                    &[22, 61, 62, 63, 64, 65, 66, 67, 68],
                )
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(Call::Gl(GlCall::CreateShader), &[71])
                .answering(Call::Gl(GlCall::GetShaderiv), &[1])
                .answering(Call::Gl(GlCall::CreateProgram), &[53])
                .answering(Call::Gl(GlCall::GetProgramiv), &[1])
                .answering(Call::Gl(GlCall::GetUniformLocation), &[4, 6])
                .answering(
                    Call::Gl(GlCall::FenceSync),
                    &[81, 82, 83, 84, 85, 86, 87, 88],
                )
                .answering(GET_SYNC, syncs)
                .answering(Call::Gl(GlCall::MapBufferRange), &[1])
                .answering(Call::Gl(GlCall::UnmapBuffer), &[1])
                .answering(Call::Gl(GlCall::ClientWaitSync), &[0x911C; 32])
                .answering(Call::Gl(GlCall::GenQueries), &[91, 92])
                .answering(GET_ERROR, &[0; 512]);
            let values = GlValues {
                version: Some("OpenGL ES 3.1"),
                ..SAMPLE.gl
            };
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(Duration::from_millis(20))));
            let device = open(part);
            let layout = BindingLayout::new(vec![7, 2, 9]);
            let pipeline = device
                .create_compute_pipeline(ComputeRequest {
                    input: PipelineInput::Wgsl {
                        source: SOURCE,
                        entry_point: "main",
                    },
                    layout: &layout,
                    constants: &[],
                    shading_language: 310,
                    capabilities: &Caps,
                })
                .unwrap();
            Self {
                source,
                device,
                pipeline,
            }
        }

        /// 長さ 512・512・16 の storage のバッファ（名前は 61・62・63）。
        fn buffers(&self) -> [BufferHandle; 3] {
            [512, 512, 16].map(|len| self.device.allocate(len, BufferUsage::STORAGE).unwrap())
        }

        fn record(
            &self,
            encoder: &mut CommandEncoder,
            buffers: &[BufferHandle; 3],
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            let [a, b, unused] = buffers;
            let bindings = [
                Binding::new(2, a, 256),
                Binding::new(7, b, 0),
                Binding::new(9, unused, 0),
            ];
            self.record_bindings(encoder, &bindings, dims)
        }

        fn record_bindings(
            &self,
            encoder: &mut CommandEncoder,
            bindings: &[Binding<'_>],
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            self.device.record_compute_dispatch(
                encoder,
                &self.pipeline,
                bindings,
                &[],
                dims,
                THREADS,
                &[],
                &DispatchOptions::new(),
            )
        }

        /// 1 つの dispatch を積んだ記録先。
        fn dispatched(&self, buffers: &[BufferHandle; 3]) -> CommandEncoder {
            let mut encoder = self.device.create_encoder();
            self.record(&mut encoder, buffers, [5, 6, 7]).unwrap();
            encoder
        }

        /// 投入し、GL の呼び出しのうち順番の取得とエラーの読みを除いたものを返す。
        fn submit(
            &self,
            encoder: CommandEncoder,
        ) -> (Result<SubmitToken, ContractError>, Vec<String>) {
            let (result, logged) = self
                .source
                .simulation
                .during(|| self.device.submit_recorded(vec![encoder], &[], &[]));
            (result, calls(&logged))
        }

        /// 次の `call` の直後の `glGetError` に `code` を返させる。
        fn fail_at(&self, call: GlCall, code: u64) {
            let source = Arc::clone(&self.source);
            self.source.simulation.before_next(Call::Gl(call), move || {
                source.simulation.answer_next(GET_ERROR, code);
            });
        }

        fn failure(&self, token: SubmitToken) -> Option<String> {
            self.device.lock_submissions().failure(token.sequence)
        }

        /// 記録を終えて、命令の列を返す。
        fn recorded(&self, encoder: &CommandEncoder) -> Vec<Command> {
            let mut commands = self
                .device
                .encoders
                .finish(&[encoder.__backend_id()])
                .unwrap();
            commands.remove(0)
        }
    }

    /// 束縛を固定し、ほかの引数を変えて記録を試す。
    struct Recorded<'a> {
        fixture: &'a Fixture,
        bindings: [Binding<'a>; 3],
    }

    impl Recorded<'_> {
        fn with(
            &self,
            encoder: &mut CommandEncoder,
            pipeline: &PipelineHandle,
            constants: &[ConstantBinding<'_>],
            threads: [u32; 3],
            memory: &[ThreadgroupMemory],
            options: &DispatchOptions<'_>,
        ) -> Result<(), ContractError> {
            self.fixture.device.record_compute_dispatch(
                encoder,
                pipeline,
                &self.bindings,
                constants,
                [1; 3],
                threads,
                memory,
                options,
            )
        }
    }

    fn open(part: Arc<GlPart>) -> GlDevice {
        let request = DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
        let context = ContextVersion::Es((3, 1));
        GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
    }

    fn calls(logged: &[Logged]) -> Vec<String> {
        logged
            .iter()
            .filter(|entry| {
                !matches!(entry.call, Call::Egl(EglCall::MakeCurrent)) && entry.call != GET_ERROR
            })
            .map(|entry| format!("{} {}", entry.call.function(), entry.args))
            .collect()
    }

    fn position(calls: &[String], prefix: &str) -> Vec<usize> {
        calls
            .iter()
            .enumerate()
            .filter(|(_, call)| call.starts_with(prefix))
            .map(|(index, _)| index)
            .collect()
    }

    const BOUND: [&str; 6] = [
        "glUseProgram 53",
        "glBindBufferRange 0x90D2 0 61 256 256",
        "glUniform1ui 4 256",
        "glBindBufferRange 0x90D2 1 62 0 512",
        "glUniform1ui 6 512",
        "glDispatchCompute 5 6 7",
    ];

    // GL-226
    #[test]
    fn a_dispatch_binds_dispatches_and_places_a_barrier_in_order() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let encoder = fixture.dispatched(&buffers);
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| fixture.device.submit_recorded(vec![encoder], &[], &[]));
        let token = result.unwrap();
        let all: Vec<String> = logged
            .iter()
            .filter(|entry| !matches!(entry.call, Call::Egl(EglCall::MakeCurrent)))
            .map(|entry| format!("{} {}", entry.call.function(), entry.args))
            .collect();
        // 束縛の前と後にエラーを読み、間に dispatch までほかの呼び出しを挟まない。
        let mut expected = vec!["glBindVertexArray 11", "glGetError ", BOUND[0]];
        expected.extend_from_slice(&BOUND[1..5]);
        expected.extend(["glGetError ", BOUND[5], "glUseProgram 0"]);
        assert_eq!(all[..expected.len()], expected);
        // 使わない slot 9 は束縛せず、barrier は束縛した全部に置く。
        assert_eq!(position(&all, "glMemoryBarrier 0x2280").len(), 3, "{all:?}");
        let dispatch = position(&all, "glDispatchCompute")[0];
        let fence = position(&all, "glFenceSync")[0];
        assert!(
            position(&all, "glMemoryBarrier")
                .iter()
                .all(|&barrier| dispatch < barrier && barrier < fence)
        );
        assert_eq!(fixture.failure(token), None);
    }

    #[test]
    fn a_dispatch_records_the_uses_then_the_dispatch_then_the_barriers() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let encoder = fixture.dispatched(&buffers);
        let commands = fixture.recorded(&encoder);
        let ids = buffers.each_ref().map(BufferHandle::__backend_id);
        let to = declared_buffer_uses(BufferUsage::STORAGE);
        let kinds: Vec<String> = commands
            .iter()
            .map(|command| match command {
                Command::Use(Used::Buffer(id)) => format!("use {id}"),
                Command::Dispatch { ranges, groups, .. } => {
                    let ranges: Vec<_> = ranges
                        .iter()
                        .map(|r| (r.binding(), r.offset(), r.size(), r.length()))
                        .collect();
                    format!("dispatch {groups:?} {ranges:?}")
                }
                Command::BufferBarrier { buffer, to: used } => {
                    assert_eq!(*used, to);
                    format!("barrier {buffer}")
                }
                other => format!("{other:?}"),
            })
            .collect();
        let mut expected: Vec<String> = ids.iter().map(|id| format!("use {id}")).collect();
        // 512 バイトのバッファを、offset 256 と 0 で束縛している。
        expected.push("dispatch [5, 6, 7] [(2, 256, 256, 256), (7, 0, 512, 512)]".to_owned());
        expected.extend(ids.iter().map(|id| format!("barrier {id}")));
        assert_eq!(kinds, expected);
    }

    #[test]
    fn a_small_or_misaligned_range_records_nothing() {
        let fixture = Fixture::new();
        let [a, b, unused] = fixture.buffers();
        let short = fixture.device.allocate(12, BufferUsage::STORAGE).unwrap();
        for (first, second) in [
            // 整列の合わない位置と、残りが無い位置と、最小の大きさに満たない範囲。
            (Binding::new(2, &a, 4), Binding::new(7, &b, 0)),
            (Binding::new(2, &a, 512), Binding::new(7, &b, 0)),
            (Binding::new(2, &a, 0), Binding::new(7, &short, 0)),
        ] {
            let mut encoder = fixture.device.create_encoder();
            let bindings = [first, second, Binding::new(9, &unused, 0)];
            let (result, logged) = fixture
                .source
                .simulation
                .during(|| fixture.record_bindings(&mut encoder, &bindings, [1; 3]));
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_eq!(logged, []);
            assert_eq!(fixture.recorded(&encoder), []);
        }
    }

    // GL-226
    #[test]
    fn a_zero_dimension_is_checked_and_records_nothing() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        for dims in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
            let mut encoder = fixture.device.create_encoder();
            let (result, logged) = fixture
                .source
                .simulation
                .during(|| fixture.record(&mut encoder, &buffers, dims));
            assert_eq!((result, logged), (Ok(()), vec![]));
            assert_eq!(fixture.recorded(&encoder), []);
        }
        // 次元が 0 でも、束縛の欠けは断る。
        let mut encoder = fixture.device.create_encoder();
        let bindings = [Binding::new(2, &buffers[0], 0)];
        assert!(matches!(
            fixture.record_bindings(&mut encoder, &bindings, [0; 3]),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn each_record_check_refuses_without_a_command() {
        let fixture = Fixture::new();
        let other = Fixture::new();
        let buffers = fixture.buffers();
        let theirs = other.buffers();
        let [a, b, c] = &buffers;
        let upload = fixture.device.allocate(512, BufferUsage::UPLOAD).unwrap();
        let cpu_only = BufferUsage::STORAGE | BufferUsage::MAP_WRITE;
        let cpu_only = fixture.device.allocate(512, cpu_only).unwrap();
        let released = fixture.device.allocate(512, BufferUsage::STORAGE).unwrap();
        fixture.device.release(&released);
        let good = || {
            [
                Binding::new(2, a, 0),
                Binding::new(7, b, 0),
                Binding::new(9, c, 0),
            ]
        };
        let with_first = |first| {
            let [_, second, third] = good();
            vec![first, second, third]
        };
        let invalid = |error: &ContractError| matches!(error, ContractError::InvalidArgument(_));
        let unsupported =
            |error: &ContractError| matches!(error, ContractError::Unsupported { .. });
        let mismatch = |error: &ContractError| *error == ContractError::DeviceMismatch;
        type Expect<'e> = &'e dyn Fn(&ContractError) -> bool;
        let cases: Vec<(Vec<Binding<'_>>, Expect<'_>)> = vec![
            (vec![], &invalid),
            (with_first(Binding::new(7, a, 0)), &invalid),
            (with_first(Binding::new(3, a, 0)), &invalid),
            (with_first(Binding::new(2, &theirs[0], 0)), &mismatch),
            (with_first(Binding::new(2, &released, 0)), &invalid),
            (with_first(Binding::new(2, &upload, 0)), &invalid),
            (with_first(Binding::new(2, &cpu_only, 0)), &unsupported),
            (with_first(Binding::new(2, a, 513)), &invalid),
        ];
        let mut encoder = fixture.device.create_encoder();
        for (index, (bindings, expected)) in cases.iter().enumerate() {
            let error = fixture
                .record_bindings(&mut encoder, bindings, [1; 3])
                .unwrap_err();
            assert!(expected(&error), "{index}: {error:?}");
        }
        // 使わない slot の束縛も、バッファを照らす。
        let [first, second, _] = good();
        let bindings = [first, second, Binding::new(9, &upload, 0)];
        let error = fixture
            .record_bindings(&mut encoder, &bindings, [1; 3])
            .unwrap_err();
        assert!(invalid(&error), "{error:?}");

        let record = Recorded {
            fixture: &fixture,
            bindings: good(),
        };
        let none = DispatchOptions::new();
        let error = record.with(&mut encoder, &other.pipeline, &[], THREADS, &[], &none);
        assert_eq!(error, Err(ContractError::DeviceMismatch));
        let error = record.with(&mut encoder, &fixture.pipeline, &[], [2, 3, 5], &[], &none);
        assert!(invalid(&error.unwrap_err()));
        let memory = [ThreadgroupMemory::new(0, 16)];
        let error = record.with(
            &mut encoder,
            &fixture.pipeline,
            &[],
            THREADS,
            &memory,
            &none,
        );
        assert!(invalid(&error.unwrap_err()));
        let constants = [ConstantBinding::new(1, &[0; 4])];
        let error = record.with(
            &mut encoder,
            &fixture.pipeline,
            &constants,
            THREADS,
            &[],
            &none,
        );
        assert!(unsupported(&error.unwrap_err()));
        let set = QuerySetDescriptor::new(QueryType::Occlusion, 1);
        let set = fixture.device.create_query_set(&set).unwrap();
        let mut options = DispatchOptions::new();
        options.timestamp_writes = Some(DispatchTimestampWrites::new(&set));
        let error = record.with(&mut encoder, &fixture.pipeline, &[], THREADS, &[], &options);
        assert!(unsupported(&error.unwrap_err()));
        assert_eq!(fixture.recorded(&encoder), []);
    }

    #[test]
    fn a_barrier_comes_before_the_next_dispatch_copy_and_readback() {
        let fixture = Fixture::new();
        let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD | BufferUsage::MAP_READ;
        let a = fixture.device.allocate(512, usage).unwrap();
        let [b, unused] = [
            BufferUsage::STORAGE,
            BufferUsage::STORAGE | BufferUsage::UPLOAD,
        ]
        .map(|usage| fixture.device.allocate(512, usage).unwrap());
        let buffers = [a, b, unused];
        let mut encoder = fixture.dispatched(&buffers);
        fixture.record(&mut encoder, &buffers, [1; 3]).unwrap();
        let [a, _, dst] = &buffers;
        fixture
            .device
            .record_copy(&mut encoder, (a, 0), (dst, 0), 16)
            .unwrap();
        let (result, calls) = fixture.submit(encoder);
        result.unwrap();
        let dispatches = position(&calls, "glDispatchCompute");
        let copy = position(&calls, "glCopyBufferSubData")[0];
        let barriers = position(&calls, "glMemoryBarrier");
        let between = |from: usize, to: usize| barriers.iter().any(|&b| from < b && b < to);
        assert!(between(dispatches[0], dispatches[1]), "{calls:?}");
        assert!(between(dispatches[1], copy), "{calls:?}");
        // 読み戻しは後の投入で、前の投入の barrier の後になる。
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| fixture.device.read_back(a, |bytes| bytes.len()));
        assert_eq!(result, Ok(512));
        let read = self::calls(&logged);
        assert_eq!(position(&read, "glMapBufferRange").len(), 1, "{read:?}");
    }

    #[test]
    fn a_failed_binding_or_length_stops_the_dispatch_and_fails_the_submission() {
        for call in [
            GlCall::UseProgram,
            GlCall::BindBufferRange,
            GlCall::Uniform1ui,
        ] {
            let fixture = Fixture::new();
            let buffers = fixture.buffers();
            let encoder = fixture.dispatched(&buffers);
            fixture.fail_at(call, INVALID_VALUE);
            let (result, calls) = fixture.submit(encoder);
            let token = result.unwrap();
            assert_eq!(position(&calls, "glDispatchCompute"), [], "{call:?}");
            // プログラムは外し、barrier は残る。
            assert_eq!(position(&calls, "glUseProgram 0").len(), 1, "{call:?}");
            assert_eq!(position(&calls, "glMemoryBarrier").len(), 3, "{call:?}");
            assert_eq!(
                fixture.failure(token).as_deref(),
                Some("the dispatch was not run (GL errors: [GL_INVALID_VALUE])"),
                "{call:?}"
            );
        }
    }

    #[test]
    fn a_fatal_error_while_binding_loses_the_device_without_a_dispatch() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let mut encoder = fixture.dispatched(&buffers);
        fixture.record(&mut encoder, &buffers, [1; 3]).unwrap();
        fixture.fail_at(GlCall::BindBufferRange, OUT_OF_MEMORY);
        let (result, calls) = fixture.submit(encoder);
        assert!(matches!(result, Err(ContractError::DeviceLost { .. })));
        assert_eq!(position(&calls, "glDispatchCompute"), []);
        // 後の dispatch は、プログラムも使わない。
        assert_eq!(position(&calls, "glUseProgram 53").len(), 1);
    }

    #[test]
    fn an_earlier_error_does_not_stop_the_dispatch() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let encoder = fixture.dispatched(&buffers);
        fixture.fail_at(GlCall::BindVertexArray, INVALID_VALUE);
        let (result, calls) = fixture.submit(encoder);
        let token = result.unwrap();
        assert_eq!(position(&calls, "glDispatchCompute").len(), 1);
        assert_eq!(fixture.failure(token).as_deref(), Some("GL_INVALID_VALUE"));
    }

    // GL-229
    #[test]
    fn a_count_over_the_limit_is_passed_to_gl_and_its_error_fails_the_submission() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let mut encoder = fixture.device.create_encoder();
        fixture
            .record(&mut encoder, &buffers, [u32::MAX, 1, 1])
            .unwrap();
        fixture.fail_at(GlCall::DispatchCompute, INVALID_VALUE);
        let (result, calls) = fixture.submit(encoder);
        assert_eq!(
            position(&calls, "glDispatchCompute 4294967295 1 1").len(),
            1
        );
        assert_eq!(
            fixture.failure(result.unwrap()).as_deref(),
            Some("GL_INVALID_VALUE")
        );
    }

    #[test]
    fn a_buffer_released_before_the_submission_refuses_it() {
        // 使わない slot のバッファも、解放していれば投入を断る。
        for index in [0, 2] {
            let fixture = Fixture::new();
            let buffers = fixture.buffers();
            let encoder = fixture.dispatched(&buffers);
            fixture.device.release(&buffers[index]);
            let (result, calls) = fixture.submit(encoder);
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_eq!(position(&calls, "glDispatchCompute"), []);
        }
    }

    #[test]
    fn a_pipeline_released_before_the_submission_is_not_dispatched() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let encoder = fixture.dispatched(&buffers);
        fixture
            .device
            .release_compute_pipeline(&fixture.pipeline)
            .unwrap();
        let (result, calls) = fixture.submit(encoder);
        assert_eq!(position(&calls, "glUseProgram"), []);
        assert_eq!(position(&calls, "glDispatchCompute"), []);
        assert_eq!(
            fixture.failure(result.unwrap()).as_deref(),
            Some("the dispatch was not run (GL errors: [])")
        );
    }

    #[test]
    fn a_buffer_released_after_the_submission_is_kept_until_it_completes() {
        let fixture = Fixture::with(Simulation::new(), &[PENDING, SIGNALED, SIGNALED]);
        let buffers = fixture.buffers();
        let encoder = fixture.dispatched(&buffers);
        fixture.submit(encoder).0.unwrap();
        let (_, logged) = fixture
            .source
            .simulation
            .during(|| fixture.device.release(&buffers[0]));
        assert_eq!(position(&calls(&logged), "glDeleteBuffers"), []);
        let (result, logged) = fixture
            .source
            .simulation
            .during(|| fixture.device.wait_idle());
        result.unwrap();
        assert_eq!(position(&calls(&logged), "glDeleteBuffers 61").len(), 1);
    }

    #[test]
    fn a_storage_buffer_is_never_mapped_and_a_mapping_in_the_ledger_refuses_the_submission() {
        let fixture = Fixture::new();
        let usage = BufferUsage::STORAGE | BufferUsage::MAP_READ;
        let a = fixture.device.allocate(512, usage).unwrap();
        let [b, unused] =
            [512, 16].map(|len| fixture.device.allocate(len, BufferUsage::STORAGE).unwrap());
        let buffers = [a, b, unused];
        // 公開の対応付けは、storage の用途を含むバッファを断る。
        let (sender, receiver) = std::sync::mpsc::channel();
        fixture.device.map_buffer_async(
            &buffers[0],
            MapMode::Read,
            0,
            16,
            Box::new(move |result| sender.send(result).unwrap()),
        );
        assert!(matches!(
            receiver.try_recv(),
            Ok(Err(ContractError::Unsupported { .. }))
        ));
        let encoder = fixture.dispatched(&buffers);
        let id = buffers[0].__backend_id();
        fixture.device.maps.begin(id, MapMode::Read, 0, 16).unwrap();
        let (result, calls) = fixture.submit(encoder);
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_eq!(position(&calls, "glDispatchCompute"), []);
    }

    /// 照らしを通る形の範囲を、宣言（`@binding`、最小の大きさ）とバッファの長さを与えて作る。
    fn ranges(declared: &[(u32, u64)], bound: &[(u32, u64, u64, u64)]) -> Vec<CheckedRange> {
        let declared: Vec<TranslatedBuffer> = declared
            .iter()
            .map(|&(binding, min_size)| TranslatedBuffer {
                binding,
                block_name: format!("B{binding}"),
                length_uniform: format!("n{binding}"),
                min_size,
                align: 4,
            })
            .collect();
        check_storage_ranges(&declared, bound).unwrap()
    }

    #[test]
    fn ranges_that_do_not_fit_the_pipeline_or_the_buffers_are_not_dispatched() {
        let fixture = Fixture::new();
        let [a, b, c] = fixture.buffers().each_ref().map(BufferHandle::__backend_id);
        let gone = fixture.device.allocate(512, BufferUsage::STORAGE).unwrap();
        fixture.device.release(&gone);
        let gone = gone.__backend_id();
        let both = [(2, 4), (7, 16)];
        let fitting = [(2, a, 512, 0), (7, b, 512, 0), (9, c, 16, 0)];
        let cases = [
            ("empty", vec![]),
            (
                "other bindings",
                ranges(&[(1, 4), (3, 4)], &[(1, a, 512, 0), (3, b, 512, 0)]),
            ),
            ("extra", ranges(&[(2, 4), (7, 16), (9, 4)], &fitting)),
            ("duplicate", ranges(&[(2, 4), (2, 4)], &fitting)),
            (
                "below the minimum size",
                ranges(&[(2, 4), (7, 4)], &[(2, a, 512, 0), (7, b, 4, 0)]),
            ),
            (
                "past the end",
                ranges(&both, &[(2, a, 512, 0), (7, b, 4096, 0)]),
            ),
            (
                "released buffer",
                ranges(&both, &[(2, a, 512, 0), (7, gone, 512, 0)]),
            ),
        ];
        for (name, ranges) in cases {
            let mut encoder = fixture.device.create_encoder();
            let command = Command::Dispatch {
                pipeline: fixture.pipeline.__backend_id(),
                ranges,
                groups: [1; 3],
            };
            let id = encoder.__backend_id();
            fixture.device.encoders.record(id, command).unwrap();
            encoder.__backend_record();
            let (result, calls) = fixture.submit(encoder);
            assert_eq!(position(&calls, "glBindBufferRange"), [], "{name}");
            assert_eq!(position(&calls, "glDispatchCompute"), [], "{name}");
            assert_eq!(
                fixture.failure(result.unwrap()).as_deref(),
                Some("the dispatch was not run (GL errors: [])"),
                "{name}"
            );
        }
    }

    #[test]
    fn a_mark_of_another_context_calls_no_gl_function() {
        let fixture = Fixture::new();
        let other = Fixture::new();
        let gl = other.device.enter().unwrap();
        let (result, logged) = other.source.simulation.during(|| {
            let id = fixture.pipeline.__backend_id();
            fixture.device.run_dispatch(&gl, id, &[], [1; 3])
        });
        assert_eq!((result, logged), (Err(RUN_OP), vec![]));
    }

    #[test]
    fn the_public_dispatch_is_still_refused() {
        let fixture = Fixture::new();
        let mut encoder = fixture.device.create_encoder();
        let result = CommandQueue::dispatch_ex(
            &fixture.device,
            &mut encoder,
            &fixture.pipeline,
            &[],
            &[],
            [1; 3],
            THREADS,
            &[],
        );
        assert_eq!(
            result,
            Err(ContractError::Unsupported {
                op: "dispatch_ex",
                backend: BACKEND,
            })
        );
        assert_eq!(fixture.recorded(&encoder), []);
    }
}
