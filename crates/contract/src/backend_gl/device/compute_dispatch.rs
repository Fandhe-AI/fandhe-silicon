//! GL の device の、dispatch の記録と実行（TASK-2665）。
//!
//! 記録を呼ぶのは試験だけで、公開の `dispatch_ex`・`dispatch_indirect_ex` は断ったまま。実行は投入の中で、順番を
//! 持って行う。範囲は `check_storage_ranges` を通ったものだけを命令に持つ。dispatch と後ろの barrier は、まとめて記録する。
//! 直接と間接は、記録の本体と、利用者のプログラムを走らせる所を共有する。間接の数の照らしは `indirect_dispatch`。

#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code records a GL dispatch yet")
)]

use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_INDIRECT_EXECUTION;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, ConstantBinding, DispatchOptions, PipelineHandle, ThreadgroupMemory,
    validate_dispatch_timestamp_writes,
};
use fandhe_silicon_core::memory::{UsageRole, validate_usage_for_role};
use fandhe_silicon_core::query_set::QueryType;

use super::super::buffer::Target;
use super::super::encoder::{Command, Used};
use super::super::gl::{Buffer, Current};
use super::super::transition::{BufferUses, buffer_barrier_bits, declared_buffer_uses};
use super::compute_pipelines::ComputePipeline;
use super::compute_ranges::{CheckedRange, check_storage_ranges};
use super::indirect_dispatch::INDIRECT_OP;
use super::transfers::check_operand;
use super::*;

/// 記録の失敗に載せる操作の名前。
const RECORD_OP: &str = "dispatch_ex";

/// 実行しなかったときに `run` が返し、投入の失敗に載る名前。
pub(super) const RUN_OP: &str = "dispatch";

/// 記録に渡す、workgroup の数の与え方。
#[derive(Clone, Copy)]
enum DispatchSize<'a> {
    Direct([u32; 3]),
    /// `buffer` の `offset` バイト目からの 3 つの `u32`。
    Indirect {
        buffer: &'a BufferHandle,
        offset: u64,
    },
}

/// 実行するときの、workgroup の数の与え方。
#[derive(Clone, Copy)]
enum Groups {
    Direct([u32; 3]),
    /// 利用者の引数のバッファの識別子と、数の始まりの位置。
    Indirect {
        buffer: u64,
        offset: u64,
    },
}

/// 呼び出しの直前に持つ数。`Indirect` は、この投入のために作って数を照らした、基盤のバッファ。
enum Checked {
    Direct([u32; 3]),
    Indirect(Buffer),
}

impl GlDevice {
    /// `encoder` の記録に、`dims` の数の workgroup の dispatch と、束縛したバッファの barrier を足す。
    ///
    /// `options` の時刻の書き込みは、開始を dispatch の前、終了を barrier の後に足す。
    ///
    /// - 戻り値: `Err` は記録を変えない。`dims` に 0 があれば時刻の書き込みだけを足し、指定も無ければ何も足さない。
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
        self.record_dispatch(
            encoder,
            pipeline,
            bindings,
            constants,
            DispatchSize::Direct(dims),
            threads,
            memory,
            options,
        )
    }

    /// `record_compute_dispatch` の、workgroup の数を `indirect` の `offset` バイト目から読む形。
    ///
    /// 3 つの数のどれかが context の上限を超えるときは、何も走らない（照らすのは実行のとき）。
    ///
    /// - 断る順: ロスト、能力（`DOWNLEVEL_INDIRECT_EXECUTION`）、直接の形と同じ照らし、引数のバッファ（この device の
    ///   生きているハンドル、用途 `INDIRECT`、GL のバッファを持つ、開始位置が 4 の倍数で 12 バイトが収まる）、時刻の指定。
    /// - 初回は、全部の照らしの後で、数を照らすプログラムを作る。作れなければ記録を変えず、次の呼び出しで作り直す。
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments are those of the contract indirect dispatch operation"
    )]
    pub(super) fn record_compute_dispatch_indirect<C: Capabilities + ?Sized>(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        constants: &[ConstantBinding<'_>],
        indirect: &BufferHandle,
        offset: u64,
        threads: [u32; 3],
        memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
        capabilities: &C,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let level = capabilities.query(DOWNLEVEL_INDIRECT_EXECUTION);
        if !satisfies(level, CapabilityLevel::S1) {
            return Err(unsupported(INDIRECT_OP));
        }
        self.record_dispatch(
            encoder,
            pipeline,
            bindings,
            constants,
            DispatchSize::Indirect {
                buffer: indirect,
                offset,
            },
            threads,
            memory,
            options,
        )
    }

    /// 直接と間接の記録の本体。
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments are those of the contract dispatch operations"
    )]
    fn record_dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        constants: &[ConstantBinding<'_>],
        size: DispatchSize<'_>,
        threads: [u32; 3],
        memory: &[ThreadgroupMemory],
        options: &DispatchOptions<'_>,
    ) -> Result<(), ContractError> {
        let op = match size {
            DispatchSize::Direct(_) => RECORD_OP,
            DispatchSize::Indirect { .. } => INDIRECT_OP,
        };
        let invalid = |msg: String| ContractError::InvalidArgument(msg);
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        let pipeline_id = pipeline.__backend_id();
        let pipeline = self.compute_pipeline(pipeline)?;
        let language = pipeline.kind.language();
        if threads != pipeline.workgroup_size {
            return Err(invalid(format!(
                "threads_per_threadgroup does not match the workgroup size of the {language} source"
            )));
        }
        if !memory.is_empty() {
            return Err(invalid(format!(
                "threadgroup memory is not accepted by a {language} pipeline"
            )));
        }
        if !constants.is_empty() {
            return Err(unsupported(op));
        }
        check_slots(&pipeline.slots, bindings)?;

        // （slot、バッファの識別子、長さ、offset）と、同じ順の barrier の先の用途。
        let mut bound = Vec::with_capacity(bindings.len());
        let mut uses = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let operand = self.operand(&self.lock_buffers(), binding.buffer);
            let entry = check_operand(operand)?;
            validate_usage_for_role(entry.usage, UsageRole::StorageBinding)?;
            self.require_gl_buffer(binding.buffer, op)?;
            if binding.offset > entry.byte_len {
                return Err(invalid(format!(
                    "binding slot {} offset exceeds the buffer length",
                    binding.slot
                )));
            }
            bound.push((binding.slot, entry.id, entry.byte_len, binding.offset));
            uses.push((entry.id, declared_buffer_uses(entry.usage)));
        }
        let ranges = check_storage_ranges(&pipeline.buffers, &bound, pipeline.kind)?;
        let groups = match size {
            DispatchSize::Direct(dims) => Groups::Direct(dims),
            DispatchSize::Indirect { buffer, offset } => Groups::Indirect {
                buffer: self.check_indirect_args(buffer, offset)?,
                offset,
            },
        };
        let [beginning, end] = self.timestamp_commands(options)?;
        if matches!(groups, Groups::Indirect { .. }) {
            self.ensure_indirect_check()?;
        }

        // 間接の数は記録のときに見えないので、いつも走らせる。
        let runs = !matches!(groups, Groups::Direct(dims) if dims.contains(&0));
        let mut commands: Vec<Command> = Vec::new();
        if runs {
            let used = uses.iter().map(|&(id, _)| Command::Use(Used::Buffer(id)));
            commands.extend(used);
            if let Groups::Indirect { buffer, .. } = groups {
                commands.push(Command::Use(Used::Buffer(buffer)));
            }
        }
        commands.extend(beginning);
        if runs {
            commands.push(match groups {
                Groups::Direct(groups) => Command::Dispatch {
                    pipeline: pipeline_id,
                    ranges,
                    groups,
                },
                Groups::Indirect { buffer, offset } => Command::DispatchIndirect {
                    pipeline: pipeline_id,
                    ranges,
                    buffer,
                    offset,
                },
            });
            // barrier は束縛の全部に足し、dispatch との間に何も挟まない。
            commands.extend(
                uses.into_iter()
                    .map(|(buffer, to)| Command::BufferBarrier { buffer, to }),
            );
        }
        commands.extend(end);
        if commands.is_empty() {
            return Ok(());
        }
        self.encoders.record_all(encoder.__backend_id(), commands)?;
        encoder.__backend_record();
        Ok(())
    }

    /// 時刻の書き込みの指定を照らし、開始と終了の命令にする。指定の無い側は `None`。
    fn timestamp_commands(
        &self,
        options: &DispatchOptions<'_>,
    ) -> Result<[Option<Command>; 2], ContractError> {
        let Some(writes) = &options.timestamp_writes else {
            return Ok([None, None]);
        };
        validate_dispatch_timestamp_writes(writes)?;
        let command = |index: Option<u32>| {
            index
                .map(|index| {
                    let set = self.check_query(writes.query_set, QueryType::Timestamp, index)?;
                    Ok::<_, ContractError>(Command::WriteTimestamp { set, index })
                })
                .transpose()
        };
        Ok([command(writes.beginning_index)?, command(writes.end_index)?])
    }

    /// `Dispatch` の実行。`Err` は、dispatch を呼ばなかったときの操作の名前。
    ///
    /// 戻った後も、storage の番号の束縛は残る。
    pub(super) fn run_dispatch(
        &self,
        gl: &Current<'_>,
        pipeline: u64,
        ranges: &[CheckedRange],
        groups: [u32; 3],
    ) -> Result<(), &'static str> {
        self.run_groups(gl, pipeline, ranges, Groups::Direct(groups))
    }

    /// `DispatchIndirect` の実行。戻り値と束縛の扱いは `run_dispatch` と同じ。
    pub(super) fn run_dispatch_indirect(
        &self,
        gl: &Current<'_>,
        pipeline: u64,
        ranges: &[CheckedRange],
        buffer: u64,
        offset: u64,
    ) -> Result<(), &'static str> {
        self.run_groups(gl, pipeline, ranges, Groups::Indirect { buffer, offset })
    }

    /// 照らしてから、直接の数か、照らした数のバッファを用意して、利用者のプログラムを走らせる。
    fn run_groups(
        &self,
        gl: &Current<'_>,
        pipeline: u64,
        ranges: &[CheckedRange],
        groups: Groups,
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
        // 利用者の物に触る最初の dispatch の前に送る。shader の書きは、ほかの GL の操作と自動では順が付かない。この旗は、
        // 後の storage への代入を前に始まったアクセスの後にし、後の storage の読みに前の shader の書きを見せる。
        // barrier のエラーは、束縛か基盤のバッファの確保の後の読みに入り、dispatch を呼ばない。
        let barrier = buffer_barrier_bits(BufferUses::STORAGE_READ_WRITE);
        gl.memory_barrier(barrier)
            .map_err(|MissingFunction| RUN_OP)?;
        // 数の照らしは、利用者のプログラムと番号を束縛する前に済ませる。
        let checked = match groups {
            Groups::Direct(groups) => Checked::Direct(groups),
            Groups::Indirect { buffer, offset } => {
                Checked::Indirect(self.prepare_indirect(gl, buffer, offset)?)
            }
        };
        let dispatched = self.bind_and_dispatch(gl, &pipeline, ranges, &checked);
        if let Checked::Indirect(scratch) = checked {
            gl.delete_buffer(scratch);
        }
        dispatched
    }

    /// 利用者のプログラムと範囲を束縛して、`checked` の数で走らせる。
    ///
    /// 前提（呼び手は `run_groups` だけ）は、`gl` がパイプラインを作った context の印であることを照らし、前から溜まって
    /// いたエラーを読み切ってあること。読み切った後の分（直接では最初の barrier、間接では照らしの dispatch と後の束縛の
    /// エラー）は残っていてよく、束縛の後の最初の読みで拾って dispatch しない。`Checked::Indirect` は、この投入で
    /// `prepare_indirect` が返した物。
    #[allow(unsafe_code)]
    fn bind_and_dispatch(
        &self,
        gl: &Current<'_>,
        pipeline: &ComputePipeline,
        ranges: &[CheckedRange],
        checked: &Checked,
    ) -> Result<(), &'static str> {
        self.with_program(RUN_OP, gl, pipeline.program, |program| {
            gl.use_program(Some(program));
        })
        .map_err(|_| RUN_OP)?;
        let bound = self.bind_ranges(gl, pipeline, ranges);
        let errors = read_errors(gl);
        let dispatched = if bound.is_err() || !errors.is_empty() {
            self.note_dispatch_errors(&errors);
            Err(RUN_OP)
        } else {
            match checked {
                Checked::Direct(groups) => {
                    // SAFETY: `dispatch_compute` の条件を、順に次が満たす。`gl` は、`run_groups` が `context_id` を照らした、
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
                    // 6. エラーが無い: 前から溜まっていた分は `run_groups` が読み切り、束縛と uniform の後に読んで 0 件。
                    //    最初の barrier のエラーも、この読みに入る。
                    unsafe { gl.dispatch_compute(*groups) }.map_err(|MissingFunction| RUN_OP)
                }
                Checked::Indirect(scratch) => {
                    // barrier の対象はこの束縛から決まるので、先に束縛する。
                    gl.bind_buffer(Target::DispatchIndirect, Some(scratch));
                    // COMMAND は、数を読む呼び出しを照らしの書き込みの後にする。storage の旗は、利用者のシェーダーの
                    // storage への代入を、照らしが引数のバッファを読み終わった後にする（利用者は同じバッファを束縛できる）。
                    // 束縛の中に在るかで分けず、いつも送る。
                    let barriers = BufferUses::INDIRECT | BufferUses::STORAGE_READ_WRITE;
                    let sent = gl.memory_barrier(buffer_barrier_bits(barriers));
                    let errors = read_errors(gl);
                    let dispatched = if sent.is_ok() && errors.is_empty() {
                        // SAFETY: `dispatch_compute_indirect` の条件を、順に次が満たす。`gl` は、`run_groups` が `context_id` を
                        // 照らした、パイプラインを作った context の印。印が在る間は、この context の順番を持つ。
                        // 1〜5. `dispatch_compute` の範囲・資源・番号・長さ・対応付けの条件は、直接の呼び出しと同じく、
                        //    `create_compute_pipeline` の変換の出力と、上の `bind_ranges`（照らして束縛し、`Ok`）が満たす。
                        // 6. 束縛したバッファと位置: `scratch` は `prepare_indirect` がこの投入のために作った 12 バイトの
                        //    物で、名前は `run_groups` の外へ出ない。位置は 0。対応付けない。
                        // 7. 数: 中身は、作ったときの 0 か、組み込みの照らしのシェーダーが書いた値だけで、どれもこの
                        //    context から引いた上限以下。これは照らしが読む間に引数が書き換わらないことに依る。前の
                        //    シェーダーの書きは、`run_groups` が照らしの前に送る `GL_SHADER_STORAGE_BARRIER_BIT` で照らしの
                        //    読みより前になり、この dispatch の代入は 8 の barrier で読みより後になる。
                        //    ほかの命令は基盤のバッファに書かない。`check_counts` が番号 1 を引数の範囲へ
                        //    置き換えて、このバッファを外してある。置き換えのエラーは 9 の読みに入るので、外せなければ
                        //    ここに来ない。削除は呼び出しを出した後で、GL は同じ context の命令を受けた順に処理する。
                        // 8. barrier: 照らしの dispatch の後、このバッファを束縛してから `GL_COMMAND_BARRIER_BIT` と
                        //    `GL_SHADER_STORAGE_BARRIER_BIT` を送った（送れなければ、ここに来ない）。後者があるので、
                        //    この呼び出しの storage への代入は、照らしが引数のバッファを読んでいる間には実行されない。
                        // 9. エラーが無い: 前から溜まっていた分は `run_groups` が読み切り、利用者の束縛と uniform の後と、
                        //    この束縛と barrier の後に読んで 0 件。照らしの dispatch のエラーは、前者の読みに入る。
                        //    最初の barrier のエラーは `prepare_indirect` の読みに入り、在ればここに来ない。
                        unsafe { gl.dispatch_compute_indirect(0) }.map_err(|MissingFunction| RUN_OP)
                    } else {
                        self.note_dispatch_errors(&errors);
                        Err(RUN_OP)
                    };
                    gl.bind_buffer(Target::DispatchIndirect, None);
                    dispatched
                }
            }
        };
        gl.use_program(None);
        dispatched
    }

    /// dispatch の途中で読んだエラーは捨てない。続けられないものはロストにし、ほかは投入の失敗に載せる。
    pub(super) fn note_dispatch_errors(&self, errors: &[u32]) {
        if is_fatal(errors) {
            let _ = self.allocation_failure(RUN_OP, errors);
        } else {
            self.part.context.keep_errors(errors);
        }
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
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};
    use fandhe_silicon_core::value_key::ValueKey;

    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::gl::IntegerName;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile;
    use super::super::compute_pipelines::ComputeRequest;
    use super::super::compute_shaders::{SourceKind, TranslatedBuffer};
    use super::*;

    mod indirect;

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

    /// device の context の版、模擬が関数の有無を決める `GL_VERSION`、変換先の言語の版。
    type Target = (ContextVersion, &'static str, u16);

    const ES: Target = (ContextVersion::Es((3, 1)), "OpenGL ES 3.1", 310);
    const DESKTOP: Target = (
        ContextVersion::Desktop((4, 3), ContextProfile::Core),
        "4.3 (Core Profile)",
        430,
    );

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
            Self::with_target(simulation, syncs, ES)
        }

        /// `glQueryCounter` の在る、デスクトップ 4.3 の device。
        fn desktop() -> Self {
            let blocks = Call::Gl(GlCall::GetProgramResourceIndex);
            let simulation = Simulation::new().answering(blocks, &[0, 1]);
            Self::with_target(simulation, &[SIGNALED; 32], DESKTOP)
        }

        fn with_target(
            simulation: Simulation,
            syncs: &[u64],
            (context, version, shading_language): Target,
        ) -> Self {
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
                .answering(
                    Call::Gl(GlCall::GenQueries),
                    &[91, 92, 93, 94, 95, 96, 97, 98],
                )
                .answering(GET_ERROR, &[0; 512]);
            // debug の組を使う試験のために、名前の長さと深さも答える。
            let mut integers = SAMPLE.gl.integers.to_vec();
            integers.extend([
                (IntegerName::MAX_DEBUG_MESSAGE_LENGTH, 8),
                (IntegerName::DEBUG_GROUP_STACK_DEPTH, 1),
                (IntegerName::MAX_DEBUG_GROUP_STACK_DEPTH, 4),
            ]);
            let values = GlValues {
                version: Some(version),
                integers: integers.leak(),
                ..SAMPLE.gl
            };
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(Duration::from_millis(20))));
            let device = open(part, context);
            let layout = BindingLayout::new(vec![7, 2, 9]);
            let pipeline = device
                .create_compute_pipeline(ComputeRequest {
                    input: PipelineInput::Wgsl {
                        source: SOURCE,
                        entry_point: "main",
                    },
                    layout: &layout,
                    constants: &[],
                    shading_language,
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
            self.record_with_options(encoder, buffers, dims, &DispatchOptions::new())
        }

        fn record_with_options(
            &self,
            encoder: &mut CommandEncoder,
            buffers: &[BufferHandle; 3],
            dims: [u32; 3],
            options: &DispatchOptions<'_>,
        ) -> Result<(), ContractError> {
            let [a, b, unused] = buffers;
            let bindings = [
                Binding::new(2, a, 256),
                Binding::new(7, b, 0),
                Binding::new(9, unused, 0),
            ];
            self.record_bindings_with(encoder, &bindings, dims, options)
        }

        fn record_bindings(
            &self,
            encoder: &mut CommandEncoder,
            bindings: &[Binding<'_>],
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            self.record_bindings_with(encoder, bindings, dims, &DispatchOptions::new())
        }

        fn record_bindings_with(
            &self,
            encoder: &mut CommandEncoder,
            bindings: &[Binding<'_>],
            dims: [u32; 3],
            options: &DispatchOptions<'_>,
        ) -> Result<(), ContractError> {
            self.device.record_compute_dispatch(
                encoder,
                &self.pipeline,
                bindings,
                &[],
                dims,
                THREADS,
                &[],
                options,
            )
        }

        fn query_set(&self, ty: QueryType, count: u32) -> QuerySetHandle {
            let descriptor = QuerySetDescriptor::new(ty, count);
            self.device.create_query_set(&descriptor).unwrap()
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

    fn open(part: Arc<GlPart>, context: ContextVersion) -> GlDevice {
        let request = DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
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
        let mut expected = vec![
            "glBindVertexArray 11",
            "glGetError ",
            "glMemoryBarrier 0x2000",
            BOUND[0],
        ];
        expected.extend_from_slice(&BOUND[1..5]);
        expected.extend(["glGetError ", BOUND[5], "glUseProgram 0"]);
        assert_eq!(all[..expected.len()], expected);
        // 使わない slot 9 は束縛せず、barrier は束縛した全部に置く。
        assert_eq!(position(&all, "glMemoryBarrier 0x2280").len(), 3, "{all:?}");
        let dispatch = position(&all, "glDispatchCompute")[0];
        let fence = position(&all, "glFenceSync")[0];
        // dispatch の前の barrier は 1 回だけで、ほかは dispatch の後。
        let (before, after): (Vec<usize>, Vec<usize>) = position(&all, "glMemoryBarrier")
            .into_iter()
            .partition(|&barrier| barrier < dispatch);
        assert_eq!(before, position(&all, "glMemoryBarrier 0x2000"), "{all:?}");
        assert_eq!(before.len(), 1, "{all:?}");
        assert!(after.iter().all(|&barrier| barrier < fence), "{all:?}");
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
        assert_eq!(fixture.recorded(&encoder), []);
    }

    #[test]
    fn a_record_refusal_names_the_kind_of_the_source() {
        let fixture = Fixture::new();
        let [a, b, c] = &fixture.buffers();
        let record = Recorded {
            fixture: &fixture,
            bindings: [
                Binding::new(2, a, 0),
                Binding::new(7, b, 0),
                Binding::new(9, c, 0),
            ],
        };
        // 大きさ 512 のバッファの終わりに束縛し、範囲の照らしで断らせる。
        let short = [
            Binding::new(2, a, 512),
            Binding::new(7, b, 0),
            Binding::new(9, c, 0),
        ];
        let none = DispatchOptions::new();
        let memory = [ThreadgroupMemory::new(0, 16)];
        let mut encoder = fixture.device.create_encoder();
        let refusals = |encoder: &mut CommandEncoder| {
            let pipeline = &fixture.pipeline;
            [
                record.with(encoder, pipeline, &[], [2, 3, 5], &[], &none),
                record.with(encoder, pipeline, &[], THREADS, &memory, &none),
                fixture.record_bindings(encoder, &short, [1; 3]),
            ]
        };
        let refused = |message: &str| Err(ContractError::InvalidArgument(message.to_owned()));
        assert_eq!(
            refusals(&mut encoder),
            [
                refused(
                    "threads_per_threadgroup does not match the workgroup size of the WGSL source"
                ),
                refused("threadgroup memory is not accepted by a WGSL pipeline"),
                refused("binding slot 2 is smaller than the minimum size of its WGSL type"),
            ]
        );
        // 種類を書き換えたパイプラインは、記録の断りまでで、投入しない。
        fixture
            .device
            .set_compute_pipeline_kind(&fixture.pipeline, SourceKind::Untranslated);
        assert_eq!(
            refusals(&mut encoder),
            [
                refused(
                    "threads_per_threadgroup does not match the workgroup size of the shader source"
                ),
                refused("threadgroup memory is not accepted by a shader pipeline"),
                refused("binding slot 2 is smaller than the minimum size of its shader type"),
            ]
        );
        assert_eq!(fixture.recorded(&encoder), []);
    }

    /// `set` の添字 `beginning`・`end` へ時刻を書く指定。
    fn timed(
        set: &QuerySetHandle,
        beginning: Option<u32>,
        end: Option<u32>,
    ) -> DispatchOptions<'_> {
        let mut writes = DispatchTimestampWrites::new(set);
        writes.beginning_index = beginning;
        writes.end_index = end;
        let mut options = DispatchOptions::new();
        options.timestamp_writes = Some(writes);
        options
    }

    /// 命令の並びを、種類の名前にする。時刻は添字も持つ。
    fn kinds(commands: &[Command]) -> Vec<String> {
        commands
            .iter()
            .map(|command| match command {
                Command::Use(_) => "use".to_owned(),
                Command::Dispatch { .. } => "dispatch".to_owned(),
                Command::BufferBarrier { .. } => "barrier".to_owned(),
                Command::WriteTimestamp { index, .. } => format!("time {index}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    // GL-225
    #[test]
    fn timestamps_are_written_before_the_dispatch_and_after_the_barriers() {
        // 組の query の名前は、添字の順に 91・92。
        for (beginning, end) in [(Some(1), Some(0)), (Some(1), None), (None, Some(0))] {
            let fixture = Fixture::desktop();
            let buffers = fixture.buffers();
            let set = fixture.query_set(QueryType::Timestamp, 2);
            let options = timed(&set, beginning, end);
            let [first, second] = [(); 2].map(|()| {
                let mut encoder = fixture.device.create_encoder();
                fixture
                    .record_with_options(&mut encoder, &buffers, [5, 6, 7], &options)
                    .unwrap();
                encoder
            });

            let mut expected = vec!["use", "use", "use"];
            expected.extend(beginning.map(|_| "time 1"));
            expected.extend(["dispatch", "barrier", "barrier", "barrier"]);
            expected.extend(end.map(|_| "time 0"));
            assert_eq!(kinds(&fixture.recorded(&first)), expected);

            let (result, calls) = fixture.submit(second);
            assert_eq!(fixture.failure(result.unwrap()), None);
            let times = position(&calls, "glQueryCounter");
            let written: Vec<&str> = times.iter().map(|&at| calls[at].as_str()).collect();
            let mut expected = Vec::new();
            expected.extend(beginning.map(|_| "glQueryCounter 92 0x8E28"));
            expected.extend(end.map(|_| "glQueryCounter 91 0x8E28"));
            assert_eq!(written, expected);
            let program = position(&calls, "glUseProgram 53")[0];
            let dispatch = position(&calls, "glDispatchCompute")[0];
            let barrier = position(&calls, "glMemoryBarrier")[3];
            let fence = position(&calls, "glFenceSync")[0];
            assert!(program < dispatch && dispatch < barrier, "{calls:?}");
            if beginning.is_some() {
                assert!(times[0] < program, "{calls:?}");
            }
            if end.is_some() {
                let last = times[times.len() - 1];
                assert!(barrier < last && last < fence, "{calls:?}");
            }
        }
    }

    #[test]
    fn refused_timestamp_writes_record_nothing() {
        let fixture = Fixture::new();
        let other = Fixture::new();
        let buffers = fixture.buffers();
        let occlusion = fixture.query_set(QueryType::Occlusion, 2);
        let set = fixture.query_set(QueryType::Timestamp, 2);
        let released = fixture.query_set(QueryType::Timestamp, 2);
        fixture.device.destroy_query_set(&released);
        let theirs = other.query_set(QueryType::Timestamp, 2);
        let cases = [
            timed(&occlusion, Some(0), None),
            timed(&set, None, None),
            timed(&set, Some(1), Some(1)),
            timed(&set, Some(2), None),
            timed(&set, None, Some(2)),
            timed(&released, Some(0), Some(1)),
            timed(&theirs, Some(0), Some(1)),
        ];
        let mut encoder = fixture.device.create_encoder();
        for (index, options) in cases.iter().enumerate() {
            for dims in [[1; 3], [0, 1, 1]] {
                let (result, logged) = fixture
                    .source
                    .simulation
                    .during(|| fixture.record_with_options(&mut encoder, &buffers, dims, options));
                let error = result.unwrap_err();
                // 最後の指定は、ほかの device の組。
                let expected = if index + 1 == cases.len() {
                    error == ContractError::DeviceMismatch
                } else {
                    matches!(error, ContractError::InvalidArgument(_))
                };
                assert!(expected, "{index}: {error:?}");
                assert_eq!(logged, [], "{index}");
            }
        }
        assert_eq!(fixture.recorded(&encoder), []);
    }

    // GL-226
    #[test]
    fn a_zero_dimension_writes_only_the_timestamps() {
        let fixture = Fixture::desktop();
        let buffers = fixture.buffers();
        let set = fixture.query_set(QueryType::Timestamp, 2);
        let options = timed(&set, Some(1), Some(0));
        for dims in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
            let mut encoder = fixture.device.create_encoder();
            fixture
                .record_with_options(&mut encoder, &buffers, dims, &options)
                .unwrap();
            assert_eq!(kinds(&fixture.recorded(&encoder)), ["time 1", "time 0"]);
        }
        let mut encoder = fixture.device.create_encoder();
        fixture
            .record_with_options(&mut encoder, &buffers, [0; 3], &options)
            .unwrap();
        let (result, calls) = fixture.submit(encoder);
        assert_eq!(fixture.failure(result.unwrap()), None);
        assert_eq!(position(&calls, "glQueryCounter").len(), 2, "{calls:?}");
        for name in ["glUseProgram", "glDispatchCompute", "glMemoryBarrier"] {
            assert_eq!(position(&calls, name), [], "{calls:?}");
        }
    }

    // GL-225
    #[test]
    fn a_debug_group_of_the_label_surrounds_the_timestamps_and_the_dispatch() {
        let mut fixture = Fixture::desktop();
        fixture.device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
        let buffers = fixture.buffers();
        let set = fixture.query_set(QueryType::Timestamp, 2);
        let mut encoder = fixture.device.create_encoder();
        fixture
            .device
            .set_encoder_label(&mut encoder, "pass")
            .unwrap();
        let options = timed(&set, Some(0), Some(1));
        fixture
            .record_with_options(&mut encoder, &buffers, [1; 3], &options)
            .unwrap();
        let (result, calls) = fixture.submit(encoder);
        assert_eq!(fixture.failure(result.unwrap()), None);
        let push = position(&calls, "glPushDebugGroup");
        let pop = position(&calls, "glPopDebugGroup");
        assert_eq!((push.len(), pop.len()), (1, 1), "{calls:?}");
        let times = position(&calls, "glQueryCounter");
        let dispatch = position(&calls, "glDispatchCompute")[0];
        let barrier = position(&calls, "glMemoryBarrier")[3];
        let order = [push[0], times[0], dispatch, barrier, times[1], pop[0]];
        assert!(order.is_sorted(), "{calls:?}");
    }

    #[test]
    fn a_range_of_exactly_the_minimum_size_is_dispatched() {
        let fixture = Fixture::new();
        // 名前は 61・62・63。binding 7 の block の最小の大きさは 16 バイト。
        let buffers =
            [512, 16, 16].map(|len| fixture.device.allocate(len, BufferUsage::STORAGE).unwrap());
        let encoder = fixture.dispatched(&buffers);
        let (result, calls) = fixture.submit(encoder);
        assert_eq!(fixture.failure(result.unwrap()), None);
        let range = position(&calls, "glBindBufferRange 0x90D2 1 62 0 16");
        let length = position(&calls, "glUniform1ui 6 16");
        let dispatch = position(&calls, "glDispatchCompute");
        assert_eq!(
            (range.len(), length.len(), dispatch.len()),
            (1, 1, 1),
            "{calls:?}"
        );
        assert!(range[0] < length[0] && length[0] < dispatch[0], "{calls:?}");
    }

    #[test]
    fn a_timed_dispatch_is_refused_at_the_submission_without_query_counter() {
        let fixture = Fixture::new();
        let buffers = fixture.buffers();
        let set = fixture.query_set(QueryType::Timestamp, 2);
        let mut encoder = fixture.device.create_encoder();
        let options = timed(&set, Some(0), Some(1));
        fixture
            .record_with_options(&mut encoder, &buffers, [1; 3], &options)
            .unwrap();
        let (result, calls) = fixture.submit(encoder);
        assert!(matches!(result, Err(ContractError::Unsupported { .. })));
        assert_eq!(position(&calls, "glDispatchCompute"), []);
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
        // どの dispatch の前にも送る 1 回は数えず、記録した barrier だけで見る。
        let before = position(&calls, "glMemoryBarrier 0x2000");
        let mut barriers = position(&calls, "glMemoryBarrier");
        barriers.retain(|at| !before.contains(at));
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
            // dispatch の前の 1 回と、束縛したバッファの 3 回。
            assert_eq!(
                position(&calls, "glMemoryBarrier 0x2000").len(),
                1,
                "{call:?}"
            );
            assert_eq!(position(&calls, "glMemoryBarrier").len(), 4, "{call:?}");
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
        check_storage_ranges(&declared, bound, SourceKind::TranslatedWgsl).unwrap()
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
