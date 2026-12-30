//! 上の層の instance の窓口（`lib.rs` から `pub use` される。TASK-2389）。
//!
//! 呼び手が渡す下の層の `SyncInstance` を借り、各操作は下の層の同名の操作を
//! ちょうど 1 回呼んで、結果を値のまま返す。instance は作らない。

use fandhe_silicon_core::adapter::AdapterOptions;
use fandhe_silicon_core::device::{Device, DeviceRequest};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{AdapterList, SyncAdapter, SyncInstance};

/// 下の層の `SyncInstance` を借用で包む、adapter の列挙・選択と device の要求の入口。
///
/// 返った device は `UpperDevice::new` で包んで使う。
///
/// ```
/// use fandhe_silicon_core::adapter::AdapterOptions;
/// use fandhe_silicon_core::device::DeviceRequest;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::instance::SyncInstance;
/// use fandhe_silicon_upper::{UpperDevice, UpperInstance};
///
/// fn probe(i: &dyn SyncInstance, req: DeviceRequest) -> Result<(), ContractError> {
///     let instance = UpperInstance::new(i);
///     let adapter = instance.request_adapter(&AdapterOptions::default())?;
///     let device = instance.request_device(&*adapter, req)?;
///     let _queue = UpperDevice::new(&*device).queue();
///     Ok(())
/// }
/// ```
pub struct UpperInstance<'i> {
    instance: &'i dyn SyncInstance,
}

impl<'i> UpperInstance<'i> {
    /// `instance` を借用で包む。
    pub fn new(instance: &'i dyn SyncInstance) -> Self {
        Self { instance }
    }

    /// 下の層の `enumerate_adapters` を 1 回呼び、値のまま返す。
    ///
    /// # Errors
    ///
    /// 下の層が返した値。
    pub fn enumerate_adapters(&self) -> Result<AdapterList, ContractError> {
        self.instance.enumerate_adapters()
    }

    /// 下の層の `request_adapter` を `options` で 1 回呼び、値のまま返す。
    ///
    /// # Errors
    ///
    /// 下の層が返した値。
    pub fn request_adapter(
        &self,
        options: &AdapterOptions,
    ) -> Result<Box<dyn SyncAdapter>, ContractError> {
        self.instance.request_adapter(options)
    }

    /// `adapter` の `request_device` を `req` で 1 回呼び、値のまま返す。
    ///
    /// instance は呼ばず、`adapter` がこの instance から得た物かどうかも調べない。
    ///
    /// # Errors
    ///
    /// `adapter` が返した値。
    pub fn request_device(
        &self,
        adapter: &dyn SyncAdapter,
        req: DeviceRequest,
    ) -> Result<Box<dyn Device>, ContractError> {
        adapter.request_device(req)
    }
}
