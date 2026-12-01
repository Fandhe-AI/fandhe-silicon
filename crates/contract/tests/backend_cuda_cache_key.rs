//! CUDA の `pipeline_cache_key` の版の問合せの差し込みの試験（TASK-538 のポインタ）。
//!
//! driver の版の問合せの失敗の provider は検査の後に失敗を返すだけで、device には触らない。
//! NVRTC の版の問合せの結果を差し込む provider で device を作る 2 本は、`#[ignore]` を付ける。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::{
    CudaDriverVersionFailsProvider, CudaNvrtcMissingProvider, CudaNvrtcVersionFailsProvider,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use std::sync::mpsc;
use std::time::Duration;

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }
}

/// 各試験の上限。
const LIMIT: Duration = Duration::from_secs(30);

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

/// 各スレッドが何もしない `CudaC` の入力。
const NOOP_C: &str = "extern \"C\" __global__ void noop() {}";

/// `NOOP_C` を手で書き直した PTX（NVRTC を通さない）。
const NOOP_PTX: &str =
    ".version 7.0\n.target sm_52\n.address_size 64\n.visible .entry noop()\n{\n\tret;\n}\n";

fn cuda_c() -> PipelineInput<'static> {
    PipelineInput::CudaC {
        source: NOOP_C,
        entry_point: "noop",
    }
}

fn ptx() -> PipelineInput<'static> {
    PipelineInput::Ptx {
        source: NOOP_PTX,
        entry_point: "noop",
    }
}

// ART-40
/// driver の版の問合せの失敗は、関数の名前を載せた `DeviceUnavailable` で、初期化の失敗に分類される。
#[test]
fn driver_version_failure_is_an_initialization_failure() {
    let e = match CudaDriverVersionFailsProvider::request(compute_only()) {
        Ok(_) => panic!("expected an error"),
        Err(e) => e,
    };
    let ContractError::DeviceUnavailable(detail) = &e else {
        panic!("{e:?}");
    };
    assert!(detail.starts_with("cuDriverGetVersion: "), "{detail}");
    assert!(detail.contains("injected"), "{detail}");
    assert_eq!(e.failure_class(), FailureClass::Initialization);
}

/// 検査で弾かれる入力は、3 つの差し込みの provider のどれも、差し込みと device の作成の前に検査の失敗を返す。
#[test]
fn version_providers_check_the_request_first() {
    let r = CudaDriverVersionFailsProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        ..compute_only()
    });
    assert!(matches!(r, Err(ContractError::InvalidCombination { .. })));
    for request in [
        CudaNvrtcMissingProvider::request,
        CudaNvrtcVersionFailsProvider::request,
    ] {
        let r = request(DeviceRequest {
            backend: BackendKind::Metal,
            ..compute_only()
        });
        assert!(matches!(r, Err(ContractError::InvalidCombination { .. })));
    }
}

/// NVRTC の版を保持していない device を差し込みの provider で作り、`CudaC` のキーが `None`、`Ptx` のキーが `Some` で、
/// `CudaC` の `create_pipeline` が `expected` を返すことを確かめる。
fn check_without_nvrtc(device: Box<dyn Device>, expected: impl Fn(&ContractError) -> bool) {
    let compute = device.compute().expect("compute");
    assert_eq!(compute.pipeline_cache_key(&cuda_c(), false), None);
    assert!(compute.pipeline_cache_key(&ptx(), false).is_some());
    let layout = BindingLayout::new(vec![]);
    let e = compute
        .create_pipeline(cuda_c(), &layout)
        .expect_err("CudaC without NVRTC");
    assert!(expected(&e), "{e:?}");
}

// ART-40
/// NVRTC のライブラリが読めない状態の差し込み: `CudaC` のキーは `None`、生成は `Unsupported`、`Ptx` のキーは `Some`。
#[test]
#[ignore = "requires a CUDA device"]
fn nvrtc_missing_gives_no_cuda_c_key_and_unsupported() {
    within(|| {
        let d = match CudaNvrtcMissingProvider::request(compute_only()) {
            Ok(d) => d,
            Err(e) => panic!("CUDA device: {e:?}"),
        };
        check_without_nvrtc(d, |e| {
            matches!(
                e,
                ContractError::Unsupported {
                    op: "create_pipeline",
                    ..
                }
            )
        });
    });
}

// ART-40
/// NVRTC の版の問合せの失敗の差し込み: `CudaC` のキーは `None`、生成は `op` が `nvrtcVersion` の `BackendFailure`、
/// `Ptx` のキーは `Some`。
#[test]
#[ignore = "requires a CUDA device"]
fn nvrtc_version_failure_gives_no_cuda_c_key_and_backend_failure() {
    within(|| {
        let d = match CudaNvrtcVersionFailsProvider::request(compute_only()) {
            Ok(d) => d,
            Err(e) => panic!("CUDA device: {e:?}"),
        };
        check_without_nvrtc(d, |e| {
            matches!(
                e,
                ContractError::BackendFailure { op: "nvrtcVersion", detail, .. }
                    if detail == "NVRTC_ERROR_INTERNAL_ERROR"
            )
        });
    });
}
