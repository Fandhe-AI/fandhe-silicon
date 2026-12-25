//! GL の背後実装の EGL の側の子モジュール（Windows 以外の target）。
//!
//! EGL のライブラリを実行時に開き、関数の表（`Functions`）を持つ。開いたライブラリは、プロセスが終わるまで手放さない。
//! どの display を得るかは `display` が選び、このモジュールは選ばれた呼び出しを行う（TASK-2597 のポインタ）。

#![expect(dead_code, reason = "the entry point has no caller")]

use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use fandhe_silicon_core::instance_flags::InstanceFlags;
use libloading::Library;

use self::display::{
    DisplayCalls, OpenFailure, Route, WindowSystem, library_names, open_display, open_first,
};

mod display;
mod setup;

/// `EGLNativeDisplayType`。Apple の target では整数、ほかではポインタ。
#[cfg(target_vendor = "apple")]
type NativeDisplayType = i32;
#[cfg(not(target_vendor = "apple"))]
type NativeDisplayType = *mut c_void;

/// `EGL_DEFAULT_DISPLAY`。
#[cfg(target_vendor = "apple")]
const DEFAULT_DISPLAY: NativeDisplayType = 0;
#[cfg(not(target_vendor = "apple"))]
const DEFAULT_DISPLAY: NativeDisplayType = ptr::null_mut();

/// `eglGetError`。
type GetError = unsafe extern "system" fn() -> i32;
/// `eglQueryString`。
type QueryString = unsafe extern "system" fn(display: *mut c_void, name: i32) -> *const c_char;
/// `eglGetDisplay`。
type GetDisplay = unsafe extern "system" fn(native: NativeDisplayType) -> *mut c_void;
/// `eglGetPlatformDisplay`。
type GetPlatformDisplay = unsafe extern "system" fn(
    platform: u32,
    native: *mut c_void,
    attributes: *const isize,
) -> *mut c_void;

const EGL_BAD_PARAMETER: i32 = 0x300C;
const EGL_EXTENSIONS: i32 = 0x3055;
const EGL_NONE: isize = 0x3038;

/// EGL の関数ポインタの組。名前は EGL の関数と同じ。
#[derive(Debug, Clone, Copy)]
struct FunctionPointers {
    get_error: GetError,
    query_string: QueryString,
    get_display: GetDisplay,
    /// EGL 1.5 の関数。ライブラリに無ければ `None`。
    get_platform_display: Option<GetPlatformDisplay>,
}

/// 呼べることが保証された EGL の関数の表。
#[derive(Debug)]
pub(super) struct Functions(FunctionPointers);

/// ライブラリを開けない、または要る関数が無い。
#[derive(Debug)]
enum LoadError {
    /// 開く・関数を引く呼び出しの失敗。
    Library(libloading::Error),
    /// 関数の番地が null。
    NullFunction,
}

impl From<libloading::Error> for LoadError {
    fn from(error: libloading::Error) -> Self {
        Self::Library(error)
    }
}

impl Functions {
    /// 関数ポインタの組から表を作る。
    ///
    /// # Safety
    ///
    /// どのポインタも、欄の名前の EGL の関数を指し、プロセスが終わるまで読み込まれたままであること。
    unsafe fn new(pointers: FunctionPointers) -> Self {
        Self(pointers)
    }

    /// プロセスで 1 つの表を返す。最初の成功までは、呼ぶたびにライブラリを開き直す。
    fn loaded() -> Result<&'static Self, OpenFailure> {
        static LOADED: OnceLock<Functions> = OnceLock::new();
        if let Some(functions) = LOADED.get() {
            return Ok(functions);
        }
        let names = library_names(cfg!(target_vendor = "apple"));
        let functions = open_first(names, |name| {
            // SAFETY: `library_names` は EGL のライブラリの名前だけを返す。
            unsafe { Self::open(name) }
        })?;
        // 同時に開いた 2 つ目の表は捨てる。表の破棄はライブラリを閉じない。
        Ok(LOADED.get_or_init(|| functions))
    }

    /// `name` のライブラリを開いて表を作る。
    ///
    /// # Safety
    ///
    /// `name` が、EGL のライブラリか、初期化のコードを走らせてよく EGL の名前の関数を持たないライブラリの名前であること。
    unsafe fn open(name: &str) -> Result<Self, LoadError> {
        // SAFETY: 呼び出し側が、初期化のコードを走らせてよいことを保証している。`ManuallyDrop` で閉じないので、
        // 終了のコードは走らず、引いた番地は、この後の失敗の経路でも、プロセスが終わるまで有効。
        let library = ManuallyDrop::new(unsafe { Library::new(name) }?);
        // SAFETY: `GetError` は、EGL の宣言 `EGLint eglGetError(void)` と同じ署名。
        let get_error = unsafe { function::<Option<GetError>>(&library, c"eglGetError") }?;
        // SAFETY: `QueryString` は、EGL の宣言 `const char *eglQueryString(EGLDisplay, EGLint)` と同じ署名。
        let query_string = unsafe { function::<Option<QueryString>>(&library, c"eglQueryString") }?;
        // SAFETY: `GetDisplay` は、EGL の宣言 `EGLDisplay eglGetDisplay(EGLNativeDisplayType)` と同じ署名。
        let get_display = unsafe { function::<Option<GetDisplay>>(&library, c"eglGetDisplay") }?;
        // SAFETY: `GetPlatformDisplay` は、EGL 1.5 の宣言
        // `EGLDisplay eglGetPlatformDisplay(EGLenum, void *, const EGLAttrib *)` と同じ署名。
        let get_platform_display =
            unsafe { function::<Option<GetPlatformDisplay>>(&library, c"eglGetPlatformDisplay") };
        let pointers = FunctionPointers {
            get_error: get_error.ok_or(LoadError::NullFunction)?,
            query_string: query_string.ok_or(LoadError::NullFunction)?,
            get_display: get_display.ok_or(LoadError::NullFunction)?,
            get_platform_display: get_platform_display.ok().flatten(),
        };
        // SAFETY: 4 つとも、欄の名前で引いた番地で、ライブラリを閉じない。
        Ok(unsafe { Self::new(pointers) })
    }

    /// 直前の呼び出しの失敗の番号。
    fn error(&self) -> i32 {
        // SAFETY: 引数は無く、display も context も要らない。このスレッドの番号を返す。
        unsafe { (self.0.get_error)() }
    }
}

/// ライブラリから `name` の関数の番地を引く。
///
/// # Safety
///
/// `F` は、`name` の関数の宣言と同じ署名の関数ポインタの `Option` であること（null の番地は `None` になる）。
unsafe fn function<F: Copy>(library: &Library, name: &CStr) -> Result<F, libloading::Error> {
    // SAFETY: 呼び出し側が、`F` が `name` の関数の署名と合うことを保証している。
    unsafe { library.get::<F>(name) }.map(|symbol| *symbol)
}

/// 呼び手が渡す、ウィンドウシステムへの接続のポインタ。
#[derive(Debug, Clone, Copy)]
pub(super) enum NativePointer {
    /// `struct wl_display`。
    Wayland(NonNull<c_void>),
    /// Xlib の `Display`。`None` は、EGL が既定の接続を作る。
    Xlib(Option<NonNull<c_void>>),
    /// `xcb_connection_t` と screen の番号。
    Xcb(NonNull<c_void>, i32),
}

/// `'w` の間は生きているウィンドウシステムへの接続。
#[derive(Debug, Clone, Copy)]
pub(super) struct NativeDisplay<'w> {
    pointer: NativePointer,
    _connection: PhantomData<&'w ()>,
}

impl NativeDisplay<'_> {
    /// 接続のポインタを受け取る。
    ///
    /// # Safety
    ///
    /// - ポインタは、値の名前の種類の、開いている接続を指すこと。
    /// - その接続は、返す値の寿命の間、閉じられず、置き換えられないこと。
    /// - 接続を複数のスレッドから使うときの、ウィンドウシステムの側の同期を守ること。
    pub(super) unsafe fn new(pointer: NativePointer) -> Self {
        Self {
            pointer,
            _connection: PhantomData,
        }
    }

    /// 接続の種類。
    fn window_system(&self) -> WindowSystem {
        match self.pointer {
            NativePointer::Wayland(_) => WindowSystem::Wayland,
            NativePointer::Xlib(_) => WindowSystem::Xlib,
            NativePointer::Xcb(_, screen) => WindowSystem::Xcb { screen },
        }
    }
}

/// EGL の display。得ただけで、初期化していない。もとの接続より長く生きない。
#[derive(Debug)]
pub(super) struct Display<'w> {
    raw: NonNull<c_void>,
    _connection: PhantomData<&'w ()>,
}

/// EGL の関数を呼ぶ側。
struct Driver<'f, 'w> {
    functions: &'f Functions,
    native: Option<NativeDisplay<'w>>,
}

impl Driver<'_, '_> {
    /// `route` に渡すポインタ。経路と接続の種類が合わなければ `None`。
    fn pointer_for(&self, route: Route) -> Option<*mut c_void> {
        match (route, self.native.map(|native| native.pointer)) {
            (Route::Wayland, Some(NativePointer::Wayland(display))) => Some(display.as_ptr()),
            (Route::X11 | Route::AngleX11 { .. }, Some(NativePointer::Xlib(display))) => {
                Some(display.map_or(ptr::null_mut(), NonNull::as_ptr))
            }
            (Route::Xcb { .. }, Some(NativePointer::Xcb(connection, _))) => {
                Some(connection.as_ptr())
            }
            (Route::Surfaceless | Route::Default, _) => Some(ptr::null_mut()),
            _ => None,
        }
    }
}

impl<'w> DisplayCalls for Driver<'_, 'w> {
    type Display = Display<'w>;

    fn client_extensions(&self) -> Option<String> {
        // SAFETY: null の display（`EGL_NO_DISPLAY`）と `EGL_EXTENSIONS` の組は、対応しない実装では null が返る。
        let text = unsafe { (self.functions.0.query_string)(ptr::null_mut(), EGL_EXTENSIONS) };
        if text.is_null() {
            // 対応しない実装が立てた番号を読み捨て、次の呼び出しの失敗の番号に混ぜない。
            self.functions.error();
            return None;
        }
        // SAFETY: null でない戻り値は、EGL が持つ、変わらない NUL 終端の文字列。
        let text = unsafe { CStr::from_ptr(text) };
        Some(text.to_string_lossy().into_owned())
    }

    fn has_platform_display(&self) -> bool {
        self.functions.0.get_platform_display.is_some()
    }

    fn display(&self, route: Route) -> Result<Display<'w>, OpenFailure> {
        let raw = if let Some(request) = route.platform_request() {
            let get = self.functions.0.get_platform_display;
            let get = get.ok_or(OpenFailure::NoPlatformDisplay)?;
            let native = self.pointer_for(route).ok_or(OpenFailure::Display {
                route,
                code: EGL_BAD_PARAMETER,
            })?;
            let mut attributes: Vec<isize> = request
                .attributes
                .iter()
                .flat_map(|(name, value)| [*name, *value])
                .collect();
            attributes.push(EGL_NONE);
            // SAFETY: `native` は、platform の種類の、開いている接続（`NativeDisplay::new` の条件）か、既定を表す null。
            // `attributes` は名前と値の組の並びで、`EGL_NONE` で終わり、呼び出しの間は生きている。
            unsafe { get(request.platform, native, attributes.as_ptr()) }
        } else {
            // SAFETY: `EGL_DEFAULT_DISPLAY` は、いつも渡せる値。
            unsafe { (self.functions.0.get_display)(DEFAULT_DISPLAY) }
        };
        let raw = NonNull::new(raw).ok_or_else(|| OpenFailure::Display {
            route,
            code: self.functions.error(),
        })?;
        Ok(Display {
            raw,
            _connection: PhantomData,
        })
    }
}

/// EGL のライブラリを開き、display を得る。
pub(super) fn open(
    native: Option<NativeDisplay<'_>>,
    flags: InstanceFlags,
) -> Result<(Route, Display<'_>), OpenFailure> {
    open_with(Functions::loaded()?, native, flags)
}

/// `functions` で display を得る。
fn open_with<'w>(
    functions: &Functions,
    native: Option<NativeDisplay<'w>>,
    flags: InstanceFlags,
) -> Result<(Route, Display<'w>), OpenFailure> {
    let window = native.map(|native| native.window_system());
    open_display(&Driver { functions, native }, window, flags)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    const EGL_SUCCESS: i32 = 0x3000;
    const EGL_BAD_DISPLAY: i32 = 0x3008;
    const EGL_BAD_ALLOC: i32 = 0x3003;

    /// 受けた呼び出し。platform の番号・ポインタの番地・属性。
    type Received = (u32, usize, Vec<isize>);

    /// `platform_of`・`display_of` が返す display の番地。
    const DISPLAY: NonNull<c_void> = NonNull::<u64>::dangling().cast();

    thread_local! {
        static EXTENSIONS: Cell<Option<&'static CStr>> = const { Cell::new(None) };
        static RECEIVED: RefCell<Vec<Received>> = const { RefCell::new(Vec::new()) };
        static RETURNED: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
        /// 直前の失敗の番号。
        static ERROR: Cell<i32> = const { Cell::new(EGL_SUCCESS) };
        /// display を返さないときに立てる番号。`None` は番号を立てない。
        static DISPLAY_ERROR: Cell<Option<i32>> = const { Cell::new(None) };
    }

    /// 番号を返して、成功に戻す。
    extern "system" fn error_of() -> i32 {
        ERROR.replace(EGL_SUCCESS)
    }

    /// `RETURNED` を返す。null なら `DISPLAY_ERROR` の番号を立てる。
    fn returned() -> *mut c_void {
        let display = RETURNED.get();
        if let (true, Some(code)) = (display.is_null(), DISPLAY_ERROR.get()) {
            ERROR.set(code);
        }
        display
    }

    extern "system" fn string_of(display: *mut c_void, name: i32) -> *const c_char {
        assert!(display.is_null() && name == EGL_EXTENSIONS);
        EXTENSIONS.get().map_or_else(
            || {
                ERROR.set(EGL_BAD_DISPLAY);
                ptr::null()
            },
            CStr::as_ptr,
        )
    }

    extern "system" fn display_of(native: NativeDisplayType) -> *mut c_void {
        assert_eq!(native, DEFAULT_DISPLAY);
        RECEIVED.with_borrow_mut(|received| received.push((0, 0, vec![])));
        returned()
    }

    /// `eglGetPlatformDisplay` の模擬。受けた値を控える。
    ///
    /// # Safety
    ///
    /// `attributes` は、`EGL_NONE` で終わる並びを指すこと。
    unsafe extern "system" fn platform_of(
        platform: u32,
        native: *mut c_void,
        attributes: *const isize,
    ) -> *mut c_void {
        let mut values = vec![];
        loop {
            // SAFETY: `EGL_NONE` を読んだら止まるので、並びの中だけを読む。
            let value = unsafe { attributes.add(values.len()).read() };
            values.push(value);
            if value == EGL_NONE {
                break;
            }
        }
        RECEIVED.with_borrow_mut(|received| received.push((platform, native.addr(), values)));
        returned()
    }

    fn functions(get_platform_display: Option<GetPlatformDisplay>) -> Functions {
        // SAFETY: 4 つとも同じ署名の、プロセスが終わるまで在る関数。
        unsafe {
            Functions::new(FunctionPointers {
                get_error: error_of,
                query_string: string_of,
                get_display: display_of,
                get_platform_display,
            })
        }
    }

    fn native(pointer: NativePointer) -> Option<NativeDisplay<'static>> {
        // SAFETY: ここの関数はポインタの先に触れない。
        Some(unsafe { NativeDisplay::new(pointer) })
    }

    /// `returned` を返す模擬の関数で display を得て、経路と、受けた呼び出しを返す。
    fn run(
        extensions: Option<&'static CStr>,
        native: Option<NativeDisplay<'static>>,
        returned: *mut c_void,
    ) -> (Result<Route, OpenFailure>, Vec<Received>) {
        ERROR.set(EGL_SUCCESS);
        EXTENSIONS.set(extensions);
        RETURNED.set(returned);
        let opened = open_with(
            &functions(Some(platform_of)),
            native,
            InstanceFlags::VALIDATION,
        );
        let route = opened.map(|(route, display)| {
            assert_eq!(display.raw, DISPLAY);
            route
        });
        (route, RECEIVED.take())
    }

    #[test]
    fn each_route_passes_its_pointer_and_terminated_attributes() {
        let connection = NonNull::<u32>::dangling().cast();
        let at = connection.addr().get();
        for (extensions, native, route, received) in [
            (
                c"EGL_EXT_platform_wayland",
                native(NativePointer::Wayland(connection)),
                Route::Wayland,
                (0x31D8, at, vec![EGL_NONE]),
            ),
            (
                c"EGL_EXT_platform_x11",
                native(NativePointer::Xlib(Some(connection))),
                Route::X11,
                (0x31D5, at, vec![EGL_NONE]),
            ),
            (
                c"EGL_EXT_platform_x11",
                native(NativePointer::Xlib(None)),
                Route::X11,
                (0x31D5, 0, vec![EGL_NONE]),
            ),
            (
                c"EGL_ANGLE_platform_angle",
                native(NativePointer::Xlib(Some(connection))),
                Route::AngleX11 { debug_layers: true },
                (0x3202, at, vec![0x348F, 0x31D5, 0x3451, 1, EGL_NONE]),
            ),
            (
                c"EGL_EXT_platform_xcb",
                native(NativePointer::Xcb(connection, 3)),
                Route::Xcb { screen: 3 },
                (0x31DC, at, vec![0x31DE, 3, EGL_NONE]),
            ),
            (
                c"EGL_MESA_platform_surfaceless",
                native(NativePointer::Wayland(connection)),
                Route::Surfaceless,
                (0x31DD, 0, vec![EGL_NONE]),
            ),
        ] {
            assert_eq!(
                run(Some(extensions), native, DISPLAY.as_ptr()),
                (Ok(route), vec![received])
            );
        }
        let default = (Ok(Route::Default), vec![(0, 0, vec![])]);
        assert_eq!(run(None, None, DISPLAY.as_ptr()), default);
    }

    #[test]
    fn a_null_display_is_a_failure_with_the_error_number() {
        DISPLAY_ERROR.set(Some(EGL_BAD_ALLOC));
        for (extensions, route) in [
            (None, Route::Default),
            (Some(c"EGL_MESA_platform_surfaceless"), Route::Surfaceless),
        ] {
            let failure = OpenFailure::Display {
                route,
                code: EGL_BAD_ALLOC,
            };
            assert_eq!(run(extensions, None, ptr::null_mut()).0, Err(failure));
        }
    }

    #[test]
    fn the_error_of_an_unreadable_extension_list_is_not_reported_as_the_display_error() {
        DISPLAY_ERROR.set(None);
        let failure = OpenFailure::Display {
            route: Route::Default,
            code: EGL_SUCCESS,
        };
        assert_eq!(run(None, None, ptr::null_mut()).0, Err(failure));
    }

    #[test]
    fn a_missing_platform_function_or_another_window_system_is_not_called() {
        let driver = |functions, native| Driver { functions, native };
        let without = functions(None);
        assert!(!driver(&without, None).has_platform_display());
        let result = driver(&without, None).display(Route::Surfaceless);
        assert_eq!(result.unwrap_err(), OpenFailure::NoPlatformDisplay);

        let with = functions(Some(platform_of));
        for native in [None, native(NativePointer::Xlib(None))] {
            let route = Route::Xcb { screen: 0 };
            let failure = OpenFailure::Display {
                route,
                code: EGL_BAD_PARAMETER,
            };
            let result = driver(&with, native).display(route);
            assert_eq!(result.unwrap_err(), failure);
        }
        assert_eq!(RECEIVED.take(), vec![]);
    }

    #[test]
    fn a_library_that_does_not_exist_is_not_opened() {
        // SAFETY: この名前のライブラリは無いので、走るコードは無い。
        let opened = unsafe { Functions::open("libfandhe-silicon-does-not-exist.so") };
        assert!(matches!(opened, Err(LoadError::Library(_))));
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_library_without_the_functions_is_a_failure() {
        // SAFETY: libc は、このプロセスにもう読み込まれていて、EGL の名前の関数を持たない。
        let opened = unsafe { Functions::open("libc.so.6") };
        assert!(opened.is_err());
    }
}
