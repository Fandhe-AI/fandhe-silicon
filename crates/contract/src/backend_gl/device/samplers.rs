//! GL の device のサンプラーの作成と破棄（TASK-2653 のポインタ）。
//!
//! 渡す値は、共通の検査（`check_sampler_descriptor`）を通ったもの。ここでは調べ直さない。
//! 破棄する公開の操作は無い。device を落とすときに、残っている物を全部消す。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

use fandhe_silicon_core::sampler::{ResolvedSampler, SamplerHandle};

use super::super::gl::Sampler;
use super::super::sampler;
use super::*;

const OP: &str = "create_sampler";

/// 1 つの device が同時に持てるサンプラーの数。GL に、この数を答える問い合わせは無い。
const CAPACITY: u32 = 4_000;

/// サンプラーの識別子の源。
static NEXT_SAMPLER_ID: AtomicU64 = AtomicU64::new(1);

/// 識別子を 1 つ取る。尽きていれば、操作 `op` の失敗を返す。
fn next_id(op: &'static str) -> Result<u64, ContractError> {
    take_next(&NEXT_SAMPLER_ID).ok_or_else(|| ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "sampler id space is exhausted".to_owned(),
    })
}

/// 発行済みのサンプラー 1 つ。
struct LiveSampler {
    /// ハンドルに載せた世代。
    generation: u64,
    name: Sampler,
    /// 作ったときの値。
    resolved: ResolvedSampler,
    /// 使う命令を送った最後の投入。無ければ 0。
    last_use: u64,
}

/// サンプラーの表。
#[derive(Default)]
pub(super) struct Samplers {
    /// 発行済みのサンプラー。鍵はハンドルの識別子。
    live: BTreeMap<u64, LiveSampler>,
    /// 作っている途中の数。
    reserved: usize,
    /// 破棄を受け付けて、GL から消していない物。
    doomed: Vec<LiveSampler>,
}

impl Samplers {
    /// 破棄を受け付けた物のうち、使った投入の完了を確かめた物を GL から消す。`confirmed` は、確かめた最後の投入。
    pub(super) fn delete_doomed(&mut self, gl: &Current<'_>, confirmed: u64) {
        let unused = |sampler: &mut LiveSampler| sampler.last_use <= confirmed;
        for sampler in self.doomed.extract_if(.., unused) {
            gl.delete_sampler(sampler.name);
        }
    }

    /// 持っている物を全部 GL から消す。使っている投入が残っていないときに呼ぶ。
    pub(super) fn delete_all(self, gl: &Current<'_>) {
        for sampler in self.doomed.into_iter().chain(self.live.into_values()) {
            gl.delete_sampler(sampler.name);
        }
    }

    /// 使う命令を送った最後の投入を書く欄。発行済みでなければ `None`。
    pub(super) fn last_use(&mut self, id: u64) -> Option<&mut u64> {
        self.live.get_mut(&id).map(|sampler| &mut sampler.last_use)
    }

    /// 枠が無いか。作っている途中の物と、破棄を受け付けて GL に残っている物も数える。
    fn is_full(&self) -> bool {
        self.live.len() + self.reserved + self.doomed.len() >= CAPACITY as usize
    }

    /// 作る枠を 1 つ取る。同時に作っても `CAPACITY` を超えない。
    fn reserve(&mut self) -> Result<(), ContractError> {
        if self.is_full() {
            return Err(ContractError::CapacityExceeded {
                op: OP,
                backend: BACKEND,
                capacity: CAPACITY,
            });
        }
        self.reserved += 1;
        Ok(())
    }
}

/// サンプラーの数。公開の計数器には載せない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SamplerCounts {
    /// 発行済み。
    pub(super) live: usize,
    /// 破棄を受け付けて、消していないもの。
    pub(super) pending: usize,
}

impl GlDevice {
    /// 表の錠を取る。扱いは `lock_buffers` と同じ。
    pub(super) fn lock_samplers(&self) -> MutexGuard<'_, Samplers> {
        self.samplers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// サンプラーを作る。
    ///
    /// - 写し方の無い値は、GL を呼ばずに `sampler::settings` のエラー。
    /// - GL に在る数が `CAPACITY` なら `CapacityExceeded`。device は使い続けられる。破棄を受け付けた物が残っているときだけ、
    ///   断る前に順番を取って、使い終えた物を消す（取れなければ `Timeout`）。残っていなければ、順番を待たず、GL も呼ばない。
    /// - 順番・溜まっていたエラー・作成の失敗の扱いは、バッファの `allocate` と同じ。
    pub(super) fn create_sampler(
        &self,
        resolved: &ResolvedSampler,
    ) -> Result<SamplerHandle, ContractError> {
        self.create_labelled_sampler(resolved, None)
    }

    /// `create_sampler` に名前を足したもの。名前の扱いは `create_texture` と同じ。
    pub(super) fn create_labelled_sampler(
        &self,
        resolved: &ResolvedSampler,
        label: Option<&str>,
    ) -> Result<SamplerHandle, ContractError> {
        self.check_not_lost()?;
        let settings = sampler::settings(resolved)?;
        let label = self.prepare_label(label)?;
        let id = next_id(OP)?;
        let waits_for_deletion = {
            let samplers = self.lock_samplers();
            samplers.is_full() && !samplers.doomed.is_empty()
        };
        if waits_for_deletion {
            // 順番が取れないことやロストを、上限のせいにしない。
            let gl = self.enter()?;
            self.delete_doomed(&gl)?;
        }
        self.lock_samplers().reserve()?;
        let created = self.create_reserved(id, *resolved, settings, label);
        if created.is_err() {
            self.lock_samplers().reserved -= 1;
        }
        created
    }

    /// `reserve` で取った枠に作る。成功したときだけ、枠を発行済みに替える。
    fn create_reserved(
        &self,
        id: u64,
        resolved: ResolvedSampler,
        settings: Vec<sampler::Setting>,
        label: Option<CString>,
    ) -> Result<SamplerHandle, ContractError> {
        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        self.keep_earlier_errors(OP, &gl)?;
        let Some(name) = gl.create_sampler() else {
            return Err(self.allocation_failure(OP, &read_errors(&gl)));
        };
        for setting in settings {
            gl.set_sampler(&name, setting);
        }
        if let Err(errors) = check_errors(&gl) {
            gl.delete_sampler(name);
            return Err(self.allocation_failure(OP, &errors));
        }
        if let Some(label) = label
            && let Err(errors) = self.name_object(&gl, Named::Sampler(&name), &label)
        {
            gl.delete_sampler(name);
            return Err(self.allocation_failure(OP, &errors));
        }

        let generation = self.generation();
        let live = LiveSampler {
            generation,
            name,
            resolved,
            last_use: 0,
        };
        let mut samplers = self.lock_samplers();
        samplers.reserved -= 1;
        samplers.live.insert(id, live);
        Ok(SamplerHandle::__backend_new(generation, id, self.id))
    }

    /// サンプラーを破棄する。この device の表に無いハンドルでは何もしない。
    ///
    /// 待たない。送った命令が使っているときと、順番が取れないときの扱いは、バッファの解放と同じ。
    pub(super) fn destroy_sampler(&self, handle: &SamplerHandle) {
        {
            let mut samplers = self.lock_samplers();
            let id = handle.__backend_id();
            let known = samplers.live.get(&id).is_some_and(|sampler| {
                handle.__backend_device_id() == self.id
                    && handle.__backend_generation() == sampler.generation
            });
            if !known {
                return;
            }
            if let Some(sampler) = samplers.live.remove(&id) {
                samplers.doomed.push(sampler);
            }
        }
        self.flush_doomed();
    }

    /// 発行済みのサンプラーを作ったときの値。
    ///
    /// エラー: ほかの device のハンドルは `DeviceMismatch`、表に無いハンドルは `InvalidArgument`。
    pub(super) fn sampler_value(
        &self,
        handle: &SamplerHandle,
    ) -> Result<ResolvedSampler, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let samplers = self.lock_samplers();
        let live = samplers.live.get(&handle.__backend_id());
        live.filter(|sampler| sampler.generation == handle.__backend_generation())
            .map(|sampler| sampler.resolved)
            .ok_or_else(|| unknown("sampler"))
    }

    /// サンプラーの数。
    pub(super) fn sampler_counts(&self) -> SamplerCounts {
        let samplers = self.lock_samplers();
        SamplerCounts {
            live: samplers.live.len(),
            pending: samplers.doomed.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::sampler::{
        AddressMode, CompareFunction, FilterMode, MipmapFilterMode, SamplerBorderColor,
        SamplerDescriptor, check_sampler_descriptor,
    };

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::values::{GlValues, SAMPLE};
    use super::*;

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GL_INVALID_VALUE: u32 = 0x0501;
    const GEN_SAMPLERS: Call = Call::Gl(GlCall::GenSamplers);
    const INTEGER: Call = Call::Gl(GlCall::SamplerParameteri);
    const FLOATS: Call = Call::Gl(GlCall::SamplerParameterfv);
    const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    const DELETE_71: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteSamplers), "71");

    /// どの機能も持つ device。
    struct Everything;
    impl Capabilities for Everything {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    /// 既定の記述子を `change` で書き換え、共通の検査を通した値。
    fn resolved(change: impl FnOnce(&mut SamplerDescriptor<'_>)) -> ResolvedSampler {
        let mut desc = SamplerDescriptor::default();
        change(&mut desc);
        check_sampler_descriptor(&desc, &Everything, |_| CapabilityLevel::S1).unwrap()
    }

    fn plain() -> ResolvedSampler {
        resolved(|_| {})
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `errors` は、`devices` 個の device を開いた後に読む値。
        fn new(devices: usize, simulation: Simulation, errors: &[u64]) -> Self {
            Self::valued(SAMPLE.gl, devices, simulation, errors)
        }

        /// `new` の、模擬が返す GL の値を選ぶもの。
        fn valued(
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
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            Self { source, part }
        }

        fn open(&self) -> GlDevice {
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
            let context = ContextVersion::Es((3, 0));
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

    /// 作っている途中の物が無いことも確かめる。
    fn counts(device: &GlDevice) -> [usize; 2] {
        assert_eq!(device.lock_samplers().reserved, 0);
        let SamplerCounts { live, pending } = device.sampler_counts();
        [live, pending]
    }

    fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    // GL-205〜GL-210
    #[test]
    fn a_sampler_is_created_with_its_settings_counted_and_deleted_once() {
        let everything = resolved(|desc| {
            desc.address_mode_u = AddressMode::Repeat;
            desc.address_mode_v = AddressMode::MirrorRepeat;
            desc.address_mode_w = AddressMode::ClampToBorder;
            desc.border_color = Some(SamplerBorderColor::OpaqueBlack);
            desc.min_filter = FilterMode::Linear;
            desc.mag_filter = FilterMode::Linear;
            desc.mipmap_filter = MipmapFilterMode::Linear;
            desc.lod_min_clamp = 1.25;
            desc.lod_max_clamp = 7.5;
            desc.anisotropy_clamp = 16;
            desc.compare = Some(CompareFunction::Less);
        });
        let without_a_border_axis =
            resolved(|desc| desc.border_color = Some(SamplerBorderColor::OpaqueWhite));
        for (sampler, settings) in [
            (
                everything,
                &[
                    Row::passes(INTEGER, "71 0x2801=0x2703"),
                    Row::passes(INTEGER, "71 0x2800=0x2601"),
                    Row::passes(INTEGER, "71 0x2802=0x2901"),
                    Row::passes(INTEGER, "71 0x2803=0x8370"),
                    Row::passes(INTEGER, "71 0x8072=0x812D"),
                    Row::passes(FLOATS, "71 0x1004=[0.0, 0.0, 0.0, 1.0]"),
                    Row::passes(FLOATS, "71 0x813A=[1.25, 0.0, 0.0, 0.0]"),
                    Row::passes(FLOATS, "71 0x813B=[7.5, 0.0, 0.0, 0.0]"),
                    Row::passes(INTEGER, "71 0x84FE=0x0010"),
                    Row::passes(INTEGER, "71 0x884C=0x884E"),
                    Row::passes(INTEGER, "71 0x884D=0x0201"),
                ][..],
            ),
            (
                without_a_border_axis,
                &[
                    Row::passes(INTEGER, "71 0x2801=0x2700"),
                    Row::passes(INTEGER, "71 0x2800=0x2600"),
                    Row::passes(INTEGER, "71 0x2802=0x812F"),
                    Row::passes(INTEGER, "71 0x2803=0x812F"),
                    Row::passes(INTEGER, "71 0x8072=0x812F"),
                    Row::passes(FLOATS, "71 0x813A=[0.0, 0.0, 0.0, 0.0]"),
                    Row::passes(FLOATS, "71 0x813B=[32.0, 0.0, 0.0, 0.0]"),
                ],
            ),
        ] {
            let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
            let fixture = Fixture::new(1, simulation, &[0, 0]);
            let device = fixture.open();
            let counters = device.internal_counters();
            let (handle, calls) = fixture.during(|| device.create_sampler(&sampler).unwrap());
            let mut expected = vec![MARK, READ_ERROR, Row::passes(GEN_SAMPLERS, "")];
            expected.extend_from_slice(settings);
            expected.push(READ_ERROR);
            assert_calls(&calls, &expected);
            assert_eq!(counts(&device), [1, 0]);
            // 公開の計数器は、バッファだけを数える。
            assert_eq!(device.internal_counters(), counters);

            let ((), calls) = fixture.during(|| device.destroy_sampler(&handle));
            assert_calls(&calls, &[MARK, DELETE_71]);
            assert_eq!(counts(&device), [0, 0]);
            let ((), calls) = fixture.during(|| device.destroy_sampler(&handle));
            assert_calls(&calls, &[]);
            fixture.assert_all_used();
        }
    }

    // GL-205
    #[test]
    fn a_device_holds_at_most_4000_samplers() {
        let names: Vec<u64> = (1..=4_003).collect();
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &names);
        let fixture = Fixture::new(1, simulation, &[0, 0x0502, 0, 0, 0, 0, 0, 0, 0]);
        let device = fixture.open();
        // 1 つずつ `create_sampler` で作ると、模擬の記録が長くなって遅い。
        let gl = fixture.part.context.enter().unwrap();
        for id in 0..3_999 {
            let live = LiveSampler {
                generation: device.generation(),
                name: gl.create_sampler().unwrap(),
                resolved: plain(),
                last_use: 0,
            };
            device.lock_samplers().live.insert(u64::MAX - id, live);
        }
        drop(gl);

        let assert_full = || {
            let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
            let full = ContractError::CapacityExceeded {
                op: "create_sampler",
                backend: BACKEND,
                capacity: 4_000,
            };
            assert_eq!(result.err(), Some(full));
            // GL も、context を使えるようにする関数も呼ばない。
            assert_calls(&calls, &[]);
            assert_eq!(device.check_not_lost(), Ok(()));
        };

        // ほかのスレッドが作っている途中の物も数える。
        device.lock_samplers().reserve().unwrap();
        assert_full();
        device.lock_samplers().reserved = 0;

        // 作れなかった分は数えない。
        assert!(matches!(
            device.create_sampler(&plain()),
            Err(ContractError::BackendFailure { .. })
        ));
        let last = device.create_sampler(&plain()).unwrap();
        assert_eq!(counts(&device), [4_000, 0]);
        assert_full();

        // 数が減れば、また作れる。
        device.destroy_sampler(&last);
        device.create_sampler(&plain()).unwrap();

        // GL に残っている物も数える。使い終えた物は、次の作成が断る前に消す。
        {
            let mut samplers = device.lock_samplers();
            let (_, sampler) = samplers.live.pop_first().unwrap();
            samplers.doomed.push(sampler);
        }
        assert_eq!(counts(&device), [3_999, 1]);
        let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
        result.unwrap();
        let order: Vec<Call> = calls[..5].iter().map(|logged| logged.call).collect();
        let [mark, delete] = [
            Call::Egl(EglCall::MakeCurrent),
            Call::Gl(GlCall::DeleteSamplers),
        ];
        assert_eq!(order, [mark, delete, mark, GET_ERROR, GEN_SAMPLERS]);
        assert_eq!(counts(&device), [4_000, 0]);

        // 使っている投入の完了を確かめるまでは消せないので、枠は空かない。
        {
            let mut samplers = device.lock_samplers();
            let (_, mut sampler) = samplers.live.pop_first().unwrap();
            sampler.last_use = 1;
            samplers.doomed.push(sampler);
        }
        let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
        assert!(matches!(
            result,
            Err(ContractError::CapacityExceeded { .. })
        ));
        assert_calls(&calls, &[MARK]);
        assert_eq!(counts(&device), [3_999, 1]);
        fixture.assert_all_used();
    }

    #[test]
    fn a_full_device_names_the_reason_it_could_not_make_room() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
        let fixture = Fixture::new(1, simulation, &[0; 2]);
        let device = fixture.open();
        device.create_sampler(&plain()).unwrap();
        {
            let mut samplers = device.lock_samplers();
            let (_, sampler) = samplers.live.pop_first().unwrap();
            samplers.doomed.push(sampler);
            samplers.reserved = 3_999;
        }
        // 順番が取れない。
        let turn = fixture.part.context.enter().unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| device.create_sampler(&plain()).map(|_| ()));
            assert_eq!(waiting.join().unwrap(), Err(ContractError::Timeout));
        });
        drop(turn);
        // 同じ context のメモリ不足。
        fixture.part.context.set_out_of_memory();
        assert_eq!(device.create_sampler(&plain()).err(), Some(lost(&device)));
        // 断った作成は、枠を取っていない。
        assert_eq!(device.lock_samplers().reserved, 3_999);
    }

    // GL-329
    #[test]
    fn a_later_error_deletes_the_sampler_and_is_named() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71, 71]);
        let fixture = Fixture::new(1, simulation, &[0, 0x0500, 0x0501, 0, 0, 0]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
        assert_eq!(
            result.err(),
            Some(ContractError::BackendFailure {
                op: "create_sampler",
                backend: BACKEND,
                detail: "GL_INVALID_ENUM, GL_INVALID_VALUE".to_owned(),
            })
        );
        assert_calls(&calls[calls.len() - 1..], &[DELETE_71]);
        assert_eq!(counts(&device), [0, 0]);
        // device は使い続けられる。
        assert!(device.create_sampler(&plain()).is_ok());
        fixture.assert_all_used();
    }

    // GL-329
    #[test]
    fn running_out_of_memory_loses_every_device_of_the_context() {
        for (name, errors, deleted) in [
            // 名前を作れない。エラーが読めなくても、メモリ不足とみなす。
            (0, &[0, 0][..], false),
            (0, &[0, 0x0505, 0], false),
            // 作成の前と後。
            (71, &[0x0505, 0], false),
            (71, &[0, 0x0505, 0], true),
        ] {
            let mut simulation = Simulation::new();
            if errors[0] == 0 {
                simulation = simulation.answering(GEN_SAMPLERS, &[name]);
            }
            let fixture = Fixture::new(2, simulation, errors);
            let [device, other] = [fixture.open(), fixture.open()];
            let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
            assert_eq!(result.err(), Some(lost(&device)), "{name} {errors:?}");
            let deletions = calls
                .iter()
                .filter(|logged| logged.call == Call::Gl(GlCall::DeleteSamplers));
            assert_eq!(deletions.count(), usize::from(deleted));
            assert_eq!(counts(&device), [0, 0]);

            // 同じ context の別の device は、次の作成で使えなくなる。
            assert_eq!(other.check_not_lost(), Ok(()));
            let (result, calls) = fixture.during(|| other.create_sampler(&plain()));
            assert_eq!(result.err(), Some(lost(&other)));
            assert_calls(&calls, &[MARK]);
            fixture.assert_all_used();
        }
    }

    // GL-329
    #[test]
    fn a_missing_name_with_another_error_is_that_error() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[0]);
        let fixture = Fixture::new(1, simulation, &[0, 0x0502, 0]);
        let device = fixture.open();
        assert_eq!(
            device.create_sampler(&plain()).err(),
            Some(ContractError::BackendFailure {
                op: "create_sampler",
                backend: BACKEND,
                detail: "GL_INVALID_OPERATION".to_owned(),
            })
        );
        assert_eq!(device.check_not_lost(), Ok(()));
        fixture.assert_all_used();
    }

    // GL-329
    #[test]
    fn an_earlier_error_is_kept_and_does_not_fail_the_creation() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
        let fixture = Fixture::new(1, simulation, &[0x0502, 0, 0]);
        let device = fixture.open();
        assert!(device.create_sampler(&plain()).is_ok());
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0502]);
        fixture.assert_all_used();
    }

    // GL-210
    #[test]
    fn a_handle_the_device_does_not_hold_destroys_nothing() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
        let fixture = Fixture::new(2, simulation, &[0, 0]);
        let [device, other] = [fixture.open(), fixture.open()];
        let handle = device.create_sampler(&plain()).unwrap();
        let (generation, id) = (handle.__backend_generation(), handle.__backend_id());
        let stale = SamplerHandle::__backend_new(generation + 9, id, device.id);
        let foreign = SamplerHandle::__backend_new(generation, id, other.id);
        let ((), calls) = fixture.during(|| {
            device.destroy_sampler(&stale);
            device.destroy_sampler(&foreign);
            other.destroy_sampler(&handle);
        });
        assert_calls(&calls, &[]);
        assert_eq!(counts(&device), [1, 0]);
    }

    // GL-210
    #[test]
    fn without_the_turn_a_sampler_waits_for_the_next_creation() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71, 73]);
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open();
        let handle = device.create_sampler(&plain()).unwrap();
        let turn = fixture.part.context.enter().unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                device.destroy_sampler(&handle);
                device.create_sampler(&plain()).map(|_| ())
            });
            assert_eq!(waiting.join().unwrap(), Err(ContractError::Timeout));
        });
        drop(turn);
        assert_eq!(counts(&device), [0, 1]);
        let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
        result.unwrap();
        assert_calls(&calls[..2], &[MARK, DELETE_71]);
        assert_eq!(counts(&device), [1, 0]);
    }

    // GL-210
    #[test]
    fn dropping_the_device_deletes_every_sampler_that_is_left() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71, 72]);
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open();
        for _ in 0..2 {
            device.create_sampler(&plain()).unwrap();
        }
        // 1 つは、破棄を受け付けて消していない物にする。
        {
            let mut samplers = device.lock_samplers();
            let (_, sampler) = samplers.live.pop_last().unwrap();
            samplers.doomed.push(sampler);
        }
        let ((), calls) = fixture.during(|| drop(device));
        let deleted = Row::passes(Call::Gl(GlCall::DeleteSamplers), "72");
        assert_calls(&calls[..3], &[MARK, deleted, DELETE_71]);
    }

    #[test]
    fn a_lost_device_creates_nothing_and_still_deletes() {
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71, 0]).failing(
            GET_ERROR,
            When::Nth(5),
            0x0507,
        );
        let fixture = Fixture::new(1, simulation, &[0; 4]);
        let device = fixture.open();
        let handle = device.create_sampler(&plain()).unwrap();
        let old = device.generation();
        // 2 回目は名前を作れず、読んだエラーが context のロスト。
        assert_eq!(device.create_sampler(&plain()).err(), Some(lost(&device)));
        assert_ne!(device.generation(), old);
        assert!(!fixture.part.context.is_out_of_memory());
        let (result, calls) = fixture.during(|| device.create_sampler(&plain()));
        assert_eq!(result.err(), Some(lost(&device)));
        assert_calls(&calls, &[]);
        let ((), calls) = fixture.during(|| device.destroy_sampler(&handle));
        assert_calls(&calls, &[MARK, DELETE_71]);
        fixture.assert_all_used();
    }

    // GL-71
    #[test]
    fn a_sampler_takes_its_label_after_the_settings() {
        for (code, failures) in [(0, 0), (u64::from(GL_INVALID_VALUE), 1)] {
            let integers = vec![(IntegerName::MAX_LABEL_LENGTH, 8)].leak();
            let values = GlValues {
                integers,
                ..SAMPLE.gl
            };
            let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
            let errors: &[u64] = if code == 0 {
                &[0, 0, 0]
            } else {
                &[0, 0, code, 0]
            };
            let fixture = Fixture::valued(values, 1, simulation, errors);
            let mut device = fixture.open();
            device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
            let create = || device.create_labelled_sampler(&plain(), Some("name"));
            let (result, calls) = fixture.during(create);
            result.unwrap();
            let label = Row::passes(Call::Gl(GlCall::ObjectLabel), "0x82E6 71 \"name\"");
            let limit = Row::passes(Call::Gl(GlCall::GetIntegerv), "0x82E8");
            let at = calls.len() - if code == 0 { 3 } else { 4 };
            assert_calls(
                &calls[at - 1..at + 3],
                &[READ_ERROR, limit, label, READ_ERROR],
            );
            assert_eq!(device.internal_counters().naming_failures(), failures);
            assert_eq!(counts(&device), [1, 0]);
            fixture.assert_all_used();
        }
    }

    // GL-71
    #[test]
    fn a_nul_byte_in_a_label_is_refused_before_any_gl_call() {
        let fixture = Fixture::new(1, Simulation::new(), &[]);
        let device = fixture.open();
        let create = || device.create_labelled_sampler(&plain(), Some("a\0b"));
        let (result, calls) = fixture.during(create);
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[]);
        assert_eq!(counts(&device), [0, 0]);
        fixture.assert_all_used();
    }

    // GL-71・GL-329
    #[test]
    fn a_fatal_error_after_the_label_call_deletes_the_sampler() {
        let integers = vec![(IntegerName::MAX_LABEL_LENGTH, 8)].leak();
        let values = GlValues {
            integers,
            ..SAMPLE.gl
        };
        let simulation = Simulation::new().answering(GEN_SAMPLERS, &[71]);
        let errors = [0, 0, u64::from(GL_CONTEXT_LOST), 0];
        let fixture = Fixture::valued(values, 1, simulation, &errors);
        let mut device = fixture.open();
        device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
        let create = || device.create_labelled_sampler(&plain(), Some("name"));
        let (result, calls) = fixture.during(create);
        assert_eq!(result.err(), Some(lost(&device)));
        assert_calls(&calls[calls.len() - 1..], &[DELETE_71]);
        assert_eq!(counts(&device), [0, 0]);
        fixture.assert_all_used();
    }
}
