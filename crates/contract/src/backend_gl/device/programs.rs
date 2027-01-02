//! GL の device の、プログラムを組ごとに共有する表（TASK-2661）。
//!
//! 同じ組の取得は 1 つのプログラムを返し、最後の解放か device の破棄で 1 回だけ消す。取得、借りる、解放を呼ぶのは兄弟の `compute_pipelines` と試験。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL pipeline yet")
)]

use std::collections::BTreeMap;
use std::sync::TryLockError;

use fandhe_silicon_core::execution::{
    FunctionConstantValue, PipelineConstant, PipelineConstantKey,
};

use super::super::gl::{Program, ShaderStage};
use super::compute_shaders::SourceKind;
use super::*;

/// 定数の鍵の所有の形。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ConstantKey {
    Id(u32),
    Name(String),
}

/// 定数の値の種類とビットの並び。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConstantBits {
    U32(u32),
    Bool(bool),
    I32(i32),
    F32(u32),
}

/// プログラムを共有してよい組。全部の欄が一致するときだけ同じ組になる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProgramKey {
    stage: ShaderStage,
    /// ソースの種類。同じ文字のソースでも、種類が違えば共有しない。
    kind: SourceKind,
    /// ソースの全文。
    source: String,
    entry_point: String,
    zero_initialize_workgroup: bool,
    /// 鍵の順に並べる。呼び手の並びは組を区別しない。
    constants: Vec<(ConstantKey, ConstantBits)>,
    slots: Vec<u32>,
    /// （`@binding`、storage block の番号）。GLES はソースに書き、デスクトップはリンクの後で設定する。
    numbers: Vec<(u32, u32)>,
}

impl ProgramKey {
    /// 計算の段の組を作る。知らない種類の定数の鍵・値があれば `None`。
    pub(super) fn compute(
        kind: SourceKind,
        source: &str,
        entry_point: &str,
        zero_initialize_workgroup: bool,
        constants: &[PipelineConstant<'_>],
        slots: &[u32],
        numbers: &[(u32, u32)],
    ) -> Option<Self> {
        let mut constants = constants
            .iter()
            .map(|constant| {
                let key = match constant.key {
                    PipelineConstantKey::Id(id) => ConstantKey::Id(id),
                    PipelineConstantKey::Name(name) => ConstantKey::Name(name.to_owned()),
                    _ => return None,
                };
                let value = match constant.value {
                    FunctionConstantValue::U32(value) => ConstantBits::U32(value),
                    FunctionConstantValue::Bool(value) => ConstantBits::Bool(value),
                    FunctionConstantValue::I32(value) => ConstantBits::I32(value),
                    FunctionConstantValue::F32(value) => ConstantBits::F32(value.to_bits()),
                    _ => return None,
                };
                Some((key, value))
            })
            .collect::<Option<Vec<_>>>()?;
        constants.sort_by(|(a, _), (b, _)| a.cmp(b));
        Some(Self {
            stage: ShaderStage::Compute,
            kind,
            source: source.to_owned(),
            entry_point: entry_point.to_owned(),
            zero_initialize_workgroup,
            constants,
            slots: slots.to_vec(),
            numbers: numbers.to_vec(),
        })
    }
}

/// 共有するプログラムの識別子。取得した device の表の中でだけ意味を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProgramId(u64);

/// 表の 1 件。
struct SharedProgram {
    key: ProgramKey,
    program: Program,
    /// 解放していない取得の数。表にある間は 1 以上。
    uses: u64,
}

/// プログラムの表。
#[derive(Default)]
pub(super) struct Programs {
    /// 鍵は `ProgramId` の中の値。
    live: BTreeMap<u64, SharedProgram>,
    /// 次に払い出す識別子。増えるだけで、使い回さない。
    next: u64,
}

impl Programs {
    /// 残っているプログラムを全部 GL から消す。
    pub(super) fn delete_all(self, gl: &Current<'_>) {
        for shared in self.live.into_values() {
            gl.delete_program(shared.program);
        }
    }
}

/// 操作 `op` の失敗。
fn failure(op: &'static str, detail: &str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: detail.to_owned(),
    }
}

impl GlDevice {
    /// 表の錠を待たずに取る。ほかが持っていれば `BackendFailure`。
    fn try_lock_programs(
        &self,
        op: &'static str,
    ) -> Result<MutexGuard<'_, Programs>, ContractError> {
        match self.programs.try_lock() {
            Ok(programs) => Ok(programs),
            Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => Err(failure(op, "the program table is busy")),
        }
    }

    /// 同じ組があれば使う数を増やして返す。無ければ `create` を 1 回呼んで入れる。
    ///
    /// - 呼び手は context の順番を持っている。`create` は順番を取り直さず、失敗するときは作りかけの物を残さない。
    /// - `create` の失敗はそのまま返し、表は変えない。
    /// - 表の錠が取れないときと、使う数か識別子が尽きたときは `BackendFailure` で、`create` を呼ばない。
    pub(super) fn acquire_program(
        &self,
        op: &'static str,
        _gl: &Current<'_>,
        key: ProgramKey,
        create: impl FnOnce() -> Result<Program, ContractError>,
    ) -> Result<ProgramId, ContractError> {
        let mut programs = self.try_lock_programs(op)?;
        let found = programs
            .live
            .iter_mut()
            .find(|(_, shared)| shared.key == key);
        if let Some((&id, shared)) = found {
            shared.uses = shared
                .uses
                .checked_add(1)
                .ok_or_else(|| failure(op, "program use count is exhausted"))?;
            return Ok(ProgramId(id));
        }
        // 作る前に確かめる。後で尽きたと分かると、作ったプログラムが表に入らず残る。
        let id = programs.next;
        let next = id
            .checked_add(1)
            .ok_or_else(|| failure(op, "program id space is exhausted"))?;
        let shared = SharedProgram {
            key,
            program: create()?,
            uses: 1,
        };
        programs.live.insert(id, shared);
        programs.next = next;
        Ok(ProgramId(id))
    }

    /// 取得した `id` のプログラムを `body` に貸す。
    ///
    /// - 呼び手は context の順番を持っている。表の錠を持ったまま呼ぶので、`body` はプログラムを取得も解放もしない。
    /// - 表に無い識別子と、表の錠が取れないときは `BackendFailure` で、`body` を呼ばない。
    pub(super) fn with_program<T>(
        &self,
        op: &'static str,
        _gl: &Current<'_>,
        id: ProgramId,
        body: impl FnOnce(&Program) -> T,
    ) -> Result<T, ContractError> {
        let programs = self.try_lock_programs(op)?;
        let shared = programs
            .live
            .get(&id.0)
            .ok_or_else(|| failure(op, "the program is not in the table"))?;
        Ok(body(&shared.program))
    }

    /// 使う数を減らし、0 になれば表から外して GL から消す。表に無い識別子は何もしない。
    ///
    /// 呼び手は context の順番を持っている。表の錠が取れないときは `BackendFailure`。
    pub(super) fn release_program(
        &self,
        op: &'static str,
        gl: &Current<'_>,
        id: ProgramId,
    ) -> Result<(), ContractError> {
        let mut programs = self.try_lock_programs(op)?;
        let Some(shared) = programs.live.get_mut(&id.0) else {
            return Ok(());
        };
        shared.uses = shared.uses.saturating_sub(1);
        if shared.uses == 0
            && let Some(shared) = programs.live.remove(&id.0)
        {
            gl.delete_program(shared.program);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::instance_flags::InstanceFlags;

    use super::super::super::context::{MarkSource, SharedContext};
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{Call, GlCall, Logged, SimulatedMarks, Simulation};
    use super::super::super::values::SAMPLE;
    use super::*;

    const OP: &str = "create_pipeline";
    const CREATE: Call = Call::Gl(GlCall::CreateProgram);
    const DELETE: Call = Call::Gl(GlCall::DeleteProgram);
    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    /// 固まりを失敗に変える上限。合否は長さで決めない。
    const LONG: Duration = Duration::from_secs(60);
    const THREADS: usize = 8;

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `names` は、`glCreateProgram` が順に返す名前。
        fn new(names: &[u64]) -> Self {
            Self::with_limit(names, Duration::from_millis(20))
        }

        /// `new` と同じで、順番を待つ上限を指定する。
        fn with_limit(names: &[u64], limit: Duration) -> Self {
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(GET_ERROR, &[0])
                .answering(CREATE, names);
            let source = Arc::new(SimulatedMarks {
                simulation,
                values: SAMPLE.gl,
            });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart::new(marks.with_limit(limit)));
            Self { source, part }
        }

        fn open(&self) -> GlDevice {
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            let context = ContextVersion::Es((3, 1));
            GlDevice::open(part, String::new(), None, labels, context, request).unwrap()
        }

        /// `op` を呼び、その値と、`op` の間のプログラムの作成と削除（引数）を返す。
        fn during<T>(&self, op: impl FnOnce() -> T) -> (T, Vec<(Call, String)>) {
            let (value, logged) = self.source.simulation.during(op);
            let calls = logged
                .into_iter()
                .filter(|entry: &Logged| entry.call == CREATE || entry.call == DELETE)
                .map(|entry| (entry.call, entry.args))
                .collect();
            (value, calls)
        }
    }

    fn created() -> (Call, String) {
        (CREATE, String::new())
    }

    fn deleted(name: u32) -> (Call, String) {
        (DELETE, name.to_string())
    }

    fn constant(
        key: PipelineConstantKey<'_>,
        value: FunctionConstantValue,
    ) -> PipelineConstant<'_> {
        PipelineConstant { key, value }
    }

    fn key_with(constants: &[PipelineConstant<'_>]) -> ProgramKey {
        let kind = SourceKind::TranslatedWgsl;
        ProgramKey::compute(kind, "src", "main", true, constants, &[0, 1], &[(0, 3)]).unwrap()
    }

    fn key() -> ProgramKey {
        key_with(&[])
    }

    /// プログラムを 1 つ作る `create` で取得する。
    fn acquire(
        device: &GlDevice,
        gl: &Current<'_>,
        key: ProgramKey,
    ) -> Result<ProgramId, ContractError> {
        device.acquire_program(OP, gl, key, || {
            gl.create_program().ok_or(ContractError::Timeout)
        })
    }

    /// 組ごとに 1 スレッドで同時に取得し、識別子と、その間の作成と削除を返す。
    fn acquire_at_once(
        fixture: &Fixture,
        device: &GlDevice,
        keys: Vec<ProgramKey>,
    ) -> (Vec<ProgramId>, Vec<(Call, String)>) {
        let part = Arc::clone(&fixture.part);
        let others = keys.len() - 1;
        // 最初の作成を、残りのスレッドが全部順番を待つまで止めて、取得を重ねる。
        fixture.source.simulation.before_next(CREATE, move || {
            let start = Instant::now();
            while part.context.waiting_threads() < others {
                assert!(start.elapsed() < LONG, "the other threads never waited");
                std::thread::yield_now();
            }
        });
        fixture.during(|| {
            std::thread::scope(|scope| {
                let threads: Vec<_> = keys
                    .into_iter()
                    .map(|key| {
                        scope.spawn(move || {
                            let gl = device.enter().unwrap();
                            acquire(device, &gl, key).unwrap()
                        })
                    })
                    .collect();
                threads
                    .into_iter()
                    .map(|thread| thread.join().unwrap())
                    .collect()
            })
        })
    }

    // GL-322
    #[test]
    fn the_same_key_shares_one_program() {
        let fixture = Fixture::new(&[71]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let (ids, calls) = fixture.during(|| {
            [
                acquire(&device, &gl, key()).unwrap(),
                acquire(&device, &gl, key()).unwrap(),
            ]
        });
        assert_eq!(ids[0], ids[1]);
        assert_eq!(calls, [created()]);
        assert_eq!(fixture.source.simulation.unused_answers(), []);
    }

    // GL-322
    #[test]
    fn a_key_that_differs_in_one_field_gets_its_own_program() {
        let one = constant(PipelineConstantKey::Id(1), FunctionConstantValue::U32(1));
        let base = ["src", "main"];
        let compute = |[source, entry]: [&str; 2], zero, slots: &[u32], numbers: &[(u32, u32)]| {
            ProgramKey::compute(
                SourceKind::TranslatedWgsl,
                source,
                entry,
                zero,
                &[one],
                slots,
                numbers,
            )
            .unwrap()
        };
        let keys = [
            compute(base, true, &[0, 1], &[(0, 3)]),
            compute(["src2", "main"], true, &[0, 1], &[(0, 3)]),
            compute(["src", "main2"], true, &[0, 1], &[(0, 3)]),
            compute(base, false, &[0, 1], &[(0, 3)]),
            compute(base, true, &[0, 2], &[(0, 3)]),
            compute(base, true, &[1, 0], &[(0, 3)]),
            compute(base, true, &[0, 1], &[(0, 4)]),
            compute(base, true, &[0, 1], &[]),
            key(),
            key_with(&[constant(
                PipelineConstantKey::Id(2),
                FunctionConstantValue::U32(1),
            )]),
            key_with(&[constant(
                PipelineConstantKey::Id(1),
                FunctionConstantValue::U32(2),
            )]),
        ];
        let names: Vec<u64> = (71..).take(keys.len()).collect();
        let fixture = Fixture::new(&names);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let (ids, calls) =
            fixture.during(|| keys.map(|key| acquire(&device, &gl, key).unwrap()).to_vec());
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[..index].contains(id), "{index}: {ids:?}");
        }
        assert_eq!(calls.len(), names.len());
        assert_eq!(fixture.source.simulation.unused_answers(), []);
    }

    // `compute` は段を固定するので、段だけが違う組は直接組み立てる。
    #[test]
    fn keys_of_different_stages_are_not_equal() {
        let other = ProgramKey {
            stage: ShaderStage::Fragment,
            ..key()
        };
        assert_ne!(key(), other);
    }

    #[test]
    fn keys_that_differ_only_in_the_kind_do_not_share_a_program() {
        let fixture = Fixture::new(&[71, 72]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let other = ProgramKey {
            kind: SourceKind::Untranslated,
            ..key()
        };
        let (ids, calls) =
            fixture.during(|| [key(), other].map(|key| acquire(&device, &gl, key).unwrap()));
        assert_ne!(ids[0], ids[1]);
        assert_eq!(calls, [created(), created()]);
        let release = fixture.during(|| device.release_program(OP, &gl, ids[1]));
        assert_eq!(release, (Ok(()), vec![deleted(72)]));
    }

    #[test]
    fn the_order_of_constants_does_not_tell_keys_apart() {
        use FunctionConstantValue::U32;
        let id = constant(PipelineConstantKey::Id(1), U32(1));
        let other = constant(PipelineConstantKey::Id(2), U32(2));
        let name = constant(PipelineConstantKey::Name("a"), U32(3));
        assert_eq!(key_with(&[id, other, name]), key_with(&[name, other, id]));
    }

    #[test]
    fn a_constant_is_told_apart_by_its_kind_and_bits() {
        use FunctionConstantValue::{Bool, F32, I32, U32};
        let of = |value| key_with(&[constant(PipelineConstantKey::Id(1), value)]);
        assert_ne!(of(U32(1)), of(I32(1)));
        assert_ne!(of(U32(1)), of(Bool(true)));
        assert_ne!(of(F32(0.0)), of(F32(-0.0)));
        assert_ne!(of(F32(1.0)), of(U32(1.0_f32.to_bits())));
        assert_eq!(of(F32(f32::NAN)), of(F32(f32::NAN)));
        let named = key_with(&[constant(PipelineConstantKey::Name("1"), U32(1))]);
        assert_ne!(of(U32(1)), named);
    }

    // GL-322
    #[test]
    fn the_last_release_deletes_the_program_once() {
        let fixture = Fixture::new(&[71, 72]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let id = acquire(&device, &gl, key()).unwrap();
        acquire(&device, &gl, key()).unwrap();
        let release = || fixture.during(|| device.release_program(OP, &gl, id));
        assert_eq!(release(), (Ok(()), vec![]));
        assert_eq!(release(), (Ok(()), vec![deleted(71)]));
        // 消した後の識別子は、GL を呼ばずに受ける。
        assert_eq!(release(), (Ok(()), vec![]));
        let (again, calls) = fixture.during(|| acquire(&device, &gl, key()).unwrap());
        assert_ne!(again, id);
        assert_eq!(calls, [created()]);
        assert_eq!(release(), (Ok(()), vec![]));
    }

    #[test]
    fn a_borrow_lends_the_acquired_program_until_it_is_released() {
        let fixture = Fixture::new(&[71, 72]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let first = acquire(&device, &gl, key()).unwrap();
        let other = ProgramKey {
            entry_point: "other".to_owned(),
            ..key()
        };
        let second = acquire(&device, &gl, other).unwrap();
        let lent = |id| {
            let name = |program: &Program| format!("{program:?}");
            device.with_program(OP, &gl, id, name)
        };
        assert_ne!(lent(first).unwrap(), lent(second).unwrap());
        assert!(lent(first).unwrap().contains("71"));
        device.release_program(OP, &gl, first).unwrap();
        let mut called = false;
        let gone = device.with_program(OP, &gl, first, |_| called = true);
        assert_eq!(gone, Err(failure(OP, "the program is not in the table")));
        assert!(!called);
    }

    #[test]
    fn a_failed_creation_leaves_nothing_in_the_table() {
        let fixture = Fixture::new(&[71]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let failed = device.acquire_program(OP, &gl, key(), || Err(ContractError::Timeout));
        assert_eq!(failed, Err(ContractError::Timeout));
        let (result, calls) = fixture.during(|| acquire(&device, &gl, key()));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(calls, [created()]);
    }

    #[test]
    fn an_exhausted_count_or_id_space_fails_without_creating() {
        let fixture = Fixture::new(&[71]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        acquire(&device, &gl, key()).unwrap();
        for shared in device.programs.lock().unwrap().live.values_mut() {
            shared.uses = u64::MAX;
        }
        let used_up = acquire(&device, &gl, key());
        assert_eq!(used_up, Err(failure(OP, "program use count is exhausted")));
        device.programs.lock().unwrap().next = u64::MAX;
        let other = ProgramKey {
            entry_point: "other".to_owned(),
            ..key()
        };
        let mut created = 0;
        let full = device.acquire_program(OP, &gl, other, || {
            created += 1;
            Err(ContractError::Timeout)
        });
        assert_eq!(full, Err(failure(OP, "program id space is exhausted")));
        assert_eq!(created, 0);
    }

    // GL-322
    #[test]
    fn dropping_the_device_deletes_each_remaining_program_once() {
        let fixture = Fixture::new(&[71, 72, 73]);
        let device = fixture.open();
        {
            let gl = device.enter().unwrap();
            let entry = |name: &str| ProgramKey {
                entry_point: name.to_owned(),
                ..key()
            };
            acquire(&device, &gl, entry("a")).unwrap();
            acquire(&device, &gl, entry("a")).unwrap();
            acquire(&device, &gl, entry("b")).unwrap();
            let released = acquire(&device, &gl, entry("c")).unwrap();
            device.release_program(OP, &gl, released).unwrap();
        }
        let ((), calls) = fixture.during(|| drop(device));
        assert_eq!(calls, [deleted(71), deleted(72)]);
    }

    // GL-322
    #[test]
    fn threads_acquiring_one_key_at_once_create_one_program() {
        let fixture = Fixture::with_limit(&[71], LONG);
        let device = fixture.open();
        let (ids, calls) = acquire_at_once(&fixture, &device, vec![key(); THREADS]);
        assert_eq!(ids, [ids[0]; THREADS]);
        assert_eq!(calls, [created()]);
        assert_eq!(fixture.source.simulation.unused_answers(), []);
        let ((), calls) = fixture.during(|| {
            std::thread::scope(|scope| {
                for &id in &ids {
                    let device = &device;
                    scope.spawn(move || {
                        let gl = device.enter().unwrap();
                        device.release_program(OP, &gl, id).unwrap();
                    });
                }
            });
        });
        assert_eq!(calls, [deleted(71)]);
    }

    // GL-322
    #[test]
    fn threads_acquiring_different_keys_at_once_create_one_program_each() {
        let names: Vec<u64> = (71..).take(THREADS).collect();
        let fixture = Fixture::with_limit(&names, LONG);
        let device = fixture.open();
        let keys = (0..THREADS)
            .map(|index| ProgramKey {
                entry_point: format!("main{index}"),
                ..key()
            })
            .collect();
        let (ids, calls) = acquire_at_once(&fixture, &device, keys);
        for (index, id) in ids.iter().enumerate() {
            assert!(!ids[..index].contains(id), "{index}: {ids:?}");
        }
        assert_eq!(calls, vec![created(); THREADS]);
        assert_eq!(fixture.source.simulation.unused_answers(), []);
    }

    // GL-322
    #[test]
    fn a_busy_table_fails_without_waiting_or_calling_gl() {
        let fixture = Fixture::with_limit(&[71, 72], LONG);
        let device = fixture.open();
        let id = acquire(&device, &device.enter().unwrap(), key()).unwrap();
        // 受け口は scope の外に置き、時間切れの後の送信も受けられるようにする。
        let (send, receive) = mpsc::channel();
        let outcome = std::thread::scope(|scope| {
            let held = device.programs.lock().unwrap();
            let (fixture, device) = (&fixture, &device);
            scope.spawn(move || {
                let gl = device.enter().unwrap();
                let outcome = fixture.source.simulation.during(|| {
                    let found = acquire(device, &gl, key());
                    let other = ProgramKey {
                        entry_point: "other".to_owned(),
                        ..key()
                    };
                    let mut created = 0;
                    let missing = device.acquire_program(OP, &gl, other, || {
                        created += 1;
                        Err(ContractError::Timeout)
                    });
                    let released = device.release_program(OP, &gl, id);
                    (found, missing, created, released)
                });
                send.send(outcome).unwrap();
            });
            let outcome = receive.recv_timeout(LONG);
            // 照らす前に錠を放す。錠を待つ実装でも、固まらずに失敗する。
            drop(held);
            outcome
        });
        let ((found, missing, created, released), calls) = outcome.expect("waited for the table");
        let busy = failure(OP, "the program table is busy");
        assert_eq!(found, Err(busy.clone()));
        assert_eq!(missing, Err(busy.clone()));
        assert_eq!(released, Err(busy));
        assert_eq!(created, 0);
        assert_eq!(calls, []);
        assert_eq!(device.check_not_lost(), Ok(()));
        let gl = device.enter().unwrap();
        let release = fixture.during(|| device.release_program(OP, &gl, id));
        assert_eq!(release, (Ok(()), vec![deleted(71)]));
    }

    // GL-322
    #[test]
    fn a_poisoned_table_keeps_working() {
        let fixture = Fixture::new(&[71, 72]);
        let device = fixture.open();
        let gl = device.enter().unwrap();
        let id = acquire(&device, &gl, key()).unwrap();
        let other = ProgramKey {
            entry_point: "other".to_owned(),
            ..key()
        };
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            device.acquire_program(OP, &gl, other.clone(), || panic!("creation panics"))
        }));
        assert!(panicked.is_err());
        assert!(device.programs.is_poisoned());
        let (again, calls) = fixture.during(|| acquire(&device, &gl, other));
        assert!(again.is_ok(), "{again:?}");
        assert_eq!(calls, [created()]);
        let release = fixture.during(|| device.release_program(OP, &gl, id));
        assert_eq!(release, (Ok(()), vec![deleted(71)]));
        drop(gl);
        let ((), calls) = fixture.during(|| drop(device));
        assert_eq!(calls, [deleted(72)]);
    }
}
