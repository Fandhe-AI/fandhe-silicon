//! GL の device の投入と、投入の完了の確かめと待ち（TASK-2694 のポインタ）。
//!
//! 公開の `CommandQueue` の操作の本体を持つ。完了と扱うのは `Submissions::confirmed` までの投入だけで、これを進めるのは、
//! sync の状態と GL のエラーを、順番を放さずに続けて読んだ後に限る。失われた context は、sync の状態に完了と答えるため。

#![forbid(unsafe_code)]

use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::Duration;
#[cfg(feature = "native-blocking-wait")]
use std::time::Instant;

use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
use fandhe_silicon_core::execution::fold_device_poll;
#[cfg(feature = "native-blocking-wait")]
use fandhe_silicon_core::execution::wait_each;
use fandhe_silicon_core::query_set::RecordedUse;

use super::super::encoder::{Command, Used, open_query};
use super::super::fence::{self, Fence, WaitOutcome};
use super::super::gl::SyncObject;
use super::map_ops::Payload;
use super::transitions::send_barrier;
use super::*;

const OP: &str = "submit";
const WAIT_OP: &str = "wait_blocking";

/// 時刻の問合せの 1 刻みのナノ秒。GL の時刻はナノ秒で返る。
const TIMESTAMP_PERIOD: f64 = 1.0;

/// GL の待ち 1 回に指定できる時間の上限（`fence::wait` が切り詰める値）。
#[cfg(feature = "native-blocking-wait")]
const FENCE_WAIT_LIMIT: Duration = Duration::from_nanos(i32::MAX as u64);

/// `wait` が `Timeout` を返す間、残りの時間（上限は `FENCE_WAIT_LIMIT`）を渡して繰り返す。1 回は必ず呼ぶ。
///
/// 残りは、`timeout` から `elapsed`（待ち始めてからの時間）を引いたもの。`wait` は、順番が来ずに渡した時間より早く戻ることも、
/// 順番を待って遅く戻ることもある。
#[cfg(feature = "native-blocking-wait")]
fn repeat_wait(
    timeout: Option<Duration>,
    elapsed: impl Fn() -> Duration,
    mut wait: impl FnMut(Option<Duration>) -> Result<(), ContractError>,
) -> Result<(), ContractError> {
    let mut left = timeout;
    loop {
        let result = wait(left.map(|left| left.min(FENCE_WAIT_LIMIT)));
        if result != Err(ContractError::Timeout) {
            return result;
        }
        if let Some(timeout) = timeout {
            let rest = timeout.saturating_sub(elapsed());
            if rest.is_zero() {
                return result;
            }
            left = Some(rest);
        }
    }
}

/// `on_complete` の通知先。
type Callback = Box<dyn FnOnce(CompletionState) + Send>;

/// 呼んでいない通知先と、待っている投入の印。預かった順。
pub(super) type Callbacks = Vec<(SubmitToken, Callback)>;

/// 公開の `poll` と通知に渡す値。失敗した投入と知らない番号は、完了を報告できないので `Lost`。
pub(super) fn completion(state: CompletionStateEx) -> CompletionState {
    match state {
        CompletionStateEx::Pending => CompletionState::Pending,
        CompletionStateEx::Complete => CompletionState::Complete,
        _ => CompletionState::Lost,
    }
}

/// 外した通知先を順に 1 回ずつ呼ぶ。1 つが panic しても残りを呼び切り、最初の panic をその後で伝える。
/// `first` は、先に呼んだ対応付けの通知先の panic で、あればこれを伝える。
///
/// 錠も GL の順番も持たずに呼ぶこと。ほかの panic で巻き戻している最中は、通知先の panic を伝えない。
pub(super) fn run_callbacks(mut first: Option<Payload>, ready: Vec<(CompletionState, Callback)>) {
    for (state, callback) in ready {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| callback(state))) {
            match first {
                None => first = Some(payload),
                // 落とすと、もう一度 panic しうる。
                Some(_) => mem::forget(payload),
            }
        }
    }
    if let Some(payload) = first {
        if std::thread::panicking() {
            mem::forget(payload);
        } else {
            resume_unwind(payload);
        }
    }
}

/// `run` が `Err` を返した命令について、失敗に載せる理由。
fn unrun_reason(op: &str) -> &'static str {
    match op {
        "resolve_query_set" => "the query results were not written to the buffer",
        "copy_buffer_to_texture" => "the buffer contents were not written to the texture",
        "dispatch" => "the dispatch was not run",
        _ => "a recorded range does not fit the buffer",
    }
}

/// 投入の表。番号は 1 から増え、fence の値と印の通し番号を兼ねる。
#[derive(Default)]
pub(super) struct Submissions {
    /// 命令を送り始めた最後の投入。無ければ 0。
    last: u64,
    /// 完了を確かめた最後の投入。これより後の投入が使う物は、GL から消さない。
    confirmed: u64,
    /// sync を作り終えた最後の投入。`last` はこれより先に進むので、待てる投入はここまで。
    signaled: u64,
    fence: Fence<Arc<SyncObject>>,
    /// 完了しても失敗と答える投入。
    failed: BTreeMap<u64, Failure>,
}

/// 失敗を控えた投入が返す `BackendFailure` の中身。
struct Failure {
    op: &'static str,
    /// 読んだ GL のエラーの名前か、命令を実行しなかった理由。
    detail: String,
}

/// 投入が使う物の表。錠は、欄の順に取る。
struct Tables<'d> {
    buffers: MutexGuard<'d, Buffers>,
    textures: MutexGuard<'d, Textures>,
    samplers: MutexGuard<'d, Samplers>,
    query_sets: MutexGuard<'d, QuerySets>,
}

impl Tables<'_> {
    /// `used` を使う命令を送った最後の投入を書く欄。解放されていれば、どの種類の物かを載せた `InvalidArgument`。
    fn last_use(&mut self, used: Used) -> Result<&mut u64, ContractError> {
        let (kind, last_use) = match used {
            Used::Buffer(id) => {
                let buffer = self.buffers.live.get_mut(&id);
                ("buffer", buffer.map(|buffer| &mut buffer.last_use))
            }
            Used::Texture(id) => ("texture", self.textures.last_use(id)),
            Used::Sampler(id) => ("sampler", self.samplers.last_use(id)),
            Used::QuerySet(id) => ("query set", self.query_sets.last_use(id)),
        };
        last_use.ok_or_else(|| {
            ContractError::InvalidArgument(format!(
                "a recorded {kind} was released before the submission"
            ))
        })
    }
}

/// 記録の順に、使うバッファと解決を台帳に当てる。外れれば `InvalidArgument`。台帳は変えない。
fn check_resolve_destinations(
    buffers: &Buffers,
    recordings: &[Vec<Command>],
) -> Result<(), ContractError> {
    let commands = || recordings.iter().flatten();
    let ids: Vec<Vec<u64>> = commands()
        .map(|command| {
            let used = command.used().into_iter().flatten();
            used.filter_map(|used| match used {
                Used::Buffer(id) => Some(id),
                _ => None,
            })
            .collect()
        })
        .collect();
    let uses: Vec<RecordedUse<'_>> = commands()
        .zip(&ids)
        .map(|(command, ids)| match *command {
            Command::ResolveQuerySet { buffer, .. } => RecordedUse::Resolve {
                destination: buffer,
            },
            _ => RecordedUse::Buffers(ids),
        })
        .collect();
    buffers.resolves.check_submission(&uses)
}

impl Submissions {
    /// 完了した sync を消し、完了した投入の番号を返す。`confirmed` は変えない。
    fn maintain(&mut self, gl: &Current<'_>) -> u64 {
        self.fence.maintain_shared(
            |sync| gl.sync_signaled(sync) == Some(true),
            |sync| drop(gl.delete_sync(sync)),
        );
        self.fence.latest(|_| false)
    }

    /// `number` の投入の状態。完了を確かめていなければ `None`。
    fn state(&self, number: u64) -> Option<CompletionStateEx> {
        if number == 0 || number > self.last {
            return Some(CompletionStateEx::Unknown);
        }
        (number <= self.confirmed).then(|| {
            if self.failed.contains_key(&number) {
                CompletionStateEx::RuntimeError
            } else {
                CompletionStateEx::Complete
            }
        })
    }

    /// `number` の投入に控えた失敗。
    pub(super) fn failure(&self, number: u64) -> Option<String> {
        self.failed
            .get(&number)
            .map(|failure| failure.detail.clone())
    }

    /// `last` までの命令が全部終わるのを待ち、残っている sync を消す。
    pub(super) fn finish(self, gl: &Current<'_>) {
        if self.last > self.confirmed {
            gl.finish();
        }
        self.fence.destroy_shared(|sync| drop(gl.delete_sync(sync)));
    }
}

impl GlDevice {
    /// 表の錠を取る。扱いは `lock_buffers` と同じ。
    pub(super) fn lock_submissions(&self) -> MutexGuard<'_, Submissions> {
        self.submissions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 記録先の命令を渡した順に実行し、投入の印を返す。記録先は、失敗しても消費する。
    ///
    /// - 前提: `after` はこの device のいまの世代の印で、`wait` は空。
    /// - エラー: 命令を送る前の拒否は、番号を使わず、どの物も使用中にしない。
    /// - 完了を確かめていない解決先を使う投入は `InvalidArgument`（`ResolveLedger::check_submission`）。
    /// - ロスト: sync を作れないか、続けられないエラーを読めば `DeviceLost`。使った物は使用中のまま残す。
    /// - ほかのエラーは、印を返してその投入の失敗として控える（順と詳細は `docs/gl-submit.md`）。
    pub(super) fn submit_recorded(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.check_not_lost()?;
        for token in after {
            self.check_owner(token)?;
        }
        if commands.is_empty() {
            return Err(ContractError::InvalidArgument(
                "a submission requires at least one encoder".to_owned(),
            ));
        }
        if !wait.is_empty() {
            return Err(unsupported("submit(wait)"));
        }
        let ids: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
        let recordings = self.encoders.finish(&ids)?;
        let labels = self.encoders.take_labels(&ids);
        // 始めたままにすると、同じ context の後の投入の描画まで数え、次の問合せを始められない。
        if recordings
            .iter()
            .any(|commands| open_query(commands).is_some())
        {
            return Err(ContractError::InvalidArgument(
                "a recorded query was begun and not ended".to_owned(),
            ));
        }

        let gl = self.enter()?;
        let number = self.start_submission(&gl, &recordings)?;
        // 実行しなかった最初の命令の操作の名前。残りの命令は続ける。
        let mut unfit = None;
        for (recording, label) in recordings.iter().zip(&labels) {
            self.restore_state(&gl);
            let label = label.as_deref();
            let grouped = match label {
                Some(label) => self.begin_group(OP, &gl, label)?,
                None => false,
            };
            for command in recording {
                if let Err(op) = self.run(&gl, command) {
                    unfit.get_or_insert(op);
                }
            }
            if grouped {
                gl.pop_debug_group();
            }
        }

        let completed = {
            let mut submissions = self.lock_submissions();
            let completed = submissions.maintain(&gl);
            submissions.fence.signal(number, || {
                let sync = gl.create_sync().map(Arc::new);
                sync.ok_or_else(|| self.lose_without_sync(&gl))
            })?;
            submissions.signaled = number;
            completed
        };
        gl.flush();
        let errors = read_errors(&gl);
        if is_fatal(&errors) {
            return Err(self.allocation_failure(OP, &errors));
        }
        // 命令の実行の中で読んだ、続けられないエラーは、上の読みには残らない。
        self.check_not_lost()?;
        let context = &self.part.context;
        context.keep_errors(&errors);
        let errors = context.take_kept_errors();
        {
            let mut submissions = self.lock_submissions();
            submissions.confirmed = completed;
            let failure = match unfit {
                Some(op) => Some(Failure {
                    op,
                    detail: format!(
                        "{} (GL errors: [{}])",
                        unrun_reason(op),
                        error_names(&errors)
                    ),
                }),
                None => (!errors.is_empty()).then(|| Failure {
                    op: OP,
                    detail: error_names(&errors),
                }),
            };
            if let Some(failure) = failure {
                submissions.failed.insert(number, failure);
            }
        }
        self.delete_unused(&gl);
        Ok(SubmitToken::__backend_new(
            self.generation(),
            number,
            self.id,
        ))
    }

    /// 投入の印が、この device のいまの世代のものか。
    fn check_owner(&self, token: &SubmitToken) -> Result<(), ContractError> {
        if token.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        if token.generation != self.generation() {
            return Err(ContractError::DeviceLost {
                generation: token.generation,
            });
        }
        Ok(())
    }

    /// 番号を取り、命令が使う物を使用中にする。
    ///
    /// 1 つでも解放されていれば `InvalidArgument`、GL へ送れない命令があれば `Unsupported` で、番号も取らない。
    ///
    /// 順番を取っている間に呼ぶので、番号を取るスレッドは 1 つだけ。
    pub(super) fn start_submission(
        &self,
        gl: &Current<'_>,
        recordings: &[Vec<Command>],
    ) -> Result<u64, ContractError> {
        let (last, confirmed) = {
            let submissions = self.lock_submissions();
            (submissions.last, submissions.confirmed)
        };
        let number = last
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op: OP,
                backend: BACKEND,
                detail: "submission number space is exhausted".to_owned(),
            })?;
        {
            // 照らしてから書き終えるまで、どの表も放さない。間に解放されると、使用中にならずに消える。
            let mut tables = Tables {
                buffers: self.lock_buffers(),
                textures: self.lock_textures(),
                samplers: self.lock_samplers(),
                query_sets: self.lock_query_sets(),
            };
            let used = || {
                recordings
                    .iter()
                    .flatten()
                    .flat_map(Command::used)
                    .flatten()
            };
            for used in used() {
                tables.last_use(used)?;
                // 対応付けの待ちの間と対応付け中のバッファは使わない。
                if let Used::Buffer(id) = used {
                    self.maps.check_not_mapped(id)?;
                }
            }
            check_resolve_destinations(&tables.buffers, recordings)?;
            // GL へ送れない命令。捨てて実行すると、違う資源を読み書きし、問合せに時刻が入らない。
            let is_not_run = |command: &Command| match command {
                Command::Bind { .. } => true,
                Command::WriteTimestamp { .. } => !gl.has_query_counter(),
                Command::BufferBarrier { .. } | Command::TextureBarrier { .. } => {
                    !gl.has_memory_barrier()
                }
                _ => false,
            };
            if recordings.iter().flatten().any(is_not_run) {
                return Err(unsupported(OP));
            }
            for used in used() {
                // 対応付けは、完了を確かめていない投入のどれが失敗しても通さないので、バッファは番号を全部控える。
                if let Used::Buffer(id) = used
                    && let Some(buffer) = tables.buffers.live.get_mut(&id)
                {
                    buffer.note_use(number, confirmed);
                } else {
                    *tables.last_use(used)? = number;
                }
            }
            // 使用中にするのと同じ錠の中で控える。間に CPU 側から読まれない。
            for command in recordings.iter().flatten() {
                if let Command::ResolveQuerySet { buffer, .. } = *command {
                    tables.buffers.resolves.register_resolve(buffer, number);
                    tables.buffers.resolving.insert(buffer);
                    self.unconfirmed_resolves.store(true, Ordering::Release);
                }
            }
        }
        self.lock_submissions().last = number;
        Ok(number)
    }

    /// 記録先 1 つの命令を実行する前に、投入の外で替わりうる状態を戻す。
    ///
    /// 同じ context の別の device が、束縛中の vertex array object を替えているかもしれない。
    fn restore_state(&self, gl: &Current<'_>) {
        let vertex_array = self.objects.vertex_array.as_ref();
        gl.bind_vertex_array(vertex_array.expect("an open device has its objects"));
    }

    /// 命令を 1 つ実行する。使う物は `start_submission` が確かめていて、順番を放すまで消えない。
    ///
    /// `Err` は、実行しなかった命令の操作の名前（範囲が表の長さに収まらない、dispatch を呼べないなど）。
    pub(super) fn run(&self, gl: &Current<'_>, command: &Command) -> Result<(), &'static str> {
        match *command {
            Command::Bind { .. } => unreachable!("start_submission refuses it"),
            Command::BeginQuery { set, index } => self.lock_query_sets().begin(gl, set, index),
            Command::EndQuery { set } => self.lock_query_sets().end(gl, set),
            Command::WriteTimestamp { set, index } => {
                self.lock_query_sets().write_timestamp(gl, set, index);
            }
            Command::CopyBuffer {
                src,
                src_offset,
                dst,
                dst_offset,
                size,
            } => return self.run_copy(gl, (src, src_offset), (dst, dst_offset), size),
            Command::ClearBuffer {
                buffer,
                offset,
                size,
            } => return self.run_clear(gl, buffer, offset, size),
            Command::ResolveQuerySet {
                set,
                first,
                count,
                buffer,
                offset,
            } => return self.run_resolve(gl, set, first, count, buffer, offset),
            Command::CopyBufferToTexture(copy) => return self.run_buffer_to_texture(gl, copy),
            Command::BufferBarrier { buffer, to } => self.run_buffer_barrier(gl, buffer, to),
            Command::TextureBarrier { bits } => send_barrier(gl, bits),
            Command::Dispatch {
                pipeline,
                ref ranges,
                groups,
            } => return self.run_dispatch(gl, pipeline, ranges, groups),
            Command::DispatchIndirect {
                pipeline,
                ref ranges,
                buffer,
                offset,
            } => return self.run_dispatch_indirect(gl, pipeline, ranges, buffer, offset),
            Command::Use(_) => {}
            #[cfg(test)]
            Command::Numbered(_) => {}
            #[cfg(test)]
            Command::BindBuffer(id) => {
                gl.bind_buffer(Target::CopyRead, self.lock_buffers().name(id));
            }
        }
        Ok(())
    }

    /// sync を作れなかった投入の失敗。完了を知る手段が無いので、エラーの種類によらずロストへ移す。
    ///
    /// 同じ context の別の device に及ぶのは、メモリ不足を読んだときだけ。
    fn lose_without_sync(&self, gl: &Current<'_>) -> ContractError {
        if read_errors(gl).contains(&GL_OUT_OF_MEMORY) {
            self.part.context.set_out_of_memory();
        }
        self.lose()
    }

    /// 完了した投入を確かめる。順番を取っている間に呼ぶ。
    ///
    /// 進んだときだけエラーを読む。続けられないエラーならロストへ移して、完了と扱わない。ほかのエラーは次の投入のために取っておく。
    pub(super) fn confirm(&self, gl: &Current<'_>) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let completed = {
            let mut submissions = self.lock_submissions();
            let completed = submissions.maintain(gl);
            if completed == submissions.confirmed {
                return Ok(());
            }
            completed
        };
        self.keep_earlier_errors(OP, gl)?;
        self.lock_submissions().confirmed = completed;
        Ok(())
    }

    /// 完了を確かめた最後の投入。
    pub(super) fn confirmed_submission(&self) -> u64 {
        self.lock_submissions().confirmed
    }

    /// 投入の状態。GPU の完了も順番も待たない。順番が空いていなければ、確かめずに `Pending`。
    ///
    /// ロストの後・別の device の印・前の世代の印は `Lost`、返していない番号は `Unknown`、失敗を控えた投入は完了の後に `RuntimeError`。
    pub(super) fn submission_state(&self, token: SubmitToken) -> CompletionStateEx {
        if self.check_not_lost().is_err() || self.check_owner(&token).is_err() {
            return CompletionStateEx::Lost;
        }
        let state = self.lock_submissions().state(token.sequence);
        if let Some(state) = state {
            return state;
        }
        let entered = self.entered(self.part.context.try_enter_now());
        match entered.and_then(|gl| self.delete_doomed(&gl)) {
            Ok(()) => {
                let state = self.lock_submissions().state(token.sequence);
                state.unwrap_or(CompletionStateEx::Pending)
            }
            Err(ContractError::Timeout) => CompletionStateEx::Pending,
            Err(_) => CompletionStateEx::Lost,
        }
    }

    /// `confirmed` より後で `signaled` までの投入の印を、番号の小さい順に写す。錠は写す間だけ持つ。
    ///
    /// 別のスレッドが送っている途中の投入は、待つ相手の sync がまだ無いので入れない。
    /// 確かめより先に写すこと。後に写すと、その確かめで失敗が分かった投入が対象から外れる。
    fn unconfirmed_tokens(&self) -> Vec<SubmitToken> {
        let submissions = self.lock_submissions();
        let generation = self.generation();
        (submissions.confirmed..submissions.signaled)
            .map(|before| SubmitToken::__backend_new(generation, before + 1, self.id))
            .collect()
    }

    /// 公開の `poll_device` の本体。写した投入の `submission_state` を 1 つの値に集める。GPU の完了も順番も待たない。
    ///
    /// ロストなら `Lost`。通知先は、対象が無くてもここで呼ぶ。
    pub(super) fn device_state(&self) -> CompletionStateEx {
        let tokens = self.unconfirmed_tokens();
        let states = tokens.into_iter().map(|token| self.submission_state(token));
        let state = fold_device_poll(states);
        self.drive_callbacks();
        if self.check_not_lost().is_err() {
            return CompletionStateEx::Lost;
        }
        state
    }

    /// 公開の `wait_device` の本体。写した投入を、番号の小さい順に `wait_blocking` と同じ待ちで待つ。
    ///
    /// `wait_blocking` と違い、解決先を確かめた状態にしない。確かめるのは、呼び出し側が自分の印で呼んだときに限る。
    ///
    /// 期限は呼び出し全体で 1 つ（`wait_each`）。対象が無いか、呼んだときにロストしていれば、待たずに通知先を呼んで
    /// ロストを照らす。
    #[cfg(feature = "native-blocking-wait")]
    pub(super) fn wait_for_device(&self, timeout: Option<Duration>) -> Result<(), ContractError> {
        let tokens = self.unconfirmed_tokens();
        if tokens.is_empty() || self.check_not_lost().is_err() {
            self.drive_callbacks();
            return self.check_not_lost();
        }
        wait_each(&tokens, timeout, |token, remaining| {
            let result = self.wait_to_the_end(*token, remaining);
            self.drive_callbacks();
            result
        })
    }

    fn lock_callbacks(&self) -> MutexGuard<'_, Callbacks> {
        self.callbacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `on_complete` の本体。通知先を預かってから、呼べるものを呼ぶ。
    pub(super) fn register_callback(&self, token: SubmitToken, callback: Callback) {
        self.lock_callbacks().push((token, callback));
        self.drive_callbacks();
    }

    /// 終わりが決まった投入の、対応付けの通知先と `on_complete` の通知先を呼ぶ。錠も順番も持たずに呼ぶこと。
    /// GPU の完了も順番も待たない。
    pub(super) fn drive_callbacks(&self) {
        let first = self.drive_maps();
        run_callbacks(first, self.take_ready_callbacks());
    }

    /// 終わりが決まった投入の通知先を、渡す値と一緒に外す。終わりを確かめていない投入があり、順番が空いていれば、先に確かめる。
    fn take_ready_callbacks(&self) -> Vec<(CompletionState, Callback)> {
        let mut ready = self.take_settled_callbacks();
        if self.lock_callbacks().is_empty() {
            return ready;
        }
        match self.entered(self.part.context.try_enter_now()) {
            Ok(gl) => drop(self.delete_doomed(&gl)),
            // 順番が空いていない。
            Err(ContractError::Timeout) => return ready,
            Err(_) => {}
        }
        // どちらの途中のロストも、ここの照らしが見る。
        ready.extend(self.take_settled_callbacks());
        ready
    }

    /// GL を呼ばずに終わりが分かる通知先を外す。
    fn take_settled_callbacks(&self) -> Vec<(CompletionState, Callback)> {
        let mut waiting = self.lock_callbacks();
        let mut ready = Vec::new();
        for (token, callback) in mem::take(&mut *waiting) {
            let state = if self.check_not_lost().is_err() || self.check_owner(&token).is_err() {
                Some(CompletionState::Lost)
            } else {
                self.lock_submissions()
                    .state(token.sequence)
                    .map(completion)
            };
            match state {
                Some(state) => ready.push((state, callback)),
                None => waiting.push((token, callback)),
            }
        }
        ready
    }

    /// device を落とすときに、預かった通知先を全部外す。終わりを確かめられないものは `Lost`。
    pub(super) fn take_all_callbacks(&self) -> Vec<(CompletionState, Callback)> {
        let mut ready = self.take_ready_callbacks();
        let left = mem::take(&mut *self.lock_callbacks());
        ready.extend(
            left.into_iter()
                .map(|(_, callback)| (CompletionState::Lost, callback)),
        );
        ready
    }

    /// 公開の `wait_blocking` の待ち。指定が無ければ完了まで、あれば呼んでから `timeout` が経つまで `wait_submission` を繰り返す。
    ///
    /// 指定が無いとき、GPU が終わらなければ戻らない。
    #[cfg(feature = "native-blocking-wait")]
    pub(super) fn wait_to_the_end(
        &self,
        token: SubmitToken,
        timeout: Option<Duration>,
    ) -> Result<(), ContractError> {
        let started = Instant::now();
        repeat_wait(
            timeout,
            || started.elapsed(),
            |part| self.wait_submission(token, part),
        )
    }

    /// 投入の完了を `timeout` まで待つ。時間の上限と区切りは `fence::wait` のとおりで、指定が無くても約 2.1 秒で `Timeout`。
    ///
    /// - 失敗を控えた投入は、完了の後に、読んだエラーの名前を載せた `BackendFailure`。何度待っても同じ。
    /// - 返していない番号は `InvalidArgument`。待てなかったときは、ロストなら `DeviceLost`、ほかは `BackendFailure`。
    ///
    /// 呼ぶスレッドは、順番を持たないこと。
    pub(super) fn wait_submission(
        &self,
        token: SubmitToken,
        timeout: Option<Duration>,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.check_owner(&token)?;
        let number = token.sequence;
        if let Some(result) = self.submission_result(number) {
            return result;
        }
        let outcome = fence::wait(
            &self.part.context,
            || self.enter(),
            timeout,
            || self.lock_submissions().fence.waiting(number),
            // 完了は、下で順番を取り直し、エラーと合わせて確かめる。
            |_| {},
        )?;
        if outcome == WaitOutcome::TimedOut {
            return Err(self.timed_out());
        }
        let gl = self.enter()?;
        if outcome == WaitOutcome::Completed {
            self.delete_doomed(&gl)?;
            let result = self.submission_result(number);
            return result.unwrap_or(Err(ContractError::Timeout));
        }
        let errors = read_errors(&gl);
        if is_fatal(&errors) {
            return Err(self.allocation_failure(WAIT_OP, &errors));
        }
        Err(ContractError::BackendFailure {
            op: WAIT_OP,
            backend: BACKEND,
            detail: format!("the wait ended with {outcome:?}: {}", error_names(&errors)),
        })
    }

    /// 時間内に終わらなかった待ちの失敗。context が失われていても時間切れの答えが返りうるので、エラーを読んで見分ける。
    ///
    /// 待つ時間を延ばさないように、順番は待たない。空いていなければ、読まずに `Timeout`。
    fn timed_out(&self) -> ContractError {
        self.entered(self.part.context.try_enter_now())
            .and_then(|gl| self.keep_earlier_errors(WAIT_OP, &gl))
            .err()
            .unwrap_or(ContractError::Timeout)
    }

    /// `number` の投入を待った結果。完了を確かめていなければ `None`。
    fn submission_result(&self, number: u64) -> Option<Result<(), ContractError>> {
        let submissions = self.lock_submissions();
        let state = submissions.state(number)?;
        Some(if state == CompletionStateEx::Unknown {
            Err(ContractError::InvalidArgument(
                "the token was not returned by a submission".to_owned(),
            ))
        } else if let Some(failure) = submissions.failed.get(&number) {
            Err(ContractError::BackendFailure {
                op: failure.op,
                backend: BACKEND,
                detail: failure.detail.clone(),
            })
        } else {
            Ok(())
        })
    }

    /// 送った命令が全部終わるまで待ち、使い終えた物を消す。`glFinish` を呼ぶので、待つ時間に上限は無い。
    ///
    /// 投入の失敗はここでは返さない。順番が来なければ `Timeout`、ロストなら `DeviceLost`。
    pub(super) fn wait_idle(&self) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let gl = self.enter()?;
        gl.finish();
        // `confirm` は完了が進んだときしか読まないので、進む投入が無いときのロストはここで見つける。
        self.keep_earlier_errors(WAIT_OP, &gl)?;
        self.delete_doomed(&gl)
    }

    /// 時刻の問合せの 1 刻みのナノ秒。
    pub(super) fn timestamp_period(&self) -> Result<f64, ContractError> {
        self.check_not_lost()?;
        Ok(TIMESTAMP_PERIOD)
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::debug_capability_key::CAPTURE_REGION;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
    use fandhe_silicon_core::sampler::{
        SamplerDescriptor, SamplerHandle, check_sampler_descriptor,
    };
    use fandhe_silicon_core::texture::{
        TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureUsage,
    };
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::*;

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const FENCE_SYNC: Call = Call::Gl(GlCall::FenceSync);
    const GET_SYNC: Call = Call::Gl(GlCall::GetSynciv);
    const WAIT: Call = Call::Gl(GlCall::ClientWaitSync);
    const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    const RESTORE: Row<'_> = Row::passes(Call::Gl(GlCall::BindVertexArray), "11");
    const BIND_61: Row<'_> = Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 61");
    const BIND_62: Row<'_> = Row::passes(Call::Gl(GlCall::BindBuffer), "0x8F36 62");
    const SYNC: Row<'_> = Row::passes(FENCE_SYNC, "");
    const FLUSH: Row<'_> = Row::passes(Call::Gl(GlCall::Flush), "");
    const FINISH: Row<'_> = Row::passes(Call::Gl(GlCall::Finish), "");
    const STATUS_81: Row<'_> = Row::passes(GET_SYNC, "81");
    const STATUS_82: Row<'_> = Row::passes(GET_SYNC, "82");
    const DELETE_SYNC_81: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteSync), "81");
    const DELETE_SYNC_82: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteSync), "82");
    const DELETE_61: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteBuffers), "61");
    const DELETE_62: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteBuffers), "62");

    const DELETE_TEXTURE: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteTextures), "71");
    const DELETE_SAMPLER: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteSamplers), "91");

    /// `glGetSynciv` が返す状態。
    const PENDING: u64 = 0x9118;
    const DONE: u64 = 0x9119;

    /// `glClientWaitSync` が返す結果。
    const EXPIRED: u64 = 0x911B;
    const SATISFIED: u64 = 0x911C;
    const WAIT_FAILED: u64 = 0x911D;

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// 名前 61・62 のバッファ 2 つを確保できる device を 1 つ開く。`errors` は、その後に読む値で、sync の名前は 81 から。
        fn open(simulation: Simulation, errors: &[u64]) -> (Self, GlDevice, [BufferHandle; 2]) {
            Self::open_within(Duration::from_millis(20), simulation, errors)
        }

        /// `open` と同じで、順番を待つ時間の上限を `limit` にする。
        fn open_within(
            limit: Duration,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice, [BufferHandle; 2]) {
            Self::open_valued(SAMPLE.gl, limit, simulation, errors)
        }

        /// `open_within` の、模擬が返す GL の値を選ぶもの。
        fn open_valued(
            values: GlValues,
            limit: Duration,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice, [BufferHandle; 2]) {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11, 11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22, 61, 62, 22])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44, 33, 44])
                .answering(FENCE_SYNC, &[81, 82, 83])
                .answering(GET_ERROR, &[&[0; 7], errors].concat());
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(limit)));
            let fixture = Self { source, part };
            let device = fixture.another();
            let buffers = [4, 4].map(|len| device.allocate(len, BufferUsage::STORAGE).unwrap());
            (fixture, device, buffers)
        }

        /// 同じ context に device を開く。
        fn another(&self) -> GlDevice {
            self.another_named(Labels::new(DebugChoice::Skip, InstanceFlags::empty()))
        }

        /// 名前の扱いを選んで、同じ context に device を開く。
        fn another_named(&self, labels: Labels) -> GlDevice {
            if self.part.context.has_opened() {
                self.source
                    .simulation
                    .answer_next(Call::Gl(GlCall::GetError), 0);
            }
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let part = Arc::clone(&self.part);
            let context = ContextVersion::Es((3, 0));
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }

        /// 読む値を全部使ったことを照らす。
        #[track_caller]
        fn assert_errors_read(&self) {
            let unused = self.source.simulation.unused_answers();
            let unread = |call: Call| unused.iter().any(|(listed, _)| *listed == call);
            assert!(
                ![GET_ERROR, GET_SYNC, WAIT].into_iter().any(unread),
                "{unused:?}"
            );
        }
    }

    /// `buffers` を順に使う命令を積んだ記録先。
    fn recorded(device: &GlDevice, buffers: &[&BufferHandle]) -> CommandEncoder {
        let encoder = device.create_encoder();
        for buffer in buffers {
            let command = Command::BindBuffer(buffer.__backend_id());
            let id = encoder.__backend_id();
            device.encoders.record(id, command).unwrap();
        }
        encoder
    }

    fn submit(device: &GlDevice, buffers: &[&BufferHandle]) -> Result<SubmitToken, ContractError> {
        device.submit_recorded(vec![recorded(device, buffers)], &[], &[])
    }

    fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    // GL-307・GL-308・GL-309
    #[test]
    fn recordings_run_in_order_and_are_followed_by_the_signal_and_a_flush() {
        let (fixture, device, [first, second]) = Fixture::open(Simulation::new(), &[0]);
        let encoders = vec![
            recorded(&device, &[&first, &second]),
            recorded(&device, &[&first]),
            recorded(&device, &[]),
        ];
        let (token, calls) = fixture.during(|| device.submit_recorded(encoders, &[], &[]).unwrap());
        // 記録先ごとに、状態を戻してから命令を流す。呼び出しの全部を照らすので、表示の呼び出しが混ざれば落ちる。
        assert_calls(
            &calls,
            &[
                MARK, RESTORE, BIND_61, BIND_62, RESTORE, BIND_61, RESTORE, SYNC, FLUSH, READ_ERROR,
            ],
        );
        let expected = SubmitToken::__backend_new(device.generation(), 1, device.id);
        assert_eq!(token, expected);
        assert_eq!(device.encoders.count(), 0);
        fixture.assert_errors_read();
    }

    /// 名前 71 のテクスチャと名前 91 のサンプラーを足した `Fixture::open`。
    fn open_with_image_objects(
        simulation: Simulation,
        errors: &[u64],
    ) -> (Fixture, GlDevice, TextureHandle, SamplerHandle) {
        let simulation = simulation
            .answering(Call::Gl(GlCall::GenTextures), &[71])
            .answering(Call::Gl(GlCall::GenSamplers), &[91]);
        let (fixture, device, _) = Fixture::open(simulation, &[&[0; 4], errors].concat());
        let size = TextureExtent {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let (format, usage) = (TextureFormat::R32Uint, TextureUsage::TEXTURE_BINDING);
        let desc = TextureDescriptor::new(TextureDimension::D2, size, format, usage);
        let texture = device.create_texture(&desc).unwrap();
        let desc = SamplerDescriptor::default();
        let resolved = check_sampler_descriptor(&desc, &device, |_| CapabilityLevel::S1);
        let sampler = device.create_sampler(&resolved.unwrap()).unwrap();
        (fixture, device, texture, sampler)
    }

    /// `used` を使う命令だけの記録を投入する。
    fn submit_uses(device: &GlDevice, used: &[Used]) -> Result<SubmitToken, ContractError> {
        let encoder = device.create_encoder();
        for used in used {
            let id = encoder.__backend_id();
            device.encoders.record(id, Command::Use(*used)).unwrap();
        }
        device.submit_recorded(vec![encoder], &[], &[])
    }

    fn pending(device: &GlDevice) -> [usize; 2] {
        [
            device.texture_counts().pending,
            device.sampler_counts().pending,
        ]
    }

    #[test]
    fn a_texture_and_a_sampler_in_use_are_deleted_after_their_submission_completes() {
        let answers = [PENDING, DONE, PENDING, PENDING, DONE];
        let simulation = Simulation::new().answering(GET_SYNC, &answers);
        let (fixture, device, texture, sampler) = open_with_image_objects(simulation, &[0; 4]);
        let texture_id = Used::Texture(texture.__backend_id());
        submit_uses(&device, &[texture_id]).unwrap();
        let sampler_id = Used::Sampler(sampler.__backend_id());
        let token = submit_uses(&device, &[sampler_id, texture_id]).unwrap();
        let ((), calls) = fixture.during(|| {
            device.destroy_texture(&texture);
            device.destroy_sampler(&sampler);
        });
        // 1 つ目の投入が終わっても、2 つ目がテクスチャを使っている。
        let expected = [
            MARK,
            STATUS_81,
            STATUS_82,
            DELETE_SYNC_81,
            READ_ERROR,
            MARK,
            STATUS_82,
        ];
        assert_calls(&calls, &expected);
        assert_eq!(pending(&device), [1, 1]);
        // 破棄した物は、残っていても新しい投入では使えない。
        for used in [texture_id, sampler_id] {
            let result = submit_uses(&device, &[used]);
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        }
        let (state, calls) = fixture.during(|| device.submission_state(token));
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls[4..], &[DELETE_TEXTURE, DELETE_SAMPLER]);
        assert_eq!(pending(&device), [0, 0]);
        fixture.assert_errors_read();
    }

    #[test]
    fn a_released_object_leaves_the_others_unused() {
        for released in ["texture", "sampler"] {
            let simulation = Simulation::new().answering(GET_SYNC, &[PENDING]);
            let (fixture, device, texture, sampler) = open_with_image_objects(simulation, &[0]);
            let used = [
                Used::Texture(texture.__backend_id()),
                Used::Sampler(sampler.__backend_id()),
            ];
            let destroy = |object| match object {
                "texture" => device.destroy_texture(&texture),
                _ => device.destroy_sampler(&sampler),
            };
            destroy(released);
            let (result, calls) = fixture.during(|| submit_uses(&device, &used));
            let message = format!("a recorded {released} was released before the submission");
            assert_eq!(result, Err(ContractError::InvalidArgument(message)));
            assert_calls(&calls, &[MARK]);
            // 残っている方は使用中でないので、別の投入が終わっていなくても消す。
            assert_eq!(submit(&device, &[]).unwrap().sequence, 1);
            let (other, deleted) = match released {
                "texture" => ("sampler", DELETE_SAMPLER),
                _ => ("texture", DELETE_TEXTURE),
            };
            let ((), calls) = fixture.during(|| destroy(other));
            assert_calls(&calls, &[MARK, STATUS_81, deleted]);
        }
    }

    #[test]
    fn dropping_the_device_waits_before_it_deletes_what_is_in_use() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING]);
        let (fixture, device, texture, sampler) = open_with_image_objects(simulation, &[0]);
        let used = [
            Used::Texture(texture.__backend_id()),
            Used::Sampler(sampler.__backend_id()),
        ];
        submit_uses(&device, &used).unwrap();
        device.destroy_texture(&texture);
        let ((), calls) = fixture.during(|| drop(device));
        let expected = [MARK, FINISH, DELETE_SYNC_81, DELETE_TEXTURE, DELETE_SAMPLER];
        assert_calls(&calls[..5], &expected);
    }

    // GL-306・GL-308
    #[test]
    fn a_submission_deletes_the_completed_syncs_before_its_signal() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE, PENDING]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let old = submit(&device, &[&first]).unwrap();
        let (new, calls) = fixture.during(|| submit(&device, &[&first]).unwrap());
        assert_calls(
            &calls,
            &[
                MARK,
                RESTORE,
                BIND_61,
                STATUS_81,
                DELETE_SYNC_81,
                SYNC,
                FLUSH,
                READ_ERROR,
            ],
        );
        assert_eq!((old.sequence, new.sequence), (1, 2));
        // 確かめ終えた投入の状態は、GL を呼ばずに答える。
        let (state, calls) = fixture.during(|| device.submission_state(old));
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls, &[]);
        let (state, calls) = fixture.during(|| device.submission_state(new));
        assert_eq!(state, CompletionStateEx::Pending);
        assert_calls(&calls, &[MARK, STATUS_82]);
        fixture.assert_errors_read();
    }

    #[test]
    fn a_submission_refused_by_its_arguments_calls_nothing() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[0, 0]);
        let other = fixture.another();
        let generation = device.generation();
        let foreign = SubmitToken::__backend_new(other.generation(), 1, other.id);
        let old = SubmitToken::__backend_new(generation - 1, 1, device.id);
        let semaphore = [ImportedSemaphoreHandle::__backend_new(1)];
        let closed = || {
            let encoder = recorded(&device, &[]);
            device.encoders.close(encoder.__backend_id());
            encoder
        };
        let good = || recorded(&device, &[&first]);
        let invalid = |result| matches!(result, Err(ContractError::InvalidArgument(_)));

        let ((), calls) = fixture.during(|| {
            // 理由が 2 つ在る投入は、先に照らす方で断る。
            let result = device.submit_recorded(vec![], &[foreign], &semaphore);
            assert_eq!(result, Err(ContractError::DeviceMismatch));
            let result = device.submit_recorded(vec![], &[old], &[]);
            let stale = ContractError::DeviceLost {
                generation: generation - 1,
            };
            assert_eq!(result, Err(stale));
            assert!(invalid(device.submit_recorded(vec![], &[], &semaphore)));
            let result = device.submit_recorded(vec![closed()], &[], &semaphore);
            assert_eq!(result, Err(unsupported("submit(wait)")));
            // 1 つでも記録中でないか、別の device の記録先なら、全部を断る。
            assert!(invalid(device.submit_recorded(
                vec![good(), closed()],
                &[],
                &[]
            )));
            let result = other.submit_recorded(vec![good()], &[], &[]);
            assert!(invalid(result));
        });
        assert_calls(&calls, &[]);
        assert_eq!(device.encoders.count(), 0);
        // 断った投入は、番号を使わない。
        assert_eq!(submit(&device, &[&first]).unwrap().sequence, 1);
    }

    #[test]
    fn a_submission_that_uses_a_released_buffer_runs_nothing() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING]);
        let (fixture, device, [first, second]) = Fixture::open(simulation, &[0]);
        let encoders = vec![
            recorded(&device, &[&first]),
            recorded(&device, &[&second, &second]),
        ];
        // 記録しただけの命令は、解放を遅らせない。
        let ((), calls) = fixture.during(|| device.free(second));
        assert_calls(&calls, &[MARK, DELETE_62]);
        let (result, calls) = fixture.during(|| device.submit_recorded(encoders, &[], &[]));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[MARK]);
        // 断った投入の、残っているバッファは使用中にならず、番号も使わない。
        assert_eq!(submit(&device, &[]).unwrap().sequence, 1);
        let ((), calls) = fixture.during(|| device.free(first));
        assert_calls(&calls, &[MARK, STATUS_81, DELETE_61]);
        assert_eq!(device.pending_release_count(), Some(0));
    }

    #[test]
    fn a_buffer_released_while_its_submission_runs_keeps_its_name() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let id = first.__backend_id();
        let ((), calls) = fixture.during(|| {
            let gl = device.enter().unwrap();
            let recordings = [vec![Command::BindBuffer(id)]];
            assert_eq!(device.start_submission(&gl, &recordings), Ok(1));
            // 順番は投入が持っているので、解放は消さずに戻る。
            device.free(first);
            assert!(!device.lock_buffers().live.contains_key(&id));
            device.run(&gl, &recordings[0][0]).unwrap();
        });
        assert_calls(&calls, &[MARK, BIND_61]);
        assert_eq!(device.pending_release_count(), Some(1));

        let token = submit(&device, &[]).unwrap();
        assert_eq!(token.sequence, 2);
        let (state, calls) = fixture.during(|| device.submission_state(token));
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(
            &calls,
            &[MARK, STATUS_81, DELETE_SYNC_81, READ_ERROR, DELETE_61],
        );
        assert_eq!(device.pending_release_count(), Some(0));
        fixture.assert_errors_read();
    }

    #[test]
    fn a_submission_without_the_turn_times_out_and_is_not_counted() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[0]);
        let held = fixture.part.context.enter().unwrap();
        let (result, calls) = fixture.during(|| submit(&device, &[&first]));
        assert_eq!(result, Err(ContractError::Timeout));
        assert_calls(&calls, &[]);
        drop(held);
        assert_eq!(submit(&device, &[&first]).unwrap().sequence, 1);
    }

    #[test]
    fn a_device_without_submission_numbers_left_runs_nothing() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[]);
        device.lock_submissions().last = u64::MAX;
        let (result, calls) = fixture.during(|| submit(&device, &[&first]));
        assert!(matches!(
            result,
            Err(ContractError::BackendFailure { op: "submit", .. })
        ));
        assert_calls(&calls, &[MARK]);
    }

    // GL-301・GL-308・GL-354
    #[test]
    fn a_sync_that_is_not_created_loses_the_device_and_keeps_what_it_used() {
        // 読むエラー、同じ context の別の device も使えなくなるか。
        for (errors, spreads) in [
            (&[0][..], false),
            (&[0x0502, 0], false),
            (&[0x0502, 0x0505, 0], true),
        ] {
            let simulation = Simulation::new().failing(FENCE_SYNC, When::Nth(1), 0x0505);
            let errors = [&[0], errors, &[0; 4]].concat();
            let (fixture, device, [first, second]) = Fixture::open(simulation, &errors);
            let other = fixture.another();
            let generation = device.generation();
            let reads = vec![READ_ERROR; errors.len() - 5];
            let (result, calls) = fixture.during(|| submit(&device, &[&first]));
            assert_eq!(result, Err(lost(&device)));
            assert!(device.generation() > generation);
            let ran = [MARK, RESTORE, BIND_61, Row::fails(FENCE_SYNC, "")];
            assert_calls(&calls, &[&ran[..], &reads].concat());

            // 完了を知れないので、使ったバッファは残す。使っていないバッファは消す。
            let ((), calls) = fixture.during(|| device.free(first));
            assert_calls(&calls, &[MARK]);
            let ((), calls) = fixture.during(|| device.free(second));
            assert_calls(&calls, &[MARK, DELETE_62]);
            assert_eq!(device.pending_release_count(), Some(1));
            // ロストは、ほかの拒否より先に照らす。
            let refused = device.submit_recorded(vec![], &[], &[]);
            assert_eq!(refused, Err(lost(&device)));

            let result = submit(&other, &[]).map(|token| token.sequence);
            let expected = if spreads { Err(lost(&other)) } else { Ok(1) };
            assert_eq!(result, expected, "{errors:?}");

            // 片付けは、命令が終わるのを待ってから消す。
            let ((), calls) = fixture.during(|| drop(device));
            assert_calls(&calls[..3], &[MARK, FINISH, DELETE_61]);
        }
    }

    // GL-329・GL-354
    #[test]
    fn a_fatal_error_after_a_submission_loses_the_device() {
        let endless = [0x0502; ERROR_READ_LIMIT];
        for errors in [&[0x0502, 0x0505, 0][..], &[0x0507, 0], &endless] {
            let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), errors);
            let result = submit(&device, &[&first]);
            assert_eq!(result, Err(lost(&device)));
            assert_eq!(
                fixture.part.context.is_out_of_memory(),
                errors.contains(&0x0505)
            );
            let ((), calls) = fixture.during(|| device.free(first));
            assert_calls(&calls, &[MARK]);
            assert_eq!(device.pending_release_count(), Some(1));
            fixture.assert_errors_read();
        }
    }

    // GL-329
    #[test]
    fn another_error_fails_only_the_token_of_its_submission() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, PENDING, DONE, DONE]);
        let errors = [0x0500, 0, 0, 0];
        let (fixture, device, [first, _]) = Fixture::open(simulation, &errors);
        // 前に取っておいたエラーも、次の投入の失敗になる。
        fixture.part.context.keep_errors(&[0x0501, 0x0500]);
        let failed = submit(&device, &[&first]).unwrap();
        assert_eq!(fixture.part.context.take_kept_errors(), []);
        let good = submit(&device, &[&first]).unwrap();
        // 失敗も、完了を確かめてから答える。
        let states = || [failed, good].map(|token| device.submission_state(token));
        assert_eq!(device.submission_state(failed), CompletionStateEx::Pending);
        for _ in 0..2 {
            let expected = [CompletionStateEx::RuntimeError, CompletionStateEx::Complete];
            assert_eq!(states(), expected);
        }
        assert_eq!(
            device.lock_submissions().failed[&failed.sequence].detail,
            "GL_INVALID_VALUE, GL_INVALID_ENUM"
        );
        fixture.assert_errors_read();
    }

    #[test]
    fn a_buffer_in_use_is_deleted_after_its_last_submission_completes() {
        let answers = [PENDING, PENDING, DONE, PENDING, DONE];
        let simulation = Simulation::new().answering(GET_SYNC, &answers);
        let (fixture, device, [first, second]) = Fixture::open(simulation, &[0; 4]);
        submit(&device, &[&first]).unwrap();
        let token = submit(&device, &[&first]).unwrap();

        // 使っていないバッファは、投入が終わっていなくても消す。
        let ((), calls) = fixture.during(|| device.free(second));
        assert_calls(&calls, &[MARK, STATUS_81, DELETE_62]);
        let held = |device: &GlDevice| device.memory_report().held().in_use_bytes();
        assert_eq!(
            (device.pending_release_count(), held(&device)),
            (Some(0), 4)
        );

        // 1 つ目の投入が終わっても、2 つ目が使っている。
        let ((), calls) = fixture.during(|| device.free(first));
        assert_calls(
            &calls,
            &[MARK, STATUS_81, STATUS_82, DELETE_SYNC_81, READ_ERROR],
        );
        assert_eq!(
            (device.pending_release_count(), held(&device)),
            (Some(1), 4)
        );

        let (state, calls) = fixture.during(|| device.submission_state(token));
        assert_eq!(state, CompletionStateEx::Complete);
        let expected = [MARK, STATUS_82, DELETE_SYNC_82, READ_ERROR, DELETE_61];
        assert_calls(&calls, &expected);
        assert_eq!(
            (device.pending_release_count(), held(&device)),
            (Some(0), 0)
        );
        fixture.assert_errors_read();
    }

    // GL-354
    #[test]
    fn a_signaled_sync_is_not_trusted_when_the_context_is_lost() {
        type Check = fn(&GlDevice, SubmitToken) -> bool;
        let checks: [Check; 5] = [
            |device, token| device.submission_state(token) == CompletionStateEx::Lost,
            |device, _| device.allocate(4, BufferUsage::STORAGE).err() == Some(lost(device)),
            |device, _| {
                let size = TextureExtent {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                };
                let format = TextureFormat::Rgba8Unorm;
                let usage = TextureUsage::TEXTURE_BINDING;
                let desc = TextureDescriptor::new(TextureDimension::D2, size, format, usage);
                device.create_texture(&desc).err() == Some(lost(device))
            },
            |device, _| {
                let desc = SamplerDescriptor::default();
                let resolved = check_sampler_descriptor(&desc, device, |_| CapabilityLevel::S1);
                device.create_sampler(&resolved.unwrap()).err() == Some(lost(device))
            },
            |device, _| {
                let desc = QuerySetDescriptor::new(QueryType::Occlusion, 2);
                device.create_query_set(&desc).err() == Some(lost(device))
            },
        ];
        for check in checks {
            let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
            let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0x0507, 0]);
            let token = submit(&device, &[&first]).unwrap();
            device.free(first);
            let (held, calls) = fixture.during(|| check(&device, token));
            assert!(held);
            let expected = [MARK, STATUS_81, DELETE_SYNC_81, READ_ERROR, READ_ERROR];
            assert_calls(&calls, &expected);
            assert_eq!(device.confirmed_submission(), 0);
            assert_eq!(device.pending_release_count(), Some(1));
            assert_eq!(device.submission_state(token), CompletionStateEx::Lost);
        }
    }

    #[test]
    fn an_error_read_while_confirming_goes_to_the_next_submission() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0x0502, 0, 0, 0]);
        let old = submit(&device, &[&first]).unwrap();
        assert_eq!(device.submission_state(old), CompletionStateEx::Complete);
        let new = submit(&device, &[&first]).unwrap();
        assert_eq!(
            device.submission_state(new),
            CompletionStateEx::RuntimeError
        );
        fixture.assert_errors_read();
    }

    #[test]
    fn a_state_query_answers_without_waiting_for_the_turn() {
        let limit = Duration::from_secs(10);
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open_within(limit, simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let held = fixture.part.context.enter().unwrap();
        let start = std::time::Instant::now();
        let (state, calls) = fixture.during(|| device.submission_state(token));
        assert!(start.elapsed() < limit / 2);
        assert_eq!(state, CompletionStateEx::Pending);
        assert_calls(&calls, &[]);
        drop(held);
        assert_eq!(device.submission_state(token), CompletionStateEx::Complete);
    }

    #[test]
    fn a_token_the_device_did_not_return_is_told_apart() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[0]);
        submit(&device, &[&first]).unwrap();
        let (generation, id) = (device.generation(), device.id);
        let ((), calls) = fixture.during(|| {
            for (generation, sequence, id, state) in [
                (generation, 0, id, CompletionStateEx::Unknown),
                (generation, 2, id, CompletionStateEx::Unknown),
                (generation - 1, 1, id, CompletionStateEx::Lost),
                (generation, 1, id + 1, CompletionStateEx::Lost),
            ] {
                let token = SubmitToken::__backend_new(generation, sequence, id);
                assert_eq!(device.submission_state(token), state, "{token:?}");
            }
            // 公開の `poll` は、知らない番号も持ち主の違う印も `Lost`。
            for (generation, sequence, id) in [
                (generation, 2, id),
                (generation - 1, 1, id),
                (generation, 1, id + 1),
            ] {
                let token = SubmitToken::__backend_new(generation, sequence, id);
                assert_eq!(device.poll(token), CompletionState::Lost, "{token:?}");
            }
        });
        assert_calls(&calls, &[]);
    }

    // GL-300
    #[test]
    fn dropping_the_device_waits_only_when_a_submission_is_not_confirmed() {
        let deleted = [
            Row::passes(Call::Gl(GlCall::DeleteFramebuffers), "44"),
            Row::passes(Call::Gl(GlCall::DeleteFramebuffers), "33"),
            Row::passes(Call::Gl(GlCall::DeleteBuffers), "22"),
            Row::passes(Call::Gl(GlCall::DeleteVertexArrays), "11"),
        ];
        for confirmed in [false, true] {
            let answers: &[u64] = if confirmed { &[DONE] } else { &[PENDING] };
            let simulation = Simulation::new().answering(GET_SYNC, answers);
            let (fixture, device, [first, _second]) = Fixture::open(simulation, &[0, 0]);
            submit(&device, &[&first]).unwrap();
            device.free(first);
            let ((), calls) = fixture.during(|| drop(device));
            let expected: &[Row<'_>] = if confirmed {
                &[MARK, DELETE_62]
            } else {
                &[MARK, FINISH, DELETE_SYNC_81, DELETE_61, DELETE_62]
            };
            assert_calls(&calls, &[expected, &deleted].concat());
        }
    }

    // GL-303・GL-305
    #[test]
    fn a_wait_confirms_the_completion_with_the_state_and_the_errors() {
        let simulation = Simulation::new()
            .answering(WAIT, &[EXPIRED, SATISFIED])
            .answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        device.free(first);
        let limit = Some(Duration::from_millis(15));
        let (result, calls) = fixture.during(|| device.wait_submission(token, limit));
        assert_eq!(result, Ok(()));
        assert_calls(
            &calls,
            &[
                MARK,
                Row::passes(WAIT, "81 10000000"),
                MARK,
                Row::passes(WAIT, "81 5000000"),
                MARK,
                STATUS_81,
                DELETE_SYNC_81,
                READ_ERROR,
                DELETE_61,
            ],
        );
        // 確かめ終えた投入は、GL を呼ばずに返る。
        let (result, calls) = fixture.during(|| device.wait_submission(token, limit));
        assert_eq!(result, Ok(()));
        assert_calls(&calls, &[]);
        fixture.assert_errors_read();
    }

    // GL-305
    #[test]
    fn a_wait_that_runs_out_of_time_leaves_the_submission_pending() {
        let simulation = Simulation::new()
            .answering(WAIT, &[EXPIRED, SATISFIED])
            .answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let zero = Some(Duration::ZERO);
        let (result, calls) = fixture.during(|| device.wait_submission(token, zero));
        assert_eq!(result, Err(ContractError::Timeout));
        assert_calls(&calls, &[MARK, Row::passes(WAIT, "81 0"), MARK, READ_ERROR]);
        assert_eq!(device.submission_state(token), CompletionStateEx::Pending);
        assert_eq!(device.wait_submission(token, zero), Ok(()));
        fixture.assert_errors_read();
    }

    // GL-329
    #[test]
    fn every_wait_for_a_failed_submission_names_its_errors() {
        let simulation = Simulation::new()
            .answering(WAIT, &[SATISFIED])
            .answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0x0502, 0x0500, 0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        for _ in 0..2 {
            let expected = ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: "GL_INVALID_OPERATION, GL_INVALID_ENUM".to_owned(),
            };
            assert_eq!(device.wait_submission(token, None), Err(expected));
        }
        fixture.assert_errors_read();
    }

    // GL-354
    #[test]
    fn a_wait_on_a_lost_context_never_reports_completion() {
        // 待ちの結果と、sync の状態。
        for (waited, states) in [
            (SATISFIED, &[DONE][..]),
            (EXPIRED, &[]),
            (WAIT_FAILED, &[]),
            (0, &[]),
        ] {
            let simulation = Simulation::new()
                .answering(WAIT, &[waited])
                .answering(GET_SYNC, states);
            let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0x0507, 0]);
            let token = submit(&device, &[&first]).unwrap();
            let result = device.wait_submission(token, Some(Duration::ZERO));
            assert_eq!(result, Err(lost(&device)), "{waited:#X}");
            assert_eq!(device.confirmed_submission(), 0);
            fixture.assert_errors_read();
        }
    }

    // GL-329
    #[test]
    fn an_error_read_after_a_wait_ran_out_of_time_goes_to_the_next_submission() {
        let simulation = Simulation::new()
            .answering(WAIT, &[EXPIRED])
            .answering(GET_SYNC, &[PENDING, DONE, DONE]);
        let errors = [0, 0x0501, 0, 0, 0];
        let (fixture, device, [first, _]) = Fixture::open(simulation, &errors);
        let token = submit(&device, &[&first]).unwrap();
        let result = device.wait_submission(token, Some(Duration::ZERO));
        assert_eq!(result, Err(ContractError::Timeout));
        let next = submit(&device, &[&first]).unwrap();
        let state = device.submission_state(next);
        assert_eq!(state, CompletionStateEx::RuntimeError);
        assert_eq!(device.submission_state(token), CompletionStateEx::Complete);
        fixture.assert_errors_read();
    }

    #[test]
    fn a_wait_that_gl_refuses_names_the_result_and_the_errors() {
        let simulation = Simulation::new().answering(WAIT, &[WAIT_FAILED]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0x0501, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let expected = ContractError::BackendFailure {
            op: "wait_blocking",
            backend: BACKEND,
            detail: "the wait ended with Failed: GL_INVALID_VALUE".to_owned(),
        };
        assert_eq!(device.wait_submission(token, None), Err(expected));
        // device は使い続けられる。
        assert_eq!(device.check_not_lost(), Ok(()));
        fixture.assert_errors_read();
    }

    #[test]
    fn a_wait_for_a_token_the_device_did_not_return_calls_nothing() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[0]);
        submit(&device, &[&first]).unwrap();
        let (generation, id) = (device.generation(), device.id);
        let wait = |generation, sequence, id| {
            let token = SubmitToken::__backend_new(generation, sequence, id);
            device.wait_submission(token, None)
        };
        let ((), calls) = fixture.during(|| {
            for sequence in [0, 2] {
                let result = wait(generation, sequence, id);
                assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            }
            let result = wait(generation, 1, id + 1);
            assert_eq!(result, Err(ContractError::DeviceMismatch));
            let stale = ContractError::DeviceLost {
                generation: generation - 1,
            };
            assert_eq!(wait(generation - 1, 1, id), Err(stale));
        });
        assert_calls(&calls, &[]);
    }

    // GL-310
    #[test]
    fn waiting_for_idle_finishes_and_deletes_what_was_in_use() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0x0500, 0, 0, 0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        device.free(first);
        let (result, calls) = fixture.during(|| device.wait_idle());
        // 投入の失敗は、印の側で返す。
        assert_eq!(result, Ok(()));
        assert_calls(
            &calls,
            &[
                MARK,
                FINISH,
                READ_ERROR,
                STATUS_81,
                DELETE_SYNC_81,
                READ_ERROR,
                DELETE_61,
            ],
        );
        let state = device.submission_state(token);
        assert_eq!(state, CompletionStateEx::RuntimeError);
        // 投入が無くても、`glFinish` は呼ぶ。
        let (result, calls) = fixture.during(|| device.wait_idle());
        assert_eq!(result, Ok(()));
        assert_calls(&calls, &[MARK, FINISH, READ_ERROR]);
        fixture.assert_errors_read();

        let held = fixture.part.context.enter().unwrap();
        assert_eq!(device.wait_idle(), Err(ContractError::Timeout));
        drop(held);
    }

    // GL-354
    #[test]
    fn waiting_for_idle_on_a_lost_context_reports_the_loss() {
        // 完了を確かめていない投入の有無によらない。`GL_CONTEXT_LOST` と `GL_OUT_OF_MEMORY`。
        for submitted in [false, true] {
            for fatal in [0x0507, 0x0505] {
                let simulation = Simulation::new().answering(GET_SYNC, &[]);
                let errors: &[u64] = if submitted {
                    &[0, fatal, 0]
                } else {
                    &[fatal, 0]
                };
                let (fixture, device, [first, _]) = Fixture::open(simulation, errors);
                if submitted {
                    submit(&device, &[&first]).unwrap();
                }
                let (result, calls) = fixture.during(|| device.wait_idle());
                assert_eq!(result, Err(lost(&device)), "{submitted} {fatal:#X}");
                assert_calls(&calls, &[MARK, FINISH, READ_ERROR, READ_ERROR]);
                assert_eq!(device.confirmed_submission(), 0);
                fixture.assert_errors_read();
            }
        }
    }

    // GL-311
    #[test]
    fn one_timestamp_tick_is_one_nanosecond() {
        let (fixture, device, _buffers) = Fixture::open(Simulation::new(), &[]);
        let (period, calls) = fixture.during(|| device.timestamp_period());
        assert_eq!(period, Ok(1.0));
        assert_calls(&calls, &[]);
        device.lose();
        let ((), calls) = fixture.during(|| {
            assert_eq!(device.timestamp_period(), Err(lost(&device)));
            assert_eq!(device.wait_idle(), Err(lost(&device)));
            let token = SubmitToken::__backend_new(device.generation(), 1, device.id);
            assert_eq!(device.wait_submission(token, None), Err(lost(&device)));
        });
        assert_calls(&calls, &[]);
    }

    const PUSH: Call = Call::Gl(GlCall::PushDebugGroup);
    const POP: Row<'_> = Row::passes(Call::Gl(GlCall::PopDebugGroup), "");
    const POP_CALL: Call = Call::Gl(GlCall::PopDebugGroup);
    const GET_INTEGER: Call = Call::Gl(GlCall::GetIntegerv);
    const MESSAGE_LIMIT: Row<'_> = Row::passes(GET_INTEGER, "0x9143");
    const DEPTH: Row<'_> = Row::passes(GET_INTEGER, "0x826D");
    const DEPTH_LIMIT: Row<'_> = Row::passes(GET_INTEGER, "0x826C");

    /// 名前の上限 8 バイト・いまの深さ `depth`・深さの上限 4 を返し、debug の関数を使う device。
    fn open_named(depth: i32) -> (Fixture, GlDevice, [BufferHandle; 2]) {
        open_reading(depth, &[0; 8])
    }

    /// `open_named` で、開いた後に読む値を `errors` にする。
    fn open_reading(depth: i32, errors: &[u64]) -> (Fixture, GlDevice, [BufferHandle; 2]) {
        let integers = vec![
            (IntegerName::MAX_DEBUG_MESSAGE_LENGTH, 8),
            (IntegerName::DEBUG_GROUP_STACK_DEPTH, depth),
            (IntegerName::MAX_DEBUG_GROUP_STACK_DEPTH, 4),
        ];
        let values = GlValues {
            integers: integers.leak(),
            ..SAMPLE.gl
        };
        let limit = Duration::from_millis(20);
        // 2 回目の投入の保守が、1 回目の sync の状態を読む。
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING]);
        let (fixture, mut device, buffers) =
            Fixture::open_valued(values, limit, simulation, errors);
        device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
        (fixture, device, buffers)
    }

    /// `label` を名前にした記録先。
    fn named(device: &GlDevice, buffers: &[&BufferHandle], label: &str) -> CommandEncoder {
        let mut encoder = recorded(device, buffers);
        device.set_encoder_label(&mut encoder, label).unwrap();
        encoder
    }

    // GL-307
    #[test]
    fn a_labelled_recording_runs_inside_a_debug_group_of_its_name() {
        let (fixture, device, [first, second]) = open_named(1);
        let mut relabelled = named(&device, &[&first], "old");
        // 最後に付けた名前が残り、空の名前も名前にする。
        device.set_encoder_label(&mut relabelled, "new").unwrap();
        let encoders = vec![
            relabelled,
            recorded(&device, &[&second]),
            named(&device, &[], ""),
        ];
        let (result, calls) = fixture.during(|| device.submit_recorded(encoders, &[], &[]));
        result.unwrap();
        let push = Row::passes(PUSH, "0x824A \"new\"");
        let empty = Row::passes(PUSH, "0x824A \"\"");
        assert_calls(
            &calls,
            &[
                MARK,
                RESTORE,
                MESSAGE_LIMIT,
                DEPTH,
                DEPTH_LIMIT,
                READ_ERROR,
                push,
                READ_ERROR,
                BIND_61,
                POP,
                RESTORE,
                BIND_62,
                RESTORE,
                MESSAGE_LIMIT,
                DEPTH,
                DEPTH_LIMIT,
                READ_ERROR,
                empty,
                READ_ERROR,
                POP,
                SYNC,
                FLUSH,
                READ_ERROR,
            ],
        );
        assert_eq!(device.internal_counters().naming_failures(), 0);
    }

    // GL-71
    #[test]
    fn a_group_over_a_limit_is_counted_and_neither_started_nor_ended() {
        // 名前は 8 バイト未満、送る前の深さは上限の 4 未満まで。
        for (depth, label, started) in [
            (3, "1234567", true),
            (3, "12345678", false),
            (4, "a", false),
            (i32::MAX, "a", false),
        ] {
            let (fixture, device, [first, _]) = open_named(depth);
            let encoder = named(&device, &[&first], label);
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            result.unwrap();
            let count = |call| calls.iter().filter(|logged| logged.call == call).count();
            assert_eq!(count(PUSH), usize::from(started), "{depth} {label}");
            assert_eq!(count(POP_CALL), usize::from(started), "{depth} {label}");
            assert_eq!(count(Call::Gl(GlCall::BindBuffer)), 1);
            let failures = device.internal_counters().naming_failures();
            assert_eq!(failures, u64::from(!started), "{depth} {label}");
        }
    }

    // GL-71
    #[test]
    fn a_group_that_gl_refuses_is_counted_and_not_ended() {
        const GL_STACK_OVERFLOW: u64 = 0x0503;
        const GL_INVALID_ENUM: u64 = 0x0500;
        // 送る前のエラー・送った後のエラー・投入の後のエラーの順。
        for (errors, failed) in [
            (&[0, GL_STACK_OVERFLOW, 0, 0][..], false),
            (&[GL_INVALID_ENUM, 0, GL_STACK_OVERFLOW, 0, 0][..], true),
        ] {
            let (fixture, device, [first, _]) = open_reading(1, errors);
            let encoder = named(&device, &[&first], "a");
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            let token = result.unwrap();
            assert!(
                calls.iter().all(|logged| logged.call != POP_CALL),
                "{calls:?}"
            );
            assert_eq!(device.internal_counters().naming_failures(), 1);
            // 名前のエラーは投入の失敗にしない。前の命令のエラーは、この投入の失敗にする。
            let kept = device
                .lock_submissions()
                .failed
                .get(&token.sequence)
                .map(|failure| failure.detail.clone());
            let expected = failed.then(|| "GL_INVALID_ENUM".to_owned());
            assert_eq!(kept, expected);
            let unused = fixture.source.simulation.unused_answers();
            assert!(
                unused.iter().all(|(call, _)| *call != GET_ERROR),
                "{unused:?}"
            );
        }
    }

    #[test]
    fn a_fatal_error_from_the_group_call_loses_the_device() {
        let (fixture, device, [first, _]) = open_reading(1, &[0, u64::from(GL_CONTEXT_LOST), 0]);
        let encoder = named(&device, &[&first], "a");
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        assert_eq!(result.err(), Some(lost(&device)));
        let after = [POP_CALL, Call::Gl(GlCall::BindBuffer), FENCE_SYNC];
        assert!(
            calls.iter().all(|logged| !after.contains(&logged.call)),
            "{calls:?}"
        );
    }

    #[test]
    fn a_name_that_is_not_sent_is_accepted_and_makes_no_group() {
        let (fixture, mut device, [first, _]) = open_named(1);
        for labels in [
            Labels::new(DebugChoice::Skip, InstanceFlags::empty()),
            Labels::new(DebugChoice::Use, InstanceFlags::DISCARD_HAL_LABELS),
        ] {
            let mut encoder = recorded(&device, &[&first]);
            // 前に付けた名前は、送らない名前に置き換わる。
            device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
            device.set_encoder_label(&mut encoder, "old").unwrap();
            device.labels = labels;
            device.set_encoder_label(&mut encoder, "new").unwrap();
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            result.unwrap();
            assert!(calls.iter().all(|logged| logged.call != PUSH), "{calls:?}");
        }
    }

    #[test]
    fn a_label_is_checked_after_the_loss_and_the_encoder() {
        let (fixture, device, [first, _]) = open_named(1);
        let other = fixture.another();
        let mut own = named(&device, &[&first], "kept");
        let mut foreign = other.create_encoder();
        let mut unnumbered = CommandEncoder::__backend_new(0, None);
        let ((), calls) = fixture.during(|| {
            let set = |encoder: &mut CommandEncoder, label| device.set_encoder_label(encoder, label);
            assert_eq!(
                set(&mut foreign, "a\0b"),
                Err(ContractError::DeviceMismatch)
            );
            let zero = set(&mut unnumbered, "a\0b");
            assert!(
                matches!(&zero, Err(ContractError::InvalidArgument(text)) if text.contains("not open")),
                "{zero:?}"
            );
            let nul = set(&mut own, "a\0b");
            assert!(
                matches!(&nul, Err(ContractError::InvalidArgument(text)) if text.contains("NUL")),
                "{nul:?}"
            );
        });
        assert_calls(&calls, &[]);
        // 断った名前は、前の名前を変えない。
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![own], &[], &[]));
        result.unwrap();
        let kept = Row::passes(PUSH, "0x824A \"kept\"");
        assert_calls(&calls[6..7], &[kept]);
        let lost = device.lose();
        assert_eq!(device.set_encoder_label(&mut foreign, "a"), Err(lost));
    }

    #[test]
    fn a_dropped_recording_leaves_no_name() {
        let (_fixture, device, _) = open_named(1);
        let encoder = named(&device, &[], "a");
        let id = encoder.__backend_id();
        drop(encoder);
        assert_eq!(device.encoders.take_labels(&[id]), [None]);
    }

    #[test]
    fn label_delivery_needs_the_debug_functions_and_ignores_the_discard_flag() {
        let (empty, discard) = (InstanceFlags::empty(), InstanceFlags::DISCARD_HAL_LABELS);
        for (choice, flags, expected) in [
            (DebugChoice::Use, empty, CUSTOM_PORT_AVAILABLE),
            (DebugChoice::Use, discard, CUSTOM_PORT_AVAILABLE),
            (DebugChoice::Skip, empty, NOT_SUPPORTED),
        ] {
            let (fixture, first, _) = open_named(1);
            assert_eq!(first.query_ex(LABEL_DELIVERY), NOT_SUPPORTED);
            drop(first);
            let device = fixture.another_named(Labels::new(choice, flags));
            assert_eq!(device.query_ex(LABEL_DELIVERY), expected, "{choice:?}");
            assert_eq!(device.query(LABEL_DELIVERY), expected.level);
            assert_eq!(device.query_ex(CAPTURE_REGION), NOT_SUPPORTED);
        }
    }

    /// 通知先が受けた値。
    type Heard = Arc<Mutex<Vec<(u32, CompletionState)>>>;

    /// `heard` に `mark` と一緒に値を残す通知先を預ける。
    fn listen(device: &GlDevice, token: SubmitToken, heard: &Heard, mark: u32) {
        let heard = Arc::clone(heard);
        let callback = move |state| heard.lock().unwrap().push((mark, state));
        device.queue().on_complete(token, Box::new(callback));
    }

    #[test]
    fn the_queue_submits_and_tells_the_state() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let queue = device.queue();
        let (token, calls) = fixture.during(|| queue.submit(recorded(&device, &[&first]), &[]));
        let token = token.unwrap();
        assert_calls(&calls, &[MARK, RESTORE, BIND_61, SYNC, FLUSH, READ_ERROR]);
        assert_eq!(queue.poll(token), CompletionState::Pending);
        assert_eq!(queue.poll(token), CompletionState::Complete);
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Complete);
        let empty = queue.submit_many(vec![], &[], &[]);
        assert!(matches!(empty, Err(ContractError::InvalidArgument(_))));
        fixture.assert_errors_read();
    }

    #[test]
    fn a_failed_submission_is_lost_to_poll_and_a_runtime_error_to_poll_ex() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0x0502, 0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let queue = device.queue();
        assert_eq!(queue.poll(token), CompletionState::Lost);
        assert_eq!(queue.poll_ex(token), CompletionStateEx::RuntimeError);
        let heard = Heard::default();
        listen(&device, token, &heard, 1);
        assert_eq!(*heard.lock().unwrap(), [(1, CompletionState::Lost)]);
        fixture.assert_errors_read();
    }

    #[test]
    fn a_callback_waits_until_an_operation_sees_the_completion() {
        // 通知先を預ける 2 回と、1 回目の問合せの中の 2 回は、終わっていないと答える。
        let answers = [PENDING, PENDING, PENDING, PENDING, DONE];
        let simulation = Simulation::new().answering(GET_SYNC, &answers);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let heard = Heard::default();
        listen(&device, token, &heard, 1);
        listen(&device, token, &heard, 2);
        assert_eq!(*heard.lock().unwrap(), []);
        assert_eq!(device.queue().poll(token), CompletionState::Pending);
        assert_eq!(*heard.lock().unwrap(), []);
        // 状態の問合せが完了を確かめ、同じ呼び出しで預かった順に呼ぶ。
        assert_eq!(device.queue().poll(token), CompletionState::Complete);
        let complete = [
            (1, CompletionState::Complete),
            (2, CompletionState::Complete),
        ];
        assert_eq!(*heard.lock().unwrap(), complete);
        // 確かめ終えた投入は、GL を呼ばずにその場で呼ぶ。
        let ((), calls) = fixture.during(|| listen(&device, token, &heard, 3));
        assert_calls(&calls, &[]);
        assert_eq!(heard.lock().unwrap()[2], (3, CompletionState::Complete));
        // 同じ番号でも、別の device の印は `Lost`。
        let other = SubmitToken::__backend_new(device.generation(), token.sequence, device.id + 1);
        listen(&device, other, &heard, 4);
        assert_eq!(heard.lock().unwrap()[3], (4, CompletionState::Lost));
        fixture.assert_errors_read();
    }

    #[test]
    fn a_later_submission_that_sees_the_completion_calls_the_callback() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let heard = Heard::default();
        listen(&device, token, &heard, 1);
        assert_eq!(*heard.lock().unwrap(), []);
        let queue = device.queue();
        queue.submit(recorded(&device, &[]), &[]).unwrap();
        assert_eq!(*heard.lock().unwrap(), [(1, CompletionState::Complete)]);
        fixture.assert_errors_read();
    }

    #[test]
    fn a_callback_for_another_token_is_lost_without_calling_gl() {
        let (fixture, device, _) = Fixture::open(Simulation::new(), &[]);
        let heard = Heard::default();
        let other = SubmitToken::__backend_new(device.generation(), 1, device.id + 1);
        let unknown = SubmitToken::__backend_new(device.generation(), 7, device.id);
        let ((), calls) = fixture.during(|| {
            listen(&device, other, &heard, 1);
            listen(&device, unknown, &heard, 2);
        });
        assert_calls(&calls, &[]);
        let lost = [(1, CompletionState::Lost), (2, CompletionState::Lost)];
        assert_eq!(*heard.lock().unwrap(), lost);
    }

    /// 完了を確かめに行ってロストが分かったら、同じ呼び出しで `Lost` を渡す。順番が空いていないだけなら、預かったまま。
    #[test]
    fn a_loss_found_while_confirming_calls_the_callbacks_at_once() {
        let (fixture, device, [first, _]) = Fixture::open(Simulation::new(), &[0]);
        let token = submit(&device, &[&first]).unwrap();
        let heard = Heard::default();
        let context = &fixture.part.context;
        let turn = context.try_enter_now().unwrap();
        std::thread::scope(|scope| {
            scope
                .spawn(|| listen(&device, token, &heard, 1))
                .join()
                .unwrap();
        });
        drop(turn);
        assert_eq!(*heard.lock().unwrap(), []);
        // 同じ context の別の device がメモリ不足を見た。
        context.set_out_of_memory();
        listen(&device, token, &heard, 2);
        let lost = [(1, CompletionState::Lost), (2, CompletionState::Lost)];
        assert_eq!(*heard.lock().unwrap(), lost);
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn a_device_without_submissions_is_complete_without_calling_gl() {
        let (fixture, device, _) = Fixture::open(Simulation::new(), &[]);
        let (state, calls) = fixture.during(|| device.poll_device());
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls, &[]);
    }

    // CMD-175
    #[test]
    fn the_device_is_pending_while_any_submission_is() {
        // 1 回目の確かめでは、1 つ目だけが終わっている。
        let answers = [PENDING, DONE, PENDING, PENDING, DONE];
        let simulation = Simulation::new().answering(GET_SYNC, &answers);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0; 4]);
        submit(&device, &[&first]).unwrap();
        submit(&device, &[&first]).unwrap();
        assert_eq!(device.poll_device(), CompletionStateEx::Pending);
        assert_eq!(device.confirmed_submission(), 1);
        let (state, calls) = fixture.during(|| device.poll_device());
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls, &[MARK, STATUS_82, DELETE_SYNC_82, READ_ERROR]);
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn a_failure_is_told_by_the_device_call_that_confirms_it_and_not_again() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0x0501, 0, 0]);
        submit(&device, &[&first]).unwrap();
        assert_eq!(device.poll_device(), CompletionStateEx::Pending);
        assert_eq!(device.poll_device(), CompletionStateEx::RuntimeError);
        let (state, calls) = fixture.during(|| device.poll_device());
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls, &[]);
        #[cfg(feature = "native-blocking-wait")]
        assert_eq!(device.wait_device(None), Ok(()));
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn a_failure_of_a_finished_submission_is_told_by_the_first_device_call() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0x0501, 0, 0]);
        submit(&device, &[&first]).unwrap();
        assert_eq!(device.poll_device(), CompletionStateEx::RuntimeError);
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn a_submission_without_its_sync_is_not_part_of_the_device_calls() {
        let (fixture, device, _) = Fixture::open(Simulation::new(), &[]);
        // 別のスレッドの投入が、番号を取って sync を作る前の状態。
        let gl = device.enter().unwrap();
        assert_eq!(device.start_submission(&gl, &[Vec::new()]), Ok(1));
        drop(gl);
        let (state, calls) = fixture.during(|| device.poll_device());
        assert_eq!(state, CompletionStateEx::Complete);
        assert_calls(&calls, &[]);
        #[cfg(feature = "native-blocking-wait")]
        {
            let (result, calls) = fixture.during(|| device.wait_device(None));
            assert_eq!(result, Ok(()));
            assert_calls(&calls, &[]);
        }
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn the_device_state_does_not_wait_for_the_turn() {
        let limit = Duration::from_secs(10);
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open_within(limit, simulation, &[0, 0]);
        submit(&device, &[&first]).unwrap();
        let held = fixture.part.context.enter().unwrap();
        let start = std::time::Instant::now();
        let (state, calls) = fixture.during(|| device.poll_device());
        assert!(start.elapsed() < limit / 2);
        assert_eq!(state, CompletionStateEx::Pending);
        assert_calls(&calls, &[]);
        drop(held);
        assert_eq!(device.poll_device(), CompletionStateEx::Complete);
        fixture.assert_errors_read();
    }

    // CMD-175
    #[test]
    fn a_lost_device_is_lost_to_the_device_calls_and_calls_the_callbacks() {
        for submitted in [false, true] {
            let simulation = Simulation::new().answering(GET_SYNC, &[PENDING]);
            let errors: &[u64] = if submitted { &[0] } else { &[] };
            let (fixture, device, [first, _]) = Fixture::open(simulation, errors);
            let heard = Heard::default();
            if submitted {
                let token = submit(&device, &[&first]).unwrap();
                listen(&device, token, &heard, 1);
            }
            device.lose();
            let (state, calls) = fixture.during(|| device.poll_device());
            assert_eq!(state, CompletionStateEx::Lost);
            assert_calls(&calls, &[]);
            let expected: &[(u32, CompletionState)] = if submitted {
                &[(1, CompletionState::Lost)]
            } else {
                &[]
            };
            assert_eq!(*heard.lock().unwrap(), expected);
            #[cfg(feature = "native-blocking-wait")]
            {
                let (result, calls) = fixture.during(|| device.wait_device(None));
                assert_eq!(result, Err(lost(&device)));
                assert_calls(&calls, &[]);
            }
        }
    }

    // CMD-175
    #[test]
    fn a_loss_found_by_a_device_call_is_reported_by_it() {
        let simulation = Simulation::new().answering(GET_SYNC, &[DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0x0507, 0]);
        submit(&device, &[&first]).unwrap();
        assert_eq!(device.poll_device(), CompletionStateEx::Lost);
        fixture.assert_errors_read();
    }

    /// `free` は通知先を呼ばないので、完了を確かめた後も通知先が残る。
    fn confirmed_with_a_waiting_callback(heard: &Heard) -> (Fixture, GlDevice) {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, second]) = Fixture::open(simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        listen(&device, token, heard, 1);
        device.free(second);
        assert_eq!(device.confirmed_submission(), 1);
        assert_eq!(*heard.lock().unwrap(), []);
        (fixture, device)
    }

    // CMD-175
    #[test]
    fn a_device_call_with_nothing_to_check_calls_the_callbacks_that_are_left() {
        let heard = Heard::default();
        let (_fixture, device) = confirmed_with_a_waiting_callback(&heard);
        assert_eq!(device.poll_device(), CompletionStateEx::Complete);
        assert_eq!(*heard.lock().unwrap(), [(1, CompletionState::Complete)]);
    }

    // CMD-175
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_device_wait_with_nothing_to_wait_for_calls_the_callbacks_that_are_left() {
        let heard = Heard::default();
        let (fixture, device) = confirmed_with_a_waiting_callback(&heard);
        let (result, calls) = fixture.during(|| device.wait_device(Some(Duration::ZERO)));
        assert_eq!(result, Ok(()));
        assert_calls(&calls, &[]);
        assert_eq!(*heard.lock().unwrap(), [(1, CompletionState::Complete)]);
    }

    /// `ClientWaitSync` を呼んだ回数。
    #[cfg(feature = "native-blocking-wait")]
    fn waits(calls: &[Logged]) -> usize {
        calls.iter().filter(|logged| logged.call == WAIT).count()
    }

    // CMD-175
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_device_wait_names_the_first_failure_after_waiting_for_the_rest() {
        // 2 つ目も失敗した投入のときは、番号の小さい方の名前を返す。
        for second_errors in [&[0][..], &[0x0500, 0]] {
            let simulation = Simulation::new()
                .answering(WAIT, &[SATISFIED, SATISFIED])
                .answering(GET_SYNC, &[PENDING, DONE, PENDING, DONE]);
            let errors = [&[0x0501, 0], second_errors, &[0, 0]].concat();
            let (fixture, device, [first, _]) = Fixture::open(simulation, &errors);
            submit(&device, &[&first]).unwrap();
            submit(&device, &[&first]).unwrap();
            let expected = ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: "GL_INVALID_VALUE".to_owned(),
            };
            let (result, calls) = fixture.during(|| device.wait_device(None));
            assert_eq!(result, Err(expected));
            assert_eq!(waits(&calls), 2);
            assert_eq!(device.confirmed_submission(), 2);
            fixture.assert_errors_read();
        }
    }

    // CMD-175
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_device_wait_that_runs_out_of_time_does_not_wait_for_the_rest() {
        let simulation = Simulation::new()
            .answering(WAIT, &[EXPIRED])
            .answering(GET_SYNC, &[PENDING]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0, 0]);
        submit(&device, &[&first]).unwrap();
        submit(&device, &[&first]).unwrap();
        let (result, calls) = fixture.during(|| device.wait_device(Some(Duration::ZERO)));
        assert_eq!(result, Err(ContractError::Timeout));
        assert_eq!(waits(&calls), 1);
        assert_eq!(device.confirmed_submission(), 0);
        fixture.assert_errors_read();
    }

    // CMD-175
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_device_wait_leaves_out_what_is_submitted_after_the_call() {
        let simulation = Simulation::new()
            .answering(WAIT, &[SATISFIED])
            .answering(GET_SYNC, &[PENDING, DONE]);
        let (fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0, 0]);
        let device = Arc::new(device);
        let token = submit(&device, &[&first]).unwrap();
        // 1 つ目の待ちの中で呼ぶ通知先が、次の投入をする。
        let again = Arc::clone(&device);
        let callback = move |_| {
            submit(&again, &[]).unwrap();
        };
        device.queue().on_complete(token, Box::new(callback));
        let (result, calls) = fixture.during(|| device.wait_device(None));
        assert_eq!(result, Ok(()));
        assert_eq!(waits(&calls), 1);
        assert_eq!(device.lock_submissions().last, 2);
        assert_eq!(device.confirmed_submission(), 1);
        fixture.assert_errors_read();
    }

    #[test]
    fn dropping_the_device_calls_every_callback_that_is_left() {
        for (state, expected) in [
            (PENDING, CompletionState::Lost),
            (DONE, CompletionState::Complete),
        ] {
            let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, state]);
            let errors: &[u64] = if state == DONE { &[0, 0] } else { &[0] };
            let (_fixture, device, [first, _]) = Fixture::open(simulation, errors);
            let token = submit(&device, &[&first]).unwrap();
            let heard = Heard::default();
            listen(&device, token, &heard, 1);
            assert_eq!(*heard.lock().unwrap(), []);
            drop(device);
            assert_eq!(*heard.lock().unwrap(), [(1, expected)]);
        }
    }

    #[test]
    fn a_panicking_callback_does_not_stop_the_others() {
        let simulation = Simulation::new().answering(GET_SYNC, &[PENDING, PENDING, DONE]);
        let (_fixture, device, [first, _]) = Fixture::open(simulation, &[0, 0]);
        let token = submit(&device, &[&first]).unwrap();
        let heard = Heard::default();
        device
            .queue()
            .on_complete(token, Box::new(|_| panic!("callback")));
        listen(&device, token, &heard, 2);
        let polled = catch_unwind(AssertUnwindSafe(|| device.queue().poll(token)));
        assert!(polled.is_err());
        assert_eq!(*heard.lock().unwrap(), [(2, CompletionState::Complete)]);
    }

    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_blocking_wait_repeats_after_the_longest_wait_of_gl() {
        // 1 回の待ちは、10 ミリ秒の区切り 215 回まで。
        const SLICES: usize = 215;
        let waits = |log: &[Logged]| log.iter().filter(|logged| logged.call == WAIT).count();
        let over = FENCE_WAIT_LIMIT + Duration::from_millis(10);
        for (timeout, expired, expected) in [
            (Some(Duration::ZERO), 1, Err(ContractError::Timeout)),
            // 模擬の待ちは時間を使わないので、時間は余っている。
            (Some(over), SLICES, Ok(())),
            (None, SLICES * 2, Ok(())),
        ] {
            let mut answers = vec![EXPIRED; expired];
            let done = expected.is_ok();
            answers.extend(done.then_some(SATISFIED));
            let states: &[u64] = if done { &[DONE] } else { &[] };
            let simulation = Simulation::new()
                .answering(WAIT, &answers)
                .answering(GET_SYNC, states);
            let (fixture, device, [first, _]) = Fixture::open(simulation, &[0; 8]);
            let token = submit(&device, &[&first]).unwrap();
            let queue = device.queue();
            let (result, calls) = fixture.during(|| queue.wait_blocking(token, timeout));
            assert_eq!(result, expected, "{timeout:?}");
            assert_eq!(waits(&calls), answers.len(), "{timeout:?}");
        }
    }

    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn a_blocking_wait_counts_only_the_time_that_has_passed() {
        let seconds = Duration::from_secs;
        let rest = Duration::from_millis(10);
        // 1 回の待ちで `step` だけ進む時計で、待ちに渡した時間を集める。
        let parts = |timeout, step| {
            let now = std::cell::Cell::new(Duration::ZERO);
            let mut parts = Vec::new();
            let result = repeat_wait(
                Some(timeout),
                || now.get(),
                |part| {
                    parts.push(part.unwrap());
                    now.set(now.get() + step);
                    Err(ContractError::Timeout)
                },
            );
            assert_eq!(result, Err(ContractError::Timeout));
            parts
        };
        let limit = FENCE_WAIT_LIMIT;
        assert_eq!(parts(limit + rest, limit), [limit, rest]);
        // 順番が 1 秒来なかった待ち。
        assert_eq!(
            parts(seconds(3), seconds(1)),
            [limit, seconds(2), seconds(1)]
        );
        // 順番を待って、渡した時間より遅く戻った待ち。
        assert_eq!(parts(seconds(3), seconds(6)), [limit]);
    }
}
