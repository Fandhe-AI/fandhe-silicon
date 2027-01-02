//! compute のパイプラインから `BindingLayout` を取り出す口を、Metal の device で確かめる試験（TASK-778）。
//!
//! 背後実装に依らない分は `binding_layout_cases` の本体を呼び、ここには Metal に固有の分だけを置く。
//! どの試験も Metal の device に触るので ignore を付け、device のある Mac でだけ流す。
//! パイプラインを作るだけで、GPU に仕事を積まない。

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};

use crate::backend_metal::MetalDeviceProvider;
use crate::binding_layout_cases::check_binding_layout;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// slot 0 に書くだけの MSL。入口は `k`。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗にする。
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

fn open(profile: Profile) -> Box<dyn Device> {
    MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("Metal device")
}

fn compute(device: &dyn Device) -> &dyn ComputeOps {
    device.compute().expect("compute")
}

fn kernel() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: KERNEL,
        entry_point: "k",
    }
}

fn create(device: &dyn Device, layout: &BindingLayout) -> Result<PipelineHandle, ContractError> {
    compute(device).create_pipeline(kernel(), layout)
}

#[test]
#[ignore = "requires a Metal device"]
fn the_metal_device_passes_the_shared_checks() {
    within(|| {
        let (a, b) = (open(Profile::ComputeOnly), open(Profile::ComputeOnly));
        check_binding_layout(a.as_ref(), b.as_ref(), &create);
    });
}

#[cfg(feature = "graphics")]
#[test]
#[ignore = "requires a Metal device"]
fn a_render_pipeline_is_not_in_the_compute_table() {
    use fandhe_silicon_core::graphics::GraphicsOps;

    use crate::binding_layout_cases::assert_invalid;

    const SHADERS: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]]) {\n\
            return points[id];\n\
        }\n\
        fragment float4 flat_fragment() { return float4(1.0); }\n";

    within(|| {
        let device = open(Profile::Graphics);
        let graphics: &dyn GraphicsOps = device.graphics().expect("graphics");
        let shader = |entry_point| PipelineInput::Msl {
            source: SHADERS,
            entry_point,
        };
        let made = create(device.as_ref(), &BindingLayout::new(vec![0])).expect("compute");
        let render = graphics
            .create_render_pipeline(
                shader("first_vertex"),
                shader("flat_fragment"),
                &BindingLayout::new(vec![0]),
            )
            .expect("render pipeline");
        assert_ne!(made.__backend_id(), render.__backend_id());
        assert_invalid(
            compute(device.as_ref()).pipeline_binding_layout(&render),
            "unknown pipeline",
        );
    });
}

/// archive を読む 2 つの入口と metallib を読む入口の、3 つで作ったパイプラインを照らす。
#[cfg(all(feature = "artifact-inspection", feature = "native-blocking-wait"))]
#[test]
#[ignore = "requires a Metal device and the Metal toolchain"]
fn pipelines_made_without_a_caller_layout_are_rejected() {
    use std::process::Command;

    use fandhe_silicon_core::execution::{DType, MslMathMode, OperandSpec};

    use crate::binding_layout_cases::assert_invalid;
    use crate::metal_broken_artifact_device_tests::{
        METAL_COMPILE_ARGS, METALLIB_LINK_ARGS, ScratchDir,
    };

    within(|| {
        let device = open(Profile::ComputeOnly);
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let scratch = ScratchDir::new("binding-layout").expect("scratch dir");
        let archive = scratch.path().join("k.binarchive");
        let source = scratch.path().join("k.metal");
        let air = scratch.path().join("k.air");
        let metallib = scratch.path().join("k.metallib");

        std::fs::write(&source, KERNEL).expect("write the source");
        let xcrun = |args: &[&str], out: &std::path::Path, input: &std::path::Path| {
            let status = Command::new("/usr/bin/xcrun")
                .args(args)
                .arg(out)
                .arg(input)
                .status()
                .expect("run xcrun");
            assert!(status.success(), "xcrun failed: {status}");
        };
        xcrun(&METAL_COMPILE_ARGS, &air, &source);
        xcrun(&METALLIB_LINK_ARGS, &metallib, &air);
        hooks
            .compile_and_write_binary_archive(KERNEL, "k", MslMathMode::Safe, &archive)
            .expect("write the archive");

        let declared = [OperandSpec {
            slot: 0,
            dtype: DType::F32,
            shape: &[4],
            stride: &[1],
            alignment: 4,
        }];
        let made = [
            hooks.create_pipeline_from_archive_path(
                KERNEL,
                "k",
                MslMathMode::Safe,
                &archive,
                false,
            ),
            hooks.create_pipeline_checked_from_archive_path(
                KERNEL,
                "k",
                MslMathMode::Safe,
                &archive,
                false,
                &declared,
            ),
            hooks.create_pipeline_checked_from_metallib(&metallib, "k", &declared),
        ];
        for pipeline in made {
            assert_invalid(
                compute(device.as_ref())
                    .pipeline_binding_layout(&pipeline.expect("pipeline from an artifact")),
                "without a caller-provided binding layout",
            );
        }
        // 同じ device で配置を渡して作った分は、その後も返る。
        let layout = BindingLayout::new(vec![0]);
        let made = create(device.as_ref(), &layout).expect("pipeline");
        assert_eq!(
            compute(device.as_ref()).pipeline_binding_layout(&made),
            Ok(layout)
        );
    });
}

#[cfg(feature = "hot-reload")]
#[test]
#[ignore = "requires a Metal device"]
fn a_replaced_pipeline_keeps_the_layout_it_was_made_with() {
    const REPLACEMENT: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 2.0; }\n";

    within(|| {
        let device = open(Profile::ComputeOnly);
        let layout = BindingLayout::new(vec![2, 0]);
        let mut pipeline = create(device.as_ref(), &layout).expect("pipeline");
        compute(device.as_ref())
            .replace_pipeline(
                &mut pipeline,
                PipelineInput::Msl {
                    source: REPLACEMENT,
                    entry_point: "k",
                },
            )
            .expect("replace");
        assert_eq!(
            compute(device.as_ref()).pipeline_binding_layout(&pipeline),
            Ok(layout)
        );
    });
}

/// ロストの照らしは、別の device と表の照らしより先。この口が見るのは記録済みのロストだけなので、
/// 模擬のロストで記録させてから引く。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a Metal device"]
fn a_lost_device_answers_device_lost_before_the_other_refusals() {
    use fandhe_silicon_core::error::DeviceLostReason;

    within(|| {
        let (device, other) = (open(Profile::ComputeOnly), open(Profile::ComputeOnly));
        let layout = BindingLayout::new(vec![0]);
        let own = create(device.as_ref(), &layout).expect("pipeline");
        let foreign = create(other.as_ref(), &layout).expect("pipeline on the other device");
        let never_made = PipelineHandle::__backend_new(u64::MAX, own.__backend_device_id());
        device
            .fault_hooks()
            .expect("fault hooks")
            .simulate_device_lost(DeviceLostReason::Unknown)
            .expect("simulate loss");
        let generation = device.generation();
        for pipeline in [&own, &foreign, &never_made] {
            let answer = compute(device.as_ref()).pipeline_binding_layout(pipeline);
            assert!(
                matches!(answer, Err(ContractError::DeviceLost { generation: g }) if g == generation),
                "{answer:?}"
            );
        }
    });
}
