//! CUDA の背後実装の、最大のスレッド数の問合せと、総数を渡す dispatch の拒否と記録を公開の口から確かめる（TASK-2070）。
//!
//! どの試験も device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。本体は別のスレッドで流し、
//! 上限の時間を過ぎたら失敗とする。dispatch を走らせる試験は単体試験の側にある。説明は `docs/launch-check-dry-run.md`。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CUSTOM_PORT_AVAILABLE, CapabilityLevel, CapabilityQuery,
};
use fandhe_silicon_core::compute_extension::{
    COMPUTE_DERIVATIVES, SHADER_CLOCK_DEVICE, SHADER_CLOCK_SUBGROUP, SHARED_MEMORY_LAYOUT_EXPLICIT,
    SHARED_MEMORY_LAYOUT_VARIABLE_SIZE, SUBGROUP_SIZE_CONTROL, WORK_GRAPHS,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::limit_value::LimitValue;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::thread_dispatch_key::{
    DISPATCH_THREADS, DISPATCH_THREADS_NON_MULTIPLE, DISPATCH_THREADS_NON_MULTIPLE_WGSL,
    PIPELINE_MAX_THREADS,
};
use fandhe_silicon_core::value_key::LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// 走らせないカーネル。
const CUDA_C: &str = "extern \"C\" __global__ void k(unsigned int* data) { if (threadIdx.x == 0) { data[0] = 9u; } }";

/// `CUDA_C` に起動の上限の属性を付けたカーネル。
const BOUNDED_CUDA_C: &str = "extern \"C\" __global__ void __launch_bounds__(64) k(unsigned int* data) { if (threadIdx.x == 0) { data[0] = 9u; } }";

/// 1 グループが `[4, 2, 2]` の WGSL。
const WGSL: &str = "@group(0) @binding(0) var<storage, read_write> data: array<u32>;\n\
    @compute @workgroup_size(4, 2, 2) fn k() { data[0] = 9u; }";

const WGSL_INPUT: PipelineInput<'static> = PipelineInput::Wgsl {
    source: WGSL,
    entry_point: "k",
};

/// `WGSL` の 1 グループの大きさの倍数でない総数。1 軸ずつと全部の軸。
const REMAINDERS: [[u32; 3]; 4] = [[7, 4, 2], [8, 3, 2], [8, 4, 1], [7, 3, 1]];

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

/// `ComputeOnly` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn make_pipeline(device: &dyn Device, input: PipelineInput<'_>) -> PipelineHandle {
    device
        .compute()
        .expect("compute ops")
        .create_pipeline(input, &BindingLayout::new(vec![0]))
        .expect("create_pipeline")
}

fn cuda_c(source: &'static str) -> PipelineInput<'static> {
    PipelineInput::CudaC {
        source,
        entry_point: "k",
    }
}

/// 最大のスレッド数は、1 以上で device の上限以下の同じ値を返し、作っていない印は断る。
#[test]
#[ignore = "requires a CUDA device"]
fn the_thread_maximum_stays_within_the_device_limit() {
    within(|| {
        let device = new_device();
        let compute = device.compute().expect("compute ops");
        let pipeline = make_pipeline(device.as_ref(), cuda_c(CUDA_C));
        let max = compute.pipeline_max_threads(&pipeline).expect("maximum");
        let limit = device
            .query_value(LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP)
            .value();
        let Some(LimitValue::Integer(limit)) = limit else {
            panic!("{limit:?}");
        };
        assert!(max >= 1);
        assert!(u64::from(max) <= limit, "{max} > {limit}");
        assert_eq!(compute.pipeline_max_threads(&pipeline), Ok(max));

        let other = new_device();
        let foreign = make_pipeline(other.as_ref(), cuda_c(CUDA_C));
        assert_eq!(
            compute.pipeline_max_threads(&foreign),
            Err(ContractError::DeviceMismatch)
        );
        let unknown = PipelineHandle::__backend_new(u64::MAX, pipeline.__backend_device_id());
        assert!(matches!(
            compute.pipeline_max_threads(&unknown),
            Err(ContractError::InvalidArgument(_))
        ));

        // 属性を付けたカーネルの値も同じ範囲に収まる。属性の値との関係は照らさず、出すだけにする。
        let bounded = make_pipeline(device.as_ref(), cuda_c(BOUNDED_CUDA_C));
        let bounded_max = compute
            .pipeline_max_threads(&bounded)
            .expect("bounded maximum");
        println!("bounded pipeline maximum: {bounded_max}");
        assert!(bounded_max >= 1);
        assert!(u64::from(bounded_max) <= limit, "{bounded_max} > {limit}");
    });
}

/// CUDA C のカーネルの倍数でない総数と、CUDA C と WGSL のカーネルの 0 は断られ、記録先には何も積まれない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_remainder_or_a_zero_is_rejected_and_records_nothing() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = memory.allocate(4, usage).expect("allocate");
        let initial = 7_u32.to_ne_bytes();
        memory.upload(&buffer, 0, &initial).expect("upload");
        let pipelines = [
            (make_pipeline(device.as_ref(), cuda_c(CUDA_C)), true),
            (make_pipeline(device.as_ref(), WGSL_INPUT), false),
        ];
        let group = [4, 2, 2];
        let zeros = [
            ([0, 4, 2], group),
            ([8, 0, 2], group),
            ([8, 4, 0], group),
            ([8, 4, 2], [0, 2, 2]),
            ([8, 4, 2], [4, 0, 2]),
            ([8, 4, 2], [4, 2, 0]),
        ];
        let mut encoder = queue.create_encoder();
        for (pipeline, refuses_remainders) in &pipelines {
            let mut record = |grid, group| {
                queue.dispatch_threads_ex(
                    &mut encoder,
                    pipeline,
                    &[Binding::new(0, &buffer, 0)],
                    &[],
                    grid,
                    group,
                    &[],
                )
            };
            for grid in REMAINDERS.into_iter().filter(|_| *refuses_remainders) {
                assert_eq!(
                    record(grid, group),
                    Err(ContractError::Unsupported {
                        op: "dispatch_threads_ex",
                        backend: BackendKind::Cuda,
                    }),
                    "{grid:?} {group:?}"
                );
            }
            for (grid, group) in zeros {
                let got = record(grid, group);
                assert!(
                    matches!(got, Err(ContractError::InvalidArgument(_))),
                    "{grid:?} {group:?} {got:?}"
                );
            }
        }
        // 製品のビルドは dispatch の記録がある投入を断るので、成功は記録が無いことも示す。
        let token = queue.submit(encoder, &[]).expect("empty record submits");
        queue
            .wait_blocking(token, Some(Duration::from_secs(10)))
            .expect("wait_blocking");
        assert_eq!(
            memory.download_blocking(&buffer, 0, 4).expect("download"),
            initial
        );
    });
}

/// WGSL のカーネルでは倍数でない総数も記録される。単体試験のほかのビルドの投入は、ほかの dispatch と同じく断り、バッファは変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_remainder_is_recorded_for_wgsl_and_the_submission_is_refused() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let queue = device.queue();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = memory.allocate(4, usage).expect("allocate");
        let initial = 7_u32.to_ne_bytes();
        memory.upload(&buffer, 0, &initial).expect("upload");
        let pipeline = make_pipeline(device.as_ref(), WGSL_INPUT);
        for grid in REMAINDERS {
            let mut encoder = queue.create_encoder();
            let recorded = queue.dispatch_threads_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &buffer, 0)],
                &[],
                grid,
                [4, 2, 2],
                &[],
            );
            assert_eq!(recorded, Ok(()), "{grid:?}");
            assert_eq!(
                queue.submit(encoder, &[]).map(drop),
                Err(ContractError::Unsupported {
                    op: "submit",
                    backend: BackendKind::Cuda,
                })
            );
        }
        assert_eq!(
            memory.download_blocking(&buffer, 0, 4).expect("download"),
            initial
        );
    });
}

/// CUDA に行の無い拡張の鍵は非対応を返し、総数の dispatch の 4 つの鍵は今の提供の状態を返す。
#[test]
#[ignore = "requires a CUDA device"]
fn the_compute_extension_keys_answer_on_a_device() {
    within(|| {
        let device = new_device();
        let unknown = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::UnknownFeature),
            evidence: None,
        };
        for key in [
            SUBGROUP_SIZE_CONTROL,
            SHARED_MEMORY_LAYOUT_EXPLICIT,
            SHARED_MEMORY_LAYOUT_VARIABLE_SIZE,
            COMPUTE_DERIVATIVES,
            SHADER_CLOCK_SUBGROUP,
            SHADER_CLOCK_DEVICE,
            WORK_GRAPHS,
        ] {
            assert_eq!(device.query_ex(key), unknown, "{key:?}");
            assert_eq!(device.query(key), CapabilityLevel::Unsupported, "{key:?}");
        }
        let not_supported = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        };
        for (key, expected) in [
            (DISPATCH_THREADS, CUSTOM_PORT_AVAILABLE),
            (PIPELINE_MAX_THREADS, CUSTOM_PORT_AVAILABLE),
            (DISPATCH_THREADS_NON_MULTIPLE, not_supported),
            (DISPATCH_THREADS_NON_MULTIPLE_WGSL, CUSTOM_PORT_AVAILABLE),
        ] {
            assert_eq!(device.query_ex(key), expected, "{key:?}");
        }
    });
}
