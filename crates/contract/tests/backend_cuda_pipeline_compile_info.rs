//! CUDA の背後実装のコンパイル結果の情報・occupancy の操作・5 つの鍵の値を公開の口から確かめる
//! （TASK-1690）。
//!
//! 3 本は device に触るので `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! 本体は別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! device に触らない試験は `src/backend_cuda.rs` にある。説明は `docs/pipeline-compile-info.md`。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::pipeline_compile_info::{
    CompileStatisticValue, PIPELINE_COMPILE_INFO, PIPELINE_COMPILE_INFO_KEYS,
    PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD, PIPELINE_COMPILE_INFO_REPRESENTATIONS,
    PIPELINE_COMPILE_INFO_STATISTICS, PIPELINE_OCCUPANCY,
};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// 共有メモリの配列（4 バイト × 64 = 256 バイト）を書いて読むカーネル。
const KERNEL: &str = "extern \"C\" __global__ void k(float* out) { \
    __shared__ float values[64]; \
    values[threadIdx.x % 64] = (float)threadIdx.x; \
    __syncthreads(); \
    out[threadIdx.x] = values[(threadIdx.x + 1) % 64]; }";

/// 取れる項目の値（`S2`・理由なし・`RuntimeApi`）。
const AVAILABLE: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::RuntimeApi),
};

/// 取れない項目の値（`Unsupported`・`NoApi`・根拠なし）。
const NO_API: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NoApi),
    evidence: None,
};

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

/// `KERNEL` からパイプラインを作る。
fn make_pipeline(device: &dyn Device) -> PipelineHandle {
    device
        .compute()
        .expect("compute ops")
        .create_pipeline(
            PipelineInput::CudaC {
                source: KERNEL,
                entry_point: "k",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("create_pipeline")
}

// ART-144
#[test]
#[ignore = "requires a CUDA device"]
fn compile_info_has_one_executable_named_after_the_entry_point() {
    within(|| {
        let device = new_device();
        let ops = device.compute().expect("compute ops");
        let p = make_pipeline(device.as_ref());
        let info = ops.pipeline_compile_info(&p).expect("info");
        assert_eq!(info.executables.len(), 1);
        let exe = &info.executables[0];
        assert_eq!(exe.name, "k");
        assert_eq!(exe.description, "");
        assert!(exe.registers_per_thread.is_some());
        assert_eq!(exe.representations, None);

        // 別の device で作った handle は `DeviceMismatch`。
        let other = new_device();
        let foreign = make_pipeline(other.as_ref());
        assert_eq!(
            ops.pipeline_compile_info(&foreign),
            Err(ContractError::DeviceMismatch)
        );
        // 同じ device の識別子で、表に無い番号は `InvalidArgument`。
        let missing = PipelineHandle::__backend_new(u64::MAX, p.__backend_device_id());
        assert!(matches!(
            ops.pipeline_compile_info(&missing),
            Err(ContractError::InvalidArgument(_))
        ));
    });
}

// ART-144
#[test]
#[ignore = "requires a CUDA device"]
fn compile_info_statistics_are_the_five_values() {
    within(|| {
        let device = new_device();
        let p = make_pipeline(device.as_ref());
        let info = device
            .compute()
            .expect("compute ops")
            .pipeline_compile_info(&p)
            .expect("info");
        let stats = info.executables[0].statistics.as_ref().expect("statistics");
        let names: Vec<&str> = stats.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "shared_size_bytes",
                "const_size_bytes",
                "local_size_bytes",
                "ptx_version",
                "binary_version",
            ]
        );
        assert!(stats.iter().all(|s| s.description.is_empty()));
        let values: Vec<i64> = stats
            .iter()
            .map(|s| match s.value {
                CompileStatisticValue::I64(v) => v,
                _ => panic!("{} is not I64", s.name),
            })
            .collect();
        assert!(values[0] >= 256, "{values:?}");
        assert!(values[3] > 0, "{values:?}");
        assert!(values[4] > 0, "{values:?}");
    });
}

// ART-144
#[test]
#[ignore = "requires a CUDA device"]
fn occupancy_checks_the_inputs_and_returns_a_count() {
    within(|| {
        let device = new_device();
        let ops = device.compute().expect("compute ops");
        let p = make_pipeline(device.as_ref());
        let blocks = ops.pipeline_occupancy(&p, 64, 0).expect("occupancy");
        assert!(blocks >= 1, "{blocks}");
        for threads in [0, i32::MAX as u32 + 1] {
            assert!(
                matches!(
                    ops.pipeline_occupancy(&p, threads, 0),
                    Err(ContractError::InvalidArgument(_))
                ),
                "{threads}"
            );
        }
        let other = new_device();
        let foreign = make_pipeline(other.as_ref());
        assert_eq!(
            ops.pipeline_occupancy(&foreign, 64, 0),
            Err(ContractError::DeviceMismatch)
        );

        let expected = [
            (PIPELINE_COMPILE_INFO, AVAILABLE),
            (PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD, AVAILABLE),
            (PIPELINE_COMPILE_INFO_STATISTICS, AVAILABLE),
            (PIPELINE_COMPILE_INFO_REPRESENTATIONS, NO_API),
            (PIPELINE_OCCUPANCY, AVAILABLE),
        ];
        assert_eq!(expected.len(), PIPELINE_COMPILE_INFO_KEYS.len());
        for (key, value) in expected {
            assert_eq!(device.query_ex(key), value, "{key:?}");
            assert_eq!(device.query(key), value.level, "{key:?}");
        }

        #[cfg(feature = "fault-injection")]
        {
            use fandhe_silicon_core::error::DeviceLostReason;
            use fandhe_silicon_core::fault::{HookFault, inject};
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            assert!(matches!(
                ops.pipeline_compile_info(&p),
                Err(ContractError::DeviceLost { .. })
            ));
            assert!(matches!(
                ops.pipeline_occupancy(&p, 64, 0),
                Err(ContractError::DeviceLost { .. })
            ));
        }
    });
}
