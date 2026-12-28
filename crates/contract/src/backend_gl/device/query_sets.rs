//! GL の device の問合せの組の作成と破棄（TASK-2695 のポインタ）。

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

use fandhe_silicon_core::execution::validate_query_set_count;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle};

use super::super::gl::Query;
use super::super::query::{self, Target};
use super::*;

const OP: &str = "create_query_set";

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
    /// ハンドルに載せた世代。
    generation: u64,
    target: Target,
    /// 添字の順。
    names: Vec<Query>,
}

/// 問合せの組の表。
#[derive(Default)]
pub(super) struct QuerySets {
    /// 発行済みの組。鍵はハンドルの識別子。
    live: BTreeMap<u64, LiveQuerySet>,
    /// 破棄を受け付けて、GL から消していない組。
    doomed: Vec<Vec<Query>>,
}

impl QuerySets {
    /// 破棄を受け付けた組を GL から消す。
    pub(super) fn delete_doomed(&mut self, gl: &Current<'_>) {
        for names in self.doomed.drain(..) {
            delete(gl, names);
        }
    }

    /// 持っている組を全部 GL から消す。
    pub(super) fn delete_all(mut self, gl: &Current<'_>) {
        self.delete_doomed(gl);
        for set in self.live.into_values() {
            delete(gl, set.names);
        }
    }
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
            generation,
            target,
            names,
        };
        self.lock_query_sets().live.insert(id, set);
        Ok(QuerySetHandle::__backend_new(
            generation, id, self.id, desc.ty, desc.count,
        ))
    }

    /// 組を破棄する。この device の表に無いハンドルでは何もしない。
    ///
    /// 投入も命令の記録も組を使わないので、GPU の完了は待たない。順番が取れないときの扱いは、バッファの解放と同じ。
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
                sets.doomed.push(set.names);
            }
        }
        self.flush_doomed();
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

    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::query_set::QueryType;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::values::SAMPLE;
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
            let simulation = (0..devices)
                .fold(simulation, |simulation, _| {
                    simulation
                        .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                        .answering(Call::Gl(GlCall::GenBuffers), &[22])
                        .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                })
                .answering(GET_ERROR, &[&vec![0; devices], errors].concat());
            let values = SAMPLE.gl;
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            Self { source, part }
        }

        fn open(&self, context: ContextVersion) -> GlDevice {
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

    /// 2 つの query を持つ組。
    fn pair() -> QuerySetDescriptor<'static> {
        QuerySetDescriptor::new(QueryType::Occlusion, 2)
    }

    fn counts(device: &GlDevice) -> [usize; 2] {
        let QuerySetCounts { live, pending } = device.query_set_counts();
        [live, pending]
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
        let desc = QuerySetDescriptor::new(QueryType::PipelineStatistics, 1);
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
            sets.doomed.push(set.names);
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
}
