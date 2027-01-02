//! CUDA のライブラリが要る試験（TASK-2882・TASK-2974）。ライブラリが無ければ失敗する。

use std::ffi::c_int;

use cudarc::cublas::sys::libraryPropertyType;
use fandhe_silicon_core::error::ContractError;

use super::library_call::{StatusText, cublasCreate_v2, cublasGetProperty, status_text};
use super::library_status::{CUBLAS_STATUS, check_cublas_status};

// TASK-2882
#[test]
#[ignore = "requires the cuBLAS library"]
fn status_names_match_the_library() {
    for (status, name) in CUBLAS_STATUS {
        assert_eq!(
            status_text(StatusText::Name, status).as_deref(),
            Some(name),
            "{status}"
        );
    }
}

// TASK-2882
#[test]
#[ignore = "requires the cuBLAS library"]
fn a_null_handle_pointer_is_an_invalid_value() {
    // SAFETY: 空のポインタは、書き込まれず引数の誤りとして値で返る。
    let status = unsafe { cublasCreate_v2(std::ptr::null_mut()) }.expect("cuBLAS is not loadable");
    let result = check_cublas_status("cublasCreate_v2", status, |status| {
        status_text(StatusText::Description, status)
    });
    match result {
        Err(ContractError::BackendFailure { detail, .. }) => {
            assert!(detail.contains("CUBLAS_STATUS_INVALID_VALUE"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

// TASK-2882
#[test]
#[ignore = "requires the cuBLAS library"]
fn the_loaded_version_is_printed() {
    let version = [
        libraryPropertyType::MAJOR_VERSION,
        libraryPropertyType::MINOR_VERSION,
        libraryPropertyType::PATCH_LEVEL,
    ]
    .map(|property| {
        let mut value: c_int = -1;
        // SAFETY: 書き込み先は、呼び出しの間生きている局所変数 1 つ。
        let status = unsafe { cublasGetProperty(property, &mut value) };
        assert_eq!(status, Some(0), "{property:?}");
        value
    });
    println!("cuBLAS {}.{}.{}", version[0], version[1], version[2]);
}

// TASK-2882
#[test]
#[ignore = "requires the cuBLAS library"]
fn every_declared_function_is_in_the_loaded_library() {
    for name in [
        "cublasCreate_v2",
        "cublasGetProperty",
        "cublasGetStatusName",
        "cublasGetStatusString",
    ] {
        assert!(super::library_call::has_cublas_function(name), "{name}");
    }
}

// TASK-2974
#[test]
#[ignore = "requires the CUDA driver library"]
fn every_declared_function_is_in_the_loaded_driver() {
    for name in [
        "cuArray3DCreate_v2",
        "cuArrayDestroy",
        "cuCtxGetCurrent",
        "cuEventCreate",
        "cuEventRecord",
        "cuEventSynchronize",
        "cuEventQuery",
        "cuEventDestroy_v2",
        "cuCtxSetCurrent",
        "cuDeviceGetAttribute",
        "cuDeviceGetName",
        "cuDeviceGetUuid",
        "cuDeviceTotalMem_v2",
        "cuDriverGetVersion",
        "cuEventElapsedTime",
        "cuFuncGetParamInfo",
        "cuGetErrorString",
        "cuInit",
        "cuLaunchHostFunc",
        "cuLaunchKernel",
        "cuLaunchKernelEx",
        "cuMemAdvise_v2",
        "cuMemHostGetDevicePointer_v2",
        "cuMemPrefetchAsync_v2",
    ] {
        assert!(super::library_call::has_driver_function(name), "{name}");
    }
}

// TASK-2974
#[test]
#[ignore = "requires the NVRTC library"]
fn every_declared_function_is_in_the_loaded_compiler() {
    let name = "nvrtcVersion";
    assert!(super::library_call::has_nvrtc_function(name), "{name}");
}
