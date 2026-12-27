//! Metal の背後実装の device に故障の差し込みのデコレータを被せ、能力不足の模擬が返す値と、
//! ほかの失敗との区別を公開の `Device` から照らす試験（TASK-176 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。macOS 以外では 0 件になる。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::{MetalDefaultDeviceNoneProvider, MetalDeviceProvider};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::{Requirement, merge_requirements, satisfies};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{
    CompletionStateEx, ContractError, DeviceLostReason, FailureClass, UnsupportedReason,
};
use fandhe_silicon_core::execution::{BindingLayout, DType, OperandSpec, PipelineInput};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
use fandhe_silicon_core::fault::{HookFault, inject};
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_SHADER_FLOAT32_ATOMIC,
};
use fandhe_silicon_core::feature_key::{FEATURE_QUERY_KEYS, FEATURE_VULKAN_EXTERNAL_MEMORY_FD};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::graphics::DepthFormat;
use fandhe_silicon_core::memory::BufferUsage;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// `src` から `dst` へ 1 語ずつ写す MSL。
const COPY_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void copy_u32(device const uint* src [[buffer(0)]],\n\
                            device uint* dst [[buffer(1)]],\n\
                            uint gid [[thread_position_in_grid]]) {\n\
        dst[gid] = src[gid];\n\
    }\n";

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(compute_only()) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

/// 公開の `Device` を借り、能力の問合せをそのまま渡す。デコレータの内側に置く。
struct Real<'a>(&'a dyn Device);

impl Capabilities for Real<'_> {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.0.limits()
    }

    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        self.0.query_ex(feature)
    }
}

/// 公開の `Device` の `compute()` から `COPY_KERNEL` のパイプラインを作り、`PipelineHandle` を外して返す。
fn create_copy(device: &dyn Device) -> Result<(), ContractError> {
    device
        .compute()
        .expect("a Metal device must expose compute()")
        .create_pipeline(
            PipelineInput::Msl {
                source: COPY_KERNEL,
                entry_point: "copy_u32",
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .map(|_| ())
}

/// `FEATURE_SHADER_FLOAT32_ATOMIC` を `S2` で要る筋書き。
fn atomic_shortage() -> FaultScript {
    FaultScript::CapabilityInsufficient {
        feature: FEATURE_SHADER_FLOAT32_ATOMIC,
        required: CapabilityLevel::S2,
    }
}

/// `atomic_shortage` の筋書きの下で `create_pipeline_with` が返す値。
fn atomic_shortage_error() -> ContractError {
    ContractError::CapabilityInsufficient {
        feature: FEATURE_SHADER_FLOAT32_ATOMIC,
        required: CapabilityLevel::S2,
        actual: CapabilityLevel::Unsupported,
    }
}

// DEV-215
/// device の機能の問合せを `Unsupported` に差し替えると、その機能の問合せは `Unsupported` になり、
/// mesh shader の機能の `query_ex` は device の値のまま。
/// パイプラインの生成は内側を呼ばずに機能・要る段階・実際の段階を載せた `CapabilityInsufficient` を返す。
/// 差し込みの無い筋書きでは、同じ device の同じ生成が通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_simulated_shortage_names_the_feature_and_both_levels_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        // 実機の元の値は固定しない（Apple の family が低い device では `S2` でない）。差し替えの前後で同じ値に戻ることだけを照らす。
        let original = device.query(FEATURE_SHADER_FLOAT32_ATOMIC);
        let mesh = device.query_ex(FEATURE_EXPERIMENTAL_MESH_SHADER);

        let pass = FaultInjecting::new(Real(device), FaultScript::PassThrough);
        assert_eq!(pass.create_pipeline_with(|d| create_copy(d.0)), Ok(()));

        let shortage = FaultInjecting::new(Real(device), atomic_shortage());
        assert_eq!(
            shortage.query(FEATURE_SHADER_FLOAT32_ATOMIC),
            CapabilityLevel::Unsupported
        );
        assert_eq!(
            shortage.query_ex(FEATURE_SHADER_FLOAT32_ATOMIC),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            }
        );
        assert_eq!(shortage.query_ex(FEATURE_EXPERIMENTAL_MESH_SHADER), mesh);
        assert_eq!(device.query(FEATURE_SHADER_FLOAT32_ATOMIC), original);

        let mut inner_calls = 0;
        let created = shortage.create_pipeline_with(|d| {
            inner_calls += 1;
            create_copy(d.0)
        });
        assert_eq!(created, Err(atomic_shortage_error()));
        assert_eq!(inner_calls, 0);
        assert_eq!(
            atomic_shortage_error().failure_class(),
            FailureClass::Capability
        );

        assert_eq!(pass.create_pipeline_with(|d| create_copy(d.0)), Ok(()));
    });
}

// DEV-215
/// 同じ device の上の能力不足の模擬・実行時エラー・完了不明・ロストの値と、初期化の失敗の差し込みの値が、
/// 戻り値の値と種類だけで互いに区別できる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_simulated_shortage_is_distinct_from_the_other_failures_over_the_metal_device() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let queue = device.queue();

        let capability = FaultInjecting::new(Real(device), atomic_shortage())
            .create_pipeline_with(|d| create_copy(d.0));
        assert_eq!(capability, Err(atomic_shortage_error()));

        let initialization = match MetalDefaultDeviceNoneProvider::request(compute_only()) {
            Ok(_) => panic!("the injected request must fail"),
            Err(e) => e,
        };
        assert_eq!(initialization.failure_class(), FailureClass::Initialization);

        let token = match queue.submit(queue.create_encoder(), &[]) {
            Ok(t) => t,
            Err(e) => panic!("submit failed: {e:?}"),
        };
        let runtime = FaultInjecting::new(
            queue,
            FaultScript::RuntimeError {
                backend: BackendKind::Metal,
                detail: "injected".into(),
            },
        )
        .poll_ex_with(|q| q.poll_ex(token));
        assert_eq!(runtime, CompletionStateEx::RuntimeError);
        let unknown = FaultInjecting::new(queue, FaultScript::CompletionUnknown)
            .poll_ex_with(|q| q.poll_ex(token));
        assert_eq!(unknown, CompletionStateEx::Unknown);

        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = device
            .memory()
            .allocate(16, BufferUsage::STORAGE)
            .map(|_| ());
        assert_eq!(
            lost,
            Err(ContractError::DeviceLost {
                generation: device.generation()
            })
        );
        assert_eq!(queue.poll_ex(token), CompletionStateEx::Lost);

        let capability = atomic_shortage_error();
        let lost = ContractError::DeviceLost {
            generation: device.generation(),
        };
        for other in [&initialization, &lost] {
            assert_ne!(&capability, other);
        }
        assert_ne!(initialization, lost);

        let classes = [
            capability.failure_class(),
            initialization.failure_class(),
            lost.failure_class(),
            runtime
                .failure_class()
                .expect("a runtime error has a class"),
            unknown
                .failure_class()
                .expect("an unknown completion has a class"),
        ];
        assert_eq!(
            classes,
            [
                FailureClass::Capability,
                FailureClass::Initialization,
                FailureClass::DeviceLost,
                FailureClass::Runtime,
                FailureClass::CompletionUnknown,
            ]
        );
        for (i, a) in classes.iter().enumerate() {
            for b in &classes[i + 1..] {
                assert_ne!(a, b);
            }
        }
    });
}

/// Metal では常に `Unsupported` の機能を `S1` で要る宣言。
fn fd_requirement() -> Requirement {
    Requirement {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        required: CapabilityLevel::S1,
    }
}

/// `fd_requirement` を宣言したときの不足の値。
fn fd_shortage_error() -> ContractError {
    ContractError::CapabilityInsufficient {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        required: CapabilityLevel::S1,
        actual: CapabilityLevel::Unsupported,
    }
}

/// `COPY_KERNEL` のパイプラインを、公開の `compute()` から宣言つきで作る。
fn create_copy_requiring(
    device: &dyn Device,
    requirements: &[Requirement],
) -> Result<fandhe_silicon_core::execution::PipelineHandle, ContractError> {
    device
        .compute()
        .expect("a Metal device must expose compute()")
        .create_pipeline_with_requirements(
            PipelineInput::Msl {
                source: COPY_KERNEL,
                entry_point: "copy_u32",
            },
            &BindingLayout::new(vec![0, 1]),
            requirements,
        )
}

// DEV-215
/// 公開の `compute()` の `create_pipeline_with_requirements` は、device が持たない機能の宣言を
/// 機能・要る段階・実際の段階つきの `CapabilityInsufficient` で返す。空の宣言の同じ入力は通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_real_shortage_is_reported_through_the_compute_port() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        assert!(create_copy_requiring(device, &[]).is_ok());
        let shortage = create_copy_requiring(device, &[fd_requirement()])
            .map(|_| ())
            .expect_err("the feature is unsupported on Metal");
        assert_eq!(shortage, fd_shortage_error());
        assert_eq!(shortage.failure_class(), FailureClass::Capability);
    });
}

// DEV-215
/// 公開の `compute()` の `create_pipeline_checked_with_requirements` は、件数と次元数の合う引数の宣言なら、
/// 不足の宣言を同じ `CapabilityInsufficient` で返し、空の宣言の同じ入力は通る。2 回とも同じ。
/// 件数の合わない引数の宣言は、不足の宣言があっても `C1:` の `InvalidArgument` で返す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_real_shortage_is_reported_through_the_checked_compute_port() {
    within(|| {
        let device = new_device();
        let compute = device
            .compute()
            .expect("a Metal device must expose compute()");
        let layout = BindingLayout::new(vec![0, 1]);
        let operands = [0, 1].map(|slot| OperandSpec {
            slot,
            dtype: DType::U32,
            shape: &[4],
            stride: &[1],
            alignment: 4,
        });
        let create = |declared: &[OperandSpec<'_>], requirements: &[Requirement]| {
            compute
                .create_pipeline_checked_with_requirements(
                    PipelineInput::Msl {
                        source: COPY_KERNEL,
                        entry_point: "copy_u32",
                    },
                    &layout,
                    declared,
                    requirements,
                )
                .map(|_| ())
        };
        for _ in 0..2 {
            assert_eq!(
                create(&operands, &[fd_requirement()]),
                Err(fd_shortage_error())
            );
            assert_eq!(create(&operands, &[]), Ok(()));
            let count = create(&operands[..1], &[fd_requirement()]);
            assert!(
                matches!(&count, Err(ContractError::InvalidArgument(m)) if m.starts_with("C1:")),
                "{count:?}"
            );
        }
    });
}

// DEV-215
/// device が `S1` 以上を返す機能を `S1` で要る宣言は通り、返った handle がまとめた要求を持つ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_satisfied_requirement_passes_through_the_compute_port() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();
        let feature = FEATURE_QUERY_KEYS
            .iter()
            .copied()
            .find(|f| satisfies(device.query(*f), CapabilityLevel::S1))
            .expect("the device supports at least one feature");
        let declared = [Requirement {
            feature,
            required: CapabilityLevel::S1,
        }];
        let pipeline = create_copy_requiring(device, &declared).expect("the requirement is met");
        let merged = merge_requirements(&[], &declared).expect("valid declaration");
        assert!(!merged.is_empty());
        assert_eq!(pipeline.__backend_requirements(), merged.as_slice());
    });
}

// DEV-215
/// 実の不足と模擬の不足は同じ種類で値が違い、初期化の失敗・ロストとは値も種類も違う。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_real_shortage_differs_from_the_simulated_one_and_the_loss() {
    within(|| {
        let device = new_device();
        let device = device.as_ref();

        let real = create_copy_requiring(device, &[fd_requirement()])
            .map(|_| ())
            .expect_err("the feature is unsupported on Metal");
        assert_eq!(real, fd_shortage_error());
        let simulated = FaultInjecting::new(Real(device), atomic_shortage())
            .create_pipeline_with(|d| create_copy(d.0))
            .expect_err("the simulated shortage must fail");
        assert_eq!(simulated, atomic_shortage_error());
        let initialization = match MetalDefaultDeviceNoneProvider::request(compute_only()) {
            Ok(_) => panic!("the injected request must fail"),
            Err(e) => e,
        };
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = device
            .memory()
            .allocate(16, BufferUsage::STORAGE)
            .map(|_| ())
            .expect_err("the device is lost");
        assert_eq!(
            lost,
            ContractError::DeviceLost {
                generation: device.generation()
            }
        );

        assert_ne!(real, simulated);
        assert_eq!(real.failure_class(), simulated.failure_class());
        assert_eq!(real.failure_class(), FailureClass::Capability);
        for other in [&initialization, &lost] {
            assert_ne!(&real, other);
            assert_ne!(&simulated, other);
            assert_ne!(real.failure_class(), other.failure_class());
        }
        assert_ne!(initialization.failure_class(), lost.failure_class());
    });
}

/// 頂点関数 1 つとフラグメント関数 1 つの MSL。slot 0 が頂点の並び、slot 1 が倍率。
#[cfg(feature = "graphics")]
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

/// `Graphics` の device を作る。
#[cfg(feature = "graphics")]
fn new_graphics_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

// DEV-215
/// 公開の `graphics()` の 2 つの宣言つきの生成が、同じ実の不足を返す。空の宣言の同じ入力は通る。
#[cfg(feature = "graphics")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_real_shortage_is_reported_through_the_graphics_ports() {
    within(|| {
        let device = new_graphics_device();
        let graphics = device.graphics().expect("graphics ops");
        let msl = |entry_point| PipelineInput::Msl {
            source: SHADERS,
            entry_point,
        };
        let layout = BindingLayout::new(vec![0, 1]);
        let depth = DepthFormat::Depth32Float;

        assert!(
            graphics
                .create_render_pipeline_with_requirements(
                    msl("first_vertex"),
                    msl("flat_fragment"),
                    &layout,
                    &[]
                )
                .is_ok()
        );
        assert!(
            graphics
                .create_render_pipeline_with_depth_and_requirements(
                    msl("first_vertex"),
                    msl("flat_fragment"),
                    &layout,
                    depth,
                    &[]
                )
                .is_ok()
        );
        let plain = graphics
            .create_render_pipeline_with_requirements(
                msl("first_vertex"),
                msl("flat_fragment"),
                &layout,
                &[fd_requirement()],
            )
            .map(|_| ());
        assert_eq!(plain, Err(fd_shortage_error()));
        let with_depth = graphics
            .create_render_pipeline_with_depth_and_requirements(
                msl("first_vertex"),
                msl("flat_fragment"),
                &layout,
                depth,
                &[fd_requirement()],
            )
            .map(|_| ());
        assert_eq!(with_depth, Err(fd_shortage_error()));
    });
}
