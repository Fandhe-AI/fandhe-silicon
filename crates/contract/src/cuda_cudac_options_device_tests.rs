//! ヘッダを読む CUDA C を、include の探索先を渡した入力と渡さない入力で `create_pipeline` に渡す device の要る試験（TASK-526 のポインタ）。
//!
//! `cuda_coopmat_device_tests` の 2 つのソースを使う。探索先は環境変数で受ける。
//! 探索先を渡した `CudaCWithOptions` は作成でき、`CudaC` は `cuda-c` の種類で拒否される。
//! 試験はすべて `#[ignore]` 付き。エラーは固定の英語の文言で、パス・ログを含めない。

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, CudaCOptions, PipelineInput};

use crate::backend_cuda::CudaDeviceProvider;
use crate::cuda_coopmat_device_tests::{
    CHUNKED_ENTRY, CHUNKED_SOURCE, DIRECT_ENTRY, DIRECT_SOURCE, INCLUDE_DIR_ENV, check_include_dir,
    include_dir_from_value,
};

/// 試験に使う (入口名, ソース) の組。
const KERNELS: [(&str, &str); 2] = [
    (DIRECT_ENTRY, DIRECT_SOURCE),
    (CHUNKED_ENTRY, CHUNKED_SOURCE),
];

/// 1 本の試験の上限。
const LIMIT: Duration = Duration::from_secs(120);

/// `body` を別のスレッドで流し、`limit` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(limit) {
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
            panic!("the test body did not end within {limit:?}")
        }
    }
}

/// 失敗を写した固定の種類の文字列。理由の文は NVRTC のログを運びうるので出さない。
fn error_kind(error: &ContractError) -> &'static str {
    match error {
        ContractError::ArtifactRejected { kind, .. } => match *kind {
            "cuda-c" => "artifact-rejected:cuda-c",
            "function" => "artifact-rejected:function",
            "module" => "artifact-rejected:module",
            _ => "artifact-rejected:other",
        },
        ContractError::Unsupported { .. } => "unsupported",
        ContractError::InvalidArgument(_) => "invalid-argument",
        ContractError::BackendFailure { .. } => "backend-failure",
        ContractError::DeviceUnavailable(_) => "device-unavailable",
        _ => "other",
    }
}

/// CUDA の device を 1 つ作る（ComputeOnly・ProductIndependent）。
fn open_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("device request failed: kind={}", error_kind(&e)),
    }
}

/// 2 つのカーネルの仮引数 `(a, b, c, m, k, n)` の配置。
fn layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1, 2, 3, 4, 5])
}

// 探索先を渡した入力は、ヘッダを読むソースからパイプラインを作れる。
#[test]
#[ignore = "requires a CUDA device"]
fn header_kernels_create_pipelines_with_the_include_dir_option() {
    within(LIMIT, || {
        let dir = match include_dir_from_value(std::env::var_os(INCLUDE_DIR_ENV).as_deref()) {
            Ok(dir) => dir,
            Err(e) => panic!("include dir: {e}"),
        };
        if let Err(e) = check_include_dir(&dir) {
            panic!("include dir: {e}");
        }
        let paths = [dir.as_str()];
        let device = open_device();
        let Some(compute) = device.compute() else {
            panic!("the device has no compute port");
        };
        for (entry, source) in KERNELS {
            let input = PipelineInput::CudaCWithOptions {
                source,
                entry_point: entry,
                options: CudaCOptions::new().with_include_paths(&paths),
            };
            if let Err(e) = compute.create_pipeline(input, &layout()) {
                panic!(
                    "create_pipeline failed: entry={entry} kind={}",
                    error_kind(&e)
                );
            }
        }
    });
}

// 探索先を渡さない `CudaC` はヘッダを解決できず、`cuda-c` の種類で拒否される。
#[test]
#[ignore = "requires a CUDA device"]
fn header_kernels_without_the_include_dir_are_rejected_as_cuda_c() {
    within(LIMIT, || {
        let device = open_device();
        let Some(compute) = device.compute() else {
            panic!("the device has no compute port");
        };
        for (entry, source) in KERNELS {
            let input = PipelineInput::CudaC {
                source,
                entry_point: entry,
            };
            match compute.create_pipeline(input, &layout()) {
                Err(ContractError::ArtifactRejected { kind: "cuda-c", .. }) => {}
                Ok(_) => panic!("create_pipeline succeeded: entry={entry}"),
                Err(e) => panic!(
                    "create_pipeline failed with an unexpected kind: entry={entry} kind={}",
                    error_kind(&e)
                ),
            }
        }
    });
}
