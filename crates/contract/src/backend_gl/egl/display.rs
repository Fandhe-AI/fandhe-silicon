//! EGL の display を得る経路の選択（TASK-2597 のポインタ）。
//!
//! EGL の関数もネイティブのポインタも持たない。ウィンドウシステムの種類、display なしで読める拡張の文字列、
//! `eglGetPlatformDisplay` の有無、instance の旗から、呼び出しを 1 つ選ぶ。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use fandhe_silicon_core::instance_flags::InstanceFlags;

const EGL_PLATFORM_X11: u32 = 0x31D5;
const EGL_PLATFORM_WAYLAND: u32 = 0x31D8;
const EGL_PLATFORM_XCB: u32 = 0x31DC;
const EGL_PLATFORM_XCB_SCREEN: isize = 0x31DE;
const EGL_PLATFORM_SURFACELESS: u32 = 0x31DD;
const EGL_PLATFORM_ANGLE: u32 = 0x3202;
const EGL_PLATFORM_ANGLE_DEBUG_LAYERS_ENABLED: isize = 0x3451;
const EGL_PLATFORM_ANGLE_NATIVE_PLATFORM_TYPE: isize = 0x348F;

/// 呼び手が渡したウィンドウシステムの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WindowSystem {
    /// Wayland。
    Wayland,
    /// Xlib。
    Xlib,
    /// XCB。
    Xcb {
        /// screen の番号。
        screen: i32,
    },
}

/// display を得る経路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::backend_gl) enum Route {
    /// Wayland の display。
    Wayland,
    /// Xlib の display。
    X11,
    /// ANGLE を通した Xlib の display。
    AngleX11 {
        /// ANGLE の debug layers を有効にするか。
        debug_layers: bool,
    },
    /// XCB の接続。
    Xcb {
        /// screen の番号。
        screen: i32,
    },
    /// ウィンドウシステムを使わない display。
    Surfaceless,
    /// `eglGetDisplay` の既定の display。
    Default,
}

/// `eglGetPlatformDisplay` に渡す platform と属性。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PlatformRequest {
    /// platform の番号。
    pub(super) platform: u32,
    /// 属性の名前と値の組。終わりの印は含まない。
    pub(super) attributes: Vec<(isize, isize)>,
}

impl Route {
    /// `eglGetPlatformDisplay` に渡す値。`Default` は `eglGetDisplay` を使うので `None`。
    pub(super) fn platform_request(self) -> Option<PlatformRequest> {
        let (platform, attributes) = match self {
            Self::Wayland => (EGL_PLATFORM_WAYLAND, vec![]),
            Self::X11 => (EGL_PLATFORM_X11, vec![]),
            Self::AngleX11 { debug_layers } => (
                EGL_PLATFORM_ANGLE,
                vec![
                    (
                        EGL_PLATFORM_ANGLE_NATIVE_PLATFORM_TYPE,
                        attribute(EGL_PLATFORM_X11),
                    ),
                    (
                        EGL_PLATFORM_ANGLE_DEBUG_LAYERS_ENABLED,
                        isize::from(debug_layers),
                    ),
                ],
            ),
            Self::Xcb { screen } => (
                EGL_PLATFORM_XCB,
                vec![(EGL_PLATFORM_XCB_SCREEN, attribute(screen))],
            ),
            Self::Surfaceless => (EGL_PLATFORM_SURFACELESS, vec![]),
            Self::Default => return None,
        };
        Some(PlatformRequest {
            platform,
            attributes,
        })
    }
}

/// 属性の値の型（`EGLAttrib`）にする。
fn attribute<T>(value: T) -> isize
where
    isize: TryFrom<T, Error: std::fmt::Debug>,
{
    isize::try_from(value).expect("the value fits in EGLAttrib")
}

/// `eglGetPlatformDisplay` が無いので、選んだ経路の display を得られない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NoPlatformDisplay;

/// display を得る経路を選ぶ。
///
/// `extensions` は display なしで読んだ拡張の文字列（空白区切り。読めなければ空）、`has_platform_display` は
/// `eglGetPlatformDisplay` を呼べるか。ウィンドウシステムの経路に当てはまらず、surfaceless の拡張があるのに
/// `eglGetPlatformDisplay` が無いときは、既定の display に替えずに失敗にする。
pub(super) fn select(
    window: Option<WindowSystem>,
    extensions: &str,
    has_platform_display: bool,
    flags: InstanceFlags,
) -> Result<Route, NoPlatformDisplay> {
    let has = |name: &str| extensions.split_ascii_whitespace().any(|e| e == name);
    if has_platform_display {
        match window {
            Some(WindowSystem::Wayland) if has("EGL_EXT_platform_wayland") => {
                return Ok(Route::Wayland);
            }
            Some(WindowSystem::Xlib) if has("EGL_EXT_platform_x11") => return Ok(Route::X11),
            Some(WindowSystem::Xlib) if has("EGL_ANGLE_platform_angle") => {
                return Ok(Route::AngleX11 {
                    debug_layers: flags.contains(InstanceFlags::VALIDATION),
                });
            }
            Some(WindowSystem::Xcb { screen }) if has("EGL_EXT_platform_xcb") => {
                return Ok(Route::Xcb { screen });
            }
            _ => {}
        }
    }
    if !has("EGL_MESA_platform_surfaceless") {
        return Ok(Route::Default);
    }
    if has_platform_display {
        Ok(Route::Surfaceless)
    } else {
        Err(NoPlatformDisplay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAYLAND: Option<WindowSystem> = Some(WindowSystem::Wayland);
    const XLIB: Option<WindowSystem> = Some(WindowSystem::Xlib);
    const XCB: Option<WindowSystem> = Some(WindowSystem::Xcb { screen: 3 });
    const WINDOW_EXTENSIONS: &str = concat!(
        "EGL_EXT_platform_wayland EGL_EXT_platform_x11 ",
        "EGL_ANGLE_platform_angle EGL_EXT_platform_xcb"
    );

    /// 旗なしで選ぶ。
    fn route(window: Option<WindowSystem>, extensions: &str, has: bool) -> Option<Route> {
        select(window, extensions, has, InstanceFlags::empty()).ok()
    }

    #[test]
    fn each_window_system_uses_its_own_extension() {
        let all = &format!("{WINDOW_EXTENSIONS} EGL_MESA_platform_surfaceless");
        assert_eq!(route(WAYLAND, all, true), Some(Route::Wayland));
        assert_eq!(route(XLIB, all, true), Some(Route::X11));
        assert_eq!(route(XCB, all, true), Some(Route::Xcb { screen: 3 }));
        assert_eq!(route(None, all, true), Some(Route::Surfaceless));
    }

    #[test]
    fn a_window_system_without_its_extension_falls_to_surfaceless_or_default() {
        for (window, others) in [
            (WAYLAND, "EGL_EXT_platform_x11 EGL_EXT_platform_xcb"),
            (XLIB, "EGL_EXT_platform_wayland EGL_EXT_platform_xcb"),
            (
                XCB,
                "EGL_EXT_platform_x11 EGL_ANGLE_platform_angle EGL_EXT_platform_wayland",
            ),
            (None, "EGL_EXT_platform_wayland EGL_EXT_platform_x11"),
        ] {
            assert_eq!(
                route(window, others, true),
                Some(Route::Default),
                "{window:?}"
            );
            let surfaceless = format!("{others} EGL_MESA_platform_surfaceless");
            assert_eq!(
                route(window, &surfaceless, true),
                Some(Route::Surfaceless),
                "{window:?}"
            );
        }
    }

    #[test]
    fn angle_is_used_only_without_the_x11_extension_and_follows_the_flag() {
        let angle = "EGL_ANGLE_platform_angle EGL_MESA_platform_surfaceless";
        for (flags, debug_layers) in [
            (InstanceFlags::empty(), false),
            (InstanceFlags::DEBUG, false),
            (InstanceFlags::VALIDATION, true),
        ] {
            assert_eq!(
                select(XLIB, angle, true, flags),
                Ok(Route::AngleX11 { debug_layers })
            );
        }
        let both = "EGL_ANGLE_platform_angle EGL_EXT_platform_x11";
        assert_eq!(route(XLIB, both, true), Some(Route::X11));
    }

    #[test]
    fn without_the_platform_function_only_the_default_display_is_left() {
        for window in [WAYLAND, XLIB, XCB, None] {
            assert_eq!(
                route(window, WINDOW_EXTENSIONS, false),
                Some(Route::Default)
            );
            let surfaceless = format!("{WINDOW_EXTENSIONS} EGL_MESA_platform_surfaceless");
            assert_eq!(
                select(window, &surfaceless, false, InstanceFlags::empty()),
                Err(NoPlatformDisplay)
            );
        }
    }

    #[test]
    fn extension_names_are_compared_whole() {
        for extensions in [
            "",
            "EGL_EXT_platform_wayland2",
            "XEGL_EXT_platform_wayland",
            "EGL_MESA_platform_surfaceless_x",
        ] {
            assert_eq!(
                route(WAYLAND, extensions, true),
                Some(Route::Default),
                "{extensions}"
            );
        }
    }

    #[test]
    fn each_route_has_its_platform_and_attributes() {
        let request = |route: Route| route.platform_request().map(|r| (r.platform, r.attributes));
        assert_eq!(request(Route::Wayland), Some((0x31D8, vec![])));
        assert_eq!(request(Route::X11), Some((0x31D5, vec![])));
        for (debug_layers, value) in [(false, 0), (true, 1)] {
            assert_eq!(
                request(Route::AngleX11 { debug_layers }),
                Some((0x3202, vec![(0x348F, 0x31D5), (0x3451, value)]))
            );
        }
        for screen in [0, 3, -1] {
            assert_eq!(
                request(Route::Xcb {
                    screen: i32::try_from(screen).unwrap()
                }),
                Some((0x31DC, vec![(0x31DE, screen)]))
            );
        }
        assert_eq!(request(Route::Surfaceless), Some((0x31DD, vec![])));
        assert_eq!(request(Route::Default), None);
    }
}
