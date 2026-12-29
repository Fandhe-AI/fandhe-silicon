//! EGL の display を得る経路の選択と、取得の流れ（TASK-2597 のポインタ）。
//!
//! EGL の関数もネイティブのポインタも持たない。ウィンドウシステムの種類、display なしで読める拡張の文字列、
//! `eglGetPlatformDisplay` の有無、instance の旗から、呼び出しを 1 つ選ぶ。呼び出しは `DisplayCalls` を通す。

#![forbid(unsafe_code)]

use std::fmt::Debug;

use fandhe_silicon_core::error::ContractError;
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
    isize: TryFrom<T, Error: Debug>,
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

/// display を得るまでの失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backend_gl) enum OpenFailure {
    /// EGL のライブラリを開けない。中は、試した名前と原因の組。
    Library(Vec<(&'static str, String)>),
    /// Apple の target なので、EGL のライブラリを開いていない。
    AppleTarget,
    /// 経路に要る `eglGetPlatformDisplay` が無い。
    NoPlatformDisplay,
    /// display を得る呼び出しが display を返さなかった。
    Display {
        /// 選んだ経路。
        route: Route,
        /// 直後の `eglGetError` の番号。display が無いだけのときは成功の番号（`0x3000`）になりうる。
        code: i32,
    },
}

impl From<NoPlatformDisplay> for OpenFailure {
    fn from(_: NoPlatformDisplay) -> Self {
        Self::NoPlatformDisplay
    }
}

impl From<OpenFailure> for ContractError {
    fn from(failure: OpenFailure) -> Self {
        Self::DeviceUnavailable(match failure {
            // 原因の文は読み込みの側のもので、利用者の名前を含むパスが入りうる。理由には、こちらで決めた名前だけを載せる。
            OpenFailure::Library(causes) => {
                let names: Vec<_> = causes.iter().map(|(name, _)| *name).collect();
                format!("unable to open libEGL: tried {names:?}")
            }
            OpenFailure::AppleTarget => {
                "no usable GL adapter: libEGL is not opened on Apple targets".into()
            }
            OpenFailure::NoPlatformDisplay => {
                "failed to get MESA surfaceless display: eglGetPlatformDisplay is missing".into()
            }
            OpenFailure::Display { route, code } => {
                let display = match route {
                    Route::Wayland => "Wayland",
                    Route::X11 => "X11",
                    Route::AngleX11 { .. } => "Angle",
                    Route::Xcb { .. } => "XCB",
                    Route::Surfaceless => "MESA surfaceless",
                    Route::Default => "default",
                };
                format!("failed to get {display} display: {route:?}: eglGetError {code:#06X}")
            }
        })
    }
}

/// 開く EGL のライブラリの名前。前から試す。
pub(super) fn library_names(apple: bool) -> &'static [&'static str] {
    if apple {
        &["libEGL.dylib"]
    } else {
        &["libEGL.so.1", "libEGL.so"]
    }
}

/// `names` を前から `open` で開き、最初に開けたものを返す。全部だめなら、全部の原因を返す。
pub(super) fn open_first<T, E: Debug>(
    names: &[&'static str],
    mut open: impl FnMut(&'static str) -> Result<T, E>,
) -> Result<T, OpenFailure> {
    let mut causes = Vec::new();
    for &name in names {
        match open(name) {
            Ok(opened) => return Ok(opened),
            Err(error) => causes.push((name, format!("{error:?}"))),
        }
    }
    Err(OpenFailure::Library(causes))
}

/// 製品の道で EGL のライブラリを開く入口。`apple` が真の target では、どの名前も `open` に渡さない。
pub(super) fn open_library<T, E: Debug>(
    apple: bool,
    open: impl FnMut(&'static str) -> Result<T, E>,
) -> Result<T, OpenFailure> {
    if apple {
        return Err(OpenFailure::AppleTarget);
    }
    open_first(library_names(apple), open)
}

/// display を得るのに使う EGL の呼び出し。
pub(super) trait DisplayCalls {
    /// 得た display。
    type Display;

    /// display なしで読む拡張の文字列。読めなければ `None`。
    fn client_extensions(&self) -> Option<String>;

    /// `eglGetPlatformDisplay` を呼べるか。
    fn has_platform_display(&self) -> bool;

    /// `route` の display を得る。
    fn display(&self, route: Route) -> Result<Self::Display, OpenFailure>;
}

/// 経路を選び、display を 1 回だけ取りに行く。失敗しても、ほかの経路は試さない。
pub(super) fn open_display<C: DisplayCalls>(
    calls: &C,
    window: Option<WindowSystem>,
    flags: InstanceFlags,
) -> Result<(Route, C::Display), OpenFailure> {
    // 拡張の文字列を持たない実装は、空と同じに扱う。
    let extensions = calls.client_extensions().unwrap_or_default();
    let route = select(window, &extensions, calls.has_platform_display(), flags)?;
    Ok((route, calls.display(route)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_gl::simulation::{Call, EglCall, Failure, Simulation, When};
    use crate::backend_gl::values::{EglValues, SAMPLE};

    /// 値の表を返す模擬。版が 1.5 以上の表だけが `eglGetPlatformDisplay` を持つ。
    struct Simulated {
        simulation: Simulation,
        values: EglValues,
    }

    impl DisplayCalls for Simulated {
        type Display = &'static str;

        fn client_extensions(&self) -> Option<String> {
            self.simulation
                .call_with(Call::Egl(EglCall::QueryString), "client extensions", || {
                    self.values.client_extensions.map(String::from)
                })
                .unwrap_or(None)
        }

        fn has_platform_display(&self) -> bool {
            self.values.version >= (1, 5)
        }

        fn display(&self, route: Route) -> Result<Self::Display, OpenFailure> {
            let (call, args) = match route.platform_request() {
                Some(request) => (
                    EglCall::GetPlatformDisplay,
                    format!("{:#06X} {:X?}", request.platform, request.attributes),
                ),
                None => (EglCall::GetDisplay, "default".to_string()),
            };
            self.simulation
                .call_with(Call::Egl(call), args, || call.function())
                .map_err(|failure| OpenFailure::Display {
                    route,
                    code: i32::try_from(failure.code).unwrap(),
                })
        }
    }

    const V1_4: (i32, i32) = (1, 4);
    const V1_5: (i32, i32) = (1, 5);

    /// 版と拡張の表に、失敗を差し込んだ模擬。
    fn simulated(
        version: (i32, i32),
        client_extensions: Option<&'static str>,
        simulation: Simulation,
    ) -> Simulated {
        Simulated {
            simulation,
            values: EglValues {
                version,
                client_extensions,
                ..SAMPLE.egl.unwrap()
            },
        }
    }

    /// 受けた呼び出しの、関数の名前と引数。
    fn calls_of(egl: &Simulated) -> Vec<(&'static str, String)> {
        let log = egl.simulation.log();
        log.into_iter()
            .map(|logged| (logged.call.function(), logged.args))
            .collect()
    }

    /// 経路ごとの、ウィンドウシステム・拡張・旗・期待の経路・期待の引数。
    type Row = (
        Option<WindowSystem>,
        &'static str,
        InstanceFlags,
        Route,
        &'static str,
    );
    const NO_FLAGS: InstanceFlags = InstanceFlags::empty();
    const PLATFORM_ROWS: [Row; 6] = [
        (
            WAYLAND,
            "EGL_EXT_platform_wayland",
            NO_FLAGS,
            Route::Wayland,
            "0x31D8 []",
        ),
        (
            XLIB,
            "EGL_EXT_platform_x11",
            NO_FLAGS,
            Route::X11,
            "0x31D5 []",
        ),
        (
            XLIB,
            "EGL_ANGLE_platform_angle",
            NO_FLAGS,
            Route::AngleX11 {
                debug_layers: false,
            },
            "0x3202 [(348F, 31D5), (3451, 0)]",
        ),
        (
            XLIB,
            "EGL_ANGLE_platform_angle",
            InstanceFlags::VALIDATION,
            Route::AngleX11 { debug_layers: true },
            "0x3202 [(348F, 31D5), (3451, 1)]",
        ),
        (
            XCB,
            "EGL_EXT_platform_xcb",
            NO_FLAGS,
            Route::Xcb { screen: 3 },
            "0x31DC [(31DE, 3)]",
        ),
        (
            None,
            "EGL_MESA_platform_surfaceless",
            NO_FLAGS,
            Route::Surfaceless,
            "0x31DD []",
        ),
    ];

    #[test]
    fn each_route_makes_one_platform_call() {
        for (window, extensions, flags, route, args) in PLATFORM_ROWS {
            let egl = simulated(V1_5, Some(extensions), Simulation::new());
            let opened = open_display(&egl, window, flags);
            assert_eq!(opened, Ok((route, "eglGetPlatformDisplay")));
            assert_eq!(
                calls_of(&egl),
                [
                    ("eglQueryString", "client extensions".to_string()),
                    ("eglGetPlatformDisplay", args.to_string()),
                ]
            );
        }
    }

    #[test]
    fn a_failed_platform_call_is_returned_without_trying_another_route() {
        let call = Call::Egl(EglCall::GetPlatformDisplay);
        for (window, extensions, flags, route, _) in PLATFORM_ROWS {
            // 後ろは、番号を立てずに display を返さなかったとき。
            for code in [0x300C, 0x3000] {
                let failing = Simulation::new().failing(call, When::Always, code);
                let egl = simulated(V1_5, Some(extensions), failing);
                let code = i32::try_from(code).unwrap();
                let failure = OpenFailure::Display { route, code };
                assert_eq!(open_display(&egl, window, flags), Err(failure));
                assert_eq!(calls_of(&egl).len(), 2);
                assert_eq!(egl.simulation.unused_failures(), Vec::<Failure>::new());
            }
        }
    }

    #[test]
    fn version_1_4_gets_the_default_display_or_fails_for_surfaceless() {
        for (window, extensions, flags, route, _) in PLATFORM_ROWS {
            let egl = simulated(V1_4, Some(extensions), Simulation::new());
            let opened = open_display(&egl, window, flags);
            if route == Route::Surfaceless {
                assert_eq!(opened, Err(OpenFailure::NoPlatformDisplay));
                assert_eq!(calls_of(&egl).len(), 1);
            } else {
                assert_eq!(opened, Ok((Route::Default, "eglGetDisplay")));
            }
        }
    }

    #[test]
    fn unreadable_extensions_leave_the_default_display() {
        let query = Call::Egl(EglCall::QueryString);
        for (extensions, simulation) in [
            (None, Simulation::new()),
            (
                Some("EGL_EXT_platform_wayland"),
                Simulation::new().failing(query, When::Always, 0x3008),
            ),
        ] {
            let egl = simulated(V1_5, extensions, simulation);
            let opened = open_display(&egl, WAYLAND, NO_FLAGS);
            assert_eq!(opened, Ok((Route::Default, "eglGetDisplay")));
            assert_eq!(egl.simulation.unused_failures(), Vec::<Failure>::new());
        }
    }

    #[test]
    fn a_missing_default_display_is_a_failure() {
        let call = Call::Egl(EglCall::GetDisplay);
        let failing = Simulation::new().failing(call, When::Always, 0x3000);
        let egl = simulated(V1_5, None, failing);
        let failure = OpenFailure::Display {
            route: Route::Default,
            code: 0x3000,
        };
        assert_eq!(open_display(&egl, None, NO_FLAGS), Err(failure));
    }

    // GL-8
    #[test]
    fn the_library_is_not_opened_on_apple_targets() {
        let refused: Result<(), _> = open_library(true, |name| -> Result<(), ()> {
            panic!("{name} was opened")
        });
        assert_eq!(refused, Err(OpenFailure::AppleTarget));
        let error = ContractError::from(OpenFailure::AppleTarget);
        assert!(matches!(error, ContractError::DeviceUnavailable(_)));
        let text = error.to_string();
        assert!(text.contains("not opened on Apple targets"), "{text}");

        let mut tried = Vec::new();
        let opened = open_library(false, |name| {
            tried.push(name);
            Ok::<_, ()>(name)
        });
        assert_eq!(opened, Ok("libEGL.so.1"));
        assert_eq!(tried, ["libEGL.so.1"]);
    }

    #[test]
    fn library_names_are_tried_in_order() {
        assert_eq!(library_names(true), ["libEGL.dylib"]);
        let names = library_names(false);
        assert_eq!(names, ["libEGL.so.1", "libEGL.so"]);
        for opens in 0..names.len() {
            let mut tried = Vec::new();
            let opened = open_first(names, |name| {
                tried.push(name);
                if name == names[opens] {
                    Ok(name)
                } else {
                    Err("missing")
                }
            });
            assert_eq!(opened, Ok(names[opens]));
            assert_eq!(tried, names[..=opens]);
        }
    }

    #[test]
    fn a_missing_library_keeps_every_cause() {
        let opened: Result<(), _> = open_first(library_names(false), |name| Err(name.len()));
        let causes = vec![
            ("libEGL.so.1", "11".to_string()),
            ("libEGL.so", "9".to_string()),
        ];
        assert_eq!(opened, Err(OpenFailure::Library(causes)));
    }

    #[test]
    fn the_reason_for_a_missing_library_has_no_loader_text() {
        let failure = open_first::<(), _>(library_names(false), |name| {
            Err(format!(
                "/home/someone/lib/{name}: cannot open shared object file"
            ))
        })
        .unwrap_err();
        let ContractError::DeviceUnavailable(reason) = ContractError::from(failure) else {
            panic!("not DeviceUnavailable");
        };
        for name in library_names(false) {
            assert!(reason.contains(name), "{reason}");
        }
        assert!(
            !reason.contains('/')
                && !reason.contains("someone")
                && !reason.contains("shared object"),
            "{reason}"
        );
    }

    #[test]
    fn every_failure_is_device_unavailable_with_its_reason_and_cause() {
        let text = |failure: OpenFailure| match ContractError::from(failure) {
            ContractError::DeviceUnavailable(text) => text,
            other => panic!("{other:?}"),
        };
        let library = text(OpenFailure::Library(vec![("libEGL.so.1", "cause".into())]));
        assert!(library.contains("unable to open libEGL") && library.contains("libEGL.so.1"));
        assert!(text(OpenFailure::NoPlatformDisplay).contains("surfaceless"));
        for (route, name) in [
            (Route::Wayland, "Wayland"),
            (Route::X11, "X11"),
            (Route::AngleX11 { debug_layers: true }, "Angle"),
            (Route::Xcb { screen: 3 }, "XCB"),
            (Route::Surfaceless, "MESA surfaceless"),
            (Route::Default, "default"),
        ] {
            let text = text(OpenFailure::Display {
                route,
                code: 0x300C,
            });
            // 末尾の経路の Debug 表示に当たらないように、表示名は前後の語ごと照らす。
            let head = format!("failed to get {name} display");
            assert!(text.contains(&head) && text.contains("0x300C"), "{text}");
        }
    }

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
