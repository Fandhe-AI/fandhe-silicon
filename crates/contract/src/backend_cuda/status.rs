//! CUDA の driver と NVRTC の失敗の値を、整数で持つ型（TASK-2974）。
//!
//! 状態の値は、束縛の定数と同じ名前で表す。名前の無い値は数をそのまま持つ。

use std::ffi::{CStr, CString, c_char};
use std::fmt;

use cudarc::driver::DriverError;
use cudarc::driver::sys::CUresult;
use cudarc::nvrtc::sys::nvrtcResult;

use super::library_call::cuGetErrorString;

/// 束縛の定数と、同じ識別子から作る C の名前の組を並べる。
macro_rules! named {
    ($binding:ident: $($name:ident),* $(,)?) => {
        [$(($binding::$name, stringify!($name))),*]
    };
}

/// driver の状態の値と名前の組。
const DRIVER_STATUS: [(CUresult, &str); 97] = named!(CUresult:
    CUDA_SUCCESS,
    CUDA_ERROR_INVALID_VALUE,
    CUDA_ERROR_OUT_OF_MEMORY,
    CUDA_ERROR_NOT_INITIALIZED,
    CUDA_ERROR_DEINITIALIZED,
    CUDA_ERROR_PROFILER_DISABLED,
    CUDA_ERROR_PROFILER_NOT_INITIALIZED,
    CUDA_ERROR_PROFILER_ALREADY_STARTED,
    CUDA_ERROR_PROFILER_ALREADY_STOPPED,
    CUDA_ERROR_STUB_LIBRARY,
    CUDA_ERROR_DEVICE_UNAVAILABLE,
    CUDA_ERROR_NO_DEVICE,
    CUDA_ERROR_INVALID_DEVICE,
    CUDA_ERROR_DEVICE_NOT_LICENSED,
    CUDA_ERROR_INVALID_IMAGE,
    CUDA_ERROR_INVALID_CONTEXT,
    CUDA_ERROR_CONTEXT_ALREADY_CURRENT,
    CUDA_ERROR_MAP_FAILED,
    CUDA_ERROR_UNMAP_FAILED,
    CUDA_ERROR_ARRAY_IS_MAPPED,
    CUDA_ERROR_ALREADY_MAPPED,
    CUDA_ERROR_NO_BINARY_FOR_GPU,
    CUDA_ERROR_ALREADY_ACQUIRED,
    CUDA_ERROR_NOT_MAPPED,
    CUDA_ERROR_NOT_MAPPED_AS_ARRAY,
    CUDA_ERROR_NOT_MAPPED_AS_POINTER,
    CUDA_ERROR_ECC_UNCORRECTABLE,
    CUDA_ERROR_UNSUPPORTED_LIMIT,
    CUDA_ERROR_CONTEXT_ALREADY_IN_USE,
    CUDA_ERROR_PEER_ACCESS_UNSUPPORTED,
    CUDA_ERROR_INVALID_PTX,
    CUDA_ERROR_INVALID_GRAPHICS_CONTEXT,
    CUDA_ERROR_NVLINK_UNCORRECTABLE,
    CUDA_ERROR_JIT_COMPILER_NOT_FOUND,
    CUDA_ERROR_UNSUPPORTED_PTX_VERSION,
    CUDA_ERROR_JIT_COMPILATION_DISABLED,
    CUDA_ERROR_UNSUPPORTED_EXEC_AFFINITY,
    CUDA_ERROR_UNSUPPORTED_DEVSIDE_SYNC,
    CUDA_ERROR_INVALID_SOURCE,
    CUDA_ERROR_FILE_NOT_FOUND,
    CUDA_ERROR_SHARED_OBJECT_SYMBOL_NOT_FOUND,
    CUDA_ERROR_SHARED_OBJECT_INIT_FAILED,
    CUDA_ERROR_OPERATING_SYSTEM,
    CUDA_ERROR_INVALID_HANDLE,
    CUDA_ERROR_ILLEGAL_STATE,
    CUDA_ERROR_LOSSY_QUERY,
    CUDA_ERROR_NOT_FOUND,
    CUDA_ERROR_NOT_READY,
    CUDA_ERROR_ILLEGAL_ADDRESS,
    CUDA_ERROR_LAUNCH_OUT_OF_RESOURCES,
    CUDA_ERROR_LAUNCH_TIMEOUT,
    CUDA_ERROR_LAUNCH_INCOMPATIBLE_TEXTURING,
    CUDA_ERROR_PEER_ACCESS_ALREADY_ENABLED,
    CUDA_ERROR_PEER_ACCESS_NOT_ENABLED,
    CUDA_ERROR_PRIMARY_CONTEXT_ACTIVE,
    CUDA_ERROR_CONTEXT_IS_DESTROYED,
    CUDA_ERROR_ASSERT,
    CUDA_ERROR_TOO_MANY_PEERS,
    CUDA_ERROR_HOST_MEMORY_ALREADY_REGISTERED,
    CUDA_ERROR_HOST_MEMORY_NOT_REGISTERED,
    CUDA_ERROR_HARDWARE_STACK_ERROR,
    CUDA_ERROR_ILLEGAL_INSTRUCTION,
    CUDA_ERROR_MISALIGNED_ADDRESS,
    CUDA_ERROR_INVALID_ADDRESS_SPACE,
    CUDA_ERROR_INVALID_PC,
    CUDA_ERROR_LAUNCH_FAILED,
    CUDA_ERROR_COOPERATIVE_LAUNCH_TOO_LARGE,
    CUDA_ERROR_NOT_PERMITTED,
    CUDA_ERROR_NOT_SUPPORTED,
    CUDA_ERROR_SYSTEM_NOT_READY,
    CUDA_ERROR_SYSTEM_DRIVER_MISMATCH,
    CUDA_ERROR_COMPAT_NOT_SUPPORTED_ON_DEVICE,
    CUDA_ERROR_MPS_CONNECTION_FAILED,
    CUDA_ERROR_MPS_RPC_FAILURE,
    CUDA_ERROR_MPS_SERVER_NOT_READY,
    CUDA_ERROR_MPS_MAX_CLIENTS_REACHED,
    CUDA_ERROR_MPS_MAX_CONNECTIONS_REACHED,
    CUDA_ERROR_MPS_CLIENT_TERMINATED,
    CUDA_ERROR_CDP_NOT_SUPPORTED,
    CUDA_ERROR_CDP_VERSION_MISMATCH,
    CUDA_ERROR_STREAM_CAPTURE_UNSUPPORTED,
    CUDA_ERROR_STREAM_CAPTURE_INVALIDATED,
    CUDA_ERROR_STREAM_CAPTURE_MERGE,
    CUDA_ERROR_STREAM_CAPTURE_UNMATCHED,
    CUDA_ERROR_STREAM_CAPTURE_UNJOINED,
    CUDA_ERROR_STREAM_CAPTURE_ISOLATION,
    CUDA_ERROR_STREAM_CAPTURE_IMPLICIT,
    CUDA_ERROR_CAPTURED_EVENT,
    CUDA_ERROR_STREAM_CAPTURE_WRONG_THREAD,
    CUDA_ERROR_TIMEOUT,
    CUDA_ERROR_GRAPH_EXEC_UPDATE_FAILURE,
    CUDA_ERROR_EXTERNAL_DEVICE,
    CUDA_ERROR_INVALID_CLUSTER_SIZE,
    CUDA_ERROR_FUNCTION_NOT_LOADED,
    CUDA_ERROR_INVALID_RESOURCE_TYPE,
    CUDA_ERROR_INVALID_RESOURCE_CONFIGURATION,
    CUDA_ERROR_UNKNOWN,
);

/// NVRTC の状態の値と名前の組。
const NVRTC_STATUS: [(nvrtcResult, &str); 13] = named!(nvrtcResult:
    NVRTC_SUCCESS,
    NVRTC_ERROR_OUT_OF_MEMORY,
    NVRTC_ERROR_PROGRAM_CREATION_FAILURE,
    NVRTC_ERROR_INVALID_INPUT,
    NVRTC_ERROR_INVALID_PROGRAM,
    NVRTC_ERROR_INVALID_OPTION,
    NVRTC_ERROR_COMPILATION,
    NVRTC_ERROR_BUILTIN_OPERATION_FAILURE,
    NVRTC_ERROR_NO_NAME_EXPRESSIONS_AFTER_COMPILATION,
    NVRTC_ERROR_NO_LOWERED_NAMES_BEFORE_COMPILATION,
    NVRTC_ERROR_NAME_EXPRESSION_NOT_VALID,
    NVRTC_ERROR_INTERNAL_ERROR,
    NVRTC_ERROR_TIME_FILE_WRITE_FAILED,
);

/// 失敗の原因。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// 関数が返した状態の値。
    Status(u32),
    /// 関数をライブラリから引けず、呼んでいない。値は関数の名前。
    NotLoaded(&'static str),
}

/// driver の関数の失敗。`Debug` は `cudarc` の `DriverError` と同じ形の文字列で、名前の無い値は数を載せる。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DriverFailure(Cause);

impl DriverFailure {
    /// 呼び出しの結果を写す。`None` は、関数 `function` をライブラリから引けなかったこと。
    pub(super) fn check(function: &'static str, status: Option<u32>) -> Result<(), Self> {
        match status {
            Some(status) if status == CUresult::CUDA_SUCCESS as u32 => Ok(()),
            Some(status) => Err(Self(Cause::Status(status))),
            None => Err(Self(Cause::NotLoaded(function))),
        }
    }

    /// 状態の値。呼んでいなければ `None`。
    pub(super) fn status(self) -> Option<u32> {
        match self.0 {
            Cause::Status(status) => Some(status),
            Cause::NotLoaded(_) => None,
        }
    }

    /// 状態の値が `known` か。
    pub(super) fn is(self, known: CUresult) -> bool {
        self.status() == Some(known as u32)
    }

    /// `Debug` が状態の名前だけになる値。`CUresult` の `Debug` と同じ形で、名前の無い値は数を載せる。
    pub(super) fn name_only(self) -> DriverStatusName {
        DriverStatusName(self.0)
    }
}

/// `DriverFailure::name_only` の返り値。driver を呼ばない。
#[derive(Clone, Copy)]
pub(super) struct DriverStatusName(Cause);

impl fmt::Debug for DriverStatusName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Cause::Status(status) => match driver_status_name(status) {
                Some(name) => f.write_str(name),
                None => write!(f, "unknown status {status}"),
            },
            Cause::NotLoaded(function) => write!(f, "{function} is not loadable"),
        }
    }
}

/// 状態の値の名前。
fn driver_status_name(status: u32) -> Option<&'static str> {
    DRIVER_STATUS
        .iter()
        .find(|(value, _)| *value as u32 == status)
        .map(|(_, name)| *name)
}

impl From<u32> for DriverFailure {
    fn from(status: u32) -> Self {
        Self(Cause::Status(status))
    }
}

impl From<CUresult> for DriverFailure {
    fn from(status: CUresult) -> Self {
        Self::from(status as u32)
    }
}

/// `cudarc` の包みが返した失敗を受ける。
impl From<DriverError> for DriverFailure {
    fn from(error: DriverError) -> Self {
        Self::from(error.0)
    }
}

impl fmt::Debug for DriverFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Cause::Status(status) => {
                write_driver_status(f, status, driver_description(status).as_deref())
            }
            Cause::NotLoaded(function) => write!(f, "{function} is not loadable"),
        }
    }
}

/// driver の状態の値を書く。`description` は driver から読めた説明。
fn write_driver_status(
    f: &mut fmt::Formatter<'_>,
    status: u32,
    description: Option<&CStr>,
) -> fmt::Result {
    let mut out = f.debug_tuple("DriverError");
    match driver_status_name(status) {
        Some(name) => {
            out.field(&format_args!("{name}"));
            match description {
                Some(text) => out.field(&text),
                None => out.field(&"<Failure when calling cuGetErrorString()>"),
            };
        }
        None => {
            out.field(&format_args!("unknown status {status}"));
            if let Some(text) = description {
                out.field(&text);
            }
        }
    }
    out.finish()
}

/// `cuGetErrorString` で状態の値の説明を読む。関数が無い・失敗を返す・null を返すときは `None`。
fn driver_description(status: u32) -> Option<CString> {
    let mut text: *const c_char = std::ptr::null();
    // SAFETY: 出力のポインタはこの関数の局所の値を指し、呼び出しの間だけ生きる。状態の値は整数で渡し、
    // driver は知らない値を失敗として返す。driver はポインタを書くだけで保持しない。
    let result = unsafe { cuGetErrorString(status, &raw mut text) };
    if result != Some(CUresult::CUDA_SUCCESS as u32) || text.is_null() {
        return None;
    }
    // SAFETY: 呼び出しが成功し null でないので、指す先は driver が持つ NUL 終端の定数の文字列。
    // 借用はこの関数の中の複製で終わる。
    Some(unsafe { CStr::from_ptr(text) }.to_owned())
}

/// NVRTC の関数の失敗。`Debug` は束縛の定数の名前で、名前の無い値は数を載せる。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct NvrtcFailure(Cause);

impl NvrtcFailure {
    /// 呼び出しの結果を写す。`None` は、関数 `function` をライブラリから引けなかったこと。
    pub(super) fn check(function: &'static str, status: Option<u32>) -> Result<(), Self> {
        match status {
            Some(status) if status == nvrtcResult::NVRTC_SUCCESS as u32 => Ok(()),
            Some(status) => Err(Self(Cause::Status(status))),
            None => Err(Self(Cause::NotLoaded(function))),
        }
    }

    /// 状態の値が `known` か。
    pub(super) fn is(self, known: nvrtcResult) -> bool {
        self.0 == Cause::Status(known as u32)
    }
}

impl From<u32> for NvrtcFailure {
    fn from(status: u32) -> Self {
        Self(Cause::Status(status))
    }
}

/// `cudarc` の包みが返した失敗の値を受ける。
impl From<nvrtcResult> for NvrtcFailure {
    fn from(status: nvrtcResult) -> Self {
        Self::from(status as u32)
    }
}

impl fmt::Debug for NvrtcFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Cause::Status(status) => match NVRTC_STATUS
                .iter()
                .find(|(value, _)| *value as u32 == status)
            {
                Some((_, name)) => f.write_str(name),
                None => write!(f, "unknown NVRTC status {status}"),
            },
            Cause::NotLoaded(function) => write!(f, "{function} is not loadable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::error::ContractError;

    use super::*;
    use crate::backend_cuda::{
        NvrtcVersion, allocation_failure, artifact_failure, backend_failure, check_driver,
        driver_error_is_artifact_cause, kernel_param_failure, nvrtc_code_is_artifact_cause,
        nvrtc_version_gate, sticky_lost_reason,
    };

    /// 名前を持たず、sticky error でもない数。
    const UNKNOWN: u32 = 12_345;

    /// 読めた説明を固定して、`status` の文字列を作る。
    fn text(status: u32, description: Option<&CStr>) -> String {
        struct Fixed<'a>(u32, Option<&'a CStr>);
        impl fmt::Debug for Fixed<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_driver_status(f, self.0, self.1)
            }
        }
        format!("{:?}", Fixed(status, description))
    }

    fn detail(error: ContractError) -> String {
        match error {
            ContractError::BackendFailure { detail, .. } => detail,
            other => panic!("{other:?}"),
        }
    }

    // TASK-2974
    #[test]
    fn a_known_status_reads_as_before() {
        let out_of_memory = CUresult::CUDA_ERROR_OUT_OF_MEMORY as u32;
        assert_eq!(
            text(out_of_memory, Some(c"out of memory")),
            r#"DriverError(CUDA_ERROR_OUT_OF_MEMORY, "out of memory")"#
        );
        assert_eq!(
            text(out_of_memory, None),
            r#"DriverError(CUDA_ERROR_OUT_OF_MEMORY, "<Failure when calling cuGetErrorString()>")"#
        );
        let failure = DriverFailure::from(CUresult::CUDA_ERROR_OUT_OF_MEMORY);
        assert!(matches!(
            allocation_failure("alloc_zeros", 64, failure),
            ContractError::AllocationFailed {
                requested_bytes: 64
            }
        ));
        let artifact = DriverFailure::from(CUresult::CUDA_ERROR_INVALID_PTX);
        assert!(driver_error_is_artifact_cause(&artifact));
        assert_eq!(
            format!(
                "{:?}",
                NvrtcFailure::from(nvrtcResult::NVRTC_ERROR_INTERNAL_ERROR)
            ),
            "NVRTC_ERROR_INTERNAL_ERROR"
        );
    }

    // TASK-2974
    #[test]
    fn an_unknown_status_keeps_its_number_and_does_not_lose_the_device() {
        let failure = DriverFailure::from(UNKNOWN);
        assert_eq!(text(UNKNOWN, None), "DriverError(unknown status 12345)");
        assert_eq!(
            text(UNKNOWN, Some(c"no such error")),
            r#"DriverError(unknown status 12345, "no such error")"#
        );
        assert!(sticky_lost_reason(failure).is_none());
        assert!(!driver_error_is_artifact_cause(&failure));
        assert!(detail(allocation_failure("alloc_zeros", 64, failure)).contains("12345"));
        assert!(detail(backend_failure("memcpy_dtod", failure)).contains("12345"));
        match check_driver(|| true, || Err(failure), || Ok::<_, DriverFailure>(0)) {
            Err(ContractError::DeviceUnavailable(message)) => {
                assert!(message.contains("12345"), "{message}");
            }
            other => panic!("{other:?}"),
        }
    }

    // TASK-2974
    #[test]
    fn the_name_only_form_has_no_description() {
        let name = |failure: DriverFailure| format!("{:?}", failure.name_only());
        let known = CUresult::CUDA_ERROR_NOT_SUPPORTED;
        assert_eq!(name(known.into()), "CUDA_ERROR_NOT_SUPPORTED");
        assert_eq!(name(UNKNOWN.into()), "unknown status 12345");
        let missing = DriverFailure::check("cuArray3DCreate_v2", None).unwrap_err();
        assert_eq!(name(missing), "cuArray3DCreate_v2 is not loadable");
        assert_eq!(
            detail(kernel_param_failure(known.into())),
            "CUDA_ERROR_NOT_SUPPORTED"
        );
    }

    // TASK-2974: 関数が無いときのエラーの種類は、`cudarc` の panic を受けていたときと同じ。
    #[test]
    fn a_function_that_was_not_loaded_keeps_the_error_kind() {
        let missing = DriverFailure::check("cuInit", None).unwrap_err();
        for result in [
            check_driver(|| true, || Err(missing), || Ok::<_, DriverFailure>(0)),
            check_driver(|| true, || Ok::<_, DriverFailure>(()), || Err(missing)),
        ] {
            assert!(
                matches!(&result, Err(ContractError::DeviceUnavailable(m)) if m.contains("cuInit is not loadable")),
                "{result:?}"
            );
        }
        for error in [
            allocation_failure("alloc_zeros", 64, missing),
            backend_failure("memcpy_dtod", missing),
            kernel_param_failure(missing),
        ] {
            assert!(
                matches!(error, ContractError::BackendFailure { .. }),
                "{error:?}"
            );
        }
        let missing = NvrtcFailure::check("nvrtcVersion", None).unwrap_err();
        let error = nvrtc_version_gate(NvrtcVersion::QueryFailed(missing)).unwrap_err();
        assert_eq!(detail(error), "nvrtcVersion is not loadable");
    }

    // TASK-2974
    #[test]
    fn a_function_that_was_not_loaded_is_a_value() {
        let missing = DriverFailure::check("cuInit", None).unwrap_err();
        assert_eq!(missing.status(), None);
        assert_eq!(format!("{missing:?}"), "cuInit is not loadable");
        assert!(sticky_lost_reason(missing).is_none());
        let missing = NvrtcFailure::check("nvrtcVersion", None).unwrap_err();
        assert_eq!(format!("{missing:?}"), "nvrtcVersion is not loadable");
        assert!(DriverFailure::check("cuInit", Some(0)).is_ok());
        assert!(NvrtcFailure::check("nvrtcVersion", Some(0)).is_ok());
    }

    // TASK-2974
    #[test]
    fn the_two_numbered_statuses_lose_the_device() {
        for (status, name) in [
            (226, "CUDA_ERROR_CONTAINED"),
            (721, "CUDA_ERROR_TENSOR_MEMORY_LEAK"),
        ] {
            let reason = sticky_lost_reason(DriverFailure::from(status));
            assert!(
                format!("{reason:?}").contains(&format!("{name}: ")),
                "{status}: {reason:?}"
            );
        }
    }

    // TASK-2974
    #[test]
    fn an_unknown_nvrtc_status_is_not_an_artifact_failure() {
        let failure = NvrtcFailure::from(UNKNOWN);
        assert!(!nvrtc_code_is_artifact_cause(failure));
        let error = artifact_failure(
            "cuda-c",
            "nvrtcCompileProgram",
            nvrtc_code_is_artifact_cause(failure),
            failure,
        );
        assert_eq!(detail(error), "unknown NVRTC status 12345");
    }

    // TASK-2974: 束縛に値が足されると `match` が通らず、並びに足すと下の照らしの対象になる。
    #[test]
    fn the_status_tables_list_every_binding_value() {
        macro_rules! every_value {
            ($binding:ident: $($value:ident),* $(,)?) => {{
                let _exhaustive = |status: $binding| match status {
                    $($binding::$value)|* => (),
                };
                [$($binding::$value),*]
            }};
        }
        let driver = every_value!(CUresult:
            CUDA_SUCCESS,
            CUDA_ERROR_INVALID_VALUE,
            CUDA_ERROR_OUT_OF_MEMORY,
            CUDA_ERROR_NOT_INITIALIZED,
            CUDA_ERROR_DEINITIALIZED,
            CUDA_ERROR_PROFILER_DISABLED,
            CUDA_ERROR_PROFILER_NOT_INITIALIZED,
            CUDA_ERROR_PROFILER_ALREADY_STARTED,
            CUDA_ERROR_PROFILER_ALREADY_STOPPED,
            CUDA_ERROR_STUB_LIBRARY,
            CUDA_ERROR_DEVICE_UNAVAILABLE,
            CUDA_ERROR_NO_DEVICE,
            CUDA_ERROR_INVALID_DEVICE,
            CUDA_ERROR_DEVICE_NOT_LICENSED,
            CUDA_ERROR_INVALID_IMAGE,
            CUDA_ERROR_INVALID_CONTEXT,
            CUDA_ERROR_CONTEXT_ALREADY_CURRENT,
            CUDA_ERROR_MAP_FAILED,
            CUDA_ERROR_UNMAP_FAILED,
            CUDA_ERROR_ARRAY_IS_MAPPED,
            CUDA_ERROR_ALREADY_MAPPED,
            CUDA_ERROR_NO_BINARY_FOR_GPU,
            CUDA_ERROR_ALREADY_ACQUIRED,
            CUDA_ERROR_NOT_MAPPED,
            CUDA_ERROR_NOT_MAPPED_AS_ARRAY,
            CUDA_ERROR_NOT_MAPPED_AS_POINTER,
            CUDA_ERROR_ECC_UNCORRECTABLE,
            CUDA_ERROR_UNSUPPORTED_LIMIT,
            CUDA_ERROR_CONTEXT_ALREADY_IN_USE,
            CUDA_ERROR_PEER_ACCESS_UNSUPPORTED,
            CUDA_ERROR_INVALID_PTX,
            CUDA_ERROR_INVALID_GRAPHICS_CONTEXT,
            CUDA_ERROR_NVLINK_UNCORRECTABLE,
            CUDA_ERROR_JIT_COMPILER_NOT_FOUND,
            CUDA_ERROR_UNSUPPORTED_PTX_VERSION,
            CUDA_ERROR_JIT_COMPILATION_DISABLED,
            CUDA_ERROR_UNSUPPORTED_EXEC_AFFINITY,
            CUDA_ERROR_UNSUPPORTED_DEVSIDE_SYNC,
            CUDA_ERROR_INVALID_SOURCE,
            CUDA_ERROR_FILE_NOT_FOUND,
            CUDA_ERROR_SHARED_OBJECT_SYMBOL_NOT_FOUND,
            CUDA_ERROR_SHARED_OBJECT_INIT_FAILED,
            CUDA_ERROR_OPERATING_SYSTEM,
            CUDA_ERROR_INVALID_HANDLE,
            CUDA_ERROR_ILLEGAL_STATE,
            CUDA_ERROR_LOSSY_QUERY,
            CUDA_ERROR_NOT_FOUND,
            CUDA_ERROR_NOT_READY,
            CUDA_ERROR_ILLEGAL_ADDRESS,
            CUDA_ERROR_LAUNCH_OUT_OF_RESOURCES,
            CUDA_ERROR_LAUNCH_TIMEOUT,
            CUDA_ERROR_LAUNCH_INCOMPATIBLE_TEXTURING,
            CUDA_ERROR_PEER_ACCESS_ALREADY_ENABLED,
            CUDA_ERROR_PEER_ACCESS_NOT_ENABLED,
            CUDA_ERROR_PRIMARY_CONTEXT_ACTIVE,
            CUDA_ERROR_CONTEXT_IS_DESTROYED,
            CUDA_ERROR_ASSERT,
            CUDA_ERROR_TOO_MANY_PEERS,
            CUDA_ERROR_HOST_MEMORY_ALREADY_REGISTERED,
            CUDA_ERROR_HOST_MEMORY_NOT_REGISTERED,
            CUDA_ERROR_HARDWARE_STACK_ERROR,
            CUDA_ERROR_ILLEGAL_INSTRUCTION,
            CUDA_ERROR_MISALIGNED_ADDRESS,
            CUDA_ERROR_INVALID_ADDRESS_SPACE,
            CUDA_ERROR_INVALID_PC,
            CUDA_ERROR_LAUNCH_FAILED,
            CUDA_ERROR_COOPERATIVE_LAUNCH_TOO_LARGE,
            CUDA_ERROR_NOT_PERMITTED,
            CUDA_ERROR_NOT_SUPPORTED,
            CUDA_ERROR_SYSTEM_NOT_READY,
            CUDA_ERROR_SYSTEM_DRIVER_MISMATCH,
            CUDA_ERROR_COMPAT_NOT_SUPPORTED_ON_DEVICE,
            CUDA_ERROR_MPS_CONNECTION_FAILED,
            CUDA_ERROR_MPS_RPC_FAILURE,
            CUDA_ERROR_MPS_SERVER_NOT_READY,
            CUDA_ERROR_MPS_MAX_CLIENTS_REACHED,
            CUDA_ERROR_MPS_MAX_CONNECTIONS_REACHED,
            CUDA_ERROR_MPS_CLIENT_TERMINATED,
            CUDA_ERROR_CDP_NOT_SUPPORTED,
            CUDA_ERROR_CDP_VERSION_MISMATCH,
            CUDA_ERROR_STREAM_CAPTURE_UNSUPPORTED,
            CUDA_ERROR_STREAM_CAPTURE_INVALIDATED,
            CUDA_ERROR_STREAM_CAPTURE_MERGE,
            CUDA_ERROR_STREAM_CAPTURE_UNMATCHED,
            CUDA_ERROR_STREAM_CAPTURE_UNJOINED,
            CUDA_ERROR_STREAM_CAPTURE_ISOLATION,
            CUDA_ERROR_STREAM_CAPTURE_IMPLICIT,
            CUDA_ERROR_CAPTURED_EVENT,
            CUDA_ERROR_STREAM_CAPTURE_WRONG_THREAD,
            CUDA_ERROR_TIMEOUT,
            CUDA_ERROR_GRAPH_EXEC_UPDATE_FAILURE,
            CUDA_ERROR_EXTERNAL_DEVICE,
            CUDA_ERROR_INVALID_CLUSTER_SIZE,
            CUDA_ERROR_FUNCTION_NOT_LOADED,
            CUDA_ERROR_INVALID_RESOURCE_TYPE,
            CUDA_ERROR_INVALID_RESOURCE_CONFIGURATION,
            CUDA_ERROR_UNKNOWN,
        );
        assert_eq!(driver.len(), DRIVER_STATUS.len());
        for value in driver {
            let found = DRIVER_STATUS.iter().find(|(known, _)| *known == value);
            assert_eq!(
                found.map(|(_, name)| (*name).to_string()),
                Some(format!("{value:?}"))
            );
        }
        let nvrtc = every_value!(nvrtcResult:
            NVRTC_SUCCESS,
            NVRTC_ERROR_OUT_OF_MEMORY,
            NVRTC_ERROR_PROGRAM_CREATION_FAILURE,
            NVRTC_ERROR_INVALID_INPUT,
            NVRTC_ERROR_INVALID_PROGRAM,
            NVRTC_ERROR_INVALID_OPTION,
            NVRTC_ERROR_COMPILATION,
            NVRTC_ERROR_BUILTIN_OPERATION_FAILURE,
            NVRTC_ERROR_NO_NAME_EXPRESSIONS_AFTER_COMPILATION,
            NVRTC_ERROR_NO_LOWERED_NAMES_BEFORE_COMPILATION,
            NVRTC_ERROR_NAME_EXPRESSION_NOT_VALID,
            NVRTC_ERROR_INTERNAL_ERROR,
            NVRTC_ERROR_TIME_FILE_WRITE_FAILED,
        );
        assert_eq!(nvrtc.len(), NVRTC_STATUS.len());
        for value in nvrtc {
            let found = NVRTC_STATUS.iter().find(|(known, _)| *known == value);
            assert_eq!(
                found.map(|(_, name)| (*name).to_string()),
                Some(format!("{value:?}"))
            );
        }
    }
}
