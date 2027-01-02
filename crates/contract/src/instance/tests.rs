//! `BundledInstance` の作成・列挙・選択と、記述子を受ける device の要求を模擬の部品で確かめる（TASK-2967）。
//! ビルドの集合は引数で渡すので、背後実装の feature と target の組に依らない。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Barrier, Mutex};

use fandhe_silicon_core::adapter::{DeviceType, FeatureLevel, InfoValue, PowerPreference};
use fandhe_silicon_core::capability::{CUSTOM_PORT_AVAILABLE, CapabilityEvidence};
use fandhe_silicon_core::compute_extension::{MemoryOrder, MemoryScope, SyncOperation};
use fandhe_silicon_core::cuda_tile::TileEntryKind;
use fandhe_silicon_core::device::{DeviceDiagnostics, DeviceOwnership, Profile, as_custom};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::feature_key::{FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC};
use fandhe_silicon_core::instance::{
    MemoryBudgetThresholds, ShaderLogOptions, as_custom_adapter, as_custom_instance,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_value::{LimitValue, XLIMIT_SIMD_WIDTH};
use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};

use super::select::{Miss, select};
use super::*;
use crate::build_backends::enabled_backends;

/// 部品の列挙の結果。adapter の列か、失敗の理由。
type Outcome = Result<Vec<Arc<MockAdapter>>, &'static str>;

struct MockPart {
    outcome: Outcome,
}

impl BackendPart for MockPart {
    fn adapters(self: Arc<Self>) -> Result<PartList, String> {
        match &self.outcome {
            Ok(adapters) => Ok(PartList {
                adapters: adapters
                    .iter()
                    .map(|adapter| Arc::clone(adapter) as Arc<dyn AdapterPart>)
                    .collect(),
                ..PartList::default()
            }),
            Err(reason) => Err((*reason).to_owned()),
        }
    }
}

const MOCK_LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 1,
    max_dispatch_dims: [2, 3, 4],
    max_texture_size: 5,
};

/// 破棄された順の記録。
type Drops = Arc<Mutex<Vec<&'static str>>>;

/// 識別と `errors` だけに答える模擬の device。`Drop` は自分を記録してから `_part` を放す。
struct MockDevice {
    backend: BackendKind,
    errors: ErrorRouter,
    drops: Option<Drops>,
    _part: Option<Arc<OwningPart>>,
}

impl MockDevice {
    fn new(backend: BackendKind) -> Self {
        Self {
            backend,
            errors: ErrorRouter::new(),
            drops: None,
            _part: None,
        }
    }
}

impl Drop for MockDevice {
    fn drop(&mut self) {
        if let Some(drops) = &self.drops {
            drops.lock().unwrap().push("device");
        }
    }
}

impl Capabilities for MockDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        MOCK_FLAGS
    }
}

impl Device for MockDevice {
    fn backend(&self) -> BackendKind {
        self.backend
    }

    fn ownership(&self) -> &DeviceOwnership {
        &DeviceOwnership::ProductIndependent
    }

    fn generation(&self) -> u64 {
        1
    }

    fn memory(&self) -> &dyn MemoryOps {
        unreachable!()
    }

    fn queue(&self) -> &dyn CommandQueue {
        unreachable!()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        unreachable!()
    }

    fn errors(&self) -> &ErrorRouter {
        &self.errors
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        unreachable!()
    }
}

/// device の作成の記録と台本。
#[derive(Default)]
struct Creation {
    /// 部品が受けた要求の背後実装・プロファイルと、渡された値。
    calls: Mutex<Vec<(BackendKind, Profile, PartContext)>>,
    /// 先頭から 1 つずつ返す失敗。空なら成功する。
    failures: Mutex<VecDeque<ContractError>>,
    /// 最初の 1 回だけ、入った合図と再開の合図の 2 回待つ。
    block: Mutex<Option<Arc<Barrier>>>,
}

/// 問合せの既定の本体からは出ない値を返し、呼ばれた method の名前を残す模擬の adapter。
struct MockAdapter {
    info: AdapterInfo,
    fits: bool,
    fits_calls: AtomicUsize,
    calls: Mutex<Vec<&'static str>>,
    creation: Creation,
    /// `SHADER_LOG` の答え。
    shader_log: CapabilityQuery,
}

impl MockAdapter {
    fn record(&self, name: &'static str) {
        self.calls.lock().unwrap().push(name);
    }
}

impl Capabilities for MockAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.record("query");
        CapabilityLevel::S3
    }

    fn limits(&self) -> &LimitsTable {
        self.record("limits");
        &MOCK_LIMITS
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.record("query_ex");
        if feature == SHADER_LOG {
            return self.shader_log;
        }
        MOCK_ROW
    }

    fn query_list(&self, _: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.record("query_list");
        [
            FeatureId("mock"),
            FEATURE_SHADER_FLOAT32_ATOMIC,
            FEATURE_SHADER_F16,
        ]
        .map(|key| (key, MOCK_ROW))
        .to_vec()
    }

    fn query_sync_combination(&self, _: SyncCombination) -> CapabilityQuery {
        self.record("query_sync_combination");
        CUSTOM_PORT_AVAILABLE
    }

    fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
        self.record("texture_format_features");
        TextureFormatFeatures::capture_failed()
    }

    fn query_entries(&self, _: FeatureId) -> CapabilityEntries {
        self.record("query_entries");
        CapabilityEntries::capture_failed()
    }

    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        self.record("query_value");
        mock_value()
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.record("tile_entries");
        vec![mock_tile_entry()]
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.record("instance_flags_supported");
        MOCK_FLAGS
    }
}

impl AdapterPart for MockAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn fits(&self, _: PowerPreference) -> bool {
        self.fits_calls.fetch_add(1, Ordering::Relaxed);
        self.fits
    }

    fn create_device(
        &self,
        req: DeviceRequest,
        context: PartContext,
    ) -> Result<Box<dyn Device>, ContractError> {
        self.creation
            .calls
            .lock()
            .unwrap()
            .push((req.backend, req.profile, context));
        let block = self.creation.block.lock().unwrap().take();
        if let Some(block) = block {
            block.wait();
            block.wait();
        }
        match self.creation.failures.lock().unwrap().pop_front() {
            Some(error) => Err(error),
            None => Ok(Box::new(MockDevice::new(req.backend))),
        }
    }
}

const MOCK_ROW: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

fn mock_value() -> LimitValueQuery {
    LimitValueQuery::with_value(
        CapabilityLevel::S1,
        Some(CapabilityEvidence::RuntimeApi),
        LimitValue::Integer(7),
    )
    .unwrap()
}

/// 既定の本体からは出ない旗の集合。
const MOCK_FLAGS: InstanceFlags = InstanceFlags::DISCARD_HAL_LABELS;

/// 既定の本体からは出ない行。
fn mock_tile_entry() -> TileEntry {
    let mut row = TileEntry::without_entry(TileEntryKind::TileIr);
    row.query = MOCK_ROW;
    row.architectures = vec![(12, 1)];
    row
}

/// `id` をベンダーの番号に持つ adapter。
fn adapter(id: u32, backend: BackendKind, device_type: DeviceType, fits: bool) -> Arc<MockAdapter> {
    adapter_with_log(id, backend, device_type, fits, MOCK_ROW)
}

/// `SHADER_LOG` に `shader_log` を答える adapter。
fn adapter_with_log(
    id: u32,
    backend: BackendKind,
    device_type: DeviceType,
    fits: bool,
    shader_log: CapabilityQuery,
) -> Arc<MockAdapter> {
    let mut info = AdapterInfo::new(backend, device_type);
    info.vendor = InfoValue::Known(id);
    Arc::new(MockAdapter {
        info,
        fits,
        fits_calls: AtomicUsize::new(0),
        calls: Mutex::new(Vec::new()),
        creation: Creation::default(),
        shader_log,
    })
}

fn discrete(id: u32, backend: BackendKind) -> Arc<MockAdapter> {
    adapter(id, backend, DeviceType::DiscreteGpu, true)
}

/// `present` を作る順の部品にし、`absent` は部品の無い背後実装にした instance。
fn bundled(
    descriptor: &InstanceDescriptor,
    present: Vec<(BackendKind, Outcome)>,
    absent: &[BackendKind],
) -> BundledInstance {
    let mut enabled = BackendSet::empty();
    for kind in present.iter().map(|(kind, _)| kind).chain(absent) {
        enabled.insert(BackendSet::from_kind(*kind));
    }
    let ctors: Vec<(BackendKind, Box<PartCtor>)> = present
        .into_iter()
        .map(|(kind, outcome)| {
            let ctor: Box<PartCtor> = Box::new(move |_| {
                Ok(Arc::new(MockPart {
                    outcome: outcome.clone(),
                }))
            });
            (kind, ctor)
        })
        .collect();
    let parts: Vec<(BackendKind, &PartCtor)> =
        ctors.iter().map(|(kind, ctor)| (*kind, &**ctor)).collect();
    BundledInstance::from_parts(descriptor, enabled, &parts).unwrap()
}

fn instance(present: Vec<(BackendKind, Outcome)>) -> BundledInstance {
    bundled(&descriptor(BackendSet::all()), present, &[])
}

/// 選択の結果を、比べられる `AdapterInfo` にする。
fn picked(
    instance: &BundledInstance,
    options: &AdapterOptions,
) -> Result<AdapterInfo, ContractError> {
    let result = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&result);
    instance.request_adapter_then(
        options,
        Box::new(move |adapter| {
            sink.lock()
                .unwrap()
                .push(adapter.map(|adapter| adapter.info().clone()));
        }),
    );
    let mut calls = result.lock().unwrap();
    assert_eq!(calls.len(), 1);
    calls.remove(0)
}

fn request() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn options(preference: PowerPreference, fallback: bool) -> AdapterOptions {
    let mut options = AdapterOptions::default();
    options.power_preference = preference;
    options.force_fallback_adapter = fallback;
    options
}

#[cfg(feature = "sync-request")]
fn enumerated(instance: &BundledInstance) -> (Vec<AdapterInfo>, Vec<BackendError>) {
    let list = instance.enumerate_adapters().unwrap();
    let infos = list
        .adapters
        .iter()
        .map(|adapter| adapter.info().clone())
        .collect();
    (infos, list.errors)
}

/// 部品の作成が呼ばれた背後実装の列。
type Log = Rc<RefCell<Vec<BackendKind>>>;

/// 呼ばれたことを `log` に残し、`failure` があればその理由で失敗する作成の関数。
fn ctor(log: &Log, kind: BackendKind, failure: Option<&'static str>) -> Box<PartCtor> {
    let log = Rc::clone(log);
    Box::new(move |_| {
        log.borrow_mut().push(kind);
        match failure {
            Some(reason) => Err(reason.to_owned()),
            None => Ok(Arc::new(MockPart {
                outcome: Ok(Vec::new()),
            })),
        }
    })
}

fn three() -> BackendSet {
    BackendSet::METAL
        .union(BackendSet::VULKAN)
        .union(BackendSet::CUDA)
}

fn descriptor(backends: BackendSet) -> InstanceDescriptor {
    let mut descriptor = InstanceDescriptor::default();
    descriptor.backends = backends;
    descriptor
}

fn kinds(instance: &BundledInstance) -> Vec<BackendKind> {
    instance
        .shared
        .parts
        .iter()
        .map(|(kind, _)| *kind)
        .collect()
}

fn unavailable(kind: BackendKind, reason: &str) -> BackendError {
    BackendError::new(kind, ContractError::DeviceUnavailable(reason.to_owned()))
}

// DEV-218
#[test]
fn partial_failure_keeps_the_others_and_records_the_reason() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, Some("boom"));
    let cuda = ctor(&log, BackendKind::Cuda, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap();
    assert_eq!(kinds(&instance), [BackendKind::Metal, BackendKind::Cuda]);
    assert_eq!(
        instance.shared.errors,
        [unavailable(BackendKind::Vulkan, "boom")]
    );
}

// DEV-218
#[test]
fn total_failure_reports_every_reason_in_order() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, Some("m"));
    let vulkan = ctor(&log, BackendKind::Vulkan, Some("v"));
    let cuda = ctor(&log, BackendKind::Cuda, Some("c"));
    let error = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap_err();
    assert_eq!(
        error,
        ContractError::DeviceUnavailable(
            "no backend could be created (Metal: m; Vulkan: v; Cuda: c)".to_owned()
        )
    );
}

// DEV-218
#[test]
fn empty_intersection_is_rejected_without_building_parts() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let error = BundledInstance::from_parts(
        &descriptor(BackendSet::VULKAN),
        BackendSet::METAL,
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
        ],
    )
    .unwrap_err();
    assert_eq!(
        error,
        ContractError::InvalidCombination(
            "none of the requested backends [Vulkan] is included in this build".to_owned()
        )
    );
    assert!(log.borrow().is_empty());
}

// DEV-218
#[test]
fn backends_outside_the_descriptor_are_not_built() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let cuda = ctor(&log, BackendKind::Cuda, None);
    BundledInstance::from_parts(
        &descriptor(BackendSet::METAL.union(BackendSet::CUDA)),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap();
    assert_eq!(*log.borrow(), [BackendKind::Metal, BackendKind::Cuda]);
}

// DEV-218
#[test]
fn backend_without_a_part_is_reported() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        BackendSet::METAL.union(BackendSet::VULKAN),
        &[(BackendKind::Metal, &*metal)],
    )
    .unwrap();
    assert_eq!(kinds(&instance), [BackendKind::Metal]);
    assert_eq!(
        instance.shared.errors,
        [unavailable(
            BackendKind::Vulkan,
            "adapter enumeration is not provided"
        )]
    );
}

// DEV-218
#[test]
fn parts_are_built_in_declaration_order() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let cuda = ctor(&log, BackendKind::Cuda, None);
    let dx12 = ctor(&log, BackendKind::Dx12Compute, None);
    let gl = ctor(&log, BackendKind::Gl, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        BackendSet::all(),
        &[
            (BackendKind::Gl, &*gl),
            (BackendKind::Dx12Compute, &*dx12),
            (BackendKind::Cuda, &*cuda),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Metal, &*metal),
        ],
    )
    .unwrap();
    let order = [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ];
    assert_eq!(*log.borrow(), order);
    assert_eq!(kinds(&instance), order);
}

// DEV-9
#[cfg(feature = "sync-request")]
#[test]
fn enumeration_follows_the_declaration_order_and_keeps_each_part_order() {
    let metal = [
        discrete(2, BackendKind::Metal),
        discrete(1, BackendKind::Metal),
    ];
    let vulkan = discrete(3, BackendKind::Vulkan);
    let cuda = discrete(4, BackendKind::Cuda);
    let dx12 = discrete(5, BackendKind::Dx12Compute);
    let gl = discrete(6, BackendKind::Gl);
    let instance = instance(vec![
        (BackendKind::Gl, Ok(vec![Arc::clone(&gl)])),
        (BackendKind::Dx12Compute, Ok(vec![Arc::clone(&dx12)])),
        (BackendKind::Cuda, Ok(vec![Arc::clone(&cuda)])),
        (BackendKind::Vulkan, Ok(vec![Arc::clone(&vulkan)])),
        (BackendKind::Metal, Ok(metal.to_vec())),
    ]);
    let (infos, errors) = enumerated(&instance);
    let expected: Vec<AdapterInfo> = [&metal[0], &metal[1], &vulkan, &cuda, &dx12, &gl]
        .iter()
        .map(|adapter| adapter.info.clone())
        .collect();
    assert_eq!(infos, expected);
    assert!(errors.is_empty());
    assert_eq!(instance.backends(), BackendSet::all());
}

// DEV-5
#[test]
fn default_options_pick_the_first() {
    let first = discrete(1, BackendKind::Metal);
    let instance = instance(vec![
        (
            BackendKind::Vulkan,
            Ok(vec![discrete(2, BackendKind::Vulkan)]),
        ),
        (BackendKind::Metal, Ok(vec![Arc::clone(&first)])),
    ]);
    assert_eq!(
        picked(&instance, &AdapterOptions::default()),
        Ok(first.info.clone())
    );
}

// DEV-218
#[cfg(feature = "sync-request")]
#[test]
fn partial_enumeration_failure_returns_the_rest_and_the_reason() {
    let metal = discrete(1, BackendKind::Metal);
    let instance = bundled(
        &descriptor(BackendSet::all()),
        vec![
            (BackendKind::Metal, Ok(vec![Arc::clone(&metal)])),
            (BackendKind::Vulkan, Err("v")),
        ],
        &[BackendKind::Cuda],
    );
    let (infos, errors) = enumerated(&instance);
    assert_eq!(infos, std::slice::from_ref(&metal.info));
    assert_eq!(errors, [unavailable(BackendKind::Vulkan, "v")]);
    assert_eq!(
        instance.backend_errors(),
        [unavailable(
            BackendKind::Cuda,
            "adapter enumeration is not provided"
        )]
    );
}

// DEV-218
#[cfg(feature = "sync-request")]
#[test]
fn total_enumeration_failure_reports_every_reason() {
    let instance = instance(vec![
        (BackendKind::Vulkan, Err("v")),
        (BackendKind::Metal, Err("m")),
    ]);
    assert_eq!(
        instance.enumerate_adapters().map(|list| list.errors),
        Err(ContractError::DeviceUnavailable(
            "no adapters could be enumerated (Metal: m; Vulkan: v)".to_owned()
        ))
    );
}

#[cfg(feature = "sync-request")]
#[test]
fn zero_adapters_is_an_empty_list() {
    let empty = instance(vec![(BackendKind::Metal, Ok(Vec::new()))]);
    assert_eq!(enumerated(&empty), (Vec::new(), Vec::new()));
    let with_failure = instance(vec![
        (BackendKind::Metal, Ok(Vec::new())),
        (BackendKind::Vulkan, Err("v")),
    ]);
    assert_eq!(
        enumerated(&with_failure),
        (Vec::new(), vec![unavailable(BackendKind::Vulkan, "v")])
    );
}

/// 表示先を持つ条件で選ぶ。表示先との照らしはいつも偽を返す。
fn select_without_surface_match(
    candidates: &[Arc<MockAdapter>],
    options: &AdapterOptions<()>,
) -> Result<usize, Miss> {
    let parts: Vec<Arc<dyn AdapterPart>> = candidates
        .iter()
        .map(|adapter| Arc::clone(adapter) as Arc<dyn AdapterPart>)
        .collect();
    select(&parts, options, |(), _| false)
}

// DEV-10
#[test]
fn each_stage_reports_its_own_miss_and_phrase() {
    let plain = AdapterOptions::<()>::default;
    let mut fallback = plain();
    fallback.force_fallback_adapter = true;
    let mut surface = plain();
    surface.compatible_surface = Some(());
    let mut compatibility = plain();
    compatibility.feature_level = FeatureLevel::Compatibility;
    let mut preference = plain();
    preference.power_preference = PowerPreference::HighPerformance;

    let vulkan = [discrete(1, BackendKind::Vulkan)];
    let dx12 = [discrete(2, BackendKind::Dx12Compute)];
    let unfit = [
        adapter(3, BackendKind::Metal, DeviceType::DiscreteGpu, false),
        adapter(4, BackendKind::Metal, DeviceType::DiscreteGpu, false),
    ];
    type Row<'a> = (&'a [Arc<MockAdapter>], AdapterOptions<()>, Miss, &'a str);
    let table: [Row<'_>; 6] = [
        (&[], plain(), Miss::NoAdapters, "no adapters found"),
        (&vulkan, fallback, Miss::Fallback, "no fallback adapter"),
        (
            &vulkan,
            surface,
            Miss::Surface,
            "no adapter compatible with the surface",
        ),
        (
            &vulkan,
            compatibility,
            Miss::FeatureLevel,
            "no adapter supporting the feature level",
        ),
        (
            &dx12,
            plain(),
            Miss::FeatureLevel,
            "no adapter supporting the feature level",
        ),
        (
            &unfit,
            preference,
            Miss::Preference,
            "no adapter matching the power preference",
        ),
    ];
    for (candidates, options, miss, phrase) in table {
        assert_eq!(
            select_without_surface_match(candidates, &options),
            Err(miss)
        );
        assert_eq!(miss.phrase(), phrase);
    }
}

// DEV-10
#[test]
fn each_stage_has_its_own_single_backend_failure() {
    let table = [
        (Miss::NoAdapters, "no adapters found (backend Metal)"),
        (Miss::Fallback, "no fallback adapter (backend Metal)"),
        (
            Miss::Surface,
            "no adapter compatible with the surface (backend Metal)",
        ),
        (
            Miss::FeatureLevel,
            "no adapter supporting the feature level (backend Metal)",
        ),
        (
            Miss::Preference,
            "no adapter matching the power preference (backend Metal)",
        ),
    ];
    for (miss, text) in table {
        assert_eq!(
            miss.single(BackendKind::Metal),
            ContractError::DeviceUnavailable(text.to_owned())
        );
    }
}

// DEV-10
#[test]
fn fallback_and_surface_stages_keep_the_matching_candidates() {
    let candidates: Vec<Arc<dyn AdapterPart>> = vec![
        adapter(1, BackendKind::Metal, DeviceType::DiscreteGpu, true),
        adapter(2, BackendKind::Metal, DeviceType::IntegratedGpu, true),
        adapter(3, BackendKind::Metal, DeviceType::Cpu, true),
        adapter(4, BackendKind::Metal, DeviceType::Cpu, true),
    ];
    let mut options = AdapterOptions::<()>::default();
    options.force_fallback_adapter = true;
    assert_eq!(select(&candidates, &options, |(), _| false), Ok(2));

    options.force_fallback_adapter = false;
    options.compatible_surface = Some(());
    let second = |(): &(), part: &dyn AdapterPart| part.info().vendor == InfoValue::Known(2);
    assert_eq!(select(&candidates, &options, second), Ok(1));

    options.force_fallback_adapter = true;
    let second_or_fourth =
        |(): &(), part: &dyn AdapterPart| matches!(part.info().vendor, InfoValue::Known(2 | 4));
    assert_eq!(select(&candidates, &options, second_or_fourth), Ok(3));
}

// DEV-10
#[test]
fn preference_applies_only_to_two_or_more_candidates() {
    use PowerPreference::{HighPerformance, LowPower, None as Unset};
    type Row = (PowerPreference, &'static [bool], Result<usize, Miss>, usize);
    let table: [Row; 21] = [
        (Unset, &[], Err(Miss::NoAdapters), 0),
        (Unset, &[false], Ok(0), 0),
        (Unset, &[true], Ok(0), 0),
        (Unset, &[false, false], Ok(0), 0),
        (Unset, &[false, true], Ok(0), 0),
        (Unset, &[true, false], Ok(0), 0),
        (Unset, &[true, true], Ok(0), 0),
        (LowPower, &[], Err(Miss::NoAdapters), 0),
        (LowPower, &[false], Ok(0), 0),
        (LowPower, &[true], Ok(0), 0),
        (LowPower, &[false, false], Err(Miss::Preference), 2),
        (LowPower, &[false, true], Ok(1), 2),
        (LowPower, &[true, false], Ok(0), 2),
        (LowPower, &[true, true], Ok(0), 2),
        (HighPerformance, &[], Err(Miss::NoAdapters), 0),
        (HighPerformance, &[false], Ok(0), 0),
        (HighPerformance, &[true], Ok(0), 0),
        (HighPerformance, &[false, false], Err(Miss::Preference), 2),
        (HighPerformance, &[false, true], Ok(1), 2),
        (HighPerformance, &[true, false], Ok(0), 2),
        (HighPerformance, &[true, true], Ok(0), 2),
    ];
    for (preference, fits, expected, calls) in table {
        let candidates: Vec<Arc<MockAdapter>> = fits
            .iter()
            .map(|&fits| adapter(0, BackendKind::Metal, DeviceType::DiscreteGpu, fits))
            .collect();
        let mut options = AdapterOptions::<()>::default();
        options.power_preference = preference;
        assert_eq!(
            select_without_surface_match(&candidates, &options),
            expected,
            "{preference:?} {fits:?}"
        );
        let asked: usize = candidates
            .iter()
            .map(|adapter| adapter.fits_calls.load(Ordering::Relaxed))
            .sum();
        assert_eq!(asked, calls, "{preference:?} {fits:?}");
    }
}

// DEV-10
#[test]
fn earlier_stages_win_over_later_ones() {
    let candidates = [
        adapter(1, BackendKind::Vulkan, DeviceType::DiscreteGpu, false),
        adapter(2, BackendKind::Vulkan, DeviceType::DiscreteGpu, false),
    ];
    let mut options = AdapterOptions::<()>::default();
    options.force_fallback_adapter = true;
    options.compatible_surface = Some(());
    options.feature_level = FeatureLevel::Compatibility;
    options.power_preference = PowerPreference::HighPerformance;
    let miss = |options: &AdapterOptions<()>| select_without_surface_match(&candidates, options);
    assert_eq!(miss(&options), Err(Miss::Fallback));
    options.force_fallback_adapter = false;
    assert_eq!(miss(&options), Err(Miss::Surface));
    options.compatible_surface = Option::None;
    assert_eq!(miss(&options), Err(Miss::FeatureLevel));

    let narrowed = [
        adapter(3, BackendKind::Dx12Compute, DeviceType::DiscreteGpu, true),
        adapter(4, BackendKind::Metal, DeviceType::DiscreteGpu, false),
    ];
    options.feature_level = FeatureLevel::Core;
    assert_eq!(select_without_surface_match(&narrowed, &options), Ok(1));
    assert_eq!(narrowed[1].fits_calls.load(Ordering::Relaxed), 0);
}

#[test]
fn a_cuda_adapter_that_fits_high_performance_can_be_picked() {
    let cuda = adapter(2, BackendKind::Cuda, DeviceType::DiscreteGpu, true);
    let instance = instance(vec![
        (
            BackendKind::Metal,
            Ok(vec![adapter(
                1,
                BackendKind::Metal,
                DeviceType::IntegratedGpu,
                false,
            )]),
        ),
        (BackendKind::Cuda, Ok(vec![Arc::clone(&cuda)])),
    ]);
    assert_eq!(
        picked(&instance, &options(PowerPreference::HighPerformance, false)),
        Ok(cuda.info.clone())
    );
}

// DEV-10
#[test]
fn failure_text_names_the_bundled_backends_and_enumeration_reasons() {
    use BackendKind::{Cuda, Metal, Vulkan};
    let one = || vec![discrete(1, Metal)];
    type Row = (
        Vec<(BackendKind, Outcome)>,
        &'static [BackendKind],
        bool,
        &'static str,
    );
    let table: [Row; 6] = [
        (
            vec![(Metal, Ok(Vec::new()))],
            &[],
            false,
            "no adapters found (backend Metal)",
        ),
        (
            vec![(Vulkan, Ok(Vec::new())), (Metal, Ok(one()))],
            &[],
            true,
            "no fallback adapter (backends Metal, Vulkan)",
        ),
        (
            vec![(Metal, Ok(one())), (Vulkan, Err("v"))],
            &[],
            true,
            "no fallback adapter (backends Metal, Vulkan); Vulkan: v",
        ),
        (
            vec![(Metal, Err("m"))],
            &[],
            false,
            "no adapters found (backend Metal); Metal: m",
        ),
        (
            vec![(Vulkan, Err("v")), (Metal, Err("m"))],
            &[],
            false,
            "no adapters found (backends Metal, Vulkan); Metal: m; Vulkan: v",
        ),
        (
            vec![(Metal, Ok(Vec::new())), (Vulkan, Err("v"))],
            &[Cuda],
            false,
            "no adapters found (backends Metal, Vulkan); Vulkan: v",
        ),
    ];
    for (present, absent, fallback, text) in table {
        let instance = bundled(&descriptor(BackendSet::all()), present, absent);
        assert_eq!(
            picked(&instance, &options(PowerPreference::None, fallback)),
            Err(ContractError::DeviceUnavailable(text.to_owned()))
        );
    }
}

#[cfg(feature = "sync-request")]
#[test]
fn callback_and_sync_forms_return_the_same_value() {
    let instance = instance(vec![(
        BackendKind::Metal,
        Ok(vec![discrete(1, BackendKind::Metal)]),
    )]);
    for fallback in [false, true] {
        let options = options(PowerPreference::None, fallback);
        let sync = instance
            .request_adapter(&options)
            .map(|adapter| adapter.info().clone());
        assert_eq!(sync.is_err(), fallback);
        assert_eq!(picked(&instance, &options), sync);
    }
}

// DEV-234
#[test]
fn strict_compliance_flag_does_not_change_the_selection() {
    let build = |flags| {
        let mut descriptor = descriptor(BackendSet::all());
        descriptor.flags = flags;
        bundled(
            &descriptor,
            vec![
                (
                    BackendKind::Metal,
                    Ok(vec![adapter(
                        1,
                        BackendKind::Metal,
                        DeviceType::IntegratedGpu,
                        false,
                    )]),
                ),
                (
                    BackendKind::Vulkan,
                    Ok(vec![discrete(2, BackendKind::Vulkan)]),
                ),
            ],
            &[],
        )
    };
    let open = build(InstanceFlags::empty());
    let strict = build(InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
    for options in [
        options(PowerPreference::None, false),
        options(PowerPreference::HighPerformance, false),
        options(PowerPreference::None, true),
    ] {
        assert_eq!(picked(&open, &options), picked(&strict, &options));
    }
}

/// 既定の条件で adapter を 1 つ得る。
fn first_adapter(instance: &BundledInstance) -> Box<dyn Adapter> {
    let slot = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&slot);
    instance.request_adapter_then(
        &AdapterOptions::default(),
        Box::new(move |adapter| *sink.lock().unwrap() = Some(adapter)),
    );
    let adapter = slot.lock().unwrap().take();
    adapter.unwrap().unwrap()
}

#[test]
fn adapter_forwards_every_query_once() {
    let part = discrete(1, BackendKind::Metal);
    let instance = instance(vec![(BackendKind::Metal, Ok(vec![Arc::clone(&part)]))]);
    let adapter = first_adapter(&instance);
    let key = FeatureId("mock");
    let combination = SyncCombination {
        operation: SyncOperation::Barrier,
        scope: MemoryScope::Workgroup,
        order: MemoryOrder::AcqRel,
    };

    assert_eq!(adapter.query(key), CapabilityLevel::S3);
    assert_eq!(adapter.limits(), &MOCK_LIMITS);
    assert_eq!(adapter.query_ex(key), MOCK_ROW);
    assert_eq!(
        adapter.query_list(KeyList::Features),
        [
            (key, MOCK_ROW),
            (FEATURE_SHADER_FLOAT32_ATOMIC, MOCK_ROW),
            (FEATURE_SHADER_F16, MOCK_ROW),
        ]
    );
    assert_eq!(
        adapter.query_sync_combination(combination),
        CUSTOM_PORT_AVAILABLE
    );
    assert_eq!(
        adapter.texture_format_features(TextureFormat::Rgba8Unorm),
        TextureFormatFeatures::capture_failed()
    );
    assert_eq!(
        adapter.query_entries(key),
        CapabilityEntries::capture_failed()
    );
    assert_eq!(adapter.query_value(XLIMIT_SIMD_WIDTH), mock_value());
    assert_eq!(adapter.tile_entries(), [mock_tile_entry()]);
    assert_eq!(adapter.instance_flags_supported(), MOCK_FLAGS);
    assert_eq!(
        *part.calls.lock().unwrap(),
        [
            "query",
            "limits",
            "query_ex",
            "query_list",
            "query_sync_combination",
            "texture_format_features",
            "query_entries",
            "query_value",
            "tile_entries",
            "instance_flags_supported",
        ]
    );
}

/// `part` を 1 つ持つ Metal だけの instance の、記述子 `descriptor` の版。
fn metal_instance(descriptor: &InstanceDescriptor, part: &Arc<MockAdapter>) -> BundledInstance {
    bundled(
        descriptor,
        vec![(BackendKind::Metal, Ok(vec![Arc::clone(part)]))],
        &[],
    )
}

/// 既定の条件で、具象の型の adapter を 1 つ得る。
fn picked_adapter(instance: &BundledInstance) -> BundledAdapter {
    instance.pick(&AdapterOptions::default()).unwrap()
}

fn created(adapter: &BundledAdapter, req: DeviceRequest) -> Result<(), ContractError> {
    adapter.create_device(req).map(|_| ())
}

fn creations(part: &MockAdapter) -> usize {
    part.creation.calls.lock().unwrap().len()
}

fn fail_next(part: &MockAdapter, error: &ContractError) {
    part.creation
        .failures
        .lock()
        .unwrap()
        .push_back(error.clone());
}

fn vulkan_request() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Vulkan,
        ..request()
    }
}

fn mismatch() -> ContractError {
    ContractError::InvalidCombination("Metal adapter cannot serve backend Vulkan".to_owned())
}

fn consumed() -> ContractError {
    ContractError::InvalidArgument("request_device: adapter is already consumed".to_owned())
}

// DEV-10
#[test]
fn backend_mismatch_is_rejected_before_the_part_and_does_not_consume() {
    let part = discrete(1, BackendKind::Metal);
    let adapter = picked_adapter(&metal_instance(&descriptor(BackendSet::all()), &part));
    assert_eq!(created(&adapter, vulkan_request()), Err(mismatch()));
    assert_eq!(creations(&part), 0);
    assert_eq!(created(&adapter, request()), Ok(()));
    assert_eq!(created(&adapter, vulkan_request()), Err(mismatch()));
}

#[test]
fn second_creation_is_rejected_without_calling_the_part() {
    let part = discrete(1, BackendKind::Metal);
    let instance = metal_instance(&descriptor(BackendSet::all()), &part);
    let adapter = picked_adapter(&instance);
    assert_eq!(created(&adapter, request()), Ok(()));
    assert_eq!(created(&adapter, request()), Err(consumed()));
    assert_eq!(creations(&part), 1);
    assert_eq!(created(&picked_adapter(&instance), request()), Ok(()));
}

#[test]
fn part_failure_is_returned_as_is_and_allows_retry() {
    let part = discrete(1, BackendKind::Metal);
    let adapter = picked_adapter(&metal_instance(&descriptor(BackendSet::all()), &part));
    let failure = ContractError::DeviceUnavailable("boom".to_owned());
    fail_next(&part, &failure);
    assert_eq!(created(&adapter, request()), Err(failure));
    assert_eq!(created(&adapter, request()), Ok(()));
    assert_eq!(creations(&part), 2);
}

#[test]
fn concurrent_creations_make_only_one_device() {
    let part = discrete(1, BackendKind::Metal);
    let adapter = picked_adapter(&metal_instance(&descriptor(BackendSet::all()), &part));
    let barrier = Arc::new(Barrier::new(2));
    *part.creation.block.lock().unwrap() = Some(Arc::clone(&barrier));
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| created(&adapter, request()));
        barrier.wait();
        let second = created(&adapter, request());
        barrier.wait();
        (first.join().unwrap(), second)
    });
    assert_eq!(first, Ok(()));
    assert_eq!(second, Err(consumed()));
    assert_eq!(creations(&part), 1);
}

/// 旗と閾値を持つ記述子と、部品が受けるはずの記録。
fn flagged() -> (InstanceDescriptor, (BackendKind, Profile, PartContext)) {
    let mut thresholds = MemoryBudgetThresholds::default();
    thresholds.for_resource_creation = Some(80);
    thresholds.for_device_loss = Some(95);
    let mut descriptor = descriptor(BackendSet::all());
    descriptor.flags = InstanceFlags::DEBUG.union(InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
    descriptor.memory_budget_thresholds = thresholds;
    let context = PartContext {
        flags: descriptor.flags,
        memory_budget_thresholds: thresholds,
        shader_log: descriptor.shader_log,
    };
    (
        descriptor,
        (BackendKind::Metal, Profile::ComputeOnly, context),
    )
}

#[test]
fn flags_and_thresholds_reach_the_part() {
    let (descriptor, expected) = flagged();
    let part = discrete(1, BackendKind::Metal);
    let adapter = picked_adapter(&metal_instance(&descriptor, &part));
    assert_eq!(created(&adapter, request()), Ok(()));
    assert_eq!(*part.creation.calls.lock().unwrap(), [expected]);
}

#[cfg(feature = "sync-request")]
#[test]
fn flags_and_thresholds_reach_the_part_from_an_enumerated_adapter() {
    let (descriptor, expected) = flagged();
    let part = discrete(1, BackendKind::Metal);
    let list = metal_instance(&descriptor, &part)
        .enumerate_adapters()
        .unwrap();
    assert_eq!(
        list.adapters[0].request_device(request()).map(|_| ()),
        Ok(())
    );
    assert_eq!(*part.creation.calls.lock().unwrap(), [expected]);
}

// DEV-225
#[test]
fn gpu_based_validation_reaches_the_part_with_validation() {
    let gpu = InstanceFlags::GPU_BASED_VALIDATION;
    let validation = InstanceFlags::VALIDATION;
    let debug = InstanceFlags::DEBUG;
    for (flags, expected) in [
        (gpu, gpu.union(validation)),
        (gpu.union(debug), gpu.union(debug).union(validation)),
        (validation, validation),
        (debug, debug),
        (InstanceFlags::empty(), InstanceFlags::empty()),
    ] {
        let mut descriptor = descriptor(BackendSet::METAL);
        descriptor.flags = flags;
        let part = discrete(1, BackendKind::Metal);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (listed, sink) = (Arc::clone(&part), Rc::clone(&seen));
        let ctor: Box<PartCtor> = Box::new(move |received| {
            sink.borrow_mut().push(received.flags);
            Ok(Arc::new(MockPart {
                outcome: Ok(vec![Arc::clone(&listed)]),
            }))
        });
        let instance =
            BundledInstance::from_parts(&descriptor, three(), &[(BackendKind::Metal, &*ctor)])
                .unwrap();
        assert_eq!(created(&picked_adapter(&instance), request()), Ok(()));
        assert_eq!(*seen.borrow(), [expected], "{flags:?}");
        let calls = part.creation.calls.lock().unwrap();
        let contexts: Vec<_> = calls.iter().map(|(_, _, context)| context.flags).collect();
        assert_eq!(contexts, [expected], "{flags:?}");
    }
}

// DEV-234
#[test]
fn strict_compliance_flag_narrows_the_adapter_queries() {
    let gated = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: None,
    };
    let open = (
        CapabilityLevel::S3,
        MOCK_ROW,
        CapabilityEntries::capture_failed(),
    );
    let closed = (
        CapabilityLevel::Unsupported,
        gated,
        CapabilityEntries::new(gated, Vec::new()).unwrap(),
    );
    for (flags, outside) in [
        (InstanceFlags::empty(), &open),
        (InstanceFlags::STRICT_WEBGPU_COMPLIANCE, &closed),
    ] {
        let mut descriptor = descriptor(BackendSet::all());
        descriptor.flags = flags;
        let part = discrete(1, BackendKind::Metal);
        let adapter = first_adapter(&metal_instance(&descriptor, &part));
        let list = adapter.query_list(KeyList::Features);
        for (key, (level, row, entries)) in [
            (FEATURE_SHADER_FLOAT32_ATOMIC, outside),
            (FEATURE_SHADER_F16, &open),
        ] {
            assert_eq!(adapter.query(key), *level, "{flags:?} {key:?}");
            assert_eq!(adapter.query_ex(key), *row, "{flags:?} {key:?}");
            assert!(list.contains(&(key, *row)), "{flags:?} {key:?}");
            assert_eq!(adapter.query_entries(key), *entries, "{flags:?} {key:?}");
        }
    }
}

/// 旗つきの記述子から作った device が、部品の device を呼ばずに WebGPU に無い用途を拒むこと。
/// `MockDevice` の `memory` は呼ぶと落ちるので、届いていれば試験が落ちる。
fn assert_rejects_exportable(device: &dyn Device) {
    assert_eq!(
        device
            .memory()
            .allocate(4, BufferUsage::EXPORTABLE)
            .map(|_| ()),
        Err(ContractError::Unsupported {
            op: "allocate",
            backend: BackendKind::Metal,
        })
    );
}

// DEV-234
#[test]
fn strict_compliance_flag_reaches_the_operations_of_the_device() {
    let strict = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;
    for flags in [strict, strict.union(InstanceFlags::DEBUG)] {
        let mut descriptor = descriptor(BackendSet::all());
        descriptor.flags = flags;
        let part = discrete(1, BackendKind::Metal);
        let adapter = picked_adapter(&metal_instance(&descriptor, &part));
        assert_rejects_exportable(&*adapter.create_device(request()).unwrap());
    }
    for flags in [InstanceFlags::empty(), InstanceFlags::DEBUG] {
        let mut descriptor = descriptor(BackendSet::all());
        descriptor.flags = flags;
        let part = discrete(1, BackendKind::Metal);
        let adapter = picked_adapter(&metal_instance(&descriptor, &part));
        let device = adapter.create_device(request()).unwrap();
        assert!(as_custom::<MockDevice>(&*device).is_some(), "{flags:?}");
    }
}

/// 約束を満たせる旗の集合は、記述子に立てた旗に依らず、adapter でも device でも部品の値のまま。
#[test]
fn the_supported_flags_do_not_depend_on_the_descriptor_flags() {
    for flags in [
        InstanceFlags::empty(),
        InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
        InstanceFlags::VALIDATION,
        InstanceFlags::all(),
    ] {
        let mut descriptor = descriptor(BackendSet::all());
        descriptor.flags = flags;
        let part = discrete(1, BackendKind::Metal);
        let adapter = picked_adapter(&metal_instance(&descriptor, &part));
        assert_eq!(adapter.instance_flags_supported(), MOCK_FLAGS, "{flags:?}");
        let device = adapter.create_device(request()).unwrap();
        assert_eq!(device.instance_flags_supported(), MOCK_FLAGS, "{flags:?}");
    }
}

/// 部品の破棄を記録する、adapter と device に共有所有される部品。
struct OwningPart {
    drops: Drops,
}

impl Drop for OwningPart {
    fn drop(&mut self) {
        self.drops.lock().unwrap().push("part");
    }
}

impl BackendPart for OwningPart {
    fn adapters(self: Arc<Self>) -> Result<PartList, String> {
        Ok(PartList {
            adapters: vec![Arc::new(OwningAdapter {
                info: AdapterInfo::new(BackendKind::Metal, DeviceType::DiscreteGpu),
                part: self,
            })],
            ..PartList::default()
        })
    }
}

struct OwningAdapter {
    info: AdapterInfo,
    part: Arc<OwningPart>,
}

impl Capabilities for OwningAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        unreachable!()
    }
}

impl AdapterPart for OwningAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn fits(&self, _: PowerPreference) -> bool {
        unreachable!()
    }

    fn create_device(
        &self,
        req: DeviceRequest,
        _: PartContext,
    ) -> Result<Box<dyn Device>, ContractError> {
        let mut device = MockDevice::new(req.backend);
        device.drops = Some(Arc::clone(&self.part.drops));
        device._part = Some(Arc::clone(&self.part));
        Ok(Box::new(device))
    }
}

#[test]
fn device_outlives_the_instance_and_the_adapter_and_drops_before_the_part() {
    let drops = Drops::default();
    let sink = Arc::clone(&drops);
    let ctor: Box<PartCtor> = Box::new(move |_| {
        Ok(Arc::new(OwningPart {
            drops: Arc::clone(&sink),
        }))
    });
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        BackendSet::METAL,
        &[(BackendKind::Metal, &*ctor)],
    )
    .unwrap();
    let adapter = picked_adapter(&instance);
    let device = adapter.create_device(request()).unwrap();
    drop(instance);
    drop(adapter);
    assert!(drops.lock().unwrap().is_empty());
    assert_eq!(device.backend(), BackendKind::Metal);
    assert_eq!(device.generation(), 1);
    drop(device);
    assert_eq!(*drops.lock().unwrap(), ["device", "part"]);
}

/// コールバックの形で呼び、戻るまでに 1 回だけ呼ばれた値を返す。
fn called_back(adapter: &dyn Adapter, req: DeviceRequest) -> Result<(), ContractError> {
    let results = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&results);
    adapter.request_device_then(
        req,
        Box::new(move |device| sink.lock().unwrap().push(device.map(|_| ()))),
    );
    let mut results = results.lock().unwrap();
    assert_eq!(results.len(), 1);
    results.remove(0)
}

/// 食い違い・部品の失敗・成功・消費済みの順に `call` し、返った値を照らす。
fn assert_creation_sequence(
    part: &MockAdapter,
    mut call: impl FnMut(DeviceRequest) -> Result<(), ContractError>,
) {
    let failure = ContractError::DeviceUnavailable("boom".to_owned());
    fail_next(part, &failure);
    assert_eq!(call(vulkan_request()), Err(mismatch()));
    assert_eq!(call(request()), Err(failure));
    assert_eq!(call(request()), Ok(()));
    assert_eq!(call(request()), Err(consumed()));
}

#[test]
fn device_callback_is_called_once_before_returning() {
    let part = discrete(1, BackendKind::Metal);
    let instance = metal_instance(&descriptor(BackendSet::all()), &part);
    let adapter = first_adapter(&instance);
    assert_creation_sequence(&part, |req| called_back(adapter.as_ref(), req));
}

#[cfg(feature = "sync-request")]
#[test]
fn sync_device_creation_returns_the_callback_values() {
    let part = discrete(1, BackendKind::Metal);
    let instance = metal_instance(&descriptor(BackendSet::all()), &part);
    let adapter = instance
        .request_adapter(&AdapterOptions::default())
        .unwrap();
    assert_creation_sequence(&part, |req| adapter.request_device(req).map(|_| ()));
}

/// 作成を `log` に残し、列挙が `outcome` を返す部品を作る関数。
#[cfg(feature = "sync-request")]
fn listing_ctor(log: &Log, kind: BackendKind, outcome: Outcome) -> Box<PartCtor> {
    let log = Rc::clone(log);
    Box::new(move |_| {
        log.borrow_mut().push(kind);
        Ok(Arc::new(MockPart {
            outcome: outcome.clone(),
        }))
    })
}

/// Metal を名指して device を要求し、戻り値の device は捨てる。
#[cfg(feature = "sync-request")]
fn requested(
    descriptor: &InstanceDescriptor,
    enabled: BackendSet,
    parts: &[(BackendKind, &PartCtor)],
) -> Result<(), ContractError> {
    request_from_parts(descriptor, enabled, parts, SHADER_LOG_BACKENDS, request()).map(|_| ())
}

// DEV-218
#[cfg(feature = "sync-request")]
#[test]
fn named_backend_failure_reports_the_reason_and_builds_no_other_part() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, Some("boom"));
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let cuda = ctor(&log, BackendKind::Cuda, None);
    let parts: [(BackendKind, &PartCtor); 3] = [
        (BackendKind::Metal, &*metal),
        (BackendKind::Vulkan, &*vulkan),
        (BackendKind::Cuda, &*cuda),
    ];
    let all = descriptor(BackendSet::all());
    assert_eq!(
        requested(&all, three(), &parts),
        Err(ContractError::DeviceUnavailable(
            "no backend could be created (Metal: boom)".to_owned()
        ))
    );
    assert_eq!(*log.borrow(), [BackendKind::Metal]);
    assert_eq!(
        requested(&all, three(), &[]),
        Err(ContractError::DeviceUnavailable(
            "no backend could be created (Metal: adapter enumeration is not provided)".to_owned()
        ))
    );
}

// DEV-10
#[cfg(feature = "sync-request")]
#[test]
fn named_backend_outside_the_descriptor_is_rejected() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    assert_eq!(
        requested(
            &descriptor(BackendSet::VULKAN),
            three(),
            &[(BackendKind::Metal, &*metal)]
        ),
        Err(ContractError::InvalidCombination(
            "backend Metal is not included in the descriptor".to_owned()
        ))
    );
    assert!(log.borrow().is_empty());
}

// DEV-10
#[cfg(feature = "sync-request")]
#[test]
fn named_backend_outside_the_build_is_rejected() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    assert_eq!(
        requested(
            &descriptor(BackendSet::all()),
            BackendSet::VULKAN,
            &[(BackendKind::Metal, &*metal)]
        ),
        Err(ContractError::InvalidCombination(
            "backend Metal is not included in this build".to_owned()
        ))
    );
    assert!(log.borrow().is_empty());
}

// DEV-218
#[cfg(feature = "sync-request")]
#[test]
fn named_backend_without_adapters_or_with_a_failed_listing_is_unavailable() {
    let table: [(Outcome, &str); 2] = [
        (Ok(Vec::new()), "no adapters found (backend Metal)"),
        (Err("m"), "no adapters found (backend Metal); Metal: m"),
    ];
    for (outcome, text) in table {
        let log = Log::default();
        let metal = listing_ctor(&log, BackendKind::Metal, outcome);
        let vulkan = ctor(&log, BackendKind::Vulkan, None);
        assert_eq!(
            requested(
                &descriptor(BackendSet::all()),
                three(),
                &[
                    (BackendKind::Metal, &*metal),
                    (BackendKind::Vulkan, &*vulkan)
                ]
            ),
            Err(ContractError::DeviceUnavailable(text.to_owned()))
        );
        assert_eq!(*log.borrow(), [BackendKind::Metal]);
    }
}

#[cfg(feature = "sync-request")]
#[test]
fn request_uses_the_first_adapter_and_passes_flags_and_thresholds() {
    let (descriptor, expected) = flagged();
    let first = discrete(1, BackendKind::Metal);
    let second = discrete(2, BackendKind::Metal);
    let log = Log::default();
    let metal = listing_ctor(
        &log,
        BackendKind::Metal,
        Ok(vec![Arc::clone(&first), Arc::clone(&second)]),
    );
    let parts: [(BackendKind, &PartCtor); 1] = [(BackendKind::Metal, &*metal)];
    let device =
        request_from_parts(&descriptor, three(), &parts, SHADER_LOG_BACKENDS, request()).unwrap();
    assert_eq!(device.backend(), BackendKind::Metal);
    assert_rejects_exportable(&*device);
    assert_eq!(*first.creation.calls.lock().unwrap(), [expected]);
    assert_eq!(creations(&second), 0);

    let failure = ContractError::InvalidArgument("boom".to_owned());
    fail_next(&first, &failure);
    assert_eq!(requested(&descriptor, three(), &parts), Err(failure));
    assert_eq!(creations(&second), 0);

    // 既定の選択条件には合わない adapter でも、列挙の先頭を使う。
    let dx12 = discrete(3, BackendKind::Dx12Compute);
    let part = listing_ctor(&log, BackendKind::Dx12Compute, Ok(vec![Arc::clone(&dx12)]));
    let req = DeviceRequest {
        backend: BackendKind::Dx12Compute,
        ..request()
    };
    let result = request_from_parts(
        &descriptor,
        BackendSet::DX12_COMPUTE,
        &[(BackendKind::Dx12Compute, &*part)],
        SHADER_LOG_BACKENDS,
        req,
    );
    assert_eq!(result.map(|_| ()), Ok(()));
    assert_eq!(creations(&dx12), 1);
}

// DEV-10
#[cfg(feature = "sync-request")]
#[test]
fn adapter_of_another_backend_from_the_named_part_is_rejected() {
    let other = discrete(1, BackendKind::Vulkan);
    let log = Log::default();
    let metal = listing_ctor(&log, BackendKind::Metal, Ok(vec![Arc::clone(&other)]));
    assert_eq!(
        requested(
            &descriptor(BackendSet::all()),
            three(),
            &[(BackendKind::Metal, &*metal)]
        ),
        Err(ContractError::InvalidCombination(
            "Vulkan adapter cannot serve backend Metal".to_owned()
        ))
    );
    assert_eq!(creations(&other), 0);
}

#[cfg(feature = "sync-request")]
#[test]
fn named_device_keeps_its_part_alive() {
    let drops = Drops::default();
    let sink = Arc::clone(&drops);
    let ctor: Box<PartCtor> = Box::new(move |_| {
        Ok(Arc::new(OwningPart {
            drops: Arc::clone(&sink),
        }))
    });
    let device = request_from_parts(
        &descriptor(BackendSet::all()),
        BackendSet::METAL,
        &[(BackendKind::Metal, &*ctor)],
        SHADER_LOG_BACKENDS,
        request(),
    )
    .unwrap();
    assert!(drops.lock().unwrap().is_empty());
    assert_eq!(device.generation(), 1);
    drop(device);
    assert_eq!(*drops.lock().unwrap(), ["device", "part"]);
}

/// ログを受け取る指定の記述子。
fn logging_descriptor() -> InstanceDescriptor {
    log_descriptor(true, 4096)
}

fn log_descriptor(enabled: bool, buffer_bytes: u32) -> InstanceDescriptor {
    let mut descriptor = descriptor(BackendSet::all());
    descriptor.shader_log.enabled = enabled;
    descriptor.shader_log.buffer_bytes = buffer_bytes;
    descriptor
}

fn log_refusal() -> ContractError {
    ContractError::Unsupported {
        op: "request(shader log)",
        backend: BackendKind::Metal,
    }
}

// ERR-71
#[test]
fn a_shader_log_request_needs_the_adapter_to_answer_s2() {
    let unsupported = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    let level = |level| CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    };
    for (answer, accepted) in [
        (MOCK_ROW, true),
        (level(CapabilityLevel::S0), false),
        (level(CapabilityLevel::S1), false),
        (unsupported, false),
    ] {
        let part = adapter_with_log(1, BackendKind::Metal, DeviceType::DiscreteGpu, true, answer);
        let expected = if accepted { Ok(()) } else { Err(log_refusal()) };
        let default = ShaderLogOptions::DEFAULT_BUFFER_BYTES;
        // 大きさだけを既定から変えた指定も、同じ答えで決まる。
        for (enabled, bytes) in [(true, default), (true, 4096), (false, 4096)] {
            let logging = log_descriptor(enabled, bytes);
            let adapter = picked_adapter(&metal_instance(&logging, &part));
            let result = created(&adapter, request());
            assert_eq!(result, expected, "{answer:?} {enabled} {bytes}");
            let calls = std::mem::take(&mut *part.creation.calls.lock().unwrap());
            let options: Vec<ShaderLogOptions> = calls.iter().map(|(.., c)| c.shader_log).collect();
            assert_eq!(options, vec![logging.shader_log; usize::from(accepted)]);
        }

        // 指定が無ければ、答えに依らず作れ、鍵を問わない。
        let plain = descriptor(BackendSet::all());
        let adapter = picked_adapter(&metal_instance(&plain, &part));
        part.calls.lock().unwrap().clear();
        assert_eq!(created(&adapter, request()), Ok(()), "{answer:?}");
        assert!(part.calls.lock().unwrap().is_empty());
    }
}

// ERR-71
#[test]
fn a_refused_shader_log_request_does_not_consume_the_adapter() {
    let mut row = MOCK_ROW;
    row.level = CapabilityLevel::S0;
    let part = adapter_with_log(1, BackendKind::Metal, DeviceType::DiscreteGpu, true, row);
    let adapter = picked_adapter(&metal_instance(&logging_descriptor(), &part));
    for _ in 0..2 {
        assert_eq!(created(&adapter, request()), Err(log_refusal()));
    }
    assert_eq!(creations(&part), 0);
}

// ERR-71
#[test]
fn the_strict_compliance_flag_refuses_a_shader_log_request() {
    let mut descriptor = logging_descriptor();
    descriptor.flags = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;
    let part = discrete(1, BackendKind::Metal);
    let adapter = picked_adapter(&metal_instance(&descriptor, &part));
    assert_eq!(created(&adapter, request()), Err(log_refusal()));
    assert_eq!(creations(&part), 0);
}

// ERR-71
#[test]
fn a_shader_log_buffer_size_outside_the_range_builds_no_part() {
    for enabled in [false, true] {
        for bytes in [0, ShaderLogOptions::MAX_BUFFER_BYTES + 1] {
            let log = Log::default();
            let metal = ctor(&log, BackendKind::Metal, None);
            let parts: [(BackendKind, &PartCtor); 1] = [(BackendKind::Metal, &*metal)];
            let mut descriptor = descriptor(BackendSet::all());
            descriptor.shader_log.enabled = enabled;
            descriptor.shader_log.buffer_bytes = bytes;
            let expected = descriptor.shader_log.check().unwrap_err();
            assert!(matches!(expected, ContractError::InvalidArgument(_)));
            let result = BundledInstance::from_parts(&descriptor, three(), &parts);
            assert_eq!(result.err(), Some(expected.clone()), "{enabled} {bytes}");
            #[cfg(feature = "sync-request")]
            assert_eq!(
                requested(&descriptor, three(), &parts),
                Err(expected),
                "{enabled} {bytes}"
            );
            assert!(log.borrow().is_empty());
        }
    }
}

// ERR-71
#[cfg(feature = "sync-request")]
#[test]
fn a_named_backend_that_cannot_receive_shader_logs_is_refused_before_its_part() {
    for (loggable, expected, built) in [
        (BackendSet::empty(), Err(log_refusal()), 0),
        (BackendSet::VULKAN, Err(log_refusal()), 0),
        (BackendSet::METAL, Ok(()), 1),
    ] {
        for descriptor in [logging_descriptor(), log_descriptor(false, 4096)] {
            let part = discrete(1, BackendKind::Metal);
            let log = Log::default();
            let metal = listing_ctor(&log, BackendKind::Metal, Ok(vec![Arc::clone(&part)]));
            let parts: [(BackendKind, &PartCtor); 1] = [(BackendKind::Metal, &*metal)];
            let result = request_from_parts(&descriptor, three(), &parts, loggable, request());
            assert_eq!(result.map(|_| ()), expected, "{loggable:?}");
            assert_eq!(log.borrow().len(), built);
            assert_eq!(creations(&part), built);
        }
    }
}

/// 利用者が実装した adapter。束ねた adapter を包む。
struct UserAdapter(Box<dyn Adapter>);

impl Capabilities for UserAdapter {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }
}

impl Adapter for UserAdapter {
    fn info(&self) -> &AdapterInfo {
        self.0.info()
    }

    fn request_device_then(&self, req: DeviceRequest, callback: RequestDeviceCallback) {
        self.0.request_device_then(req, callback);
    }
}

/// 利用者が実装した instance。束ねた instance を包む。
struct UserInstance(BundledInstance);

impl Instance for UserInstance {
    fn backends(&self) -> BackendSet {
        self.0.backends()
    }

    fn backend_errors(&self) -> &[BackendError] {
        self.0.backend_errors()
    }

    fn request_adapter_then(&self, options: &AdapterOptions, callback: RequestAdapterCallback) {
        self.0.request_adapter_then(options, callback);
    }
}

// TASK-2929 のポインタ。
#[test]
fn bundled_adapters_do_not_return_to_a_user_type() {
    let instance = metal_instance(
        &descriptor(BackendSet::all()),
        &discrete(1, BackendKind::Metal),
    );
    let adapter = first_adapter(&instance);
    assert!(as_custom_adapter::<UserAdapter>(&*adapter).is_none());

    let user: Box<dyn Adapter> = Box::new(UserAdapter(adapter));
    let back = as_custom_adapter::<UserAdapter>(&*user).expect("user adapter");
    assert_eq!(back.0.info().backend, BackendKind::Metal);
    assert!(as_custom_adapter::<BundledAdapter>(&*user).is_none());
}

// TASK-2929 のポインタ。
#[test]
fn a_bundled_instance_returns_only_to_its_own_type() {
    let part = discrete(1, BackendKind::Metal);
    let bundled: Box<dyn Instance> =
        Box::new(metal_instance(&descriptor(BackendSet::all()), &part));
    assert!(as_custom_instance::<BundledInstance, _>(&*bundled).is_some());
    assert!(as_custom_instance::<UserInstance, _>(&*bundled).is_none());

    let user: Box<dyn Instance> = Box::new(UserInstance(metal_instance(
        &descriptor(BackendSet::all()),
        &part,
    )));
    assert!(as_custom_instance::<UserInstance, _>(&*user).is_some());
    assert!(as_custom_instance::<BundledInstance, _>(&*user).is_none());
}

// 製品の表の関数は本物のライブラリを開くので、呼ばない。
#[test]
fn the_product_parts_hold_gl_wherever_it_is_counted() {
    let rows = PARTS
        .iter()
        .filter(|(kind, _)| *kind == BackendKind::Gl)
        .count();
    let compiled = cfg!(all(feature = "backend-gl", not(target_arch = "wasm32")));
    assert_eq!(rows, usize::from(compiled));
    if enabled_backends().contains(BackendSet::GL) {
        assert_eq!(rows, 1);
    }
}

// 表示先を作る入口。借りたハンドルはこの crate の `surface_handles.rs` の外で作れないので、取り出しから先は
// `create_surface_from_raw` を直に呼ぶ。
#[cfg(feature = "graphics")]
mod surfaces {
    use core::ptr::without_provenance_mut;

    use super::*;
    use crate::instance::part::SurfacePart;
    use crate::surface::{__BackendSurface, HasWindowHandle, Surface, SurfaceSource};
    use crate::surface_handles::{RawDisplay, RawWindow, WindowHandle};

    /// 呼び出しと落ちた順の記録。
    type Events = Arc<Mutex<Vec<String>>>;

    /// 落ちたときに名前を記録する値。
    struct Recorder(Events, String);

    impl Drop for Recorder {
        fn drop(&mut self) {
            self.0.lock().unwrap().push(format!("drop {}", self.1));
        }
    }

    impl __BackendSurface for Recorder {}

    /// 取り出しに必ず失敗し、呼ばれた回数を記録するウィンドウ。
    struct Closed(Recorder);

    impl HasWindowHandle for Closed {
        fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
            self.0.0.lock().unwrap().push("window_handle".to_owned());
            Err(ContractError::Timeout)
        }
    }

    fn source(events: &Events) -> SurfaceSource<'static> {
        SurfaceSource::from_window_without_display(Closed(Recorder(
            Arc::clone(events),
            "window".to_owned(),
        )))
    }

    /// 部品の表示先の答え。
    #[derive(Clone)]
    enum Answer {
        /// 表示先を作る口を持たない。
        NoMaker,
        Create,
        Fail(ContractError),
    }

    struct Part {
        answer: Answer,
        record: Recorder,
        kind: BackendKind,
    }

    impl BackendPart for Part {
        fn adapters(self: Arc<Self>) -> Result<PartList, String> {
            Ok(PartList::default())
        }

        fn surfaces(&self) -> Option<&dyn SurfacePart> {
            match self.answer {
                Answer::NoMaker => None,
                _ => Some(self),
            }
        }
    }

    impl SurfacePart for Part {
        fn create_surface(
            &self,
            window: RawWindow,
            display: Option<RawDisplay>,
        ) -> Result<Box<dyn __BackendSurface>, ContractError> {
            assert!(window == raw_window() && display.is_none());
            let name = format!("{:?}", self.kind);
            self.record.0.lock().unwrap().push(format!("create {name}"));
            match &self.answer {
                Answer::Fail(error) => Err(error.clone()),
                _ => Ok(Box::new(Recorder(
                    Arc::clone(&self.record.0),
                    format!("surface {name}"),
                ))),
            }
        }
    }

    fn with_parts(events: &Events, parts: &[(BackendKind, Answer)]) -> BundledInstance {
        let mut enabled = BackendSet::empty();
        let ctors: Vec<(BackendKind, Box<PartCtor>)> = parts
            .iter()
            .map(|(kind, answer)| {
                enabled.insert(BackendSet::from_kind(*kind));
                let (events, kind, answer) = (Arc::clone(events), *kind, answer.clone());
                let ctor: Box<PartCtor> = Box::new(move |_| {
                    Ok(Arc::new(Part {
                        answer: answer.clone(),
                        record: Recorder(Arc::clone(&events), format!("part {kind:?}")),
                        kind,
                    }) as Arc<dyn BackendPart>)
                });
                (kind, ctor)
            })
            .collect();
        let parts: Vec<(BackendKind, &PartCtor)> =
            ctors.iter().map(|(kind, ctor)| (*kind, &**ctor)).collect();
        BundledInstance::from_parts(&descriptor(enabled), enabled, &parts).unwrap()
    }

    fn raw_window() -> RawWindow {
        RawWindow::AppKit {
            ns_view: without_provenance_mut(1),
        }
    }

    fn from_raw(
        instance: &BundledInstance,
        events: &Events,
    ) -> Result<Surface<'static>, ContractError> {
        instance.create_surface_from_raw(source(events), raw_window(), None)
    }

    fn recorded(events: &Events) -> Vec<String> {
        events.lock().unwrap().clone()
    }

    fn unsupported(backend: BackendKind) -> ContractError {
        ContractError::Unsupported {
            op: "create_surface",
            backend,
        }
    }

    fn failure(detail: &str) -> ContractError {
        ContractError::InvalidArgument(detail.to_owned())
    }

    #[test]
    fn without_a_maker_the_handles_are_not_taken() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Vulkan, Answer::NoMaker),
                (BackendKind::Gl, Answer::NoMaker),
            ],
        );
        let result = instance.create_surface(source(&events));
        assert_eq!(result.unwrap_err(), unsupported(BackendKind::Vulkan));
        assert_eq!(recorded(&events), ["drop window"]);
    }

    #[test]
    fn unavailable_handle_takes_once_and_calls_no_part() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Metal, Answer::NoMaker),
                (BackendKind::Vulkan, Answer::Create),
            ],
        );
        let result = instance.create_surface(source(&events));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_eq!(recorded(&events), ["window_handle", "drop window"]);
    }

    #[test]
    fn parts_are_called_in_order_and_failures_are_readable() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Metal, Answer::NoMaker),
                (BackendKind::Vulkan, Answer::Create),
                (BackendKind::Cuda, Answer::Fail(failure("cuda"))),
                (BackendKind::Gl, Answer::Create),
            ],
        );
        let surface = from_raw(&instance, &events).unwrap();
        assert_eq!(
            surface.backend_errors(),
            [
                BackendError::new(BackendKind::Metal, unsupported(BackendKind::Metal)),
                BackendError::new(BackendKind::Cuda, failure("cuda")),
            ]
        );
        assert_eq!(
            recorded(&events),
            ["create Vulkan", "create Cuda", "create Gl"]
        );
    }

    #[test]
    fn all_unsupported_returns_the_first() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Metal, Answer::NoMaker),
                (
                    BackendKind::Vulkan,
                    Answer::Fail(unsupported(BackendKind::Vulkan)),
                ),
            ],
        );
        assert_eq!(
            from_raw(&instance, &events).unwrap_err(),
            unsupported(BackendKind::Metal)
        );
        assert_eq!(recorded(&events), ["create Vulkan", "drop window"]);
    }

    #[test]
    fn the_first_failure_other_than_unsupported_wins() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Metal, Answer::NoMaker),
                (BackendKind::Vulkan, Answer::Fail(failure("vulkan"))),
                (BackendKind::Gl, Answer::Fail(failure("gl"))),
            ],
        );
        assert_eq!(from_raw(&instance, &events).unwrap_err(), failure("vulkan"));
        assert_eq!(
            recorded(&events),
            ["create Vulkan", "create Gl", "drop window"]
        );
    }

    #[test]
    fn surface_keeps_the_parts_and_drops_before_the_source_and_the_instance() {
        let events = Events::default();
        let instance = with_parts(
            &events,
            &[
                (BackendKind::Vulkan, Answer::Create),
                (BackendKind::Gl, Answer::Create),
            ],
        );
        let surface = from_raw(&instance, &events).unwrap();
        drop(instance);
        assert_eq!(recorded(&events), ["create Vulkan", "create Gl"]);
        drop(surface);
        assert_eq!(
            recorded(&events)[2..],
            [
                "drop surface Vulkan",
                "drop surface Gl",
                "drop window",
                "drop part Vulkan",
                "drop part Gl",
            ]
        );
    }
}
