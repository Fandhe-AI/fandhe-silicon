//! Metal の device から取るパイプラインのコンパイル結果の情報・occupancy の操作・5 つの鍵の値の確認（TASK-1688 のポインタ）。
//!
//! device に触らない試験は `src/backend_metal.rs` の module `pipeline_compile_info_capability_tests` にある。
//! ここの 3 本は device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! いずれも本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。説明は `docs/pipeline-compile-info.md`。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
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
const LIMIT: Duration = Duration::from_secs(30);

/// threadgroup 配列（4 バイト × 64 = 256 バイト）を書いて読む compute の MSL。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void fill(device float* out [[buffer(0)]],\n\
        uint tid [[thread_position_in_threadgroup]]) {\n\
        threadgroup float shared_values[64];\n\
        shared_values[tid % 64] = float(tid);\n\
        threadgroup_barrier(mem_flags::mem_threadgroup);\n\
        out[tid] = shared_values[(tid + 1) % 64];\n\
    }\n";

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
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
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
            PipelineInput::Msl {
                source: KERNEL,
                entry_point: "fill",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("create_pipeline")
}

// ART-144
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn compile_info_has_one_executable_named_after_the_entry_point() {
    within(|| {
        let device = new_device();
        let ops = device.compute().expect("compute ops");
        let p = make_pipeline(device.as_ref());
        let info = ops.pipeline_compile_info(&p).expect("info");
        assert_eq!(info.executables.len(), 1);
        let exe = &info.executables[0];
        assert_eq!(exe.name, "fill");
        assert_eq!(exe.description, "");
        assert_eq!(exe.registers_per_thread, None);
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
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn compile_info_statistics_are_the_two_static_values() {
    within(|| {
        let device = new_device();
        let p = make_pipeline(device.as_ref());
        let info = device
            .compute()
            .expect("compute ops")
            .pipeline_compile_info(&p)
            .expect("info");
        let stats = info.executables[0].statistics.as_ref().expect("statistics");
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].name, "static_threadgroup_memory_length");
        assert_eq!(stats[1].name, "thread_execution_width");
        assert_eq!(stats[0].description, "");
        assert_eq!(stats[1].description, "");
        let CompileStatisticValue::U64(memory) = stats[0].value else {
            panic!("static_threadgroup_memory_length is not U64");
        };
        let CompileStatisticValue::U64(width) = stats[1].value else {
            panic!("thread_execution_width is not U64");
        };
        assert!(memory >= 256, "{memory}");
        assert!(width > 0, "{width}");
    });
}

// ART-144
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn occupancy_is_unsupported_and_queries_match_the_fields() {
    within(|| {
        let device = new_device();
        let ops = device.compute().expect("compute ops");
        let p = make_pipeline(device.as_ref());
        let unsupported = ContractError::Unsupported {
            op: "pipeline_occupancy",
            backend: BackendKind::Metal,
        };
        assert_eq!(ops.pipeline_occupancy(&p, 64, 0), Err(unsupported));

        let expected = [
            (PIPELINE_COMPILE_INFO, AVAILABLE),
            (PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD, NO_API),
            (PIPELINE_COMPILE_INFO_STATISTICS, AVAILABLE),
            (PIPELINE_COMPILE_INFO_REPRESENTATIONS, NO_API),
            (PIPELINE_OCCUPANCY, NO_API),
        ];
        assert_eq!(expected.len(), PIPELINE_COMPILE_INFO_KEYS.len());
        for (key, value) in expected {
            assert_eq!(device.query_ex(key), value, "{key:?}");
            assert_eq!(device.query(key), value.level, "{key:?}");
        }

        // 取れる項目の欄は `Some`、取れない項目の欄は `None`。
        let exe = &ops.pipeline_compile_info(&p).expect("info").executables[0];
        assert!(exe.statistics.is_some());
        assert!(exe.registers_per_thread.is_none());
        assert!(exe.representations.is_none());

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
