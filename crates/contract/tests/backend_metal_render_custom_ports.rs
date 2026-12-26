//! Metal の描画パイプラインと描画パスの `as_custom` の 2 行を、公開の口だけから呼ぶ契約テスト（TASK-867 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use std::collections::BTreeMap;

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{
    API_RENDER_PASS_AS_CUSTOM, API_RENDER_PIPELINE_AS_CUSTOM, BackendKind, CUSTOM_PORT_AVAILABLE,
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_rule::check_render_custom_ports;
use fandhe_silicon_core::device::{
    __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider,
    DeviceRequest, Profile, as_custom,
};
use fandhe_silicon_core::execution::{BindingLayout, CommandQueue, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat, RenderEncoder};
use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};
use fandhe_silicon_core::scoped_device::__backend_unscoped;
use fandhe_silicon_core::stub_device::StubDevice;

const ROWS: [(FeatureId, CapabilityQuery); 2] = [
    (API_RENDER_PIPELINE_AS_CUSTOM, CUSTOM_PORT_AVAILABLE),
    (API_RENDER_PASS_AS_CUSTOM, CUSTOM_PORT_AVAILABLE),
];

const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 bare_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
        return points[id];\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

fn request_of(profile: Profile) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn request(profile: Profile) -> Box<dyn Device> {
    match MetalDeviceProvider::request(request_of(profile)) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

fn graphics(device: &dyn Device) -> &dyn GraphicsOps {
    device.graphics().expect("graphics ops")
}

fn msl(entry_point: &str) -> PipelineInput<'_> {
    PipelineInput::Msl {
        source: SHADERS,
        entry_point,
    }
}

/// 利用者が実装した device。能力と記憶域は内側の device へ委ね、識別から名前を引く表を持つ。
struct UserDevice {
    inner: Box<dyn Device>,
    device_id: u64,
    pipelines: BTreeMap<u64, &'static str>,
    passes: BTreeMap<u64, &'static str>,
}

impl UserDevice {
    fn new() -> Self {
        Self {
            inner: Box::new(StubDevice::new(request_of(Profile::ComputeOnly))),
            device_id: __backend_next_device_id().expect("device id"),
            pipelines: BTreeMap::new(),
            passes: BTreeMap::new(),
        }
    }

    fn create_pipeline(&mut self, id: u64, name: &'static str) -> PipelineHandle {
        self.pipelines.insert(id, name);
        PipelineHandle::__backend_new(id, self.device_id)
    }

    /// device の識別が自分のものと一致する handle だけを識別で引く。
    fn lookup_pipeline(&self, handle: &PipelineHandle) -> Option<&'static str> {
        if handle.__backend_device_id() != self.device_id {
            return None;
        }
        self.pipelines.get(&handle.__backend_id()).copied()
    }

    fn create_pass(&mut self, id: u64, name: &'static str) -> RenderEncoder {
        self.passes.insert(id, name);
        RenderEncoder::__backend_new(1, id, self.device_id)
    }

    fn lookup_pass(&self, encoder: &RenderEncoder) -> Option<&'static str> {
        if encoder.__backend_device_id() != self.device_id {
            return None;
        }
        self.passes.get(&encoder.__backend_id()).copied()
    }
}

impl Capabilities for UserDevice {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }
    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for UserDevice {
    fn errors(&self) -> &fandhe_silicon_core::error_scope::ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }
    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }
    fn generation(&self) -> u64 {
        self.inner.generation()
    }
    fn memory(&self) -> &dyn MemoryOps {
        self.inner.memory()
    }
    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }
    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }
}

// TASK-867 のポインタ。REND-37・REND-72。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn render_custom_ports_return_the_fixed_value_over_the_public_api() {
    for profile in [Profile::ComputeOnly, Profile::Graphics] {
        let device = request(profile);
        for (key, expected) in ROWS {
            let q = device.query_ex(key);
            println!(
                "query: profile={profile:?} feature={} level={:?} reason={:?} evidence={:?}",
                key.0, q.level, q.unsupported_reason, q.evidence
            );
            assert_eq!(q, expected, "{profile:?} {key:?}");
            assert_eq!(device.query(key), expected.level, "{profile:?} {key:?}");
        }
        assert_eq!(check_render_custom_ports(device.as_ref()), Ok(()));
        device.destroy();
    }
}

// TASK-867 のポインタ。REND-37。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_pipeline_handles_are_not_found_in_a_user_table_over_the_public_api() {
    let metal = request(Profile::Graphics);
    let handle = graphics(&*metal)
        .create_render_pipeline(
            msl("bare_vertex"),
            msl("flat_fragment"),
            &BindingLayout::new(vec![0]),
        )
        .expect("render pipeline");
    let mut user = UserDevice::new();
    assert_ne!(handle.__backend_device_id(), user.device_id);
    // 同じ識別の項目があっても、device の識別が違う handle は引けない。
    let own = user.create_pipeline(handle.__backend_id(), "own");
    assert_eq!(user.lookup_pipeline(&handle), None);
    assert_eq!(user.lookup_pipeline(&own), Some("own"));

    assert!(as_custom::<UserDevice>(&*metal).is_none());
    assert!(as_custom::<UserDevice>(__backend_unscoped(&*metal)).is_none());

    let boxed: Box<dyn Device> = Box::new(user);
    let back = as_custom::<UserDevice>(&*boxed).expect("user type");
    assert_eq!(back.lookup_pipeline(&own), Some("own"));
    assert_eq!(back.lookup_pipeline(&handle), None);
    assert!(as_custom::<StubDevice>(&*boxed).is_none());
    metal.destroy();
}

// TASK-867 のポインタ。REND-72。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_render_encoders_are_not_found_in_a_user_table_over_the_public_api() {
    let metal = request(Profile::Graphics);
    let ops = graphics(&*metal);
    let target = ops
        .create_offscreen_target(512, 512, PixelFormat::Rgba8Unorm)
        .expect("target");
    let encoder = ops.create_render_encoder(&target);
    assert!(encoder.__backend_rejected().is_none());
    let mut user = UserDevice::new();
    assert_ne!(encoder.__backend_device_id(), user.device_id);
    let own = user.create_pass(encoder.__backend_id(), "own");
    assert_eq!(user.lookup_pass(&encoder), None);
    assert_eq!(user.lookup_pass(&own), Some("own"));

    assert!(as_custom::<UserDevice>(&*metal).is_none());
    assert!(as_custom::<UserDevice>(__backend_unscoped(&*metal)).is_none());

    let boxed: Box<dyn Device> = Box::new(user);
    let back = as_custom::<UserDevice>(&*boxed).expect("user type");
    assert_eq!(back.lookup_pass(&own), Some("own"));
    assert_eq!(back.lookup_pass(&encoder), None);
    assert!(as_custom::<StubDevice>(&*boxed).is_none());
    metal.destroy();
}

// TASK-867 のポインタ。REND-37・REND-72。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn render_custom_port_queries_do_not_change_with_device_state_over_the_public_api() {
    let device = request(Profile::Graphics);
    let snapshot = |d: &dyn Device| -> Vec<_> {
        ROWS.iter()
            .map(|(key, _)| (d.query(*key), d.query_ex(*key)))
            .collect()
    };
    let before = snapshot(&*device);
    let generation = device.generation();

    let buffer = device
        .memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("allocate");
    let ops = graphics(&*device);
    let target = ops
        .create_offscreen_target(512, 512, PixelFormat::Rgba8Unorm)
        .expect("target");
    let _pipeline = ops
        .create_render_pipeline(
            msl("bare_vertex"),
            msl("flat_fragment"),
            &BindingLayout::new(vec![0]),
        )
        .expect("render pipeline");
    let encoder = ops.create_render_encoder(&target);
    assert!(encoder.__backend_rejected().is_none());

    assert_eq!(before, snapshot(&*device));
    assert_eq!(generation, device.generation());
    device.memory().free(buffer);
    device.destroy();
}
