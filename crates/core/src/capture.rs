//! 投入の捕捉（キャプチャ）の出力先と、開いた捕捉の値（TASK-1918 のポインタ）。
//!
//! 開始の操作は `CommandQueue::begin_capture`（区間）と `Device::start_capture`（device 全体）。
//! 捕捉の値は所有の値で、終える操作は値を消費する。終えずに捨てたときも捕捉を閉じる。

use std::path::PathBuf;

use crate::error::ContractError;

/// 捕捉した内容の出力先。
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureDestination {
    /// 開発ツール。
    DeveloperTools,
    /// トレースの文書。値は出力のパス。
    TraceDocument(PathBuf),
}

/// 背後実装が捕捉の値に持たせる、捕捉を閉じる口。
///
/// `finish` は値を消費するので、共通の crate からは高々 1 回だけ呼ばれる。
/// 実装は、閉じるまでに要る背後実装の物（device の持ち分など）を自分で持つ。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendCaptureCloser {
    /// 捕捉を閉じる。
    fn finish(self: Box<Self>) -> Result<(), ContractError>;
}

/// 開いた捕捉 1 つ。2 つの公開の型が共有する。
struct OpenCapture(Option<Box<dyn __BackendCaptureCloser>>);

impl OpenCapture {
    fn finish(&mut self) -> Result<(), ContractError> {
        self.0.take().map_or(Ok(()), |closer| closer.finish())
    }
}

impl Drop for OpenCapture {
    /// 終えずに捨てた捕捉を閉じる。閉じる操作の失敗は返す先が無いので捨てる。
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// `CommandQueue::begin_capture` が開いた区間。
///
/// 終えた値は使えない。
///
/// ```compile_fail,E0382
/// fn twice(region: fandhe_silicon_core::capture::CaptureRegion) {
///     let _ = region.end_capture();
///     let _ = region.end_capture();
/// }
/// ```
#[must_use = "dropping the region ends the capture"]
pub struct CaptureRegion(OpenCapture);

impl CaptureRegion {
    /// 背後実装向けの組み立ての口。契約の利用側は使わない。
    #[doc(hidden)]
    pub fn __backend_new(closer: Box<dyn __BackendCaptureCloser>) -> Self {
        Self(OpenCapture(Some(closer)))
    }

    /// 区間を終える。値を消費する。
    ///
    /// # Errors
    ///
    /// 背後実装が閉じる操作で返した値をそのまま返す。
    pub fn end_capture(mut self) -> Result<(), ContractError> {
        self.0.finish()
    }
}

/// `Device::start_capture` が開いた device 全体の捕捉。
///
/// 終えた値は使えない。
///
/// ```compile_fail,E0382
/// fn twice(capture: fandhe_silicon_core::capture::DeviceCapture) {
///     let _ = capture.stop_capture();
///     let _ = capture.stop_capture();
/// }
/// ```
#[must_use = "dropping the value stops the capture"]
pub struct DeviceCapture(OpenCapture);

impl DeviceCapture {
    /// 背後実装向けの組み立ての口。契約の利用側は使わない。
    #[doc(hidden)]
    pub fn __backend_new(closer: Box<dyn __BackendCaptureCloser>) -> Self {
        Self(OpenCapture(Some(closer)))
    }

    /// 捕捉を終える。値を消費する。
    ///
    /// # Errors
    ///
    /// 背後実装が閉じる操作で返した値をそのまま返す。
    pub fn stop_capture(mut self) -> Result<(), ContractError> {
        self.0.finish()
    }
}

impl std::fmt::Debug for CaptureRegion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureRegion").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for DeviceCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCapture").finish_non_exhaustive()
    }
}
