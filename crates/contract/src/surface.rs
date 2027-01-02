//! 表示先の作成元と表示先の型（TASK-654）。
//!
//! 作成元はハンドルを取り出す trait を実装した値を持ち、下位の API を呼ぶ前にハンドルを照らす。
//! 表示先を作る操作はこの module に無く、`instance::BundledInstance::create_surface` が呼ぶ。表示先の能力の問合せ・設定・取得・手放しは
//! `operations` が持つ。型の関係と操作は `docs/surface-handles.md`。

#![forbid(unsafe_code)]

use std::fmt;
use std::sync::Arc;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    CurrentSurfaceTexture, SurfaceCapabilities, SurfaceConfiguration,
};
use fandhe_silicon_core::instance::BackendError;

use crate::surface_handles::{DisplayHandle, RawDisplay, RawWindow, WindowHandle};

mod operations;

/// ウィンドウのハンドルを貸す型。
pub trait HasWindowHandle {
    /// ウィンドウのハンドルを `self` を借りる間だけ返す。
    ///
    /// # Errors
    ///
    /// ハンドルを取り出せない。作成元の照らしは、中身に依らず `InvalidArgument` にする。
    fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError>;
}

/// ディスプレイのハンドルを貸す型。
pub trait HasDisplayHandle {
    /// ディスプレイのハンドルを `self` を借りる間だけ返す。
    ///
    /// # Errors
    ///
    /// ハンドルを取り出せない。作成元の照らしは、中身に依らず `InvalidArgument` にする。
    fn display_handle(&self) -> Result<DisplayHandle<'_>, ContractError>;
}

/// 作成元が持つウィンドウ。借りるか、受け取って持つ。
enum WindowSource<'w> {
    Borrowed(&'w (dyn HasWindowHandle + Send + Sync)),
    Owned(Box<dyn HasWindowHandle + Send + Sync + 'w>),
}

/// 表示先の作成元。ウィンドウと、あればディスプレイを `'w` の間持つ。
///
/// 借りたウィンドウは、作成元より先に手放せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_contract::surface::{HasWindowHandle, SurfaceSource};
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
/// use fandhe_silicon_core::error::ContractError;
///
/// struct Window;
/// impl HasWindowHandle for Window {
///     fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
///         Err(ContractError::InvalidArgument("closed".into()))
///     }
/// }
///
/// let window = Window;
/// let source = SurfaceSource::from_window(&window);
/// drop(window);
/// drop(source);
/// ```
///
/// ```
/// use fandhe_silicon_contract::surface::{HasWindowHandle, SurfaceSource};
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
/// use fandhe_silicon_core::error::ContractError;
///
/// struct Window;
/// impl HasWindowHandle for Window {
///     fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
///         Err(ContractError::InvalidArgument("closed".into()))
///     }
/// }
///
/// let window = Window;
/// let source = SurfaceSource::from_window(&window);
/// drop(source);
/// drop(window);
/// ```
///
/// 受ける値は `Send` と `Sync` を持つ型に限る。
///
/// ```compile_fail,E0277
/// use core::marker::PhantomData;
/// use fandhe_silicon_contract::surface::{HasWindowHandle, SurfaceSource};
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
/// use fandhe_silicon_core::error::ContractError;
///
/// struct Window(PhantomData<*const ()>);
/// impl HasWindowHandle for Window {
///     fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
///         Err(ContractError::InvalidArgument("closed".into()))
///     }
/// }
///
/// let source = SurfaceSource::from_window_without_display(Window(PhantomData));
/// ```
pub struct SurfaceSource<'w> {
    window: WindowSource<'w>,
    display: Option<&'w (dyn HasDisplayHandle + Send + Sync)>,
}

impl<'w> SurfaceSource<'w> {
    /// ウィンドウを借りる。ディスプレイは持たない。
    pub fn from_window(window: &'w (dyn HasWindowHandle + Send + Sync)) -> Self {
        Self {
            window: WindowSource::Borrowed(window),
            display: None,
        }
    }

    /// ディスプレイとウィンドウを借りる。
    pub fn from_display_and_window(
        display: &'w (dyn HasDisplayHandle + Send + Sync),
        window: &'w (dyn HasWindowHandle + Send + Sync),
    ) -> Self {
        Self {
            window: WindowSource::Borrowed(window),
            display: Some(display),
        }
    }

    /// ウィンドウを受け取って持つ。ディスプレイは持たない。
    pub fn from_window_without_display(window: impl HasWindowHandle + Send + Sync + 'w) -> Self {
        Self {
            window: WindowSource::Owned(Box::new(window)),
            display: None,
        }
    }

    /// 背後実装向けの照らしの口。契約の利用側は使わない。
    ///
    /// - 前提: 下位の API を呼ぶ前に呼び、返した値をそのまま使う（取り直さない）
    /// - 引数: `instance_display` は instance の側のディスプレイ
    /// - 戻り値: 照らし終えたウィンドウと、あればディスプレイの生の値。取り出しの口は 1 回ずつだけ呼ぶ
    /// - エラー: 取り出せない・null・ディスプレイの不足や食い違いは `InvalidArgument`
    #[doc(hidden)]
    pub fn __resolve(
        &self,
        instance_display: Option<DisplayHandle<'_>>,
    ) -> Result<(RawWindow, Option<RawDisplay>), ContractError> {
        let window: &dyn HasWindowHandle = match &self.window {
            WindowSource::Borrowed(window) => *window,
            WindowSource::Owned(window) => window.as_ref(),
        };
        let window = window
            .window_handle()
            .map_err(|error| unavailable("window", &error))?
            .raw();
        let display = match self.display {
            Some(display) => Some(
                display
                    .display_handle()
                    .map_err(|error| unavailable("display", &error))?
                    .raw(),
            ),
            None => None,
        };
        check_handles(window, display, instance_display.map(|handle| handle.raw()))
    }
}

impl fmt::Debug for SurfaceSource<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceSource").finish_non_exhaustive()
    }
}

/// 作成元の誤りの値。
fn invalid(reason: impl fmt::Display) -> ContractError {
    ContractError::InvalidArgument(format!("surface source: {reason}"))
}

/// ハンドルを取り出せないときの値。元の誤りの文は後ろに残す。
fn unavailable(handle: &str, error: &ContractError) -> ContractError {
    invalid(format_args!("failed to get the {handle} handle: {error}"))
}

/// 生の値を、null、ディスプレイの不足、2 つの側の食い違い、種類の食い違いの順に照らす。
fn check_handles(
    window: RawWindow,
    source_display: Option<RawDisplay>,
    instance_display: Option<RawDisplay>,
) -> Result<(RawWindow, Option<RawDisplay>), ContractError> {
    let window_is_null = match window {
        RawWindow::AppKit { ns_view } => ns_view.is_null(),
        RawWindow::Wayland { surface } => surface.is_null(),
    };
    if window_is_null {
        return Err(invalid("the window handle is null"));
    }
    let is_null =
        |display| matches!(display, Some(RawDisplay::Wayland { display }) if display.is_null());
    if is_null(source_display) {
        return Err(invalid("the display handle of the source is null"));
    }
    if is_null(instance_display) {
        return Err(invalid("the display handle of the instance is null"));
    }
    let display = source_display.or(instance_display);
    if display.is_none() && matches!(window, RawWindow::Wayland { .. }) {
        return Err(invalid(
            "the window needs a display handle, but neither the source nor the instance has one",
        ));
    }
    if source_display.is_some() && instance_display.is_some() && source_display != instance_display
    {
        return Err(invalid(
            "the display handles of the source and the instance differ",
        ));
    }
    match (window, display) {
        (RawWindow::AppKit { .. }, None | Some(RawDisplay::AppKit))
        | (RawWindow::Wayland { .. }, Some(RawDisplay::Wayland { .. })) => Ok((window, display)),
        _ => Err(invalid(
            "the window handle and the display handle are for different window systems",
        )),
    }
}

/// 背後実装が表示先に持たせる下位の表示先。下位の API の呼び出しと資源だけを持つ。
///
/// 照らしの順と状態の移り変わりは [`Surface`] が持つ。device は `Surface` が包みを 1 段外して渡す。
///
/// 実装する側の約束:
/// - `accept_device` は、自分の型でない device と、別の instance の device を `InvalidArgument` で断る。受けるときは、
///   その device の識別子（取得したテクスチャの `__backend_device_id` になる値）を返す。
/// - 取得した画像は、`acquire` が受けた表示先の枠の識別子と取得の番号の組で自分の表に持つ。表示・読み戻しなど、
///   取得したテクスチャを使う操作は、値の印を信じず、値の組を自分の表と照らす。値の世代と device の識別子は、
///   `configure` が受けた device の `generation()` と、その device に `accept_device` が返す値になる。
///   `accept_device` は同じ device に同じ値を返す。
/// - `discard` は、表に無い番号（表示した後など）と、ロストの後は何もしない。表示先の枠の識別子は渡さない。
///   下位の表示先は 1 つの [`Surface`] だけが持ち、取得の番号はその中で重ならない。
/// - [`Surface`] は、落ちるときに手放していない取得があれば、下位の表示先を落とす前に `discard` を呼ぶ。
///   取得したテクスチャの値が残っていても呼ぶので、その後に値を使う操作は表に無いとして断る。
/// - `acquire` と `discard` の既定の本体は、未実装の値を返さない。どちらも `configure` が成功した後にしか呼ばれず、
///   `configure` の既定の本体は失敗するので、設定を実装しない下位では呼ばれない。`configure` を実装する下位は、
///   この 2 つも実装する。
/// - 失敗の文に機材の識別子を載せない。
///
/// 既定の本体を持つ操作を実装しない背後実装では、`Surface` の操作は `UnsupportedExtensionDefault` を返す。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendSurface: Send + Sync {
    /// `device` をこの表示先で使えるかを照らし、device の識別子を返す。
    fn accept_device(&self, _device: &dyn Device) -> Result<u64, ContractError> {
        Err(not_implemented("accept_surface_device"))
    }

    /// 設定した device をロストと分かっていれば、その世代を返す。下位の API を呼ばない。
    fn lost_generation(&self) -> Option<u64> {
        None
    }

    /// 下位が報告した能力。表示モードと合成の方式は具体の値を返せばよい（`Auto` の値は `Surface` が足す）。
    fn capabilities(&self, _device: &dyn Device) -> Result<SurfaceCapabilities, ContractError> {
        Err(not_implemented("surface_capabilities"))
    }

    /// 遅延の回数の下限と上限。
    fn frame_latency_range(&self, _device: &dyn Device) -> Result<(u32, u32), ContractError> {
        Err(not_implemented("surface_frame_latency_range"))
    }

    /// 照らし終えた設定（`Auto` の値は含まない）を当てる。
    fn configure(
        &mut self,
        _device: &dyn Device,
        _config: &SurfaceConfiguration,
    ) -> Result<(), ContractError> {
        Err(not_implemented("configure_surface"))
    }

    /// 次の画像を取得する。`Success`・`Suboptimal` のときだけ画像を持つ。`Err` はロストした device の世代。
    fn acquire(
        &mut self,
        _surface_id: u64,
        _acquisition: u64,
    ) -> Result<CurrentSurfaceTexture<()>, u64> {
        Ok(CurrentSurfaceTexture::Validation)
    }

    /// 取得した画像を手放す。
    fn discard(&mut self, _acquisition: u64) {}
}

/// 下位の表示先が操作を持たないときの値。
fn not_implemented(op: &'static str) -> ContractError {
    ContractError::UnsupportedExtensionDefault { op }
}

/// 表示先。下位の表示先、作成元、instance を持つ所有の値で、複製できない。
///
/// 落ちる順は、下位の表示先、作成元（受け取って持つウィンドウを含む）、instance。
///
/// 作成元が借りたウィンドウは、表示先より先に手放せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_contract::surface::{HasWindowHandle, Surface, SurfaceSource};
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
/// use fandhe_silicon_core::error::ContractError;
///
/// struct Window;
/// impl HasWindowHandle for Window {
///     fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
///         Err(ContractError::InvalidArgument("closed".into()))
///     }
/// }
///
/// fn check(create: impl for<'w> FnOnce(SurfaceSource<'w>) -> Surface<'w>) {
///     let window = Window;
///     let surface = create(SurfaceSource::from_window(&window));
///     drop(window);
///     drop(surface);
/// }
/// ```
///
/// ```
/// use fandhe_silicon_contract::surface::{HasWindowHandle, Surface, SurfaceSource};
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
/// use fandhe_silicon_core::error::ContractError;
///
/// struct Window;
/// impl HasWindowHandle for Window {
///     fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
///         Err(ContractError::InvalidArgument("closed".into()))
///     }
/// }
///
/// fn check(create: impl for<'w> FnOnce(SurfaceSource<'w>) -> Surface<'w>) {
///     let window = Window;
///     let surface = create(SurfaceSource::from_window(&window));
///     drop(surface);
///     drop(window);
/// }
/// ```
///
/// ```compile_fail,E0599
/// use fandhe_silicon_contract::surface::Surface;
///
/// fn duplicate(surface: Surface<'_>) {
///     let copy = surface.clone();
/// }
/// ```
pub struct Surface<'w> {
    // 欄の並びが落ちる順になるので、並べ替えない。
    /// 背後実装ごとの下位の表示先。束ねた順。
    backends: Vec<(BackendKind, Box<dyn __BackendSurface>)>,
    _source: SurfaceSource<'w>,
    _instance: Arc<dyn Send + Sync>,
    errors: Vec<BackendError>,
    /// 設定と取得の状態。
    state: operations::State,
}

impl<'w> Surface<'w> {
    /// 背後実装向けの組み立ての口。契約の利用側は使わない。
    #[doc(hidden)]
    pub fn __backend_new(
        backends: Vec<(BackendKind, Box<dyn __BackendSurface>)>,
        errors: Vec<BackendError>,
        source: SurfaceSource<'w>,
        instance: Arc<dyn Send + Sync>,
    ) -> Self {
        Self {
            backends,
            _source: source,
            _instance: instance,
            errors,
            state: operations::State::new(),
        }
    }

    /// 表示先を作れなかった背後実装と理由。束ねた順で、全部で作れたときは空。
    pub fn backend_errors(&self) -> &[BackendError] {
        &self.errors
    }
}

impl fmt::Debug for Surface<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Surface").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use core::ffi::c_void;
    use core::ptr::{null_mut, without_provenance_mut};
    use std::sync::Mutex;

    use super::*;

    fn pointer(address: usize) -> *mut c_void {
        without_provenance_mut(address)
    }

    fn appkit_window() -> RawWindow {
        RawWindow::AppKit {
            ns_view: pointer(1),
        }
    }

    fn wayland_window() -> RawWindow {
        RawWindow::Wayland {
            surface: pointer(2),
        }
    }

    fn wayland_display(address: usize) -> RawDisplay {
        RawDisplay::Wayland {
            display: pointer(address),
        }
    }

    fn message(
        window: RawWindow,
        source: Option<RawDisplay>,
        instance: Option<RawDisplay>,
    ) -> String {
        match check_handles(window, source, instance) {
            Err(ContractError::InvalidArgument(message)) => message,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    const NULL_WINDOW: &str = "surface source: the window handle is null";
    const NULL_SOURCE_DISPLAY: &str = "surface source: the display handle of the source is null";
    const NULL_INSTANCE_DISPLAY: &str =
        "surface source: the display handle of the instance is null";
    const NO_DISPLAY: &str = concat!(
        "surface source: the window needs a display handle, ",
        "but neither the source nor the instance has one",
    );
    const DIFFERENT_DISPLAYS: &str =
        "surface source: the display handles of the source and the instance differ";
    const DIFFERENT_SYSTEMS: &str = concat!(
        "surface source: the window handle and the display handle ",
        "are for different window systems",
    );

    #[test]
    fn null_window_is_rejected() {
        let appkit = RawWindow::AppKit {
            ns_view: null_mut(),
        };
        let wayland = RawWindow::Wayland {
            surface: null_mut(),
        };
        assert_eq!(message(appkit, None, None), NULL_WINDOW);
        assert_eq!(
            message(wayland, Some(wayland_display(3)), None),
            NULL_WINDOW
        );
    }

    #[test]
    fn null_display_is_rejected_on_both_sides() {
        let null = Some(wayland_display(0));
        let valid = Some(wayland_display(3));
        assert_eq!(message(wayland_window(), null, valid), NULL_SOURCE_DISPLAY);
        assert_eq!(
            message(wayland_window(), valid, null),
            NULL_INSTANCE_DISPLAY
        );
    }

    #[test]
    fn missing_display_is_rejected() {
        assert_eq!(message(wayland_window(), None, None), NO_DISPLAY);
    }

    #[test]
    fn different_displays_are_rejected() {
        assert_eq!(
            message(
                wayland_window(),
                Some(wayland_display(3)),
                Some(wayland_display(4))
            ),
            DIFFERENT_DISPLAYS
        );
    }

    #[test]
    fn different_window_systems_are_rejected() {
        assert_eq!(
            message(wayland_window(), Some(RawDisplay::AppKit), None),
            DIFFERENT_SYSTEMS
        );
        assert_eq!(
            message(appkit_window(), None, Some(wayland_display(3))),
            DIFFERENT_SYSTEMS
        );
    }

    #[test]
    fn the_earlier_cause_wins() {
        let null_window = RawWindow::Wayland {
            surface: null_mut(),
        };
        let null = Some(wayland_display(0));
        // null のウィンドウは、null のディスプレイと不足より先。
        assert_eq!(message(null_window, null, None), NULL_WINDOW);
        assert_eq!(message(null_window, None, None), NULL_WINDOW);
        // null は、2 つの側の食い違いと種類の食い違いより先。
        assert_eq!(
            message(appkit_window(), null, Some(RawDisplay::AppKit)),
            NULL_SOURCE_DISPLAY
        );
        // 2 つの側の食い違いは、種類の食い違いより先。
        assert_eq!(
            message(
                wayland_window(),
                Some(RawDisplay::AppKit),
                Some(wayland_display(3))
            ),
            DIFFERENT_DISPLAYS
        );
    }

    #[test]
    fn valid_pairs_pass() {
        let appkit = Some(RawDisplay::AppKit);
        let wayland = Some(wayland_display(3));
        for (window, source, instance, expected) in [
            (appkit_window(), None, None, None),
            (appkit_window(), appkit, appkit, appkit),
            (wayland_window(), wayland, None, wayland),
            (wayland_window(), None, wayland, wayland),
            (wayland_window(), wayland, wayland, wayland),
        ] {
            assert_eq!(
                check_handles(window, source, instance),
                Ok((window, expected))
            );
        }
    }

    /// 取り出しに必ず失敗するウィンドウ兼ディスプレイ。
    struct Closed;

    impl HasWindowHandle for Closed {
        fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
            Err(ContractError::DeviceMismatch)
        }
    }

    impl HasDisplayHandle for Closed {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, ContractError> {
            Err(ContractError::Timeout)
        }
    }

    #[test]
    fn unavailable_window_handle_is_invalid_argument() {
        let source = SurfaceSource::from_window(&Closed);
        assert_eq!(
            source.__resolve(None),
            Err(ContractError::InvalidArgument(format!(
                "surface source: failed to get the window handle: {}",
                ContractError::DeviceMismatch
            )))
        );
    }

    #[test]
    fn unavailable_window_is_reported_before_the_display() {
        let source = SurfaceSource::from_display_and_window(&Closed, &Closed);
        let Err(ContractError::InvalidArgument(message)) = source.__resolve(None) else {
            panic!("expected InvalidArgument");
        };
        assert!(
            message.starts_with("surface source: failed to get the window handle: "),
            "{message}"
        );
    }

    type Log = Arc<Mutex<Vec<&'static str>>>;

    /// 落ちたときに名前を記録する値。
    struct Recorder(Log, &'static str);

    impl Drop for Recorder {
        fn drop(&mut self) {
            self.0.lock().unwrap().push(self.1);
        }
    }

    impl __BackendSurface for Recorder {}

    impl HasWindowHandle for Recorder {
        fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
            Err(ContractError::DeviceMismatch)
        }
    }

    #[test]
    fn surface_drops_backend_then_source_then_instance() {
        let log = Log::default();
        let source = SurfaceSource::from_window_without_display(Recorder(log.clone(), "window"));
        assert_eq!(format!("{source:?}"), "SurfaceSource { .. }");
        let surface = Surface::__backend_new(
            vec![(
                BackendKind::Metal,
                Box::new(Recorder(log.clone(), "backend")) as Box<dyn __BackendSurface>,
            )],
            Vec::new(),
            source,
            Arc::new(Recorder(log.clone(), "instance")),
        );
        assert_eq!(format!("{surface:?}"), "Surface { .. }");
        assert!(log.lock().unwrap().is_empty());
        drop(surface);
        assert_eq!(*log.lock().unwrap(), ["backend", "window", "instance"]);
    }

    #[test]
    fn source_and_surface_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SurfaceSource<'static>>();
        assert_send_sync::<Surface<'static>>();
    }
}
