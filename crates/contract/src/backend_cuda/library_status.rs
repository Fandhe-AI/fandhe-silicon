//! CUDA のライブラリの状態の値（整数）を失敗の値に写す純粋な部品（TASK-2882）。
//! ライブラリにも device にも触れない。

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no product code calls a CUDA library function yet"
    )
)]

use cudarc::cublas::sys::cublasStatus_t;
use fandhe_silicon_core::error::ContractError;

use super::BACKEND;

/// 束縛の定数の値と、同じ識別子から作る C の名前の組を並べる。
macro_rules! status_names {
    ($($name:ident),* $(,)?) => {
        [$((cublasStatus_t::$name as u32, stringify!($name))),*]
    };
}

/// cuBLAS の状態の値と C の名前。
pub(super) const CUBLAS_STATUS: [(u32, &str); 10] = status_names!(
    CUBLAS_STATUS_SUCCESS,
    CUBLAS_STATUS_NOT_INITIALIZED,
    CUBLAS_STATUS_ALLOC_FAILED,
    CUBLAS_STATUS_INVALID_VALUE,
    CUBLAS_STATUS_ARCH_MISMATCH,
    CUBLAS_STATUS_MAPPING_ERROR,
    CUBLAS_STATUS_EXECUTION_FAILED,
    CUBLAS_STATUS_INTERNAL_ERROR,
    CUBLAS_STATUS_NOT_SUPPORTED,
    CUBLAS_STATUS_LICENSE_ERROR,
);

/// 表に在る値の C の名前。無ければ `None`。
pub(super) fn cublas_status_name(status: u32) -> Option<&'static str> {
    CUBLAS_STATUS
        .iter()
        .find(|(value, _)| *value == status)
        .map(|(_, name)| *name)
}

/// cuBLAS の状態の値を写す。
///
/// - 戻り値: 0 は `Ok`。ほかは表に無い値も含めて `BackendFailure`。
/// - `op`: 呼んだ cuBLAS の関数の名前。
/// - `describe`: 表に在る値の説明を返す。表に無い値には呼ばない。
pub(super) fn check_cublas_status(
    op: &'static str,
    status: u32,
    describe: impl FnOnce(u32) -> Option<String>,
) -> Result<(), ContractError> {
    if status == cublasStatus_t::CUBLAS_STATUS_SUCCESS as u32 {
        return Ok(());
    }
    let detail = match cublas_status_name(status) {
        Some(name) => match describe(status) {
            Some(text) => format!("cuBLAS: {name} ({status}): {text}"),
            None => format!("cuBLAS: {name} ({status})"),
        },
        None => format!("cuBLAS: unknown status {status}"),
    };
    Err(ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const OP: &str = "cublasSaxpy_v2";

    /// `status` を写した失敗の `detail`。ほかの種類の失敗と `Ok` は panic。
    fn detail_of(status: u32, description: Option<&str>) -> String {
        match check_cublas_status(OP, status, |_| description.map(str::to_string)) {
            Err(ContractError::BackendFailure {
                op,
                backend,
                detail,
            }) => {
                assert_eq!((op, backend), (OP, BACKEND));
                detail
            }
            other => panic!("status {status}: {other:?}"),
        }
    }

    // TASK-2882
    #[test]
    fn every_failure_value_becomes_a_backend_failure() {
        let mut failures = 0;
        for (status, name) in CUBLAS_STATUS.into_iter().filter(|(v, _)| *v != 0) {
            let detail = detail_of(status, None);
            assert!(detail.contains(name), "{detail}");
            assert!(detail.contains(&format!("({status})")), "{detail}");
            failures += 1;
        }
        assert_eq!(failures, 9);
    }

    // TASK-2882
    #[test]
    fn success_is_not_a_failure() {
        assert!(check_cublas_status(OP, 0, |_| None).is_ok());
    }

    // TASK-2882
    #[test]
    fn a_number_outside_the_table_is_reported_without_a_description() {
        for status in [2, 999, u32::MAX] {
            let asked = Cell::new(false);
            let result = check_cublas_status(OP, status, |_| {
                asked.set(true);
                None
            });
            assert!(result.is_err());
            assert!(!asked.get(), "{status}");
            assert!(detail_of(status, None).contains(&status.to_string()));
        }
    }

    // TASK-2882
    #[test]
    fn the_description_is_added_when_there_is_one() {
        let value = cublasStatus_t::CUBLAS_STATUS_INVALID_VALUE as u32;
        assert!(detail_of(value, Some("bad argument")).contains("bad argument"));
        assert!(detail_of(value, None).ends_with("(7)"));
    }

    // TASK-2882
    #[test]
    fn the_status_table_lists_every_binding_value() {
        use cublasStatus_t::*;
        // 腕を全部書くので、束縛に値が足されるとこの match が網羅でなくなる。
        let listed = |status: cublasStatus_t| match status {
            CUBLAS_STATUS_SUCCESS
            | CUBLAS_STATUS_NOT_INITIALIZED
            | CUBLAS_STATUS_ALLOC_FAILED
            | CUBLAS_STATUS_INVALID_VALUE
            | CUBLAS_STATUS_ARCH_MISMATCH
            | CUBLAS_STATUS_MAPPING_ERROR
            | CUBLAS_STATUS_EXECUTION_FAILED
            | CUBLAS_STATUS_INTERNAL_ERROR
            | CUBLAS_STATUS_NOT_SUPPORTED
            | CUBLAS_STATUS_LICENSE_ERROR => cublas_status_name(status as u32),
        };
        for status in [
            CUBLAS_STATUS_SUCCESS,
            CUBLAS_STATUS_NOT_INITIALIZED,
            CUBLAS_STATUS_ALLOC_FAILED,
            CUBLAS_STATUS_INVALID_VALUE,
            CUBLAS_STATUS_ARCH_MISMATCH,
            CUBLAS_STATUS_MAPPING_ERROR,
            CUBLAS_STATUS_EXECUTION_FAILED,
            CUBLAS_STATUS_INTERNAL_ERROR,
            CUBLAS_STATUS_NOT_SUPPORTED,
            CUBLAS_STATUS_LICENSE_ERROR,
        ] {
            assert_eq!(listed(status), Some(format!("{status:?}").as_str()));
        }
    }
}
