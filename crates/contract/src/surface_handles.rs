//! 表示先の作成元が受ける、ウィンドウとディスプレイの生の値と、借りたハンドルの型（TASK-654）。
//!
//! 生の値は番地を持つだけで、この crate はたどらない。借りたハンドルを作る口は無い。

#![forbid(unsafe_code)]

use core::ffi::c_void;
use core::fmt;
use core::marker::PhantomData;

/// ウィンドウの生の値。番地は null も入る。
///
/// `Debug` は種類の名前だけを出し、番地を出さない。
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RawWindow {
    /// AppKit の view。
    AppKit {
        /// view の番地。
        ns_view: *mut c_void,
    },
    /// Wayland の surface。
    Wayland {
        /// surface の番地。
        surface: *mut c_void,
    },
}

impl fmt::Debug for RawWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AppKit { .. } => "AppKit",
            Self::Wayland { .. } => "Wayland",
        })
    }
}

/// ディスプレイの生の値。番地は null も入る。
///
/// `Debug` は種類の名前だけを出し、番地を出さない。
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RawDisplay {
    /// AppKit。渡す値は無い。
    AppKit,
    /// Wayland の display。
    Wayland {
        /// display の番地。
        display: *mut c_void,
    },
}

impl fmt::Debug for RawDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AppKit => "AppKit",
            Self::Wayland { .. } => "Wayland",
        })
    }
}

/// `'a` の間だけ借りたウィンドウのハンドル。
///
/// 欄は非公開で、作る口は無い。生ポインタを持つので `Send` と `Sync` を持たない。
///
/// ```compile_fail,E0451
/// use core::marker::PhantomData;
/// use fandhe_silicon_contract::surface_handles::{RawWindow, WindowHandle};
///
/// let raw = RawWindow::AppKit { ns_view: core::ptr::null_mut() };
/// let handle = WindowHandle { raw, lifetime: PhantomData };
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
///
/// fn requires_send<T: Send>() {}
/// requires_send::<WindowHandle<'static>>();
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_contract::surface_handles::WindowHandle;
///
/// fn requires_sync<T: Sync>() {}
/// requires_sync::<WindowHandle<'static>>();
/// ```
#[derive(Clone, Copy, Debug)]
pub struct WindowHandle<'a> {
    raw: RawWindow,
    lifetime: PhantomData<&'a ()>,
}

impl WindowHandle<'_> {
    /// 持っている生の値。
    pub fn raw(&self) -> RawWindow {
        self.raw
    }
}

/// `'a` の間だけ借りたディスプレイのハンドル。
///
/// 欄は非公開で、作る口は無い。生ポインタを持つ型を含むので `Send` と `Sync` を持たない。
///
/// ```compile_fail,E0451
/// use core::marker::PhantomData;
/// use fandhe_silicon_contract::surface_handles::{DisplayHandle, RawDisplay};
///
/// let handle = DisplayHandle { raw: RawDisplay::AppKit, lifetime: PhantomData };
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_contract::surface_handles::DisplayHandle;
///
/// fn requires_send<T: Send>() {}
/// requires_send::<DisplayHandle<'static>>();
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_contract::surface_handles::DisplayHandle;
///
/// fn requires_sync<T: Sync>() {}
/// requires_sync::<DisplayHandle<'static>>();
/// ```
#[derive(Clone, Copy, Debug)]
pub struct DisplayHandle<'a> {
    raw: RawDisplay,
    lifetime: PhantomData<&'a ()>,
}

impl DisplayHandle<'_> {
    /// 持っている生の値。
    pub fn raw(&self) -> RawDisplay {
        self.raw
    }
}

// 借りたハンドルの値が要る試験は、非公開の欄に届くこの子の module にだけ置く。
#[cfg(test)]
mod tests {
    use core::ptr::without_provenance_mut;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use fandhe_silicon_core::error::ContractError;

    use super::*;
    use crate::surface::{HasDisplayHandle, HasWindowHandle, SurfaceSource};

    /// 決めた生の値を返し、呼ばれた回数を数えるウィンドウ兼ディスプレイ。番地は整数で持つ。
    struct Target {
        window: usize,
        display: usize,
        window_calls: AtomicUsize,
        display_calls: AtomicUsize,
    }

    impl Target {
        fn new(window: usize, display: usize) -> Self {
            Self {
                window,
                display,
                window_calls: AtomicUsize::new(0),
                display_calls: AtomicUsize::new(0),
            }
        }

        fn raw_window(&self) -> RawWindow {
            RawWindow::Wayland {
                surface: without_provenance_mut(self.window),
            }
        }

        fn raw_display(&self) -> RawDisplay {
            RawDisplay::Wayland {
                display: without_provenance_mut(self.display),
            }
        }

        fn calls(&self) -> (usize, usize) {
            (
                self.window_calls.load(Ordering::Relaxed),
                self.display_calls.load(Ordering::Relaxed),
            )
        }
    }

    impl HasWindowHandle for Target {
        fn window_handle(&self) -> Result<WindowHandle<'_>, ContractError> {
            self.window_calls.fetch_add(1, Ordering::Relaxed);
            Ok(WindowHandle {
                raw: self.raw_window(),
                lifetime: PhantomData,
            })
        }
    }

    impl HasDisplayHandle for Target {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, ContractError> {
            self.display_calls.fetch_add(1, Ordering::Relaxed);
            Ok(DisplayHandle {
                raw: self.raw_display(),
                lifetime: PhantomData,
            })
        }
    }

    fn display_of(raw: RawDisplay) -> DisplayHandle<'static> {
        DisplayHandle {
            raw,
            lifetime: PhantomData,
        }
    }

    #[test]
    fn handles_return_the_raw_value_and_hide_the_address_in_debug() {
        let target = Target::new(0x1234, 0x5678);
        let window = target.window_handle().unwrap();
        let display = target.display_handle().unwrap();
        assert!(window.raw() == target.raw_window());
        assert!(display.raw() == target.raw_display());
        assert_eq!(format!("{:?}", window.raw()), "Wayland");
        assert_eq!(format!("{:?}", display.raw()), "Wayland");
        for text in [format!("{window:?}"), format!("{display:?}")] {
            assert!(text.contains("Wayland"), "{text}");
            assert!(!text.contains("1234") && !text.contains("5678"), "{text}");
        }
    }

    #[test]
    fn borrowed_window_uses_the_instance_display() {
        let target = Target::new(1, 2);
        let source = SurfaceSource::from_window(&target);
        let resolved = source.__resolve(Some(display_of(target.raw_display())));
        assert_eq!(
            resolved,
            Ok((target.raw_window(), Some(target.raw_display())))
        );
        assert_eq!(target.calls(), (1, 0));
    }

    #[test]
    fn borrowed_display_and_window_take_each_handle_once() {
        let target = Target::new(1, 2);
        let source = SurfaceSource::from_display_and_window(&target, &target);
        assert_eq!(
            source.__resolve(None),
            Ok((target.raw_window(), Some(target.raw_display())))
        );
        assert_eq!(target.calls(), (1, 1));
    }

    #[test]
    fn owned_window_uses_the_instance_display() {
        let target = Target::new(1, 2);
        let expected = (target.raw_window(), Some(target.raw_display()));
        let display = display_of(target.raw_display());
        let source = SurfaceSource::from_window_without_display(target);
        assert_eq!(source.__resolve(Some(display)), Ok(expected));
    }

    /// 取り出しに必ず失敗するディスプレイ。
    struct NoDisplay;

    impl HasDisplayHandle for NoDisplay {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, ContractError> {
            Err(ContractError::Timeout)
        }
    }

    #[test]
    fn unavailable_display_handle_is_invalid_argument() {
        let target = Target::new(1, 2);
        let source = SurfaceSource::from_display_and_window(&NoDisplay, &target);
        assert_eq!(
            source.__resolve(Some(display_of(target.raw_display()))),
            Err(ContractError::InvalidArgument(format!(
                "surface source: failed to get the display handle: {}",
                ContractError::Timeout
            )))
        );
    }

    #[test]
    fn unavailable_display_is_reported_before_a_null_window() {
        let target = Target::new(0, 2);
        let source = SurfaceSource::from_display_and_window(&NoDisplay, &target);
        assert!(matches!(
            source.__resolve(None),
            Err(ContractError::InvalidArgument(message))
                if message.starts_with("surface source: failed to get the display handle: ")
        ));
    }

    #[test]
    fn null_handles_from_the_traits_are_rejected() {
        for (window, display) in [(0, 2), (1, 0)] {
            let target = Target::new(window, display);
            let source = SurfaceSource::from_display_and_window(&target, &target);
            assert!(matches!(
                source.__resolve(None),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }
}
