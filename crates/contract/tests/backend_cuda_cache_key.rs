//! CUDA の `pipeline_cache_key` の版の問合せの差し込みの試験（TASK-538 のポインタ）。
//!
//! driver の版の問合せの失敗の provider は検査の後に失敗を返すだけで、device には触らない。
//! NVRTC の版の問合せの結果を差し込む provider は、検査で弾かれる入力だけを渡す。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::{
    CudaDriverVersionFailsProvider, CudaNvrtcMissingProvider, CudaNvrtcVersionFailsProvider,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::{ContractError, FailureClass};

fn compute_only() -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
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
