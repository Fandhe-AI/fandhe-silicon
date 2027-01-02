//! GL の device の問合せの組の作成と破棄と、問合せの命令の記録と実行（TASK-2695・TASK-2696 のポインタ）。
//!
//! 記録は GL を呼ばず、context の順番も取らない。query を初期化する命令は、GL に無いので記録しない。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

use fandhe_silicon_core::execution::{
    QUERY_SIZE, validate_query_resolve, validate_query_set_count,
};
use fandhe_silicon_core::memory::{UsageRole, validate_usage_for_role};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType, RecordedUse};

use super::super::buffer::target_of;
use super::super::encoder::{Command, open_query};
use super::super::gl::{NoResultBuffer, Query};
use super::super::query::{self, Target};
use super::transfers::{check_operand, gl_span, range_within};
use super::*;

const OP: &str = "create_query_set";
const RESOLVE_OP: &str = "resolve_query_set";

/// 解決先の用途の照らし。外れた文言の先頭に操作の名前を付ける。
fn check_resolve_usage(usage: BufferUsage) -> Result<(), ContractError> {
    let checked = validate_usage_for_role(usage, UsageRole::QueryResolveDestination);
    checked.map_err(|error| match error {
        ContractError::InvalidArgument(message) => {
            ContractError::InvalidArgument(format!("{RESOLVE_OP}: {message}"))
        }
        other => other,
    })
}

/// 問合せの組の識別子の源。
static NEXT_QUERY_SET_ID: AtomicU64 = AtomicU64::new(1);

/// 識別子を 1 つ取る。尽きていれば、操作 `op` の失敗を返す。
fn next_id(op: &'static str) -> Result<u64, ContractError> {
    take_next(&NEXT_QUERY_SET_ID).ok_or_else(|| ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "query set id space is exhausted".to_owned(),
    })
}

/// 発行済みの組 1 つ。
struct LiveQuerySet {
    /// ハンドルの識別子。
    id: u64,
    /// ハンドルに載せた世代。
    generation: u64,
    target: Target,
    /// 添字の順。
    names: Vec<Query>,
    /// 添字の順。結果を読める query は真。実行した命令で変える。
    written: Vec<bool>,
    /// 実行して、まだ終えていない遮蔽の問合せの添字。
    begun: Option<u32>,
    /// 使う命令を送った最後の投入。無ければ 0。
    last_use: u64,
}

/// 問合せの組の表。
#[derive(Default)]
pub(super) struct QuerySets {
    /// 発行済みの組。鍵はハンドルの識別子。
    live: BTreeMap<u64, LiveQuerySet>,
    /// 破棄を受け付けて、GL から消していない組。
    doomed: Vec<LiveQuerySet>,
}

impl QuerySets {
    /// 破棄を受け付けた組のうち、使った投入の完了を確かめた組を GL から消す。`confirmed` は、確かめた最後の投入。
    pub(super) fn delete_doomed(&mut self, gl: &Current<'_>, confirmed: u64) {
        let unused = |set: &mut LiveQuerySet| set.last_use <= confirmed;
        for set in self.doomed.extract_if(.., unused) {
            delete(gl, set.names);
        }
    }

    /// 持っている組を全部 GL から消す。使っている投入が残っていないときに呼ぶ。
    pub(super) fn delete_all(self, gl: &Current<'_>) {
        for set in self.doomed.into_iter().chain(self.live.into_values()) {
            delete(gl, set.names);
        }
    }

    /// 使う命令を送った最後の投入を書く欄。発行済みでなければ `None`。
    pub(super) fn last_use(&mut self, id: u64) -> Option<&mut u64> {
        self.live.get_mut(&id).map(|set| &mut set.last_use)
    }

    /// 識別子の組。破棄を受け付けていても、消すまでは在る。消した後と知らない識別子では panic する。
    fn get(&self, id: u64) -> &LiveQuerySet {
        let doomed = || self.doomed.iter().find(|set| set.id == id);
        self.live
            .get(&id)
            .or_else(doomed)
            .expect("a checked query set stays while the turn is held")
    }

    /// `get` の、書き込める借用。
    fn get_mut(&mut self, id: u64) -> &mut LiveQuerySet {
        let doomed = &mut self.doomed;
        self.live
            .get_mut(&id)
            .or_else(|| doomed.iter_mut().find(|set| set.id == id))
            .expect("a checked query set stays while the turn is held")
    }

    /// `id` の組の `index` 番の query で、遮蔽の問合せを始める。
    pub(super) fn begin(&mut self, gl: &Current<'_>, id: u64, index: u32) {
        let set = self.get_mut(id);
        gl.begin_query(set.target, &set.names[index as usize]);
        set.written[index as usize] = false;
        set.begun = Some(index);
    }

    /// `id` の組で始めた遮蔽の問合せを終える。
    pub(super) fn end(&mut self, gl: &Current<'_>, id: u64) {
        let set = self.get_mut(id);
        gl.end_query(set.target);
        if let Some(index) = set.begun.take() {
            set.written[index as usize] = true;
        }
    }

    /// `id` の組の `index` 番の query に時刻を書く。関数の無い context の投入は、先に断ってある。
    pub(super) fn write_timestamp(&mut self, gl: &Current<'_>, id: u64, index: u32) {
        let set = self.get_mut(id);
        gl.write_timestamp(&set.names[index as usize])
            .expect("start_submission refuses a context without the function");
        set.written[index as usize] = true;
    }

    /// `id` の組の `first` 番から `count` 個のうち、結果を読める query の結果を、`into` の先頭から添字の順に 8 バイトずつ書かせる。
    ///
    /// 書いていない query と、始めたままの query は読まず、`into` のその場所を変えない。添字か位置が表せない・
    /// 組の外なら、GL を呼ばずに `NoResultBuffer`。
    fn write_results(
        &self,
        gl: &Current<'_>,
        id: u64,
        into: &super::super::gl::Buffer,
        first: u32,
        count: u32,
    ) -> Result<(), NoResultBuffer> {
        let set = self.get(id);
        let mut results: Vec<(&Query, u32)> = Vec::new();
        for at in 0..count {
            let index = first
                .checked_add(at)
                .and_then(|index| usize::try_from(index).ok());
            let slot =
                index.and_then(|index| Some((set.names.get(index)?, set.written.get(index)?)));
            let (name, &written) = slot.ok_or(NoResultBuffer)?;
            if written {
                let offset = u64::from(at).checked_mul(QUERY_SIZE);
                let offset = offset.and_then(|offset| u32::try_from(offset).ok());
                results.push((name, offset.ok_or(NoResultBuffer)?));
            }
        }
        gl.write_results_to_buffer(into, &results)
    }

    /// `id` の組の `first` 番から `count` 個の query の名前の写し。読まない場所は `None`。範囲が組の外なら `None`。
    ///
    /// 読まないのは、書いていない query と、始めたままの query。
    fn readable(&self, id: u64, first: u32, count: u32) -> Option<Vec<Option<Query>>> {
        let set = self.get(id);
        let start = usize::try_from(first).ok()?;
        let end = start.checked_add(usize::try_from(count).ok()?)?;
        let names = set.names.get(start..end)?;
        let written = set.written.get(start..end)?;
        let readable = names.iter().zip(written);
        Some(
            readable
                .map(|(query, &written)| written.then(|| query.copied()))
                .collect(),
        )
    }
}

/// query の結果を CPU 側へ読み、1 件 8 バイトで並びの順に並べる。`None` の場所は 0。結果が出るまで戻らない。
fn read_results(gl: &Current<'_>, queries: &[Option<Query>]) -> Vec<u8> {
    queries
        .iter()
        .flat_map(|query| {
            let value = query.as_ref().map_or(0, |query| gl.query_result(query));
            value.to_ne_bytes()
        })
        .collect()
}

/// 1 つの組の query を全部消す。
fn delete(gl: &Current<'_>, names: Vec<Query>) {
    for name in names {
        gl.delete_query(name);
    }
}

/// 問合せの組の数。query の数ではない。公開の計数器には載せない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QuerySetCounts {
    /// 発行済み。
    pub(super) live: usize,
    /// 破棄を受け付けて、消していないもの。
    pub(super) pending: usize,
}

impl GlDevice {
    /// 表の錠を取る。扱いは `lock_buffers` と同じ。
    pub(super) fn lock_query_sets(&self) -> MutexGuard<'_, QuerySets> {
        self.query_sets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `desc.count` 個の query を持つ組を作る。1 つでも作れなければ、作った分を消して失敗を返す。
    ///
    /// - 1〜4096 でない個数は `InvalidArgument`、`query::target` が断る種類はそのエラー。どちらも GL を呼ばない。
    /// - `Timestamp` を使える context かは見ない。
    /// - 名前（`desc.label`）は GL へ送らない。query は、使うまで GL の物でないため。途中の NUL は `InvalidArgument`。
    /// - 順番・溜まっていたエラー・作成の失敗の扱いは、バッファの `allocate` と同じ。
    pub(super) fn create_query_set(
        &self,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<QuerySetHandle, ContractError> {
        self.check_not_lost()?;
        validate_query_set_count(desc.count)?;
        let target = query::target(desc.ty, self.context)?;
        self.prepare_label(desc.label)?;
        let id = next_id(OP)?;

        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        self.keep_earlier_errors(OP, &gl)?;
        let names: Vec<Query> = (0..desc.count).map_while(|_| gl.create_query()).collect();
        let errors = read_errors(&gl);
        if names.len() < desc.count as usize || !errors.is_empty() {
            delete(&gl, names);
            return Err(self.allocation_failure(OP, &errors));
        }

        let generation = self.generation();
        let set = LiveQuerySet {
            id,
            generation,
            target,
            names,
            written: vec![false; desc.count as usize],
            begun: None,
            last_use: 0,
        };
        self.lock_query_sets().live.insert(id, set);
        Ok(QuerySetHandle::__backend_new(
            generation, id, self.id, desc.ty, desc.count,
        ))
    }

    /// 組を破棄する。この device の表に無いハンドルでは何もしない。
    ///
    /// 待たない。送った命令が使っているときと、順番が取れないときの扱いは、バッファの解放と同じ。
    pub(super) fn destroy_query_set(&self, handle: &QuerySetHandle) {
        {
            let mut sets = self.lock_query_sets();
            let id = handle.__backend_id();
            let known = sets.live.get(&id).is_some_and(|set| {
                handle.__backend_device_id() == self.id
                    && handle.__backend_generation() == set.generation
            });
            if !known {
                return;
            }
            if let Some(set) = sets.live.remove(&id) {
                sets.doomed.push(set);
            }
        }
        self.flush_doomed();
    }

    /// `encoder` の記録に、`set` の `index` 番の query で遮蔽の問合せを始める命令を足す。
    ///
    /// - 始めた問合せは、同じ記録の中で `end_query` で終える。終えていない記録の投入は断る。
    /// - エラーは順に、`encoder` が記録中でない（`InvalidArgument`）、ロスト（`DeviceLost`）、ほかの device の組
    ///   （`DeviceMismatch`）、表に無い組・遮蔽でない組・個数以上の `index`・この記録の問合せが始まっている
    ///   （`InvalidArgument`）。失敗すると、何も足さない。
    pub(super) fn begin_query(
        &self,
        encoder: &mut CommandEncoder,
        set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.encoders
            .record_with(encoder.__backend_id(), |recorded| {
                let set = self.check_query(set, QueryType::Occlusion, index)?;
                if open_query(recorded).is_some() {
                    return Err(ContractError::InvalidArgument(
                        "a query is already open in this recording".to_owned(),
                    ));
                }
                Ok(Command::BeginQuery { set, index })
            })?;
        encoder.__backend_record();
        Ok(())
    }

    /// `encoder` の記録に、始まっている遮蔽の問合せを終える命令を足す。
    ///
    /// 記録中でない・始まっている問合せが無いときは `InvalidArgument`、ロストの後は `DeviceLost`。失敗すると、何も足さない。
    pub(super) fn end_query(&self, encoder: &mut CommandEncoder) -> Result<(), ContractError> {
        self.encoders
            .record_with(encoder.__backend_id(), |recorded| {
                self.check_not_lost()?;
                let set = open_query(recorded).ok_or_else(|| {
                    ContractError::InvalidArgument("no query is open in this recording".to_owned())
                })?;
                Ok(Command::EndQuery { set })
            })?;
        encoder.__backend_record();
        Ok(())
    }

    /// `encoder` の記録に、`set` の `index` 番の query へ時刻を書く命令を足す。
    ///
    /// エラーは `begin_query` と同じ順で、種類は時刻でない組を断り、始まっている問合せは照らさない。
    pub(super) fn write_timestamp(
        &self,
        encoder: &mut CommandEncoder,
        set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError> {
        self.encoders.record_with(encoder.__backend_id(), |_| {
            let set = self.check_query(set, QueryType::Timestamp, index)?;
            Ok(Command::WriteTimestamp { set, index })
        })?;
        encoder.__backend_record();
        Ok(())
    }

    /// `ty` の組の `index` 番の query が在ることを照らし、組の識別子を返す。種類と個数は、ハンドルでなく表のもの。
    pub(super) fn check_query(
        &self,
        handle: &QuerySetHandle,
        ty: QueryType,
        index: u32,
    ) -> Result<u64, ContractError> {
        self.check_not_lost()?;
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let id = handle.__backend_id();
        let sets = self.lock_query_sets();
        let set = sets
            .live
            .get(&id)
            .filter(|set| set.generation == handle.__backend_generation())
            .ok_or_else(|| unknown("query set"))?;
        if (set.target == Target::Timestamp) != (ty == QueryType::Timestamp) {
            return Err(ContractError::InvalidArgument(format!(
                "the query set does not hold {ty:?} queries"
            )));
        }
        if index as usize >= set.names.len() {
            return Err(ContractError::InvalidArgument(format!(
                "query index {index} is out of range for a set of {} queries",
                set.names.len()
            )));
        }
        Ok(id)
    }

    /// `encoder` の記録に、`set` の `first_query` 番から `query_count` 個の結果を `destination` へ解決する命令を足す。
    /// GL は呼ばない。個数 0 は、下の 1〜6 を通した後に何も足さない。
    ///
    /// 照らす順は次のとおり。失敗すると、何も足さない。
    ///
    /// 1. 記録先が記録中（`InvalidArgument`）
    /// 2. ロストしていない（`DeviceLost`）
    /// 3. 組がこの device のもの（`DeviceMismatch`）で、表にある（`InvalidArgument`）
    /// 4. 解決先の device・世代・表・大きさ（`record_clear` と同じ）
    /// 5. 解決先の用途が `QUERY_RESOLVE` を含む（`InvalidArgument`）
    /// 6. 範囲・offset の整列・解決先の長さ（`validate_query_resolve`。`InvalidArgument`）
    /// 7. 解決先が、完了を確かめていない解決の解決先でない（`InvalidArgument`）
    pub(super) fn resolve_query_set(
        &self,
        encoder: &mut CommandEncoder,
        set: &QuerySetHandle,
        first_query: u32,
        query_count: u32,
        destination: &BufferHandle,
        destination_offset: u64,
    ) -> Result<(), ContractError> {
        self.encoders.check_open(encoder.__backend_id())?;
        self.check_not_lost()?;
        if set.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let set_id = set.__backend_id();
        let set_count = self
            .lock_query_sets()
            .live
            .get(&set_id)
            .filter(|live| live.generation == set.__backend_generation())
            .map(|live| live.names.len() as u32)
            .ok_or_else(|| unknown("query set"))?;
        let operand = self.operand(&self.lock_buffers(), destination);
        let entry = check_operand(operand)?;
        check_resolve_usage(entry.usage)?;
        validate_query_resolve(
            set_count,
            QUERY_SIZE,
            first_query,
            query_count,
            entry.byte_len,
            destination_offset,
        )?;
        if query_count == 0 {
            return Ok(());
        }
        let use_as_destination = RecordedUse::Resolve {
            destination: entry.id,
        };
        self.lock_buffers()
            .resolves
            .check_submission(&[use_as_destination])?;
        let command = Command::ResolveQuerySet {
            set: set_id,
            first: first_query,
            count: query_count,
            buffer: entry.id,
            offset: destination_offset,
        };
        self.encoders.record(encoder.__backend_id(), command)?;
        encoder.__backend_record();
        Ok(())
    }

    /// query の結果を GL の buffer へ書かせられるか。デスクトップの context で、拡張の一方があるとき。
    ///
    /// 最初の 1 回だけ拡張を読む。順番を取っている間に呼ぶ。
    pub(super) fn has_query_result_buffer(&self, gl: &Current<'_>) -> bool {
        *self.query_result_buffer.get_or_init(|| {
            matches!(self.context, ContextVersion::Desktop(..))
                && gl.extensions().is_some_and(|extensions| {
                    query::RESULT_BUFFER_EXTENSIONS
                        .iter()
                        .any(|name| extensions.iter().any(|listed| listed == name))
                })
        })
    }

    /// `ResolveQuerySet` の実行。書いていない query の場所は 0 になる。
    ///
    /// - GL の buffer を持つ解決先で、query の結果を buffer へ書かせられる context では、0 で作った一時の buffer に
    ///   書かせて写す。ほかは CPU 側へ読み、GL の buffer か CPU 側のメモリへ書く。読みは、結果が出るまで戻らない。
    ///
    /// `Err` は、解決先へ何も写さなかったときの操作の名前。
    pub(super) fn run_resolve(
        &self,
        gl: &Current<'_>,
        set: u64,
        first: u32,
        count: u32,
        id: u64,
        offset: u64,
    ) -> Result<(), &'static str> {
        let has_name = self.lock_buffers().name(id).is_some();
        if has_name && self.has_query_result_buffer(gl) {
            return self.copy_results(gl, set, first, count, id, offset);
        }
        // 読みは結果を待つので、バッファの錠の外で行う。順番を持つ間は、解決先は消えない。
        // 問合せの組の錠は名前を写す間だけ持つ。順番を持つ間は、写した名前の query は GL から消されない。
        let queries = self.lock_query_sets().readable(set, first, count);
        let bytes = read_results(gl, &queries.ok_or(RESOLVE_OP)?);
        let mut buffers = self.lock_buffers();
        let buffer = buffers.held_mut(id);
        let size = u64::from(count) * QUERY_SIZE;
        let range = range_within(offset, size, buffer.byte_len).ok_or(RESOLVE_OP)?;
        let Some(name) = &buffer.name else {
            let memory = buffer.memory.as_mut();
            memory
                .and_then(|memory| memory.bytes_mut().ok())
                .and_then(|bytes| bytes.get_mut(range))
                .ok_or(RESOLVE_OP)?
                .copy_from_slice(&bytes);
            return Ok(());
        };
        let (offset, _) = gl_span(&range).ok_or(RESOLVE_OP)?;
        let target = target_of(buffer.usage);
        gl.bind_buffer(target, Some(name));
        gl.write_buffer(target, offset, &bytes);
        gl.bind_buffer(target, None);
        Ok(())
    }

    /// 0 で作った一時の buffer に結果を書かせ、解決先の範囲へ写す。解決先は GL の buffer を持つこと。
    fn copy_results(
        &self,
        gl: &Current<'_>,
        set: u64,
        first: u32,
        count: u32,
        id: u64,
        offset: u64,
    ) -> Result<(), &'static str> {
        // 表の錠を持つ理由と順は `run_clear` と同じ。問合せの組の錠は、バッファの錠の後に取る。
        let buffers = self.lock_buffers();
        let buffer = buffers.held(id);
        let size = u64::from(count) * QUERY_SIZE;
        let range = range_within(offset, size, buffer.byte_len).ok_or(RESOLVE_OP)?;
        let name = buffer.name.as_ref().ok_or(RESOLVE_OP)?;
        let (offset, size) = gl_span(&range).ok_or(RESOLVE_OP)?;
        let staging = gl.create_buffer().ok_or(RESOLVE_OP)?;
        // 中身を決めないと、読まない query の場所の、前の持ち主のバイトが解決先へ写る。
        gl.fill_buffer(&staging, &vec![0; range.len()]);
        let written = self
            .lock_query_sets()
            .write_results(gl, set, &staging, first, count);
        if written.is_ok() {
            let target = target_of(buffer.usage);
            // `fill_buffer` が `staging` を `GL_COPY_READ_BUFFER` に束縛したままにしている。
            gl.bind_buffer(target, Some(name));
            gl.copy_to_buffer(target, 0, offset, size);
            gl.bind_buffer(target, None);
        }
        gl.delete_buffer(staging);
        written.map_err(|NoResultBuffer| RESOLVE_OP)
    }

    /// 問合せの組の数。
    pub(super) fn query_set_counts(&self) -> QuerySetCounts {
        let sets = self.lock_query_sets();
        QuerySetCounts {
            live: sets.live.len(),
            pending: sets.doomed.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx};
    use fandhe_silicon_core::execution::PipelineStatisticsFlags;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    #[cfg(feature = "native-blocking-wait")]
    use fandhe_silicon_core::query_set::ResolveDestinationState;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile;
    use super::*;

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GEN_QUERIES: Call = Call::Gl(GlCall::GenQueries);
    const DELETE_QUERIES: Call = Call::Gl(GlCall::DeleteQueries);
    const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    const CREATE: Row<'_> = Row::passes(GEN_QUERIES, "");
    const DELETE_71: Row<'_> = Row::passes(DELETE_QUERIES, "71");
    const DELETE_72: Row<'_> = Row::passes(DELETE_QUERIES, "72");

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `errors` は、`devices` 個の device を開いた後に読む値。
        fn new(devices: usize, simulation: Simulation, errors: &[u64]) -> Self {
            Self::with_values(SAMPLE.gl, devices, simulation, errors)
        }

        fn with_values(
            values: GlValues,
            devices: usize,
            simulation: Simulation,
            errors: &[u64],
        ) -> Self {
            let simulation = (0..devices)
                .fold(simulation, |simulation, _| {
                    simulation
                        .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                        .answering(Call::Gl(GlCall::GenBuffers), &[22])
                        .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                })
                .answering(GET_ERROR, &[&vec![0; devices], errors].concat());
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(Duration::from_millis(20))));
            Self { source, part }
        }

        fn open(&self, context: ContextVersion) -> GlDevice {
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
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }

        #[track_caller]
        fn assert_all_used(&self) {
            assert_eq!(self.source.simulation.unused_answers(), []);
            assert_eq!(self.source.simulation.unused_failures(), []);
        }
    }

    const ES: ContextVersion = ContextVersion::Es((3, 0));
    /// 模擬の値の版（`SAMPLE`）。
    const DESKTOP: ContextVersion = ContextVersion::Desktop((4, 6), ContextProfile::Core);

    /// 2 つの query を持つ組。
    fn pair() -> QuerySetDescriptor<'static> {
        QuerySetDescriptor::new(QueryType::Occlusion, 2)
    }

    fn counts(device: &GlDevice) -> [usize; 2] {
        let QuerySetCounts { live, pending } = device.query_set_counts();
        [live, pending]
    }

    /// 名前 71・72 の遮蔽の組と、名前 73・74 の時刻の組を持つ device。`errors` は、作った後に読む値。
    fn open_with_both_kinds(
        simulation: Simulation,
        errors: &[u64],
    ) -> (Fixture, GlDevice, [QuerySetHandle; 2]) {
        open_with_both_kinds_on(SAMPLE.gl, DESKTOP, simulation, errors)
    }

    /// `values` を返す `context` の版の、`open_with_both_kinds`。
    fn open_with_both_kinds_on(
        values: GlValues,
        context: ContextVersion,
        simulation: Simulation,
        errors: &[u64],
    ) -> (Fixture, GlDevice, [QuerySetHandle; 2]) {
        let simulation = simulation.answering(GEN_QUERIES, &[71, 72, 73, 74]);
        let fixture = Fixture::with_values(values, 1, simulation, &[&[0; 4], errors].concat());
        let device = fixture.open(context);
        let sets = [QueryType::Occlusion, QueryType::Timestamp].map(|ty| {
            let desc = QuerySetDescriptor::new(ty, 2);
            device.create_query_set(&desc).unwrap()
        });
        (fixture, device, sets)
    }

    /// `encoder` の記録を取り出す。
    fn finish(device: &GlDevice, encoder: &CommandEncoder) -> Vec<Command> {
        let mut recordings = device.encoders.finish(&[encoder.__backend_id()]).unwrap();
        recordings.remove(0)
    }

    #[track_caller]
    fn assert_invalid(result: Result<(), ContractError>, reason: &str) {
        assert_eq!(
            result,
            Err(ContractError::InvalidArgument(reason.to_owned()))
        );
    }

    fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    // GL-312・GL-316
    #[test]
    fn a_set_is_created_with_its_target_counted_and_deleted_once() {
        let old_desktop = ContextVersion::Desktop((4, 2), ContextProfile::Core);
        for (context, ty, target) in [
            (old_desktop, QueryType::Occlusion, Target::AnySamplesPassed),
            (
                ES,
                QueryType::Occlusion,
                Target::AnySamplesPassedConservative,
            ),
            (old_desktop, QueryType::Timestamp, Target::Timestamp),
        ] {
            let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72]);
            let fixture = Fixture::new(1, simulation, &[0, 0]);
            let device = fixture.open(context);
            let counters = device.internal_counters();
            let desc = QuerySetDescriptor::new(ty, 2);
            let (handle, calls) = fixture.during(|| device.create_query_set(&desc).unwrap());
            assert_calls(&calls, &[MARK, READ_ERROR, CREATE, CREATE, READ_ERROR]);
            assert_eq!((handle.ty(), handle.count()), (ty, 2));
            assert_eq!(
                device.lock_query_sets().live[&handle.__backend_id()].target,
                target
            );
            // 組を 1 つと数える。公開の計数器は、バッファだけを数える。
            assert_eq!(counts(&device), [1, 0]);
            assert_eq!(device.internal_counters(), counters);

            let ((), calls) = fixture.during(|| device.destroy_query_set(&handle));
            assert_calls(&calls, &[MARK, DELETE_71, DELETE_72]);
            assert_eq!(counts(&device), [0, 0]);
            let ((), calls) = fixture.during(|| device.destroy_query_set(&handle));
            assert_calls(&calls, &[]);
            fixture.assert_all_used();
        }
    }

    // GL-312・GL-348
    #[test]
    fn a_refused_set_calls_no_gl_function() {
        let fixture = Fixture::new(1, Simulation::new(), &[]);
        let device = fixture.open(ES);
        for count in [0, 4_097] {
            let desc = QuerySetDescriptor::new(QueryType::Occlusion, count);
            let (result, calls) = fixture.during(|| device.create_query_set(&desc));
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_calls(&calls, &[]);
        }
        let desc = QuerySetDescriptor::new(
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
            1,
        );
        let (result, calls) = fixture.during(|| device.create_query_set(&desc));
        assert_eq!(
            result.err(),
            Some(ContractError::Unsupported {
                op: "create_query_set",
                backend: BACKEND,
            })
        );
        assert_calls(&calls, &[]);
        assert_eq!(counts(&device), [0, 0]);
    }

    // GL-312・GL-316
    #[test]
    fn the_largest_set_has_4096_queries() {
        let names: Vec<u64> = (1..=4_096).collect();
        let simulation = Simulation::new().answering(GEN_QUERIES, &names);
        let fixture = Fixture::new(1, simulation, &[0, 0]);
        let device = fixture.open(ES);
        let desc = QuerySetDescriptor::new(QueryType::Occlusion, 4_096);
        let handle = device.create_query_set(&desc).unwrap();
        assert_eq!(counts(&device), [1, 0]);
        let ((), calls) = fixture.during(|| device.destroy_query_set(&handle));
        let deleted: Vec<String> = calls[1..]
            .iter()
            .filter(|logged| logged.call == DELETE_QUERIES)
            .map(|logged| logged.args.clone())
            .collect();
        let expected: Vec<String> = names.iter().map(u64::to_string).collect();
        assert_eq!(deleted, expected);
        fixture.assert_all_used();
    }

    // GL-312
    #[test]
    fn a_later_error_deletes_the_whole_set_and_is_named() {
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72, 71, 72]);
        let fixture = Fixture::new(1, simulation, &[0, 0x0500, 0x0501, 0, 0, 0]);
        let device = fixture.open(ES);
        let (result, calls) = fixture.during(|| device.create_query_set(&pair()));
        assert_eq!(
            result.err(),
            Some(ContractError::BackendFailure {
                op: "create_query_set",
                backend: BACKEND,
                detail: "GL_INVALID_ENUM, GL_INVALID_VALUE".to_owned(),
            })
        );
        assert_calls(&calls[calls.len() - 2..], &[DELETE_71, DELETE_72]);
        assert_eq!(counts(&device), [0, 0]);
        // device は使い続けられる。
        assert!(device.create_query_set(&pair()).is_ok());
        fixture.assert_all_used();
    }

    // GL-312
    #[test]
    fn a_missing_name_stops_the_creation_and_deletes_the_queries_made_before_it() {
        // 3 つの組の 2 つ目を作れない。3 つ目は作らない。
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 0]);
        let fixture = Fixture::new(1, simulation, &[0, 0x0502, 0]);
        let device = fixture.open(ES);
        let desc = QuerySetDescriptor::new(QueryType::Occlusion, 3);
        let (result, calls) = fixture.during(|| device.create_query_set(&desc));
        assert_eq!(
            result.err(),
            Some(ContractError::BackendFailure {
                op: "create_query_set",
                backend: BACKEND,
                detail: "GL_INVALID_OPERATION".to_owned(),
            })
        );
        assert_calls(
            &calls,
            &[
                MARK, READ_ERROR, CREATE, CREATE, READ_ERROR, READ_ERROR, DELETE_71,
            ],
        );
        assert_eq!(counts(&device), [0, 0]);
        assert_eq!(device.check_not_lost(), Ok(()));
        fixture.assert_all_used();
    }

    // GL-312
    #[test]
    fn running_out_of_memory_loses_every_device_of_the_context() {
        for (names, errors, deleted) in [
            // 名前を作れない。エラーが読めなくても、メモリ不足とみなす。
            (&[0][..], &[0, 0][..], 0),
            (&[71, 0], &[0, 0], 1),
            (&[71, 0], &[0, 0x0505, 0], 1),
            // 作成の前と後。
            (&[], &[0x0505, 0], 0),
            (&[71, 72], &[0, 0x0505, 0], 2),
        ] {
            let simulation = Simulation::new().answering(GEN_QUERIES, names);
            let fixture = Fixture::new(2, simulation, errors);
            let [device, other] = [fixture.open(ES), fixture.open(ES)];
            let (result, calls) = fixture.during(|| device.create_query_set(&pair()));
            assert_eq!(result.err(), Some(lost(&device)), "{names:?} {errors:?}");
            let deletions = calls.iter().filter(|logged| logged.call == DELETE_QUERIES);
            assert_eq!(deletions.count(), deleted);
            assert_eq!(counts(&device), [0, 0]);

            // 同じ context の別の device は、次の作成で使えなくなる。
            assert_eq!(other.check_not_lost(), Ok(()));
            let (result, calls) = fixture.during(|| other.create_query_set(&pair()));
            assert_eq!(result.err(), Some(lost(&other)));
            assert_calls(&calls, &[MARK]);
            fixture.assert_all_used();
        }
    }

    // GL-312
    #[test]
    fn an_earlier_error_is_kept_and_does_not_fail_the_creation() {
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72]);
        let fixture = Fixture::new(1, simulation, &[0x0502, 0, 0]);
        let device = fixture.open(ES);
        assert!(device.create_query_set(&pair()).is_ok());
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0502]);
        fixture.assert_all_used();
    }

    // GL-316
    #[test]
    fn a_handle_the_device_does_not_hold_destroys_nothing() {
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72]);
        let fixture = Fixture::new(2, simulation, &[0, 0]);
        let [device, other] = [fixture.open(ES), fixture.open(ES)];
        let handle = device.create_query_set(&pair()).unwrap();
        let (generation, id) = (handle.__backend_generation(), handle.__backend_id());
        let ty = QueryType::Occlusion;
        let stale = QuerySetHandle::__backend_new(generation + 9, id, device.id, ty, 2);
        let foreign = QuerySetHandle::__backend_new(generation, id, other.id, ty, 2);
        let ((), calls) = fixture.during(|| {
            device.destroy_query_set(&stale);
            device.destroy_query_set(&foreign);
            other.destroy_query_set(&handle);
        });
        assert_calls(&calls, &[]);
        assert_eq!(counts(&device), [1, 0]);
    }

    // GL-316
    #[test]
    fn without_the_turn_a_set_waits_for_the_next_creation() {
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72, 73, 74]);
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open(ES);
        let handle = device.create_query_set(&pair()).unwrap();
        let turn = fixture.part.context.enter().unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                device.destroy_query_set(&handle);
                device.create_query_set(&pair()).map(|_| ())
            });
            assert_eq!(waiting.join().unwrap(), Err(ContractError::Timeout));
        });
        drop(turn);
        assert_eq!(counts(&device), [0, 1]);
        let (result, calls) = fixture.during(|| device.create_query_set(&pair()));
        result.unwrap();
        assert_calls(&calls[..3], &[MARK, DELETE_71, DELETE_72]);
        assert_eq!(counts(&device), [1, 0]);
    }

    // GL-316
    #[test]
    fn dropping_the_device_deletes_every_set_that_is_left() {
        let simulation = Simulation::new().answering(GEN_QUERIES, &[71, 72, 73, 74]);
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open(ES);
        for _ in 0..2 {
            device.create_query_set(&pair()).unwrap();
        }
        // 1 つは、破棄を受け付けて消していない組にする。
        {
            let mut sets = device.lock_query_sets();
            let (_, set) = sets.live.pop_last().unwrap();
            sets.doomed.push(set);
        }
        let ((), calls) = fixture.during(|| drop(device));
        let deleted = [
            Row::passes(DELETE_QUERIES, "73"),
            Row::passes(DELETE_QUERIES, "74"),
        ];
        assert_calls(&calls[1..3], &deleted);
        assert_calls(&calls[3..5], &[DELETE_71, DELETE_72]);
    }

    #[test]
    fn a_lost_device_creates_nothing_and_still_deletes() {
        let simulation = Simulation::new()
            .answering(GEN_QUERIES, &[71, 72, 0])
            .failing(GET_ERROR, When::Nth(5), 0x0507);
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open(ES);
        let handle = device.create_query_set(&pair()).unwrap();
        let old = device.generation();
        // 2 回目は名前を作れず、読んだエラーが context のロスト。
        assert_eq!(device.create_query_set(&pair()).err(), Some(lost(&device)));
        assert_ne!(device.generation(), old);
        assert!(!fixture.part.context.is_out_of_memory());
        let (result, calls) = fixture.during(|| device.create_query_set(&pair()));
        assert_eq!(result.err(), Some(lost(&device)));
        assert_calls(&calls, &[]);
        let ((), calls) = fixture.during(|| device.destroy_query_set(&handle));
        assert_calls(&calls, &[MARK, DELETE_71, DELETE_72]);
        fixture.assert_all_used();
    }

    // GL-313
    #[test]
    fn queries_are_recorded_by_their_set_and_index_without_calling_gl() {
        let (fixture, device, [occlusion, timestamps]) =
            open_with_both_kinds(Simulation::new(), &[]);
        let mut encoder = device.create_encoder();
        let ((), calls) = fixture.during(|| {
            device
                .write_timestamp(&mut encoder, &timestamps, 0)
                .unwrap();
            device.begin_query(&mut encoder, &occlusion, 1).unwrap();
            // 時刻は、遮蔽の問合せの途中でも書ける。
            device
                .write_timestamp(&mut encoder, &timestamps, 1)
                .unwrap();
            device.end_query(&mut encoder).unwrap();
            // 終えた後は、同じ記録で次を始められる。
            device.begin_query(&mut encoder, &occlusion, 0).unwrap();
            device.end_query(&mut encoder).unwrap();
        });
        assert_calls(&calls, &[]);
        assert!(format!("{encoder:?}").contains("recorded: 6"));
        let [set, times] = [&occlusion, &timestamps].map(QuerySetHandle::__backend_id);
        // query を初期化する命令は、間に無い。
        assert_eq!(
            finish(&device, &encoder),
            [
                Command::WriteTimestamp {
                    set: times,
                    index: 0
                },
                Command::BeginQuery { set, index: 1 },
                Command::WriteTimestamp {
                    set: times,
                    index: 1
                },
                Command::EndQuery { set },
                Command::BeginQuery { set, index: 0 },
                Command::EndQuery { set },
            ]
        );
    }

    #[test]
    fn one_occlusion_query_is_open_at_a_time_in_a_recording() {
        let (_fixture, device, [set, _]) = open_with_both_kinds(Simulation::new(), &[]);
        let [mut encoder, mut other] = [device.create_encoder(), device.create_encoder()];
        let not_open = "no query is open in this recording";
        assert_invalid(device.end_query(&mut encoder), not_open);
        device.begin_query(&mut encoder, &set, 0).unwrap();
        let already = "a query is already open in this recording";
        for index in [0, 1] {
            assert_invalid(device.begin_query(&mut encoder, &set, index), already);
        }
        // 始まっているかは、記録ごとに見る。
        assert_invalid(device.end_query(&mut other), not_open);
        device.begin_query(&mut other, &set, 1).unwrap();
        device.end_query(&mut encoder).unwrap();
        assert_invalid(device.end_query(&mut encoder), not_open);
        // 断った操作は、何も残さない。
        let id = set.__backend_id();
        assert_eq!(
            finish(&device, &encoder),
            [
                Command::BeginQuery { set: id, index: 0 },
                Command::EndQuery { set: id }
            ]
        );
        assert_eq!(
            finish(&device, &other),
            [Command::BeginQuery { set: id, index: 1 }]
        );
    }

    type Record =
        fn(&GlDevice, &mut CommandEncoder, &QuerySetHandle, u32) -> Result<(), ContractError>;
    /// 遮蔽を始める操作と、時刻を書く操作。
    const RECORDS: [Record; 2] = [GlDevice::begin_query, GlDevice::write_timestamp];

    #[test]
    fn a_query_the_set_does_not_hold_is_not_recorded() {
        let (fixture, device, sets) = open_with_both_kinds(Simulation::new(), &[]);
        for (record, [set, other]) in RECORDS.into_iter().zip([[0, 1], [1, 0]]) {
            let [set, other] = [&sets[set], &sets[other]];
            let mut encoder = device.create_encoder();
            let (generation, id) = (set.__backend_generation(), set.__backend_id());
            let forged = |generation, id, device_id| {
                QuerySetHandle::__backend_new(generation, id, device_id, set.ty(), 9)
            };
            let ((), calls) = fixture.during(|| {
                let reason = format!("the query set does not hold {:?} queries", set.ty());
                assert_invalid(record(&device, &mut encoder, other, 0), &reason);
                let reason = "query index 2 is out of range for a set of 2 queries";
                assert_invalid(record(&device, &mut encoder, set, 2), reason);
                // 個数は、ハンドルでなく表のもの。
                let larger = forged(generation, id, device.id);
                assert_invalid(record(&device, &mut encoder, &larger, 2), reason);
                for unknown in [
                    forged(generation + 9, id, device.id),
                    forged(generation, u64::MAX, device.id),
                ] {
                    let result = record(&device, &mut encoder, &unknown, 0);
                    assert_invalid(result, "unknown query set handle");
                }
                let foreign = forged(generation, id, u64::MAX);
                assert_eq!(
                    record(&device, &mut encoder, &foreign, 0),
                    Err(ContractError::DeviceMismatch)
                );
            });
            assert_calls(&calls, &[]);
            assert_eq!(finish(&device, &encoder), []);

            // 取り出した記録先には、組より先に、記録中でないと答える。
            let result = record(&device, &mut encoder, other, 9);
            assert_invalid(result, "encoder is not open on this device");
        }
    }

    #[test]
    fn a_destroyed_set_or_a_lost_device_records_nothing() {
        let (_fixture, device, [occlusion, timestamps]) =
            open_with_both_kinds(Simulation::new(), &[]);
        let mut encoder = device.create_encoder();
        device.destroy_query_set(&occlusion);
        let result = device.begin_query(&mut encoder, &occlusion, 0);
        assert_invalid(result, "unknown query set handle");
        device.lose();
        for record in RECORDS {
            let result = record(&device, &mut encoder, &timestamps, 9);
            assert_eq!(result, Err(lost(&device)));
        }
        assert_eq!(device.end_query(&mut encoder), Err(lost(&device)));
        assert_eq!(finish(&device, &encoder), []);
    }

    #[test]
    fn a_submission_with_an_open_query_is_refused_before_the_turn() {
        let (fixture, device, [set, _]) = open_with_both_kinds(Simulation::new(), &[0]);
        let [mut open, closed] = [device.create_encoder(), device.create_encoder()];
        device.begin_query(&mut open, &set, 0).unwrap();
        device.end_query(&mut open).unwrap();
        device.begin_query(&mut open, &set, 1).unwrap();
        let (result, calls) =
            fixture.during(|| device.submit_recorded(vec![closed, open], &[], &[]));
        let reason = "a recorded query was begun and not ended";
        assert_invalid(result.map(|_| ()), reason);
        assert_calls(&calls, &[]);
        assert_eq!(device.encoders.count(), 0);
    }

    const RESTORE: Row<'_> = Row::passes(Call::Gl(GlCall::BindVertexArray), "11");
    const BEGIN: Call = Call::Gl(GlCall::BeginQuery);
    const END: Call = Call::Gl(GlCall::EndQuery);
    const COUNTER: Call = Call::Gl(GlCall::QueryCounter);
    const SYNC: Row<'_> = Row::passes(Call::Gl(GlCall::FenceSync), "");
    const FLUSH: Row<'_> = Row::passes(Call::Gl(GlCall::Flush), "");

    /// GLES の context の値。時刻を書く関数が無い。
    const GLES: GlValues = GlValues {
        version: Some("OpenGL ES 3.0 Simulated"),
        ..SAMPLE.gl
    };
    const OLD_DESKTOP: ContextVersion = ContextVersion::Desktop((3, 3), ContextProfile::Core);

    // GL-313
    #[test]
    fn a_submission_begins_ends_and_times_its_queries_in_order() {
        for (context, target) in [(DESKTOP, "0x8D6A"), (OLD_DESKTOP, "0x8C2F")] {
            let simulation = Simulation::new().answering(Call::Gl(GlCall::FenceSync), &[81]);
            let (fixture, device, [occlusion, timestamps]) =
                open_with_both_kinds_on(SAMPLE.gl, context, simulation, &[0]);
            let [mut first, mut second] = [device.create_encoder(), device.create_encoder()];
            device.write_timestamp(&mut first, &timestamps, 1).unwrap();
            device.begin_query(&mut first, &occlusion, 1).unwrap();
            device.end_query(&mut first).unwrap();
            device.begin_query(&mut second, &occlusion, 0).unwrap();
            device.write_timestamp(&mut second, &timestamps, 0).unwrap();
            device.end_query(&mut second).unwrap();
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![first, second], &[], &[]));
            assert_eq!(result.map(|token| token.sequence), Ok(1));
            let [begin_71, begin_72] = ["71", "72"].map(|name| format!("{target} {name}"));
            let end = Row::passes(END, target);
            assert_calls(
                &calls,
                &[
                    MARK,
                    RESTORE,
                    Row::passes(COUNTER, "74 0x8E28"),
                    Row::passes(BEGIN, &begin_72),
                    end,
                    RESTORE,
                    Row::passes(BEGIN, &begin_71),
                    Row::passes(COUNTER, "73 0x8E28"),
                    end,
                    SYNC,
                    FLUSH,
                    READ_ERROR,
                ],
            );
        }
    }

    #[test]
    fn a_timestamp_without_its_function_is_refused_and_an_occlusion_query_is_not() {
        let simulation = Simulation::new().answering(Call::Gl(GlCall::FenceSync), &[81]);
        let (fixture, device, [occlusion, timestamps]) =
            open_with_both_kinds_on(GLES, ES, simulation, &[0]);
        let occluded = || {
            let mut encoder = device.create_encoder();
            device.begin_query(&mut encoder, &occlusion, 0).unwrap();
            device.end_query(&mut encoder).unwrap();
            encoder
        };
        let mut timed = device.create_encoder();
        device.write_timestamp(&mut timed, &timestamps, 0).unwrap();
        let commands = vec![occluded(), timed];
        let (result, calls) = fixture.during(|| device.submit_recorded(commands, &[], &[]));
        assert_eq!(result, Err(unsupported("submit")));
        assert_calls(&calls, &[MARK]);
        // 断った投入は番号も組も使わないので、すぐに消せる。
        device.destroy_query_set(&timestamps);
        assert_eq!(counts(&device), [1, 0]);

        let (result, calls) = fixture.during(|| device.submit_recorded(vec![occluded()], &[], &[]));
        assert_eq!(result.map(|token| token.sequence), Ok(1));
        let begin = Row::passes(BEGIN, "0x8D6A 71");
        assert_calls(&calls[2..4], &[begin, Row::passes(END, "0x8D6A")]);
    }

    #[test]
    fn a_submission_with_a_released_set_is_refused_without_calling_gl() {
        for timed in [false, true] {
            let (fixture, device, sets) = open_with_both_kinds(Simulation::new(), &[]);
            let set = &sets[usize::from(timed)];
            let mut encoder = device.create_encoder();
            if timed {
                device.write_timestamp(&mut encoder, set, 0).unwrap();
            } else {
                device.begin_query(&mut encoder, set, 0).unwrap();
                device.end_query(&mut encoder).unwrap();
            }
            device.destroy_query_set(set);
            assert_eq!(counts(&device), [1, 0]);
            let (result, calls) =
                fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
            let reason = "a recorded query set was released before the submission";
            assert_invalid(result.map(|_| ()), reason);
            assert_calls(&calls, &[MARK]);
        }
    }

    #[test]
    fn a_set_destroyed_while_its_submission_runs_keeps_its_queries() {
        let (fixture, device, sets) = open_with_both_kinds(Simulation::new(), &[]);
        let [occlusion, timestamps] = &sets;
        let mut encoder = device.create_encoder();
        device.begin_query(&mut encoder, occlusion, 1).unwrap();
        device.end_query(&mut encoder).unwrap();
        device.write_timestamp(&mut encoder, timestamps, 1).unwrap();
        let recordings = [finish(&device, &encoder)];

        let gl = device.enter().unwrap();
        device.start_submission(&gl, &recordings).unwrap();
        // 別のスレッドの破棄は、順番を取れないので表を移すだけで終わる。
        std::thread::scope(|scope| {
            scope.spawn(|| sets.each_ref().map(|set| device.destroy_query_set(set)));
        });
        assert_eq!(counts(&device), [0, 2]);
        let ((), calls) = fixture.during(|| {
            for command in &recordings[0] {
                device.run(&gl, command).unwrap();
            }
        });
        assert_calls(
            &calls,
            &[
                Row::passes(BEGIN, "0x8D6A 72"),
                Row::passes(END, "0x8D6A"),
                Row::passes(COUNTER, "74 0x8E28"),
            ],
        );
    }

    // GL-316
    #[test]
    fn a_set_in_use_is_deleted_after_its_submission_completes() {
        const STATUS: Call = Call::Gl(GlCall::GetSynciv);
        let [pending, done] = [0x9118, 0x9119];
        for finishes in [true, false] {
            let answers: &[u64] = if finishes {
                &[pending, done]
            } else {
                &[pending]
            };
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::FenceSync), &[81])
                .answering(STATUS, answers);
            let (fixture, device, [set, _]) = open_with_both_kinds(simulation, &[0; 2]);
            let mut encoder = device.create_encoder();
            device.begin_query(&mut encoder, &set, 0).unwrap();
            device.end_query(&mut encoder).unwrap();
            let token = device.submit_recorded(vec![encoder], &[], &[]).unwrap();
            let ((), calls) = fixture.during(|| device.destroy_query_set(&set));
            assert_calls(&calls, &[MARK, Row::passes(STATUS, "81")]);
            assert_eq!(counts(&device), [1, 1]);
            // 破棄した組は、残っていても新しい記録では使えない。
            encoder = device.create_encoder();
            let result = device.begin_query(&mut encoder, &set, 0);
            assert_invalid(result, "unknown query set handle");

            if finishes {
                let (state, calls) = fixture.during(|| device.submission_state(token));
                assert_eq!(state, CompletionStateEx::Complete);
                assert_calls(&calls[4..], &[DELETE_71, DELETE_72]);
                assert_eq!(counts(&device), [1, 0]);
                continue;
            }
            // 完了を確かめないまま device を落とすと、待ってから消す。
            let ((), calls) = fixture.during(|| drop(device));
            let finish = Row::passes(Call::Gl(GlCall::Finish), "");
            assert_calls(&calls[1..2], &[finish]);
            assert_calls(&calls[3..5], &[DELETE_71, DELETE_72]);
        }
    }

    const UI64V: Call = Call::Gl(GlCall::GetQueryObjectui64v);
    const RESOLVE: BufferUsage = BufferUsage::QUERY_RESOLVE;

    /// query の結果を buffer へ書かせられる、GL 4.6 の模擬の値。
    fn with_result_buffer() -> GlValues {
        GlValues {
            extensions: &["GL_ARB_query_buffer_object"],
            ..SAMPLE.gl
        }
    }

    /// 遮蔽と時刻の組と、解決に要る模擬の値を持つ device。バッファの名前は 61 から、一時の buffer は 91 から。
    fn open_for_resolve(
        values: GlValues,
        context: ContextVersion,
        buffers: &[u64],
        simulation: Simulation,
    ) -> (Fixture, GlDevice, [QuerySetHandle; 2]) {
        let simulation = simulation
            .answering(Call::Gl(GlCall::GenBuffers), &[22])
            .answering(Call::Gl(GlCall::GenBuffers), buffers)
            .answering(Call::Gl(GlCall::FenceSync), &[81, 82, 83, 84])
            .answering(Call::Gl(GlCall::GetSynciv), &[0x9119; 32])
            .answering(Call::Gl(GlCall::ClientWaitSync), &[0x911C; 16]);
        open_with_both_kinds_on(values, context, simulation, &[0; 64])
    }

    fn encode(device: &GlDevice, record: impl FnOnce(&mut CommandEncoder)) -> CommandEncoder {
        let mut encoder = device.create_encoder();
        record(&mut encoder);
        encoder
    }

    fn submit(
        device: &GlDevice,
        record: impl FnOnce(&mut CommandEncoder),
    ) -> Result<SubmitToken, ContractError> {
        device.submit_recorded(vec![encode(device, record)], &[], &[])
    }

    /// 解決の実行で見る呼び出しだけを、名前と引数にする。
    fn resolve_calls(calls: &[Logged]) -> Vec<String> {
        const SEEN: [GlCall; 7] = [
            GlCall::BufferSubData,
            GlCall::GetQueryObjectuiv,
            GlCall::BufferData,
            GlCall::GetQueryObjectui64v,
            GlCall::CopyBufferSubData,
            GlCall::DeleteBuffers,
            GlCall::GenBuffers,
        ];
        calls
            .iter()
            .filter(|logged| SEEN.map(Call::Gl).contains(&logged.call))
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect()
    }

    fn rejected_as_unconfirmed(result: Result<SubmitToken, ContractError>) {
        let error = result.unwrap_err();
        assert!(
            matches!(&error, ContractError::InvalidArgument(text) if text.contains("resolve")),
            "{error:?}"
        );
    }

    // GL-314
    #[test]
    fn a_resolve_reads_only_written_queries_into_a_zeroed_buffer_and_copies_it() {
        let (fixture, device, [occlusion, timestamp]) = open_for_resolve(
            with_result_buffer(),
            DESKTOP,
            &[61, 91, 92, 93],
            Simulation::new(),
        );
        let destination = device.allocate(512, RESOLVE).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device.write_timestamp(encoder, &timestamp, 1).unwrap();
                device.begin_query(encoder, &occlusion, 0).unwrap();
                device.end_query(encoder).unwrap();
                for (set, offset) in [(&timestamp, 256), (&occlusion, 0)] {
                    device
                        .resolve_query_set(encoder, set, 0, 2, &destination, offset)
                        .unwrap();
                }
            })
        });
        let token = result.unwrap();
        assert_eq!(
            resolve_calls(&calls),
            [
                "glGenBuffers()",
                "glBufferData(0x8F36 size=16 zeros=true usage=0x88E4)",
                "glGetQueryObjectui64v(74 offset=8)",
                "glCopyBufferSubData(0x8F36 -> 0x8892 offset=256 size=16)",
                "glDeleteBuffers(91)",
                "glGenBuffers()",
                "glBufferData(0x8F36 size=16 zeros=true usage=0x88E4)",
                "glGetQueryObjectui64v(71 offset=0)",
                "glCopyBufferSubData(0x8F36 -> 0x8892 offset=0 size=16)",
                "glDeleteBuffers(92)",
            ]
        );
        assert_eq!(device.poll_ex(token), CompletionStateEx::Complete);
    }

    // GL-314
    #[test]
    fn a_resolve_of_nothing_written_copies_zeros_without_reading() {
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device
                    .resolve_query_set(encoder, &occlusion, 0, 2, &destination, 0)
                    .unwrap();
            })
        });
        result.unwrap();
        assert_eq!(
            resolve_calls(&calls),
            [
                "glGenBuffers()",
                "glBufferData(0x8F36 size=16 zeros=true usage=0x88E4)",
                "glCopyBufferSubData(0x8F36 -> 0x8892 offset=0 size=16)",
                "glDeleteBuffers(91)",
            ]
        );
        assert!(calls.iter().all(|logged| logged.call != UI64V));
    }

    // GL-312
    #[test]
    fn a_query_begun_again_is_read_after_it_is_ended() {
        let (fixture, device, [occlusion, _]) = open_for_resolve(
            with_result_buffer(),
            DESKTOP,
            &[61, 91, 92],
            Simulation::new(),
        );
        let destinations = [(); 1].map(|()| device.allocate(16, RESOLVE).unwrap());
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device.begin_query(encoder, &occlusion, 1).unwrap();
                device.end_query(encoder).unwrap();
                device.begin_query(encoder, &occlusion, 1).unwrap();
                // 始めたままの query は読まない。
                device
                    .resolve_query_set(encoder, &occlusion, 0, 2, &destinations[0], 0)
                    .unwrap();
                device.end_query(encoder).unwrap();
            })
        });
        result.unwrap();
        assert!(calls.iter().all(|logged| logged.call != UI64V));
        assert_eq!(
            device.lock_query_sets().live[&occlusion.__backend_id()].written,
            [false, true]
        );
    }

    // GL-314
    #[test]
    fn a_resolve_is_refused_at_the_record_without_gl() {
        let (fixture, device, [occlusion, timestamp]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 62], Simulation::new());
        let destination = device.allocate(512, RESOLVE).unwrap();
        let plain = device.allocate(512, BufferUsage::UPLOAD).unwrap();
        device.destroy_query_set(&timestamp);
        let mut encoder = device.create_encoder();
        let ((), calls) = fixture.during(|| {
            let mut resolve = |set: &QuerySetHandle, first, count, to: &BufferHandle, offset| {
                device.resolve_query_set(&mut encoder, set, first, count, to, offset)
            };
            assert_invalid(
                resolve(&timestamp, 0, 1, &destination, 0),
                "unknown query set handle",
            );
            let lacking = check_resolve_usage(BufferUsage::UPLOAD);
            assert!(matches!(&lacking, Err(ContractError::InvalidArgument(text))
                if text.starts_with("resolve_query_set: ") && text.contains("QUERY_RESOLVE")));
            assert_eq!(resolve(&occlusion, 0, 1, &plain, 0), lacking);
            for (first, count, offset) in [(0, 3, 0), (2, 1, 0), (0, 1, 8), (0, 1, 512)] {
                let result = resolve(&occlusion, first, count, &destination, offset);
                assert!(
                    matches!(result, Err(ContractError::InvalidArgument(_))),
                    "{first} {count} {offset}: {result:?}"
                );
            }
            assert_eq!(resolve(&occlusion, 0, 0, &destination, 0), Ok(()));
        });
        assert_calls(&calls, &[]);
        assert_eq!(finish(&device, &encoder), []);
        let mut ended = device.create_encoder();
        finish(&device, &ended);
        let result = device.resolve_query_set(&mut ended, &occlusion, 0, 1, &destination, 0);
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));

        let (_second, other, _) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[], Simulation::new());
        let mut encoder = other.create_encoder();
        let result = other.resolve_query_set(&mut encoder, &occlusion, 0, 1, &destination, 0);
        assert_eq!(result, Err(ContractError::DeviceMismatch));
    }

    // GL-98・GL-315
    #[test]
    fn a_resolve_without_the_extension_reads_the_results_and_updates_the_buffer() {
        let value = 0x0102_0304_0506_0708_u64;
        let simulation = Simulation::new().answering(UI64V, &[value]);
        let (fixture, device, [_, timestamp]) =
            open_for_resolve(SAMPLE.gl, DESKTOP, &[61], simulation);
        let destination = device.allocate(512, RESOLVE).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device.write_timestamp(encoder, &timestamp, 1).unwrap();
                device
                    .resolve_query_set(encoder, &timestamp, 0, 2, &destination, 256)
                    .unwrap();
            })
        });
        let token = result.unwrap();
        let bytes = [[0; 8], value.to_ne_bytes()].concat();
        assert_eq!(
            resolve_calls(&calls),
            [
                "glGetQueryObjectui64v(74)".to_owned(),
                format!("glBufferSubData(0x8892 offset=256 {bytes:?})"),
            ]
        );
        assert_eq!(device.poll_ex(token), CompletionStateEx::Complete);
    }

    // GL-315
    #[test]
    fn a_resolve_on_es_widens_the_32_bit_results() {
        let uiv = Call::Gl(GlCall::GetQueryObjectuiv);
        // ES では、拡張の名前があっても buffer へは書かせない。
        let values = GlValues {
            version: Some("OpenGL ES 3.0 Simulated"),
            ..with_result_buffer()
        };
        let simulation = Simulation::new().answering(uiv, &[u64::from(u32::MAX)]);
        let (fixture, device, [occlusion, _]) = open_for_resolve(values, ES, &[61], simulation);
        let destination = device.allocate(16, RESOLVE).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device.begin_query(encoder, &occlusion, 0).unwrap();
                device.end_query(encoder).unwrap();
                device
                    .resolve_query_set(encoder, &occlusion, 0, 2, &destination, 0)
                    .unwrap();
            })
        });
        result.unwrap();
        let bytes = [u64::from(u32::MAX).to_ne_bytes(), [0; 8]].concat();
        assert_eq!(
            resolve_calls(&calls),
            [
                "glGetQueryObjectuiv(71)".to_owned(),
                format!("glBufferSubData(0x8892 offset=0 {bytes:?})"),
            ]
        );
    }

    // GL-315
    #[test]
    fn a_resolve_into_a_cpu_only_buffer_writes_its_memory_at_the_offset() {
        // 拡張があっても、GL の buffer の無い解決先は CPU 側へ読む。
        for values in [SAMPLE.gl, with_result_buffer()] {
            let simulation = Simulation::new().answering(UI64V, &[5]);
            let (fixture, device, [occlusion, _]) =
                open_for_resolve(values, DESKTOP, &[], simulation);
            let destination = device
                .allocate(512, RESOLVE | BufferUsage::MAP_WRITE)
                .unwrap();
            let id = destination.__backend_id();
            let memory = |device: &GlDevice| {
                let buffers = device.lock_buffers();
                let memory = buffers.held(id).memory.as_ref();
                memory.map(|memory| memory.bytes().unwrap().to_vec())
            };
            device
                .lock_buffers()
                .held_mut(id)
                .memory
                .as_mut()
                .expect("the buffer has a CPU side")
                .bytes_mut()
                .unwrap()
                .fill(7);
            let (result, calls) = fixture.during(|| {
                submit(&device, |encoder| {
                    device.begin_query(encoder, &occlusion, 1).unwrap();
                    device.end_query(encoder).unwrap();
                    device
                        .resolve_query_set(encoder, &occlusion, 0, 2, &destination, 256)
                        .unwrap();
                })
            });
            result.unwrap();
            assert_eq!(resolve_calls(&calls), ["glGetQueryObjectui64v(72)"]);
            let mut expected = vec![7; 512];
            expected[256..272].copy_from_slice(&[[0; 8], 5_u64.to_ne_bytes()].concat());
            assert_eq!(memory(&device), Some(expected));
        }
    }

    // GL-314
    #[test]
    fn a_destination_is_used_only_after_the_caller_confirms_its_submission() {
        type Confirm = fn(&GlDevice, SubmitToken);
        let confirms: [(&str, Confirm); 2] = [
            ("poll", |device, token| {
                assert_eq!(device.poll(token), CompletionState::Complete);
            }),
            ("poll_ex", |device, token| {
                assert_eq!(device.poll_ex(token), CompletionStateEx::Complete);
            }),
        ];
        for (name, confirm) in confirms {
            let (_fixture, device, [occlusion, _]) =
                open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
            let destination = device.allocate(16, RESOLVE | BufferUsage::UPLOAD).unwrap();
            let token = submit(&device, |encoder| {
                device
                    .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                    .unwrap();
            })
            .unwrap();
            let clear = |encoder: &mut CommandEncoder| {
                device.clear_buffer(encoder, &destination, 0, 16).unwrap();
            };
            rejected_as_unconfirmed(submit(&device, clear));
            // 記録の時点の解決も断る。
            let mut encoder = device.create_encoder();
            let again = device.resolve_query_set(&mut encoder, &occlusion, 0, 1, &destination, 0);
            assert!(
                matches!(again, Err(ContractError::InvalidArgument(_))),
                "{name}"
            );

            confirm(&device, token);
            submit(&device, clear).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    // GL-314
    #[cfg(feature = "native-blocking-wait")]
    #[test]
    fn only_wait_blocking_confirms_a_destination_among_the_waits() {
        let (_fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let token = submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        })
        .unwrap();
        let id = destination.__backend_id();
        let unconfirmed = Some(ResolveDestinationState::Unconfirmed {
            sequence: token.sequence,
        });
        device.wait_for_device(None).unwrap();
        assert_eq!(device.device_state(), CompletionStateEx::Complete);
        assert_eq!(device.lock_buffers().resolves.state(id), unconfirmed);
        device.wait_blocking(token, None).unwrap();
        assert_eq!(
            device.lock_buffers().resolves.state(id),
            Some(ResolveDestinationState::Confirmed)
        );
    }

    // GL-314
    #[test]
    fn a_use_after_the_resolve_in_the_same_submission_is_refused() {
        let (_fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device.allocate(16, RESOLVE | BufferUsage::UPLOAD).unwrap();
        let resolve = |encoder: &mut CommandEncoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        };
        let clear = |encoder: &mut CommandEncoder| {
            device.clear_buffer(encoder, &destination, 0, 16).unwrap();
        };
        rejected_as_unconfirmed(submit(&device, |encoder| {
            resolve(encoder);
            clear(encoder);
        }));
        let state = device
            .lock_buffers()
            .resolves
            .state(destination.__backend_id());
        assert_eq!(state, None);
        // 解決より前の使用は断らない。
        submit(&device, |encoder| {
            clear(encoder);
            resolve(encoder);
        })
        .unwrap();
    }

    // GL-314
    #[test]
    fn a_failed_resolve_keeps_the_destination_unconfirmed_until_it_is_freed() {
        // 一時の buffer を作れない。
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 0], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let (result, calls) = fixture.during(|| {
            submit(&device, |encoder| {
                device
                    .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                    .unwrap();
            })
        });
        let token = result.unwrap();
        assert_eq!(resolve_calls(&calls), ["glGenBuffers()"]);
        assert_eq!(device.poll_ex(token), CompletionStateEx::RuntimeError);
        let id = destination.__backend_id();
        assert!(
            device
                .lock_buffers()
                .resolves
                .check_host_access(id)
                .is_err()
        );
        device.free(destination);
        assert_eq!(device.lock_buffers().resolves.state(id), None);
    }

    #[test]
    fn an_unconfirmed_resolve_destination_is_not_mapped() {
        let (_fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device
            .allocate(16, RESOLVE | BufferUsage::MAP_READ)
            .unwrap();
        let token = submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        })
        .unwrap();
        let map = || {
            let (sender, result) = std::sync::mpsc::channel();
            let callback = Box::new(move |value| sender.send(value).unwrap());
            device.map_buffer_async(&destination, MapMode::Read, 0, 16, callback);
            result.try_recv().unwrap()
        };
        let refused = map();
        assert!(
            matches!(&refused, Err(ContractError::InvalidArgument(text)) if text.contains("resolve")),
            "{refused:?}"
        );
        assert_eq!(device.poll_ex(token), CompletionStateEx::Complete);
        // 確かめた後は、用途の制限で断る。
        assert!(matches!(map(), Err(ContractError::Unsupported { .. })));
    }

    /// 解決を 1 つ投入して、印と解決先を返す。
    fn submit_resolve(device: &GlDevice, set: &QuerySetHandle) -> (SubmitToken, BufferHandle) {
        let destination = device.allocate(16, RESOLVE | BufferUsage::UPLOAD).unwrap();
        let token = submit(device, |encoder| {
            device
                .resolve_query_set(encoder, set, 0, 1, &destination, 0)
                .unwrap();
        });
        (token.unwrap(), destination)
    }

    // GL-314
    #[test]
    fn a_poll_takes_the_buffer_table_lock_only_while_a_destination_is_unconfirmed() {
        let (_fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let poll_under_the_lock = |token: SubmitToken| {
            std::thread::scope(|scope| {
                let buffers = device.lock_buffers();
                let (done, polled) = std::sync::mpsc::channel();
                let device = &device;
                scope.spawn(move || {
                    done.send((device.poll(token), device.poll_ex(token))).ok();
                });
                let polled = polled.recv_timeout(Duration::from_secs(1));
                drop(buffers);
                polled.is_ok()
            })
        };
        let plain = device.allocate(16, BufferUsage::UPLOAD).unwrap();
        let cleared = submit(&device, |encoder| {
            device.clear_buffer(encoder, &plain, 0, 16).unwrap();
        });
        // 完了の確かめそのものは表の錠を取るので、先に台帳に当てない操作で済ませる。
        assert_eq!(device.device_state(), CompletionStateEx::Complete);
        assert!(poll_under_the_lock(cleared.unwrap()));

        let (token, _destination) = submit_resolve(&device, &occlusion);
        assert_eq!(device.device_state(), CompletionStateEx::Complete);
        assert!(!poll_under_the_lock(token));
        assert!(poll_under_the_lock(token));
    }

    // GL-314
    #[test]
    fn a_token_of_another_device_does_not_confirm_a_destination() {
        let open = || open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let (_fixture, device, [occlusion, _]) = open();
        let (_second, other, [others, _]) = open();
        let (token, destination) = submit_resolve(&device, &occlusion);
        let (foreign, _) = submit_resolve(&other, &others);
        assert_eq!(foreign.sequence, token.sequence);
        assert_ne!(device.poll(foreign), CompletionState::Complete);
        assert_ne!(device.poll_ex(foreign), CompletionStateEx::Complete);
        rejected_as_unconfirmed(submit(&device, |encoder| {
            device.clear_buffer(encoder, &destination, 0, 16).unwrap();
        }));
    }

    // GL-314
    #[test]
    fn a_copy_from_an_unconfirmed_destination_is_refused() {
        let (_fixture, device, [occlusion, _]) = open_for_resolve(
            with_result_buffer(),
            DESKTOP,
            &[61, 62, 91],
            Simulation::new(),
        );
        let destination = device
            .allocate(16, RESOLVE | BufferUsage::DOWNLOAD)
            .unwrap();
        let copied = device.allocate(16, BufferUsage::UPLOAD).unwrap();
        submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        })
        .unwrap();
        rejected_as_unconfirmed(submit(&device, |encoder| {
            device
                .copy_buffer_to_buffer(encoder, &destination, 0, &copied, 0, 16)
                .unwrap();
        }));
    }

    // GL-314
    #[test]
    fn a_staging_buffer_without_memory_loses_the_device_and_confirms_nothing() {
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let id = destination.__backend_id();
        // 一時の buffer の確保が `GL_OUT_OF_MEMORY` になり、投入の終わりに読まれる。
        fixture
            .source
            .simulation
            .answer_next(Call::Gl(GlCall::GetError), 0x0505);
        let result = submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        });
        assert!(
            matches!(result, Err(ContractError::DeviceLost { .. })),
            "{result:?}"
        );
        let state = device.lock_buffers().resolves.state(id);
        assert!(
            matches!(state, Some(ResolveDestinationState::Unconfirmed { .. })),
            "{state:?}"
        );
    }

    // GL-315
    #[test]
    fn a_resolve_waiting_for_a_result_leaves_the_query_sets_unlocked() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::channel;

        let simulation = Simulation::new().answering(UI64V, &[5]);
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(SAMPLE.gl, DESKTOP, &[61], simulation);
        let destination = device.allocate(16, RESOLVE).unwrap();
        let (reached, at_the_read) = channel();
        let (finished, others) = channel();
        let done_meanwhile = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&done_meanwhile);
        fixture.source.simulation.before_next(UI64V, move || {
            reached.send(()).ok();
            let others = others.recv_timeout(Duration::from_secs(2));
            seen.store(others.is_ok(), Ordering::Release);
        });
        let (result, calls) = std::thread::scope(|scope| {
            let (device, occlusion) = (&device, &occlusion);
            scope.spawn(move || {
                at_the_read.recv_timeout(Duration::from_secs(5)).unwrap();
                let mut encoder = device.create_encoder();
                device.begin_query(&mut encoder, occlusion, 1).unwrap();
                device.destroy_query_set(occlusion);
                finished.send(()).ok();
            });
            fixture.during(|| {
                submit(device, |encoder| {
                    device.begin_query(encoder, occlusion, 0).unwrap();
                    device.end_query(encoder).unwrap();
                    device
                        .resolve_query_set(encoder, occlusion, 0, 1, &destination, 0)
                        .unwrap();
                })
            })
        });
        result.unwrap();
        assert!(done_meanwhile.load(Ordering::Acquire));
        // 消す側は順番を取るので、読む前には消えない。
        let position = |call: GlCall| calls.iter().position(|seen| seen.call == Call::Gl(call));
        let read = position(GlCall::GetQueryObjectui64v).expect("the result is read");
        assert!(position(GlCall::DeleteQueries).is_none_or(|deleted| read < deleted));
    }

    // GL-314
    #[test]
    fn a_destination_released_after_the_record_fails_the_submission_without_gl() {
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let mut encoder = device.create_encoder();
        device
            .resolve_query_set(&mut encoder, &occlusion, 0, 1, &destination, 0)
            .unwrap();
        device.free(destination);
        let (result, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        assert_invalid(
            result.map(drop),
            "a recorded buffer was released before the submission",
        );
        assert!(resolve_calls(&calls).is_empty(), "{calls:?}");
    }

    // GL-314
    #[test]
    fn a_destination_of_a_pending_resolve_is_deleted_only_after_the_completion() {
        let (fixture, device, [occlusion, _]) =
            open_for_resolve(with_result_buffer(), DESKTOP, &[61, 91], Simulation::new());
        let destination = device.allocate(16, RESOLVE).unwrap();
        let id = destination.__backend_id();
        let token = submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        })
        .unwrap();
        assert_eq!(device.lock_buffers().held(id).last_use, token.sequence);
        // 解放の確かめでは、sync はまだ終わっていない（`GL_UNSIGNALED`）。
        let simulation = &fixture.source.simulation;
        simulation.answer_next(Call::Gl(GlCall::GetSynciv), 0x9118);
        let deletes = |calls: &[Logged]| {
            resolve_calls(calls)
                .into_iter()
                .filter(|call| call == "glDeleteBuffers(61)")
                .count()
        };
        let ((), calls) = fixture.during(|| device.free(destination));
        assert_eq!(deletes(&calls), 0, "{calls:?}");
        let (state, calls) = fixture.during(|| device.poll(token));
        assert_eq!(state, CompletionState::Complete);
        assert_eq!(deletes(&calls), 1, "{calls:?}");
    }

    // GL-314
    #[test]
    fn an_unconfirmed_destination_is_not_read_by_the_host() {
        let (fixture, device, [occlusion, _]) = open_for_resolve(
            with_result_buffer(),
            DESKTOP,
            &[61, 91],
            Simulation::new().answering(Call::Gl(GlCall::GetBufferSubData), &[0]),
        );
        let destination = device
            .allocate(16, RESOLVE | BufferUsage::MAP_READ)
            .unwrap();
        let token = submit(&device, |encoder| {
            device
                .resolve_query_set(encoder, &occlusion, 0, 1, &destination, 0)
                .unwrap();
        })
        .unwrap();
        let (result, calls) = fixture.during(|| device.read_back(&destination, <[u8]>::len));
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{result:?}"
        );
        assert_calls(&calls, &[]);
        assert_eq!(device.poll(token), CompletionState::Complete);
        assert_eq!(device.read_back(&destination, <[u8]>::len), Ok(16));
    }
}
