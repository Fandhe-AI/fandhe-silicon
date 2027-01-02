//! 2 つの利用コードの模擬の、契約の crate の試験の側の口（TASK-219 のポインタ）。
//!
//! 試験のファイルが `mod policy_mocks;` で取り込む。模擬の本体は下-2 の試験と共有する
//! `crates/core/tests/common/policy_mocks.rs` で、ここはそれを再公開し、
//! device を取得する口 `request_or_fail` だけを足す。

#[path = "../../../core/tests/common/policy_mocks.rs"]
mod shared;

#[cfg(any(feature = "sync-request", feature = "test-support"))]
use fandhe_silicon_core::device::{Device, DeviceProvider, DeviceRequest};
pub use shared::*;

/// fail-fast の模擬の device の取得。名指した provider の `request` を 1 回だけ呼び、失敗は値のまま返す。
#[cfg(any(feature = "sync-request", feature = "test-support"))]
pub fn request_or_fail<P: DeviceProvider>(
    req: DeviceRequest,
) -> Result<Box<dyn Device>, FailFastError> {
    P::request(req).map_err(FailFastError::Request)
}
