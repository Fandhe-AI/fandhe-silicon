//! `Shared` の要求に同じ device を返すための部品（TASK-172・TASK-171 のポインタ）。
//!
//! 同じスレッドの要求が使い回す device の表 `SharedTable` と、1 つの device を分け合う値 `SharedDevice` を持つ。
//! 下位の API は呼ばず、`unsafe` を持たない。どの背後実装の device かは型の引数で決まる。

use std::cell::RefCell;
use std::rc::{Rc, Weak};
#[cfg(any(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    )
))]
use std::thread::LocalKey;

use fandhe_silicon_core::adapter::{FeatureLevel, FeatureLevelSupport};
use fandhe_silicon_core::allocator_report::{AllocatorReport, InternalCounters};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, KeyList, LimitsTable,
};
use fandhe_silicon_core::capability_entries::CapabilityEntries;
use fandhe_silicon_core::compute_extension::SyncCombination;
use fandhe_silicon_core::cuda_tile::TileEntry;
#[cfg(any(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    )
))]
use fandhe_silicon_core::device::DeviceRequest;
use fandhe_silicon_core::device::{
    Device, DeviceDiagnostics, DeviceOwnership, Profile, RegistryEntryId, TraceStatus,
};
use fandhe_silicon_core::device_fingerprint::DeviceFingerprint;
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::ErrorRouter;
use fandhe_silicon_core::execution::{CommandQueue, ComputeOps, QueueDescriptor};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::limit_value::LimitValueQuery;
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::pipeline_input_kind::PipelineInputKinds;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::TextureFormatFeatures;
use fandhe_silicon_core::value_key::ValueKey;

/// `profile` ごとに device への弱い参照を 1 つ持つ表。スレッドごとに 1 つ置く（`Rc` なので、スレッドをまたげない）。
///
/// 弱い参照だけを持つので、device を生かし続けない。
pub(crate) struct SharedTable<T> {
    compute_only: RefCell<Weak<T>>,
    graphics: RefCell<Weak<T>>,
}

impl<T> SharedTable<T> {
    pub(crate) const fn new() -> Self {
        Self {
            compute_only: RefCell::new(Weak::new()),
            graphics: RefCell::new(Weak::new()),
        }
    }

    /// `profile` の場所。device を共有しない `profile` には無い。
    fn slot(&self, profile: Profile) -> Option<&RefCell<Weak<T>>> {
        match profile {
            Profile::ComputeOnly => Some(&self.compute_only),
            Profile::Graphics => Some(&self.graphics),
            _ => None,
        }
    }

    /// `profile` の場所の値が生きていて、`is_lost` が偽なら、それを返す。そうでなければ `create` で作り、場所に置いて返す。
    ///
    /// `create` が失敗したら、その値を返して場所を変えない。`is_lost` と `create` は、場所を借用していない間に呼ぶ。
    pub(crate) fn get_or_create<E>(
        &self,
        profile: Profile,
        is_lost: impl FnOnce(&T) -> bool,
        create: impl FnOnce() -> Result<T, E>,
    ) -> Result<Rc<T>, E> {
        let slot = self.slot(profile);
        let found = slot.and_then(|slot| slot.borrow().upgrade());
        if let Some(live) = found
            && !is_lost(&live)
        {
            return Ok(live);
        }
        let created = Rc::new(create()?);
        if let Some(slot) = slot {
            slot.replace(Rc::downgrade(&created));
        }
        Ok(created)
    }
}

/// `req` の所有形態が `Shared` なら、呼んだスレッドの `table` から得た device を分け合う値を返す。
///
/// ほかの所有形態は `table` を読まず書かず、`create` で作った device を返す。要求は、呼ぶ側が先に照らしておく。
#[cfg(any(
    test,
    all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    )
))]
pub(crate) fn share_or_create<D: Device, E>(
    table: &'static LocalKey<SharedTable<D>>,
    req: &DeviceRequest,
    is_lost: impl FnOnce(&D) -> bool,
    create: impl FnOnce() -> Result<D, E>,
) -> Result<Box<dyn Device>, E> {
    if !matches!(req.ownership, DeviceOwnership::Shared) {
        return Ok(Box::new(create()?));
    }
    let shared = table.with(|table| table.get_or_create(req.profile, is_lost, create))?;
    Ok(Box::new(SharedDevice::new(shared)))
}

/// `Shared` で返す device。同じ `D` への参照を持ち、どの口も中の device に委ねる。
///
/// 中の device は、最後の 1 つが落ちたときに落ちる。
pub(crate) struct SharedDevice<D> {
    inner: Rc<D>,
}

impl<D> SharedDevice<D> {
    pub(crate) fn new(inner: Rc<D>) -> Self {
        Self { inner }
    }
}

impl<D: Device> Capabilities for SharedDevice<D> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.inner.query_ex(feature)
    }

    fn query_list(&self, list: KeyList) -> Vec<(FeatureId, CapabilityQuery)> {
        self.inner.query_list(list)
    }

    fn query_sync_combination(&self, combination: SyncCombination) -> CapabilityQuery {
        self.inner.query_sync_combination(combination)
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        self.inner.texture_format_features(format)
    }

    fn query_entries(&self, key: FeatureId) -> CapabilityEntries {
        self.inner.query_entries(key)
    }

    fn query_value(&self, key: ValueKey) -> LimitValueQuery {
        self.inner.query_value(key)
    }

    fn tile_entries(&self) -> Vec<TileEntry> {
        self.inner.tile_entries()
    }

    fn instance_flags_supported(&self) -> InstanceFlags {
        self.inner.instance_flags_supported()
    }
}

impl<D: Device> Device for SharedDevice<D> {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.inner.generation()
    }

    fn lost_generation(&self) -> Option<u64> {
        self.inner.lost_generation()
    }

    fn lost_notify(&self) -> Option<&dyn fandhe_silicon_core::device_lost::DeviceLostNotify> {
        self.inner.lost_notify()
    }

    fn feature_level_support(&self, level: FeatureLevel) -> FeatureLevelSupport {
        self.inner.feature_level_support(level)
    }

    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
        self.inner.accepted_pipeline_inputs()
    }

    fn wgsl_language_features(&self) -> &'static [&'static str] {
        self.inner.wgsl_language_features()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }

    fn create_queue(
        &self,
        descriptor: &QueueDescriptor,
    ) -> Result<Box<dyn CommandQueue + '_>, ContractError> {
        self.inner.create_queue(descriptor)
    }

    fn start_capture(
        &self,
        destination: &fandhe_silicon_core::capture::CaptureDestination,
    ) -> Result<
        fandhe_silicon_core::capture::DeviceCapture,
        fandhe_silicon_core::error::ContractError,
    > {
        self.inner.start_capture(destination)
    }

    fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
        self.inner.registry_entry_id()
    }

    fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
        self.inner.fingerprint()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> AllocatorReport {
        self.inner.allocator_report()
    }

    fn compute(&self) -> Option<&dyn ComputeOps> {
        self.inner.compute()
    }

    #[cfg(feature = "graphics")]
    fn graphics(&self) -> Option<&dyn fandhe_silicon_core::graphics::GraphicsOps> {
        self.inner.graphics()
    }

    #[cfg(feature = "ext-interop")]
    fn external_interop(&self) -> Option<&dyn fandhe_silicon_core::interop::ExternalInterop> {
        self.inner.external_interop()
    }

    #[cfg(feature = "ext-interop")]
    fn physical_gpu_id(&self) -> Option<fandhe_silicon_core::interop::PhysicalGpuId> {
        self.inner.physical_gpu_id()
    }

    #[cfg(feature = "fault-injection")]
    fn fault_hooks(&self) -> Option<&dyn fandhe_silicon_core::fault::FaultHooks> {
        self.inner.fault_hooks()
    }

    fn textures(&self) -> Option<&dyn fandhe_silicon_core::texture::TextureOps> {
        self.inner.textures()
    }

    fn bindings(&self) -> Option<&dyn fandhe_silicon_core::binding::BindingOps> {
        self.inner.bindings()
    }

    fn matrices(&self) -> Option<&dyn fandhe_silicon_core::matrix::MatrixOps> {
        self.inner.matrices()
    }

    fn query_sets(&self) -> Option<&dyn fandhe_silicon_core::query_set::QuerySetOps> {
        self.inner.query_sets()
    }

    fn complex(&self) -> Option<&dyn fandhe_silicon_core::complex::ComplexOps> {
        self.inner.complex()
    }

    fn pipeline_caches(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::pipeline_cache::PipelineCacheOps> {
        self.inner.pipeline_caches()
    }

    fn diagnostic_messages(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DiagnosticMessageNotify> {
        self.inner.diagnostic_messages()
    }

    fn dropped_logs(
        &self,
    ) -> Option<&dyn fandhe_silicon_core::diagnostic_message::DroppedLogReport> {
        self.inner.dropped_logs()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn native_kernels(&self) -> Option<&dyn fandhe_silicon_core::native_kernel::NativeKernelOps> {
        self.inner.native_kernels()
    }

    #[cfg(feature = "artifact-inspection")]
    fn artifact_hooks(&self) -> Option<&dyn fandhe_silicon_core::artifact::ArtifactHooks> {
        self.inner.artifact_hooks()
    }

    fn trace_status(&self) -> TraceStatus {
        self.inner.trace_status()
    }

    fn poll_device(&self) -> CompletionStateEx {
        self.inner.poll_device()
    }

    #[cfg(feature = "native-blocking-wait")]
    fn wait_device(&self, timeout: Option<std::time::Duration>) -> Result<(), ContractError> {
        self.inner.wait_device(timeout)
    }

    /// 最後の 1 つのときだけ中の device を破棄する。ほかは参照を手放すだけ。
    fn destroy(self: Box<Self>) {
        if let Ok(device) = Rc::try_unwrap(self.inner) {
            Box::new(device).destroy();
        }
    }
}

/// device に触らない試験。
#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::device::NativeDeviceHandle;
    use fandhe_silicon_core::device_lost::{DeviceLostNotify, LostCallback};
    use fandhe_silicon_core::diagnostic_message::{
        DiagnosticMessageNotify, DiagnosticMessageRouter, DroppedLogCount, DroppedLogCounter,
        DroppedLogReport,
    };
    use std::cell::Cell;

    fn made(value: u32) -> impl FnOnce() -> Result<u32, &'static str> {
        move || Ok(value)
    }

    fn not_made() -> Result<u32, &'static str> {
        panic!("a new device was made")
    }

    /// 生きている間は同じ値を返し、全部落ちた後は作り直す。
    #[test]
    fn the_same_value_is_given_until_every_holder_is_gone() {
        let table = SharedTable::new();
        let first = table.get_or_create(Profile::ComputeOnly, |_| false, made(1));
        let first = first.expect("made");
        let second = table.get_or_create(Profile::ComputeOnly, |_| false, not_made);
        let second = second.expect("shared");
        assert!(Rc::ptr_eq(&first, &second));
        drop(first);
        let third = table.get_or_create(Profile::ComputeOnly, |_| false, not_made);
        let third = third.expect("shared");
        assert!(Rc::ptr_eq(&second, &third));
        // 表は生かし続けない。
        assert_eq!(Rc::strong_count(&second), 2);
        drop((second, third));
        let fourth = table.get_or_create(Profile::ComputeOnly, |_| panic!("asked"), made(4));
        assert_eq!(fourth.as_deref(), Ok(&4));
    }

    /// `profile` が違えば別の値で、片方を作っても、もう片方の場所は変わらない。
    #[test]
    fn each_profile_has_its_own_value() {
        let table = SharedTable::new();
        let compute = table.get_or_create(Profile::ComputeOnly, |_| false, made(1));
        let compute = compute.expect("made");
        let graphics = table.get_or_create(Profile::Graphics, |_| false, made(2));
        let graphics = graphics.expect("made");
        assert_eq!((*compute, *graphics), (1, 2));
        for (profile, held) in [
            (Profile::ComputeOnly, &compute),
            (Profile::Graphics, &graphics),
        ] {
            let again = table.get_or_create(profile, |_| false, not_made);
            assert!(Rc::ptr_eq(held, &again.expect("shared")));
        }
    }

    /// device を共有しない `profile` は、毎回作り、場所を変えない。
    #[test]
    fn a_profile_without_a_place_is_made_every_time() {
        let table = SharedTable::new();
        let first = table.get_or_create(Profile::CpuOnly, |_| panic!("asked"), made(1));
        let second = table.get_or_create(Profile::CpuOnly, |_| panic!("asked"), made(2));
        assert_eq!((first.as_deref(), second.as_deref()), (Ok(&1), Ok(&2)));
        let compute = table.get_or_create(Profile::ComputeOnly, |_| panic!("asked"), made(3));
        assert_eq!(compute.as_deref(), Ok(&3));
    }

    /// ロストした値は生きていても使い回さず、作り直した値を次から使う。
    #[test]
    fn a_lost_value_is_replaced() {
        let table = SharedTable::new();
        let lost = table.get_or_create(Profile::ComputeOnly, |_| false, made(1));
        let lost = lost.expect("made");
        let fresh = table.get_or_create(Profile::ComputeOnly, |value| *value == 1, made(2));
        let fresh = fresh.expect("made");
        assert_eq!((*lost, *fresh), (1, 2));
        let again = table.get_or_create(Profile::ComputeOnly, |value| *value == 1, not_made);
        assert!(Rc::ptr_eq(&fresh, &again.expect("shared")));
    }

    /// 作成の失敗はそのまま返り、場所は変わらない。
    #[test]
    fn a_failed_creation_leaves_the_place_as_it_was() {
        let table = SharedTable::new();
        let failed = table.get_or_create(Profile::ComputeOnly, |_| false, || Err::<u32, _>("no"));
        assert_eq!(failed, Err("no"));
        let held = table.get_or_create(Profile::ComputeOnly, |_| false, made(1));
        let held = held.expect("made");
        let failed = table.get_or_create(Profile::ComputeOnly, |_| true, || Err::<u32, _>("no"));
        assert_eq!(failed, Err("no"));
        let again = table.get_or_create(Profile::ComputeOnly, |_| false, not_made);
        assert!(Rc::ptr_eq(&held, &again.expect("shared")));
    }

    /// `create` の中から同じ表を使っても、借用が重ならない。
    #[test]
    fn the_table_is_not_borrowed_while_a_value_is_made() {
        let table = SharedTable::new();
        let outer = table.get_or_create(
            Profile::ComputeOnly,
            |_| false,
            || {
                table
                    .get_or_create(Profile::ComputeOnly, |_| false, made(1))
                    .map(|inner| *inner + 1)
            },
        );
        assert_eq!(outer.as_deref(), Ok(&2));
    }

    type Count = Rc<Cell<u32>>;

    /// 落とされた回数と `destroy` の回数を数える device。
    struct Counted {
        generation: u64,
        ownership: DeviceOwnership,
        errors: ErrorRouter,
        limits: LimitsTable,
        messages: DiagnosticMessageRouter,
        dropped_logs: DroppedLogCounter,
        dropped: Count,
        destroyed: Count,
        /// ロストの通知先の登録を受けた回数。
        registrations: Cell<u32>,
    }

    impl DeviceLostNotify for Counted {
        fn set_lost_callback(&self, _: LostCallback) {
            self.registrations.set(self.registrations.get() + 1);
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    impl Capabilities for Counted {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::Unsupported
        }
        fn limits(&self) -> &LimitsTable {
            &self.limits
        }
    }

    impl Device for Counted {
        fn lost_notify(&self) -> Option<&dyn DeviceLostNotify> {
            Some(self)
        }
        fn backend(&self) -> BackendKind {
            BackendKind::Cuda
        }
        fn registry_entry_id(&self) -> Result<RegistryEntryId, ContractError> {
            Ok(RegistryEntryId::from_u64(41))
        }
        fn fingerprint(&self) -> Result<DeviceFingerprint, ContractError> {
            Ok(DeviceFingerprint::from_u64(43))
        }
        fn ownership(&self) -> &DeviceOwnership {
            &self.ownership
        }
        fn generation(&self) -> u64 {
            self.generation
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
        fn wgsl_language_features(&self) -> &'static [&'static str] {
            &["counted"]
        }
        fn internal_counters(&self) -> InternalCounters {
            unreachable!()
        }
        fn allocator_report(&self) -> AllocatorReport {
            unreachable!()
        }
        fn diagnostic_messages(&self) -> Option<&dyn DiagnosticMessageNotify> {
            Some(&self.messages)
        }
        fn dropped_logs(&self) -> Option<&dyn DroppedLogReport> {
            Some(&self.dropped_logs)
        }
        fn trace_status(&self) -> TraceStatus {
            TraceStatus::Stopped(std::io::ErrorKind::WriteZero)
        }
        fn destroy(self: Box<Self>) {
            self.destroyed.set(self.destroyed.get() + 1);
        }
    }

    /// `generation` の `Counted`。
    fn counted(generation: u64, dropped: &Count, destroyed: &Count) -> Counted {
        Counted {
            generation,
            ownership: DeviceOwnership::Shared,
            errors: ErrorRouter::new(),
            limits: LimitsTable {
                max_buffer_bytes: 1,
                max_dispatch_dims: [1; 3],
                max_texture_size: 1,
            },
            messages: DiagnosticMessageRouter::new(),
            dropped_logs: DroppedLogCounter::counting(),
            dropped: Rc::clone(dropped),
            destroyed: Rc::clone(destroyed),
            registrations: Cell::new(0),
        }
    }

    /// ロストの通知先の登録は、中の device の口へ届く。
    #[test]
    fn a_lost_callback_is_registered_on_the_shared_device() {
        let inner = Rc::new(counted(1, &Count::default(), &Count::default()));
        let shared = SharedDevice::new(Rc::clone(&inner));
        let notify = shared.lost_notify().expect("lost_notify");
        notify.set_lost_callback(Box::new(|_| {}));
        assert_eq!(inner.registrations.get(), 1);
    }

    /// 分け合う 3 つと、落とされた回数・`destroy` の回数。
    fn three() -> ([Box<dyn Device>; 3], Count, Count) {
        let (dropped, destroyed) = (Count::default(), Count::default());
        let inner = Rc::new(counted(1, &dropped, &destroyed));
        let devices = [(); 3].map(|()| {
            let shared: Box<dyn Device> = Box::new(SharedDevice::new(Rc::clone(&inner)));
            shared
        });
        (devices, dropped, destroyed)
    }

    // TASK-153 のポインタ
    #[cfg(feature = "test-support")]
    #[test]
    fn the_language_features_port_is_answered_by_the_inner_device() {
        use fandhe_silicon_core::capability::{
            API_INSTANCE_WGSL_LANGUAGE_FEATURES, CUSTOM_PORT_AVAILABLE,
        };
        use fandhe_silicon_core::device::{DeviceRequest, Profile};
        use fandhe_silicon_core::stub_device::StubDevice;

        let inner = Rc::new(StubDevice::new(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::Shared,
        }));
        let shared = SharedDevice::new(inner);
        assert_eq!(
            shared.query_ex(API_INSTANCE_WGSL_LANGUAGE_FEATURES),
            CUSTOM_PORT_AVAILABLE
        );
    }

    // TASK-153 のポインタ
    #[test]
    fn wgsl_language_features_come_from_the_inner_device() {
        let (devices, _, _) = three();
        for device in &devices {
            assert_eq!(device.wgsl_language_features(), ["counted"]);
        }
    }

    // TASK-1417 のポインタ
    #[test]
    fn the_identifiers_of_the_shared_device_are_returned_unchanged() {
        let (devices, _, _) = three();
        for device in &devices {
            assert_eq!(
                device.registry_entry_id(),
                Ok(RegistryEntryId::from_u64(41))
            );
            assert_eq!(device.fingerprint(), Ok(DeviceFingerprint::from_u64(43)));
        }
    }

    // TASK-1423 のポインタ
    #[test]
    fn the_trace_status_comes_from_the_inner_device() {
        let (devices, _, _) = three();
        for device in &devices {
            assert_eq!(
                device.trace_status(),
                TraceStatus::Stopped(std::io::ErrorKind::WriteZero)
            );
        }
    }

    /// 中の device は、最後の 1 つを `destroy` したときに 1 回だけ `destroy` される。落としただけの分は数えない。
    #[test]
    fn only_the_last_destroy_reaches_the_shared_device() {
        let ([a, b, c], dropped, destroyed) = three();
        assert!(std::ptr::eq(a.ownership(), b.ownership()));
        assert!(std::ptr::eq(a.errors(), c.errors()));
        a.destroy();
        drop(b);
        assert_eq!((dropped.get(), destroyed.get()), (0, 0));
        c.destroy();
        assert_eq!((dropped.get(), destroyed.get()), (1, 1));
    }

    /// 診断の 2 つの口は、分け合うどの device からも中の device の同じ値へ届く。
    #[test]
    fn every_holder_reaches_the_same_diagnostic_ports() {
        let (dropped, destroyed) = (Count::default(), Count::default());
        let inner = Rc::new(counted(1, &dropped, &destroyed));
        inner.dropped_logs.record(3);
        for _ in 0..2 {
            let shared = SharedDevice::new(Rc::clone(&inner));
            let logs = shared.dropped_logs().expect("dropped_logs");
            assert_eq!(logs.dropped_log_count(), DroppedLogCount::Counted(3));
            inner.dropped_logs.report_increase(&inner.messages);
        }
        let shared = SharedDevice::new(Rc::clone(&inner));
        let messages = shared.diagnostic_messages().expect("diagnostic_messages");
        assert_eq!(messages.take_diagnostic_messages().messages().len(), 1);
        assert!(
            inner
                .messages
                .take_diagnostic_messages()
                .messages()
                .is_empty()
        );
    }

    /// 最後の 1 つを落とせば、中の device は `destroy` を通らずに 1 回だけ落ちる。
    #[test]
    fn the_shared_device_is_dropped_with_the_last_holder() {
        let ([a, b, c], dropped, destroyed) = three();
        a.destroy();
        drop(b);
        drop(c);
        assert_eq!((dropped.get(), destroyed.get()), (1, 0));
    }

    thread_local! {
        static TABLE: SharedTable<Counted> = const { SharedTable::new() };
        /// このスレッドで作った device の数。
        static MADE: Cell<u64> = const { Cell::new(0) };
    }

    /// `TABLE` で要求を 1 回流し、返った device の世代を付けて返す。世代は、`first` に、このスレッドで先に作った数を足した値。
    fn requested(
        ownership: DeviceOwnership,
        profile: Profile,
        first: u64,
        lost: bool,
    ) -> (Box<dyn Device>, u64) {
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile,
            ownership,
        };
        let device = share_or_create(
            &TABLE,
            &req,
            |_| lost,
            || {
                let made = MADE.replace(MADE.get() + 1);
                let unused = Count::default();
                Ok::<_, ()>(counted(first + made, &unused, &unused))
            },
        );
        let device = device.expect("made");
        let generation = device.generation();
        (device, generation)
    }

    /// 表を使うのは `Shared` だけで、ほかの所有形態は毎回作り、`Shared` の共有を変えない。
    #[test]
    fn only_shared_requests_use_the_table() {
        let compute = Profile::ComputeOnly;
        let (_own, before) = requested(DeviceOwnership::ProductIndependent, compute, 1, false);
        let (_a, a) = requested(DeviceOwnership::Shared, compute, 1, false);
        let (_own, between) = requested(DeviceOwnership::ProductIndependent, compute, 1, false);
        let native = NativeDeviceHandle::new(0_u8);
        let (_own, given) = requested(DeviceOwnership::Imported { native }, compute, 1, false);
        let (_b, b) = requested(DeviceOwnership::Shared, compute, 1, false);
        assert_eq!((before, a, between, given, b), (1, 2, 3, 4, 2));
    }

    /// `profile` が違う要求・ロストの後の要求・全部を手放した後の要求は、作り直す。
    #[test]
    fn a_shared_request_makes_a_device_when_none_can_be_shared() {
        let shared = |profile, lost| requested(DeviceOwnership::Shared, profile, 1, lost);
        let (a, first) = shared(Profile::ComputeOnly, false);
        let (_graphics, graphics) = shared(Profile::Graphics, false);
        let (b, replaced) = shared(Profile::ComputeOnly, true);
        let (c, again) = shared(Profile::ComputeOnly, false);
        assert_eq!((first, graphics, replaced, again), (1, 2, 3, 3));
        drop((a, b, c));
        assert_eq!(shared(Profile::ComputeOnly, false).1, 4);
    }

    /// 別のスレッドは別の表を使い、そのスレッドの中では分け合う。
    #[test]
    fn another_thread_uses_its_own_table() {
        let here = requested(DeviceOwnership::Shared, Profile::ComputeOnly, 1, false);
        let there = std::thread::spawn(|| {
            let a = requested(DeviceOwnership::Shared, Profile::ComputeOnly, 100, false);
            let b = requested(DeviceOwnership::Shared, Profile::ComputeOnly, 100, false);
            (a.1, b.1)
        });
        assert_eq!(there.join().expect("the other thread"), (100, 100));
        let again = requested(DeviceOwnership::Shared, Profile::ComputeOnly, 1, false);
        assert_eq!((here.1, again.1), (1, 1));
    }
}
