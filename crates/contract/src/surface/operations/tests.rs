//! `Surface` の操作を、下位と device の模擬で確かめる（TASK-654）。

use std::mem;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceDiagnostics, DeviceOwnership, as_custom};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::graphics::{
    CompositeAlphaMode, CurrentSurfaceTexture, PresentMode, SurfaceCapabilities, SurfaceColorSpace,
    SurfaceColorSpaces, SurfaceConfiguration, SurfaceFormatCapabilities, SurfaceStatus,
    SurfaceTexture,
};
use fandhe_silicon_core::memory::MemoryOps;
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::texture::TextureUsage;
use fandhe_silicon_core::texture_format::TextureFormat;

use crate::surface::{__BackendSurface, HasWindowHandle, Surface, SurfaceSource};
use crate::surface_handles::WindowHandle;

const LIMIT: u32 = 4096;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0; 3],
    max_texture_size: LIMIT,
};

/// 種類・instance・世代・ロストだけを持つ device。ほかの操作は呼ばれない。
#[derive(Clone, Copy)]
struct MockDevice {
    backend: BackendKind,
    instance: u32,
    generation: u64,
    lost: bool,
}

const DEVICE: MockDevice = MockDevice {
    backend: BackendKind::Vulkan,
    instance: 1,
    generation: 5,
    lost: false,
};

impl Capabilities for MockDevice {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        unreachable!()
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

impl Device for MockDevice {
    fn backend(&self) -> BackendKind {
        self.backend
    }

    fn ownership(&self) -> &DeviceOwnership {
        unreachable!()
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn lost_generation(&self) -> Option<u64> {
        self.lost.then_some(self.generation)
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

    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        unreachable!()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        unreachable!()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        unreachable!()
    }
}

/// 下位の模擬が持つ値。試験が書き換え、呼ばれた操作を読む。
struct Script {
    calls: Vec<String>,
    capabilities: Result<SurfaceCapabilities, ContractError>,
    latency: (u32, u32),
    configure: Result<(), ContractError>,
    acquire: Result<CurrentSurfaceTexture<()>, u64>,
    lost: Option<u64>,
    configured: Option<SurfaceConfiguration>,
    /// `configure` が受けた device の世代と識別子。
    device: Option<(u64, u64)>,
    /// `acquire` が受けた表示先の枠の識別子と取得の番号。
    acquired: Option<(u64, u64)>,
}

type Shared = Arc<Mutex<Script>>;

fn failure(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BackendKind::Vulkan,
        detail: "scripted".into(),
    }
}

fn capabilities() -> SurfaceCapabilities {
    SurfaceCapabilities::__backend_new(
        vec![TextureFormat::Bgra8Unorm],
        vec![SurfaceFormatCapabilities::__backend_new(
            TextureFormat::Bgra8Unorm,
            SurfaceColorSpaces::SRGB,
        )],
        vec![PresentMode::Fifo, PresentMode::Mailbox],
        vec![CompositeAlphaMode::Opaque],
        TextureUsage::RENDER_ATTACHMENT,
    )
}

struct Lower(Shared);

impl Lower {
    fn record(&self, call: impl Into<String>) {
        self.0.lock().unwrap().calls.push(call.into());
    }
}

impl __BackendSurface for Lower {
    fn accept_device(&self, device: &dyn Device) -> Result<u64, ContractError> {
        match as_custom::<MockDevice>(device) {
            Some(device) if device.instance == 1 => Ok(100 + device.generation),
            _ => Err(ContractError::InvalidArgument("other instance".into())),
        }
    }

    fn lost_generation(&self) -> Option<u64> {
        self.0.lock().unwrap().lost
    }

    fn capabilities(&self, _: &dyn Device) -> Result<SurfaceCapabilities, ContractError> {
        self.record("capabilities");
        self.0.lock().unwrap().capabilities.clone()
    }

    fn frame_latency_range(&self, _: &dyn Device) -> Result<(u32, u32), ContractError> {
        self.record("latency");
        Ok(self.0.lock().unwrap().latency)
    }

    fn configure(
        &mut self,
        device: &dyn Device,
        config: &SurfaceConfiguration,
    ) -> Result<(), ContractError> {
        self.record("configure");
        let id = self.accept_device(device)?;
        let mut script = self.0.lock().unwrap();
        script.device = Some((device.generation(), id));
        script.configured = Some(config.clone());
        script.configure.clone()
    }

    fn acquire(
        &mut self,
        surface_id: u64,
        acquisition: u64,
    ) -> Result<CurrentSurfaceTexture<()>, u64> {
        self.record(format!("acquire {acquisition}"));
        self.0.lock().unwrap().acquired = Some((surface_id, acquisition));
        match &self.0.lock().unwrap().acquire {
            Ok(CurrentSurfaceTexture::Success(())) => Ok(CurrentSurfaceTexture::Success(())),
            Ok(CurrentSurfaceTexture::Suboptimal(())) => Ok(CurrentSurfaceTexture::Suboptimal(())),
            Ok(CurrentSurfaceTexture::Timeout) => Ok(CurrentSurfaceTexture::Timeout),
            Ok(CurrentSurfaceTexture::Occluded) => Ok(CurrentSurfaceTexture::Occluded),
            Ok(CurrentSurfaceTexture::Outdated) => Ok(CurrentSurfaceTexture::Outdated),
            Ok(CurrentSurfaceTexture::Lost) => Ok(CurrentSurfaceTexture::Lost),
            Ok(_) => Ok(CurrentSurfaceTexture::Validation),
            Err(generation) => Err(*generation),
        }
    }

    fn discard(&mut self, acquisition: u64) {
        self.record(format!("discard {acquisition}"));
    }
}

struct Window;

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
        unreachable!()
    }
}

fn surface_of(lower: Box<dyn __BackendSurface>) -> Surface<'static> {
    Surface::__backend_new(
        vec![(BackendKind::Vulkan, lower)],
        Vec::new(),
        SurfaceSource::from_window_without_display(Window),
        Arc::new(()),
    )
}

fn surface() -> (Surface<'static>, Shared) {
    let script = Arc::new(Mutex::new(Script {
        calls: Vec::new(),
        capabilities: Ok(capabilities()),
        latency: (1, 3),
        configure: Ok(()),
        acquire: Ok(CurrentSurfaceTexture::Success(())),
        lost: None,
        configured: None,
        device: None,
        acquired: None,
    }));
    (surface_of(Box::new(Lower(Arc::clone(&script)))), script)
}

fn config() -> SurfaceConfiguration {
    SurfaceConfiguration::__backend_new(TextureFormat::Bgra8Unorm, 64, 32)
}

/// 設定を済ませ、呼び出しの記録を空にする。
fn configured() -> (Surface<'static>, Shared) {
    let (mut surface, script) = surface();
    surface.configure(&DEVICE, &config()).unwrap();
    take(&script);
    (surface, script)
}

fn take(script: &Shared) -> Vec<String> {
    mem::take(&mut script.lock().unwrap().calls)
}

fn acquire(surface: &mut Surface<'_>) -> SurfaceTexture {
    match surface.get_current_texture() {
        Ok(CurrentSurfaceTexture::Success(texture)) => texture,
        other => panic!("expected a texture, got {other:?}"),
    }
}

fn status(surface: &mut Surface<'_>) -> SurfaceStatus {
    surface.get_current_texture().unwrap().status()
}

fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}

/// 能力の問合せ・既定の設定・設定の 3 つの入口が同じ値で断り、下位を呼ばないことを確かめる。
fn assert_device_rejected(device: &dyn Device, expected: impl Fn(&'static str, ContractError)) {
    let (mut surface, script) = surface();
    expected(
        "get_capabilities",
        surface.get_capabilities(device).unwrap_err(),
    );
    expected(
        "get_default_config",
        surface.get_default_config(device, 1, 1).unwrap_err(),
    );
    expected(
        "configure",
        surface.configure(device, &config()).unwrap_err(),
    );
    assert_eq!(take(&script), Vec::<String>::new());
    assert_eq!(surface.get_configuration(), None);
}

#[test]
fn a_device_of_a_backend_without_a_surface_is_unsupported() {
    for backend in [BackendKind::Cuda, BackendKind::Metal] {
        let device = MockDevice { backend, ..DEVICE };
        assert_device_rejected(&device, |op, error| {
            assert_eq!(error, ContractError::Unsupported { op, backend });
        });
    }
}

#[test]
fn a_device_of_another_instance_is_an_invalid_argument() {
    let device = MockDevice {
        instance: 2,
        ..DEVICE
    };
    assert_device_rejected(&device, |_, error| assert_invalid::<()>(Err(error)));
}

#[test]
fn a_lost_device_is_reported_as_lost() {
    let device = MockDevice {
        lost: true,
        ..DEVICE
    };
    assert_device_rejected(&device, |_, error| {
        assert_eq!(error, ContractError::DeviceLost { generation: 5 });
    });
}

#[test]
fn a_scoped_device_reaches_the_lower_surface_unwrapped() {
    let (mut surface, _) = surface();
    let device = __backend_scoped(Box::new(DEVICE));
    surface.configure(&*device, &config()).unwrap();
}

#[test]
fn capabilities_list_the_resolvable_auto_values() {
    let (surface, _) = surface();
    let capabilities = surface.get_capabilities(&DEVICE).unwrap();
    assert_eq!(
        capabilities.present_modes,
        [
            PresentMode::Fifo,
            PresentMode::Mailbox,
            PresentMode::AutoVsync,
            PresentMode::AutoNoVsync,
        ]
    );
    assert_eq!(
        capabilities.alpha_modes,
        [CompositeAlphaMode::Opaque, CompositeAlphaMode::Auto]
    );
    assert_eq!(
        surface.get_default_config(&DEVICE, 64, 32).unwrap(),
        config()
    );
}

#[test]
fn configure_resolves_auto_values_and_clamps_the_latency() {
    let (mut surface, script) = surface();
    assert_eq!(surface.get_configuration(), None);
    let mut requested = config();
    requested.present_mode = PresentMode::AutoNoVsync;
    requested.desired_maximum_frame_latency = 9;
    surface.configure(&DEVICE, &requested).unwrap();
    assert_eq!(take(&script), ["capabilities", "latency", "configure"]);

    let mut expected = config();
    expected.color_space = SurfaceColorSpace::Srgb;
    expected.alpha_mode = CompositeAlphaMode::Opaque;
    expected.present_mode = PresentMode::Mailbox;
    expected.desired_maximum_frame_latency = 3;
    assert_eq!(surface.get_configuration(), Some(expected.clone()));
    assert_eq!(script.lock().unwrap().configured, Some(expected));
    assert_eq!(take(&script), Vec::<String>::new());
}

#[test]
fn a_rejected_size_does_not_call_the_lower_surface() {
    let (mut surface, script) = configured();
    let before = surface.get_configuration();
    for (width, height) in [(0, 1), (1, 0), (LIMIT + 1, 1), (1, LIMIT + 1)] {
        let mut requested = config();
        (requested.width, requested.height) = (width, height);
        assert_invalid(surface.configure(&DEVICE, &requested));
        assert_eq!(take(&script), Vec::<String>::new());
        assert_eq!(surface.get_configuration(), before);
    }
    let mut requested = config();
    (requested.width, requested.height) = (LIMIT, LIMIT);
    surface.configure(&DEVICE, &requested).unwrap();
}

#[test]
fn a_value_outside_the_capabilities_keeps_the_previous_configuration() {
    let (mut surface, script) = configured();
    let before = surface.get_configuration();
    let changes: [fn(&mut SurfaceConfiguration); 6] = [
        |c| c.format = TextureFormat::Rgba8Unorm,
        |c| c.color_space = SurfaceColorSpace::DisplayP3,
        |c| c.usage = TextureUsage::COPY_SRC,
        |c| c.view_formats = vec![TextureFormat::Rgba8Unorm],
        |c| c.present_mode = PresentMode::Immediate,
        |c| c.alpha_mode = CompositeAlphaMode::Inherit,
    ];
    for change in changes {
        let mut requested = config();
        change(&mut requested);
        assert_invalid(surface.configure(&DEVICE, &requested));
        assert!(!take(&script).contains(&"configure".to_owned()));
        assert_eq!(surface.get_configuration(), before);
    }
}

#[test]
fn a_failed_lower_call_leaves_the_surface_unconfigured() {
    let breaks: [fn(&mut Script); 3] = [
        |s| s.configure = Err(failure("configure")),
        |s| s.capabilities = Err(failure("capabilities")),
        |s| s.latency = (3, 1),
    ];
    for break_lower in breaks {
        let (mut surface, script) = configured();
        break_lower(&mut script.lock().unwrap());
        let result = surface.configure(&DEVICE, &config());
        assert!(
            matches!(result, Err(ContractError::BackendFailure { .. })),
            "{result:?}"
        );
        assert_eq!(surface.get_configuration(), None);
        take(&script);
        assert_invalid(surface.get_current_texture());
        assert_eq!(take(&script), Vec::<String>::new());
    }
}

#[test]
fn another_device_cannot_configure_the_surface() {
    let (mut surface, script) = configured();
    let other = MockDevice {
        generation: 6,
        ..DEVICE
    };
    let expected = Err(ContractError::Unsupported {
        op: "configure",
        backend: BackendKind::Vulkan,
    });
    assert_eq!(surface.configure(&other, &config()), expected);
    assert_eq!(take(&script), Vec::<String>::new());
    assert!(surface.get_configuration().is_some());

    // 下位の失敗で未設定になった後も、別の device は受けない。
    script.lock().unwrap().configure = Err(failure("configure"));
    assert!(surface.configure(&DEVICE, &config()).is_err());
    take(&script);
    assert_eq!(surface.configure(&other, &config()), expected);
    assert_eq!(take(&script), Vec::<String>::new());
}

#[test]
fn every_lower_result_is_returned_as_its_status() {
    let results = [
        (CurrentSurfaceTexture::Success(()), SurfaceStatus::Good),
        (
            CurrentSurfaceTexture::Suboptimal(()),
            SurfaceStatus::Suboptimal,
        ),
        (CurrentSurfaceTexture::Timeout, SurfaceStatus::Timeout),
        (CurrentSurfaceTexture::Occluded, SurfaceStatus::Occluded),
        (CurrentSurfaceTexture::Outdated, SurfaceStatus::Outdated),
        (CurrentSurfaceTexture::Lost, SurfaceStatus::Lost),
        (CurrentSurfaceTexture::Validation, SurfaceStatus::Validation),
    ];
    for (lower, expected) in results {
        let (mut surface, script) = configured();
        let before = surface.get_configuration();
        script.lock().unwrap().acquire = Ok(lower);
        assert_eq!(status(&mut surface), expected);
        assert_eq!(take(&script), ["acquire 1"]);
        assert_eq!(surface.get_configuration(), before);
    }
}

#[test]
fn acquiring_fails_only_when_unconfigured_or_lost() {
    let (mut surface, script) = surface();
    assert_invalid(surface.get_current_texture());
    assert_eq!(take(&script), Vec::<String>::new());

    surface.configure(&DEVICE, &config()).unwrap();
    take(&script);
    let lost = ContractError::DeviceLost { generation: 5 };
    script.lock().unwrap().acquire = Err(5);
    assert_eq!(surface.get_current_texture().unwrap_err(), lost);
    assert_eq!(take(&script), ["acquire 1"]);
    script.lock().unwrap().lost = Some(5);
    assert_eq!(surface.get_current_texture().unwrap_err(), lost);
    assert_eq!(take(&script), Vec::<String>::new());
}

#[test]
fn a_live_texture_blocks_acquiring_and_configuring() {
    let (mut surface, script) = configured();
    let texture = acquire(&mut surface);
    take(&script);
    let before = surface.get_configuration();

    assert_eq!(status(&mut surface), SurfaceStatus::Validation);
    assert_invalid(surface.configure(&DEVICE, &config()));
    assert_eq!(take(&script), Vec::<String>::new());
    assert_eq!(surface.get_configuration(), before);
    drop(texture);
}

#[test]
fn a_dropped_texture_is_discarded_by_the_next_acquire_or_configure() {
    let (mut surface, script) = configured();
    drop(acquire(&mut surface));
    take(&script);
    drop(acquire(&mut surface));
    assert_eq!(take(&script), ["discard 1", "acquire 2"]);

    // 断られる設定は、手放しも行わない。
    let mut rejected = config();
    rejected.width = 0;
    assert_invalid(surface.configure(&DEVICE, &rejected));
    assert_eq!(take(&script), Vec::<String>::new());

    surface.configure(&DEVICE, &config()).unwrap();
    assert_eq!(
        take(&script),
        ["capabilities", "latency", "discard 2", "configure"]
    );
}

#[test]
fn a_forgotten_texture_stays_acquired() {
    let (mut surface, script) = configured();
    mem::forget(acquire(&mut surface));
    take(&script);
    for _ in 0..2 {
        assert_eq!(status(&mut surface), SurfaceStatus::Validation);
        assert_invalid(surface.configure(&DEVICE, &config()));
    }
    assert_eq!(take(&script), Vec::<String>::new());
}

#[test]
fn discard_texture_discards_only_the_current_value_of_this_surface() {
    let (mut surface, script) = configured();
    let (mut other, other_script) = configured();
    let texture = acquire(&mut surface);
    let foreign = acquire(&mut other);
    take(&script);
    take(&other_script);

    surface.discard_texture(foreign);
    assert_eq!(take(&script), Vec::<String>::new());
    // 別の表示先へ渡して落ちた値は、元の表示先の次の取得で手放す。
    drop(acquire(&mut other));
    assert_eq!(take(&other_script), ["discard 1", "acquire 2"]);

    surface.discard_texture(texture);
    assert_eq!(take(&script), ["discard 1"]);
    drop(acquire(&mut surface));
    assert_eq!(take(&script), ["acquire 2"]);
}

#[test]
fn a_value_with_the_same_numbers_does_not_discard_the_acquisition() {
    let (mut surface, script) = configured();
    let texture = acquire(&mut surface);
    take(&script);
    let forged = SurfaceTexture::__backend_new(
        texture.__backend_generation(),
        texture.__backend_surface_id(),
        texture.__backend_acquisition(),
        texture.__backend_device_id(),
    );
    surface.discard_texture(forged);
    assert_eq!(take(&script), Vec::<String>::new());
    assert_eq!(status(&mut surface), SurfaceStatus::Validation);
    surface.discard_texture(texture);
    assert_eq!(take(&script), ["discard 1"]);
}

#[test]
fn a_flag_set_from_outside_never_discards_twice() {
    let (mut surface, script) = configured();
    let old = acquire(&mut surface);
    take(&script);
    old.__backend_dropped_flag().store(true, Ordering::Release);

    let new = acquire(&mut surface);
    assert_eq!(take(&script), ["discard 1", "acquire 2"]);
    // 手放し済みの値は、後から渡しても落としても、下位へ届かない。
    surface.discard_texture(old);
    assert_eq!(take(&script), Vec::<String>::new());
    assert_eq!(status(&mut surface), SurfaceStatus::Validation);
    surface.discard_texture(new);
    assert_eq!(take(&script), ["discard 2"]);
}

#[test]
fn the_lower_surface_knows_the_numbers_of_the_texture() {
    let (mut first, first_script) = configured();
    let (mut second, second_script) = configured();
    let mut ids = Vec::new();
    for (surface, script) in [(&mut first, &first_script), (&mut second, &second_script)] {
        let texture = acquire(surface);
        let script = script.lock().unwrap();
        assert_eq!(
            script.acquired,
            Some((
                texture.__backend_surface_id(),
                texture.__backend_acquisition()
            ))
        );
        assert_eq!(
            script.device,
            Some((
                texture.__backend_generation(),
                texture.__backend_device_id()
            ))
        );
        ids.push(texture.__backend_surface_id());
    }
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn dropping_the_surface_discards_the_outstanding_acquisition_once() {
    // 値が残っている場合、値を落とした場合、値を忘れた場合。
    let ends: [fn(SurfaceTexture) -> Option<SurfaceTexture>; 3] = [
        Some,
        |texture| {
            drop(texture);
            None
        },
        |texture| {
            mem::forget(texture);
            None
        },
    ];
    for end in ends {
        let (mut surface, script) = configured();
        let texture = end(acquire(&mut surface));
        take(&script);
        drop(surface);
        assert_eq!(take(&script), ["discard 1"]);
        drop(texture);
        assert_eq!(take(&script), Vec::<String>::new());
    }

    let (mut surface, script) = configured();
    let texture = acquire(&mut surface);
    surface.discard_texture(texture);
    take(&script);
    drop(surface);
    assert_eq!(take(&script), Vec::<String>::new());
}

#[test]
fn a_lower_surface_without_the_operations_is_not_implemented() {
    struct Bare;
    impl __BackendSurface for Bare {}

    let mut surface = surface_of(Box::new(Bare));
    let expected = ContractError::UnsupportedExtensionDefault {
        op: "accept_surface_device",
    };
    assert_eq!(surface.get_capabilities(&DEVICE), Err(expected.clone()));
    assert_eq!(surface.configure(&DEVICE, &config()), Err(expected));
    assert_invalid(surface.get_current_texture());
}
