//! GL の背後実装の EGL の側の子モジュール（Windows 以外の target）。
//!
//! EGL のライブラリを実行時に開き、関数の表（`Functions`）を持つ。開いたライブラリは、プロセスが終わるまで手放さない。
//! どの display を得るかは `display` が、得た display の config の選択と使っている数は `setup` が、context の作り方は
//! `creation` が受け持ち、このモジュールは呼び出しを行う（TASK-2597・TASK-2598・TASK-2599 のポインタ）。
//! 作った context は `EglSource` に入れ、順番（`SharedContext`）を取った側だけが current にする。

#![expect(
    dead_code,
    reason = "window system connections are not passed, and some load and route details are not read"
)]

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::fmt;
use std::marker::PhantomData;
use std::mem::{self, ManuallyDrop};
use std::ops::Deref;
use std::panic;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::{GlBackendOptions, Gles3MinorVersion, InstanceDescriptor};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use libloading::Library;

use crate::instance::part::BackendPart;

use super::adapter::GlPart;
use super::context::{Held, MarkSource, SharedContext};
use super::debug;
use super::gl::{self, Current, HoldsCurrent};
use super::message_store::{LoggedPart, MessageStore};
use super::version::enable_framebuffer_srgb;

use self::creation::{
    ClientApi, ContextCalls, Created, DisplayFacts, PBUFFER_ATTRIBUTES, create_context, es_minor,
    needs_pbuffer,
};
use self::display::{DisplayCalls, OpenFailure, Route, WindowSystem, open_display, open_library};
use self::messages::{COMMAND_BYTES, CONTROL_ATTRIBUTES, TEXT_BYTES};
use self::setup::{
    DisplayUses, Setup, SetupCalls, SetupFailure, SrgbFramebuffer, TierRules, set_up,
};

mod creation;
mod display;
mod messages;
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
/// `eglInitialize`。
type Initialize =
    unsafe extern "system" fn(display: *mut c_void, major: *mut i32, minor: *mut i32) -> u32;
/// `eglTerminate`。
type Terminate = unsafe extern "system" fn(display: *mut c_void) -> u32;
/// `eglChooseConfig`。
type ChooseConfig = unsafe extern "system" fn(
    display: *mut c_void,
    attributes: *const i32,
    configs: *mut *mut c_void,
    size: i32,
    count: *mut i32,
) -> u32;

/// `eglBindAPI`。
type BindApi = unsafe extern "system" fn(api: u32) -> u32;
/// `eglCreateContext`。
type CreateContext = unsafe extern "system" fn(
    display: *mut c_void,
    config: *mut c_void,
    share: *mut c_void,
    attributes: *const i32,
) -> *mut c_void;
/// `eglDestroyContext`。
type DestroyContext = unsafe extern "system" fn(display: *mut c_void, context: *mut c_void) -> u32;

/// `eglCreatePbufferSurface`。
type CreatePbufferSurface = unsafe extern "system" fn(
    display: *mut c_void,
    config: *mut c_void,
    attributes: *const i32,
) -> *mut c_void;
/// `eglDestroySurface`。
type DestroySurface = unsafe extern "system" fn(display: *mut c_void, surface: *mut c_void) -> u32;
/// `eglMakeCurrent`。
type MakeCurrent = unsafe extern "system" fn(
    display: *mut c_void,
    draw: *mut c_void,
    read: *mut c_void,
    context: *mut c_void,
) -> u32;
/// `eglGetProcAddress`。
type GetProcAddress = unsafe extern "system" fn(name: *const c_char) -> *const c_void;

/// `EGLDEBUGPROCKHR`。
type DebugProc = unsafe extern "system" fn(
    error: u32,
    command: *const c_char,
    message_type: i32,
    thread_label: *mut c_void,
    object_label: *mut c_void,
    message: *const c_char,
);
/// `eglDebugMessageControlKHR`。
type DebugMessageControl =
    unsafe extern "system" fn(callback: Option<DebugProc>, attributes: *const isize) -> i32;

/// `EGL_KHR_debug` で受けたメッセージの置き場。受け取る関数は値を運べないので、プロセスで 1 つ。
static MESSAGES: MessageStore = MessageStore::new("EGL");

/// surface と context の破棄と `eglTerminate` の失敗の置き場。どの instance の列挙も、旗に依らず取り出す。
static FAILURES: MessageStore = MessageStore::new("EGL");

thread_local! {
    /// このスレッドで、このモジュールが context を current にしたままか。
    static BOUND_HERE: Cell<bool> = const { Cell::new(false) };
}

const EGL_BAD_PARAMETER: i32 = 0x300C;
const EGL_CLIENT_APIS: i32 = 0x308D;
const EGL_OPENGL_ES_API: u32 = 0x30A0;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_EXTENSIONS: i32 = 0x3055;
const EGL_SUCCESS_CODE: i32 = 0x3000;
const EGL_NONE: isize = 0x3038;
/// `eglChooseConfig` の属性の並びの `EGL_NONE`。
const EGL_CONFIG_NONE: i32 = 0x3038;

/// EGL の関数ポインタの組。名前は EGL の関数と同じ。
#[derive(Debug, Clone, Copy)]
struct FunctionPointers {
    get_error: GetError,
    query_string: QueryString,
    get_display: GetDisplay,
    /// EGL 1.5 の関数。ライブラリに無ければ `None`。
    get_platform_display: Option<GetPlatformDisplay>,
    initialize: Initialize,
    terminate: Terminate,
    choose_config: ChooseConfig,
    bind_api: BindApi,
    create_context: CreateContext,
    destroy_context: DestroyContext,
    create_pbuffer_surface: CreatePbufferSurface,
    destroy_surface: DestroySurface,
    make_current: MakeCurrent,
    get_proc_address: GetProcAddress,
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
        let functions = open_library(cfg!(target_vendor = "apple"), |name| {
            // SAFETY: `open_library` が渡すのは、EGL のライブラリの名前だけ。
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
        // SAFETY: `Initialize` は、EGL の宣言 `EGLBoolean eglInitialize(EGLDisplay, EGLint *, EGLint *)` と同じ署名。
        let initialize = unsafe { function::<Option<Initialize>>(&library, c"eglInitialize") }?;
        // SAFETY: `Terminate` は、EGL の宣言 `EGLBoolean eglTerminate(EGLDisplay)` と同じ署名。
        let terminate = unsafe { function::<Option<Terminate>>(&library, c"eglTerminate") }?;
        // SAFETY: `ChooseConfig` は、EGL の宣言
        // `EGLBoolean eglChooseConfig(EGLDisplay, const EGLint *, EGLConfig *, EGLint, EGLint *)` と同じ署名。
        let choose_config =
            unsafe { function::<Option<ChooseConfig>>(&library, c"eglChooseConfig") }?;
        // SAFETY: `BindApi` は、EGL の宣言 `EGLBoolean eglBindAPI(EGLenum)` と同じ署名。
        let bind_api = unsafe { function::<Option<BindApi>>(&library, c"eglBindAPI") }?;
        // SAFETY: `CreateContext` は、EGL の宣言
        // `EGLContext eglCreateContext(EGLDisplay, EGLConfig, EGLContext, const EGLint *)` と同じ署名。
        let create_context =
            unsafe { function::<Option<CreateContext>>(&library, c"eglCreateContext") }?;
        // SAFETY: `DestroyContext` は、EGL の宣言 `EGLBoolean eglDestroyContext(EGLDisplay, EGLContext)` と同じ署名。
        let destroy_context =
            unsafe { function::<Option<DestroyContext>>(&library, c"eglDestroyContext") }?;
        // SAFETY: `CreatePbufferSurface` は、EGL の宣言
        // `EGLSurface eglCreatePbufferSurface(EGLDisplay, EGLConfig, const EGLint *)` と同じ署名。
        let create_pbuffer_surface = unsafe {
            function::<Option<CreatePbufferSurface>>(&library, c"eglCreatePbufferSurface")
        }?;
        // SAFETY: `DestroySurface` は、EGL の宣言 `EGLBoolean eglDestroySurface(EGLDisplay, EGLSurface)` と同じ署名。
        let destroy_surface =
            unsafe { function::<Option<DestroySurface>>(&library, c"eglDestroySurface") }?;
        // SAFETY: `MakeCurrent` は、EGL の宣言
        // `EGLBoolean eglMakeCurrent(EGLDisplay, EGLSurface, EGLSurface, EGLContext)` と同じ署名。
        let make_current = unsafe { function::<Option<MakeCurrent>>(&library, c"eglMakeCurrent") }?;
        // SAFETY: `GetProcAddress` は、EGL の宣言
        // `__eglMustCastToProperFunctionPointerType eglGetProcAddress(const char *)` と同じ呼び方で、戻り値はポインタの大きさ。
        let get_proc_address =
            unsafe { function::<Option<GetProcAddress>>(&library, c"eglGetProcAddress") }?;
        let pointers = FunctionPointers {
            get_error: get_error.ok_or(LoadError::NullFunction)?,
            query_string: query_string.ok_or(LoadError::NullFunction)?,
            get_display: get_display.ok_or(LoadError::NullFunction)?,
            get_platform_display: get_platform_display.ok().flatten(),
            initialize: initialize.ok_or(LoadError::NullFunction)?,
            terminate: terminate.ok_or(LoadError::NullFunction)?,
            choose_config: choose_config.ok_or(LoadError::NullFunction)?,
            bind_api: bind_api.ok_or(LoadError::NullFunction)?,
            create_context: create_context.ok_or(LoadError::NullFunction)?,
            destroy_context: destroy_context.ok_or(LoadError::NullFunction)?,
            create_pbuffer_surface: create_pbuffer_surface.ok_or(LoadError::NullFunction)?,
            destroy_surface: destroy_surface.ok_or(LoadError::NullFunction)?,
            make_current: make_current.ok_or(LoadError::NullFunction)?,
            get_proc_address: get_proc_address.ok_or(LoadError::NullFunction)?,
        };
        // SAFETY: 14 個とも、欄の名前で引いた番地で、ライブラリを閉じない。
        Ok(unsafe { Self::new(pointers) })
    }

    /// 直前の呼び出しの失敗の番号。
    fn error(&self) -> i32 {
        // SAFETY: 引数は無く、display も context も要らない。このスレッドの番号を返す。
        unsafe { (self.0.get_error)() }
    }

    /// `display` の `name` の文字列を写す。`display` が `None` なら、display なしで読む。失敗は `eglGetError` の番号。
    fn string(&self, display: Option<&Initialized<'_, '_>>, name: i32) -> Result<String, i32> {
        let display = display.map_or(ptr::null_mut(), |initialized| {
            initialized.display.raw.as_ptr()
        });
        // SAFETY: `display` は、初期化した display か null（`EGL_NO_DISPLAY`）で、受けない組には null が返る。
        let text = unsafe { (self.0.query_string)(display, name) };
        if text.is_null() {
            // 番号は失敗のときに必ず読み、次の呼び出しの失敗の番号に混ぜない。
            return Err(self.error());
        }
        // SAFETY: null でない戻り値は、EGL が持つ、変わらない NUL 終端の文字列。display の文字列は終了するまで在り、
        // 借りている `Initialized` がある間は、この crate は終了させない。
        let text = unsafe { CStr::from_ptr(text) };
        Ok(text.to_string_lossy().into_owned())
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
    /// - その接続は、返す値の寿命の間と、返す値から得た display を使う `Initialized` が破棄されるまでの間、閉じられず、
    ///   置き換えられないこと（`Initialized` を破棄せずに手放したら、ずっと）。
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

/// EGL の display・config・context・surface のハンドル。このクレートは参照先をたどらず、EGL へ値として渡すだけ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Handle(NonNull<c_void>);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }

    fn as_ptr(self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// 番地。同じ display かを見分ける鍵に使う。
    fn addr(self) -> usize {
        self.0.addr().get()
    }
}

// SAFETY: 中身は EGL のハンドルで、参照先をたどらない。EGL はどのスレッドからも呼べて（EGL 1.5 の 2.6）、current は
// スレッドごとの状態（3.7）。別のスレッドで current の context を current にしようとすると、EGL は `EGL_BAD_ACCESS` を返す
// （3.7.3）。context を current にするのは `into_shared`（関数の読み込みの間）と `mark` の 2 つで、どちらも値を落とすと
// 外す。外せなかったとき（`EglContext::release`）や `Binding` を `mem::forget` したときは、current のまま context の値が
// 落ちうるが、EGL は surface と context の破棄と終了を、current でなくなるまで遅らせる（3.5・3.7.2・3.2）。
// display・config・context・surface はこの同じ型で、context と一緒に別のスレッドへ渡る。呼び手が接続を渡した display
// では、ウィンドウシステムの側の同期は `NativeDisplay::new` の呼び手の約束。`part` は接続を渡さないので、経路は
// surfaceless か既定の display。既定の display で EGL の実装が内部に開く接続の扱いは、EGL の側の約束（2.6）に
// 含まれると読む。初期化した display はほかのスレッドから使える（3.2）。同じ display は複数の部品で共有されうる。
// `DisplayUses` が順に並べるのは初期化と終了だけで、ほかの呼び出しの重なりは 2.6 に依る。`Sync` は持たせない。
unsafe impl Send for Handle {}

/// EGL の display。得ただけで、初期化していない。もとの接続より長く生きない。
#[derive(Debug)]
pub(super) struct Display<'w> {
    raw: Handle,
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
        // 対応しない実装は null を返す。
        self.functions.string(None, EGL_EXTENSIONS).ok()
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
        let raw = Handle::new(raw).ok_or_else(|| OpenFailure::Display {
            route,
            code: self.functions.error(),
        })?;
        Ok(Display {
            raw,
            _connection: PhantomData,
        })
    }
}

/// 初期化した display。drop で、同じ display のほかの値が残っていなければ終了する。
#[derive(Debug)]
struct Initialized<'f, 'w> {
    functions: &'f Functions,
    uses: &'f DisplayUses,
    display: Display<'w>,
    /// 破棄と終了の失敗を積む置き場。`prepare` が渡すまでは `None`。
    report: Option<&'static MessageStore>,
}

impl<'f, 'w> Initialized<'f, 'w> {
    /// `display` を初期化し、EGL の版と一緒に返す。`uses` は、同じ display に使う値の全部で同じ表を渡す。
    fn new(
        functions: &'f Functions,
        uses: &'f DisplayUses,
        display: Display<'w>,
    ) -> Result<(Self, (i32, i32)), SetupFailure> {
        let version = uses.enter(display.raw.addr(), || {
            let (mut major, mut minor) = (0, 0);
            // SAFETY: `display` は得た display で、もとの接続は開いている（`NativeDisplay::new` の条件）。
            // 2 つのポインタは、呼び出しの間だけ書かれる `i32` を指す。
            let done = unsafe {
                (functions.0.initialize)(display.raw.as_ptr(), &raw mut major, &raw mut minor)
            };
            if done == 0 {
                Err(SetupFailure::Initialize(functions.error()))
            } else {
                Ok((major, minor))
            }
        })?;
        let initialized = Self {
            functions,
            uses,
            display,
            report: None,
        };
        Ok((initialized, version))
    }

    /// 失敗した破棄か終了の呼び出しの番号を読み、置き場があれば警告を 1 件積む。
    ///
    /// 破棄は失敗を返さない。番号は置き場が無くても読み、次の呼び出しの失敗の番号に混ぜない。
    fn report_failure(&self, call: &str) {
        let code = self.functions.error();
        if let Some(store) = self.report {
            store.warn(format!("{call} failed: {code:#06X}"));
        }
    }
}

impl Drop for Initialized<'_, '_> {
    fn drop(&mut self) {
        self.uses.leave(self.display.raw.addr(), || {
            // SAFETY: `display` は得た display で、もとの接続は開いている（`NativeDisplay::new` の条件）。
            // この crate の中に、同じ display の初期化した値はもう無い。
            let done = unsafe { (self.functions.0.terminate)(self.display.raw.as_ptr()) };
            if done == 0 {
                self.report_failure("eglTerminate");
            }
        });
    }
}

/// framebuffer の config。もとの display が初期化されている間だけ使える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Config(Handle);

impl SetupCalls for Initialized<'_, '_> {
    type Config = Config;

    fn string(&self, name: i32) -> Result<String, i32> {
        self.functions.string(Some(self), name)
    }

    fn choose_config(&self, attributes: &[i32]) -> Result<Option<Config>, i32> {
        // EGL は名前と値の組で読む。終わりの `EGL_NONE` が値の位置にあると、並びの先を読む。
        assert!(attributes.len() % 2 == 1 && attributes.last() == Some(&EGL_CONFIG_NONE));
        let (mut config, mut count) = (ptr::null_mut(), 0);
        // SAFETY: `display` は初期化した display。`attributes` は名前と値の組の後に、名前の位置の `EGL_NONE` で終わり、
        // 呼び出しの間は生きている。
        // 書き込み先は config 1 つと `i32` 1 つで、渡した大きさ 1 を超えて書かれない。
        let done = unsafe {
            (self.functions.0.choose_config)(
                self.display.raw.as_ptr(),
                attributes.as_ptr(),
                &raw mut config,
                1,
                &raw mut count,
            )
        };
        if done == 0 {
            return Err(self.functions.error());
        }
        // null は `EGL_NO_CONFIG_KHR` と同じ値なので、config として使わない。
        Ok(Handle::new(config).filter(|_| count > 0).map(Config))
    }
}

/// 用意のできた display。破棄すると、使っている数から外れる。
#[derive(Debug)]
pub(super) struct EglDisplay<'f, 'w> {
    initialized: Initialized<'f, 'w>,
    /// display を得た経路。
    pub(super) route: Route,
    /// 版・拡張・config の答え。
    pub(super) setup: Setup<Config>,
}

/// 作った context と、もとの display。drop で surface と context を破棄し、その後に display を手放す。
///
/// current にするのは `make_current` が返す値の間だけ。外せなかったときは `broken` が真で、そのスレッドで current のまま残りうる。
#[derive(Debug)]
pub(super) struct EglContext<'f, 'w> {
    /// context と、その作り方。
    created: Created<Handle>,
    /// surface を持たずに current にできない display の、1×1 の pbuffer。
    surface: Option<Handle>,
    /// 一度、current を外せなかったか。そのあとは current にしない。
    broken: Cell<bool>,
    display: EglDisplay<'f, 'w>,
}

impl Drop for EglContext<'_, '_> {
    fn drop(&mut self) {
        let initialized = &self.display.initialized;
        let functions = initialized.functions;
        if let Some(surface) = self.surface {
            // SAFETY: surface はこの display で作り、破棄はここだけ。display はまだ初期化されている。
            let done = unsafe {
                (functions.0.destroy_surface)(initialized.display.raw.as_ptr(), surface.as_ptr())
            };
            if done == 0 {
                initialized.report_failure("eglDestroySurface");
            }
        }
        // SAFETY: context はこの display で作り、破棄はここだけ。`display` の欄はこの後に落ちるので、まだ初期化されている。
        let done = unsafe {
            (functions.0.destroy_context)(
                initialized.display.raw.as_ptr(),
                self.created.context.as_ptr(),
            )
        };
        if done == 0 {
            initialized.report_failure("eglDestroyContext");
        }
    }
}

/// context を current にできなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindFailure {
    /// このスレッドで、このモジュールの context がまだ current。
    Nested,
    /// 前に current を外せなかった。
    Unusable,
    /// EGL の呼び出しの失敗。中は `eglGetError` の番号。
    Egl(i32),
}

impl fmt::Display for BindFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nested => f.write_str("another GL context is current on this thread"),
            Self::Unusable => f.write_str("the context could not be released earlier"),
            Self::Egl(code) => write!(f, "eglGetError {code:#06X}"),
        }
    }
}

/// `context` をこのスレッドで current にする。返す値を落とすと外す。
///
/// このスレッドで、返した値がまだ在る間は、EGL を呼ばずに断る。重ねると、内側の context への切り替えや内側の値を
/// 落とすことで、外側の値の間の current が崩れるため。
fn make_current<'f, 'w, C>(context: C) -> Result<Binding<'f, 'w, C>, BindFailure>
where
    C: Deref<Target = EglContext<'f, 'w>>,
{
    if BOUND_HERE.get() {
        return Err(BindFailure::Nested);
    }
    context.bind()?;
    BOUND_HERE.set(true);
    Ok(Binding(context, PhantomData))
}

impl EglContext<'_, '_> {
    fn driver(&self) -> ContextDriver<'_, '_, '_> {
        ContextDriver {
            initialized: &self.display.initialized,
            config: self.display.setup.config,
        }
    }

    fn bind(&self) -> Result<(), BindFailure> {
        if self.broken.get() {
            return Err(BindFailure::Unusable);
        }
        self.driver()
            .bind_api(self.created.api)
            .map_err(BindFailure::Egl)?;
        let initialized = &self.display.initialized;
        let functions = initialized.functions;
        let surface = self.surface.map_or(ptr::null_mut(), Handle::as_ptr);
        // SAFETY: display は初期化していて、context と surface はこの display で作り、`self` を借りている間は破棄しない。
        // surface が null なのは、surface を持たずに current にできる display だけ（`needs_pbuffer`）。ほかのスレッドで
        // current の context を渡すと、EGL は失敗を返す。
        let done = unsafe {
            (functions.0.make_current)(
                initialized.display.raw.as_ptr(),
                surface,
                surface,
                self.created.context.as_ptr(),
            )
        };
        if done == 0 {
            return Err(BindFailure::Egl(functions.error()));
        }
        Ok(())
    }

    /// このスレッドの current を外す。外せなければ、この context を以後使わない。
    fn release(&self) {
        // 外すのは、いまの client API の context。印の間に替わっていても、この context の API を選び直す。
        // 選べなければ、ほかの API の context を外しうるので、外す呼び出しをしない。失敗の番号は `bind_api` が読み切る。
        if self.driver().bind_api(self.created.api).is_err() {
            self.broken.set(true);
            return;
        }
        let initialized = &self.display.initialized;
        let functions = initialized.functions;
        // SAFETY: display は初期化していて、surface と context を渡さず、このスレッドの current を外す。
        let done = unsafe {
            (functions.0.make_current)(
                initialized.display.raw.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if done == 0 {
            functions.error();
            self.broken.set(true);
        }
    }
}

/// context を current から外せなかったときの、作成の失敗の原因。
const RELEASE_FAILURE: &str = "eglMakeCurrent failed to release the context";

/// context を使える形にできなかった失敗。
fn unusable(cause: String) -> ContractError {
    ContractError::DeviceUnavailable(format!(
        "unable to create OpenGL or GLES 3.x context: {cause}"
    ))
}

impl EglContext<'static, 'static> {
    /// GL の関数の表を読み込み、順番に並べて使う値にする。
    ///
    /// このスレッドで context を current にするのは、読み込みと下の設定の間だけ。失敗したら context と display を手放す。
    ///
    /// sRGB の描画先を持つ display のデスクトップの GL は、もう一度 current にして `FRAMEBUFFER_SRGB` を有効にする。
    /// GLES には無い切り替えなので呼ばない。
    pub(super) fn into_shared(self) -> Result<SharedContext, ContractError> {
        let binding = make_current(&self)
            .map_err(|failure| unusable(format!("eglMakeCurrent failed: {failure}")))?;
        let get_proc_address = self.display.initialized.functions.0.get_proc_address;
        let mut address = |name: &CStr| {
            // SAFETY: `name` は NUL 終端で、呼び出しの間は生きている。
            unsafe { get_proc_address(name.as_ptr()) }
        };
        // SAFETY: context は `binding` が落ちるまで、このスレッドで current。context は、EGL 1.5 以上か
        // `get_all_proc_addresses` の拡張のある display でだけ作る（`create_context`）。番地は、閉じないライブラリと EGL の実装のもの。
        // 表は、この context を持つ `EglSource` だけが使う。
        let functions = unsafe { gl::load::load(&mut address) };
        drop(binding);
        let functions = functions.map_err(|error| unusable(error.cause()))?;
        if self.broken.get() {
            return Err(unusable(RELEASE_FAILURE.into()));
        }
        let srgb = self.display.setup.srgb != SrgbFramebuffer::Unavailable
            && self.created.api == ClientApi::Desktop;
        let source = Arc::new(EglSource {
            context: Mutex::new(self),
            functions,
        });
        let shared = SharedContext::new(source);
        if srgb {
            // 読み込みの印は `unsafe` を足さずには作れないので、順番を取り直して current にする。有効にした状態は context に残る。
            let entered = shared.enter().map_err(unusable)?;
            enable_framebuffer_srgb(&entered);
            drop(entered);
            // 外せなければ、読み込みの後と同じく作成を失敗にする。
            if shared.release_failed() {
                return Err(unusable(RELEASE_FAILURE.into()));
            }
        }
        Ok(shared)
    }
}

/// このスレッドで current にした context。落とすと外す。
///
/// current はスレッドに属するので、`C` の型に依らず、この値はほかのスレッドへ渡せない。
struct Binding<'f, 'w, C>(C, PhantomData<*const ()>)
where
    C: Deref<Target = EglContext<'f, 'w>>;

impl<'f, 'w, C> Drop for Binding<'f, 'w, C>
where
    C: Deref<Target = EglContext<'f, 'w>>,
{
    fn drop(&mut self) {
        BOUND_HERE.set(false);
        self.0.release();
    }
}

impl<'f, 'w, C> HoldsCurrent for Binding<'f, 'w, C> where C: Deref<Target = EglContext<'f, 'w>> {}

/// 基盤が作った EGL の context と、その GL の関数の表。`into_shared` だけが作り、`SharedContext` 1 つに渡す。
///
/// 鍵は `Sync` を得るためのもの。取るのは、順番（`Held`）を取った側と、作成の途中でほかの持ち主がいない
/// `release_failed` だけなので、待たない。
struct EglSource {
    context: Mutex<EglContext<'static, 'static>>,
    functions: gl::Functions,
}

impl MarkSource for EglSource {
    fn release_failed(&self) -> bool {
        let context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        context.broken.get()
    }

    fn mark(&self, _turn: &Held<'_>) -> Result<Current<'_>, String> {
        let context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        let binding = make_current(context)
            .map_err(|failure| format!("failed to make the GL context current: {failure}"))?;
        // SAFETY: `functions` はこの context で読み込んだ表で、ほかの context には使わない。`binding` が在る間、context は
        // このスレッドで current で、順番があるのでほかのスレッドは current にしない。
        Ok(unsafe { Current::new(&self.functions, Box::new(binding)) })
    }
}

/// 初期化した display の config の上で context を作る呼び出し。
struct ContextDriver<'a, 'f, 'w> {
    initialized: &'a Initialized<'f, 'w>,
    config: Config,
}

impl ContextCalls for ContextDriver<'_, '_, '_> {
    type Context = Handle;

    fn bind_api(&self, api: ClientApi) -> Result<(), i32> {
        let api = match api {
            ClientApi::Desktop => EGL_OPENGL_API,
            ClientApi::Es => EGL_OPENGL_ES_API,
        };
        let functions = self.initialized.functions;
        // SAFETY: 引数は列挙の値だけで、呼んだスレッドの状態を変える。受けない値には失敗が返る。
        if unsafe { (functions.0.bind_api)(api) } == 0 {
            return Err(functions.error());
        }
        Ok(())
    }

    fn create_context(&self, attributes: &[i32]) -> Result<Handle, i32> {
        // EGL は名前と値の組で読む。終わりの `EGL_NONE` が値の位置にあると、並びの先を読む。
        assert!(attributes.len() % 2 == 1 && attributes.last() == Some(&EGL_CONFIG_NONE));
        let functions = self.initialized.functions;
        // SAFETY: `display` は初期化した display で、`config` はその display で選んだ config。共有する context は
        // 渡さない（`EGL_NO_CONTEXT`）。`attributes` は名前と値の組の後に、名前の位置の `EGL_NONE` で終わり、
        // 呼び出しの間は生きている。
        let context = unsafe {
            (functions.0.create_context)(
                self.initialized.display.raw.as_ptr(),
                self.config.0.as_ptr(),
                ptr::null_mut(),
                attributes.as_ptr(),
            )
        };
        Handle::new(context).ok_or_else(|| functions.error())
    }
}

impl<'f, 'w> EglDisplay<'f, 'w> {
    /// この display の上に context を作る。失敗したら display を手放す。`gles_minor_version` は GLES の context にだけ当たる。
    pub(super) fn into_context(
        self,
        flags: InstanceFlags,
        gles_minor_version: Gles3MinorVersion,
    ) -> Result<EglContext<'f, 'w>, ContractError> {
        let es_minor = es_minor(gles_minor_version)?;
        let functions = self.initialized.functions;
        // 読めない文字列は空とする。番号は `string` が読み切る。
        let client_extensions = functions.string(None, EGL_EXTENSIONS).unwrap_or_default();
        // `EGL_CLIENT_APIS` は EGL 1.2 からの値で、デスクトップの GL を選べるのは 1.4 から。
        let client_apis = if self.setup.version >= (1, 4) {
            SetupCalls::string(&self.initialized, EGL_CLIENT_APIS).unwrap_or_default()
        } else {
            String::new()
        };
        let facts = DisplayFacts {
            version: self.setup.version,
            display_extensions: &self.setup.extensions,
            client_extensions: &client_extensions,
            client_apis: &client_apis,
        };
        let calls = ContextDriver {
            initialized: &self.initialized,
            config: self.setup.config,
        };
        let created = create_context(&calls, facts, flags, es_minor)?;
        // この後の失敗では、値を落として context と display を手放す。
        let mut context = EglContext {
            created,
            surface: None,
            broken: Cell::new(false),
            display: self,
        };
        if needs_pbuffer(
            context.display.setup.version,
            &context.display.setup.extensions,
        ) {
            context.surface = Some(context.display.pbuffer()?);
        }
        Ok(context)
    }

    /// 1×1 の pbuffer の surface を作る。
    fn pbuffer(&self) -> Result<Handle, ContractError> {
        let functions = self.initialized.functions;
        // SAFETY: display は初期化していて、config はその display で選んだもの。pbuffer に使えない config なら、EGL は
        // 失敗を返す。属性の並びは名前と値の組の後に `EGL_NONE` で終わる定数。
        let surface = unsafe {
            (functions.0.create_pbuffer_surface)(
                self.initialized.display.raw.as_ptr(),
                self.setup.config.0.as_ptr(),
                PBUFFER_ATTRIBUTES.as_ptr(),
            )
        };
        Handle::new(surface).ok_or_else(|| {
            ContractError::DeviceUnavailable(format!(
                "error in create_pbuffer_surface: eglGetError {:#06X}",
                functions.error()
            ))
        })
    }
}

/// GL の部品を作る。束ねた instance が部品を作る口（`PartCtor`）の形。
///
/// ウィンドウシステムへの接続は渡さない。display を得て context を作り、GL の関数の表を読み込む。
/// 失敗は理由の文だけを返し、束ねた instance が GL を外して理由を残す。
///
/// context と surface の破棄と `eglTerminate` の失敗は、旗に依らずプロセスで 1 つの置き場に積み、後の列挙に出る。
///
/// 検証の旗のときのメッセージの受け取りは、置き場も登録もプロセスで 1 つ。検証の旗の instance の列挙は置き場の全部を
/// 取り出すので、別の instance や、作成に失敗した部品のときのメッセージも混ざる。破棄と終了の失敗の置き場も同じで、
/// 取り出した列挙の背後実装のものとは限らない。登録は、このプロセスのほかの EGL の利用者の登録を置き換える。ほかの利用者が後で登録し直すと受け取りは止まり、この crate は気付かない。
/// 同じプロセスのほかの EGL の利用者の呼び出しのメッセージも受ける。
///
/// 呼んだ側のスレッドと、このプロセスには、次のことが残る。
///
/// - 作成は、呼んだスレッドの current の context と、選んだ client API を置き換えて、戻さない。
/// - ここで得る display はプロセスの中で共有されうるが、`DisplayUses` はこの crate の分しか数えない。
///   最後の部品を落とすと、ほかの利用者がいても `eglTerminate` を呼ぶ。
/// - メッセージを受け取る関数の登録は解除しないので、この crate を含むライブラリは途中で外せない。GL の受け取りの登録も、
///   context を落とすときに解除できないことがあるので同じ。
/// - 検証の旗で GL の受け取りを登録した部品は、最後の持ち主が落ちるときに解除のために context を current にする。落とした
///   スレッドの current の context と client API を置き換えて、戻さない。
pub(super) fn part(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
    /// このプロセスで、受け取る関数の登録が成功したか。
    static REGISTERED: Mutex<bool> = Mutex::new(false);
    let flags = descriptor.flags;
    // display の初期化のメッセージも受けるので、登録を先にする。
    let logs = Functions::loaded()
        .map_err(ContractError::from)
        .and_then(|functions| enable_debug_output(functions, flags, &REGISTERED, &MESSAGES));
    part_with_logs(
        logs,
        |failures| open(None, flags, failures),
        flags,
        &FAILURES,
        &descriptor.gl,
    )
}

/// 登録の結果と display から部品を作る。`logs` は受けたメッセージの置き場で、`failures` は破棄の失敗の置き場。
/// `display` には `failures` をそのまま渡し、積む側と列挙が取り出す側を同じ置き場にする。
///
/// 登録が失敗なら display を得ずに、その理由を返す。部品は、置き場を列挙へ渡す部品で包む。
fn part_with_logs(
    logs: Result<Option<&'static MessageStore>, ContractError>,
    display: impl FnOnce(&'static MessageStore) -> Result<EglDisplay<'static, 'static>, ContractError>,
    flags: InstanceFlags,
    failures: &'static MessageStore,
    options: &GlBackendOptions,
) -> Result<Arc<dyn BackendPart>, String> {
    let (display, store) = match logs {
        Ok(store) => (display(failures), store),
        Err(failure) => (Err(failure), None),
    };
    let part = part_from(display, flags, options)?;
    Ok(Arc::new(LoggedPart {
        inner: part,
        failures,
        received: store,
    }))
}

/// 検証の旗があれば、受けたメッセージの置き場（`store`）を返す。旗が無ければ `None`。client の拡張に `EGL_KHR_debug` があれば、
/// メッセージを受け取る関数も登録する。拡張が無くても置き場は返す。
///
/// 登録はプロセスに 1 つで、このプロセスのほかの EGL の利用者が登録した関数は置き換わる。成功した後は呼び直さない。
/// 登録の呼び出しが失敗したら、受け取らないまま進み、`store` に警告を 1 件ためて返す。関数を引けないときは失敗。
fn enable_debug_output(
    functions: &Functions,
    flags: InstanceFlags,
    registered: &Mutex<bool>,
    store: &'static MessageStore,
) -> Result<Option<&'static MessageStore>, ContractError> {
    if !flags.contains(InstanceFlags::VALIDATION) {
        return Ok(None);
    }
    // 対応しない実装は拡張の並びに null を返す。
    let extensions = functions.string(None, EGL_EXTENSIONS).unwrap_or_default();
    if !extensions
        .split_ascii_whitespace()
        .any(|name| name == "EGL_KHR_debug")
    {
        return Ok(Some(store));
    }
    let mut registered = registered.lock().unwrap_or_else(PoisonError::into_inner);
    if *registered {
        return Ok(Some(store));
    }
    // SAFETY: 名前は NUL 終端の定数。`eglGetProcAddress` は display が無くても呼べる。
    let address = unsafe { (functions.0.get_proc_address)(c"eglDebugMessageControlKHR".as_ptr()) };
    if address.is_null() {
        return Err(ContractError::DeviceUnavailable(
            "failed to get eglDebugMessageControlKHR proc address".into(),
        ));
    }
    // SAFETY: null でない番地は、client の拡張に `EGL_KHR_debug` がある実装の `eglDebugMessageControlKHR` で、
    // `DebugMessageControl` は拡張の宣言と同じ署名。
    let control = unsafe { mem::transmute::<*const c_void, DebugMessageControl>(address) };
    // SAFETY: `debug_message` は拡張の宣言と同じ署名の、この crate が読み込まれている間在る関数。属性の並びは
    // `EGL_NONE` で終わる定数で、呼び出しの間だけ読まれる。登録はプロセスが終わるまで残るので、この crate を含む
    // ライブラリが途中で外されないことを前提にする。
    let code = unsafe { control(Some(debug_message), CONTROL_ATTRIBUTES.as_ptr()) };
    *registered = code == EGL_SUCCESS_CODE;
    if !*registered {
        // このスレッドの番号を読み捨てて、後の呼び出しの失敗の番号に混ぜない。
        functions.error();
        store.warn(format!(
            "eglDebugMessageControlKHR failed: {code:#06X}; EGL debug messages are not received"
        ));
    }
    Ok(Some(store))
}

/// EGL がメッセージを渡す関数。呼んだスレッドにも、実装の内部のスレッドにも呼ばれうる。
///
/// EGL は呼ばない（拡張はこの中の EGL の呼び出しを未定義とする）。触るのは `MESSAGES` だけ。
///
/// # Safety
///
/// `command` と `message` は、null か、呼び出しの間だけ読める NUL 終端の文字列であること。
unsafe extern "system" fn debug_message(
    error: u32,
    command: *const c_char,
    message_type: i32,
    _thread_label: *mut c_void,
    _object_label: *mut c_void,
    message: *const c_char,
) {
    // panic を EGL の側へ出さない。
    let _ = panic::catch_unwind(|| {
        // SAFETY: `command` の条件は、呼び手（EGL）がこの関数の条件として保証している。戻る前に写し終える。
        let command = unsafe { copy_bounded(command, COMMAND_BYTES) };
        // SAFETY: `message` の条件も同じ。
        let message = unsafe { copy_bounded(message, TEXT_BYTES) };
        MESSAGES.push(error, command.as_deref(), message_type, message.as_deref());
    });
}

/// NUL の手前か `limit` バイトまでを写す。null は `None`。
///
/// # Safety
///
/// `text` は、null か、NUL か `limit` バイト目のうち先に来る方まで読める番地であること。
unsafe fn copy_bounded(text: *const c_char, limit: usize) -> Option<Vec<u8>> {
    if text.is_null() {
        return None;
    }
    let text = text.cast::<u8>();
    let mut bytes = Vec::new();
    while bytes.len() < limit {
        // SAFETY: 前の番地はどれも NUL でなく、`limit` に届いていないので、この番地は読める（呼び手の条件）。
        let byte = unsafe { *text.add(bytes.len()) };
        if byte == 0 {
            break;
        }
        bytes.push(byte);
    }
    Some(bytes)
}

/// 得た display か、得るまでの失敗から、GL の部品を作る。検証の旗があれば、context の debug のメッセージの受け取りも登録する。
/// `options` の GLES への指定は GLES の context に当て、デスクトップの GL では部品の警告にする。
fn part_from(
    display: Result<EglDisplay<'static, 'static>, ContractError>,
    flags: InstanceFlags,
    options: &GlBackendOptions,
) -> Result<Arc<dyn BackendPart>, String> {
    let context = display.and_then(|display| {
        let context = display.into_context(flags, options.gles_minor_version)?;
        let api = context.created.api;
        let mut context = context.into_shared()?;
        debug::receive_messages(&mut context, flags)
            .map_err(|_| unusable(RELEASE_FAILURE.into()))?;
        Ok((context, api))
    });
    match context {
        Ok((context, api)) => {
            let part = GlPart::new(context)
                .with_debug_fns(options.debug_fns)
                .with_fence_behavior(options.fence_behavior);
            Ok(Arc::new(match api {
                ClientApi::Desktop => part.on_desktop(options),
                ClientApi::Es => part,
            }))
        }
        // 種類は束ねた側が付けるので、文だけを返す。
        Err(ContractError::DeviceUnavailable(reason)) => Err(reason),
        Err(other) => Err(other.to_string()),
    }
}

/// EGL のライブラリを開き、display を得て、config を選ぶ。
pub(super) fn open<'w>(
    native: Option<NativeDisplay<'w>>,
    flags: InstanceFlags,
    failures: &'static MessageStore,
) -> Result<EglDisplay<'static, 'w>, ContractError> {
    /// プロセスで 1 つの表。
    static USES: DisplayUses = DisplayUses::new();
    let functions = Functions::loaded()?;
    let (route, display) = open_with(functions, native, flags)?;
    let rules = TierRules::new(cfg!(target_os = "android"), cfg!(target_env = "ohos"));
    Ok(prepare(functions, &USES, route, display, rules, failures)?)
}

/// `display` を初期化して config を選ぶ。失敗したら、初期化を取り消してから返す。
///
/// 破棄と終了の失敗は `failures` に積む。
fn prepare<'f, 'w>(
    functions: &'f Functions,
    uses: &'f DisplayUses,
    route: Route,
    display: Display<'w>,
    rules: TierRules,
    failures: &'static MessageStore,
) -> Result<EglDisplay<'f, 'w>, SetupFailure> {
    let (mut initialized, version) = Initialized::new(functions, uses, display)?;
    // 後の段の失敗で終了するときの失敗も積むので、初期化の直後に渡す。
    initialized.report = Some(failures);
    let setup = set_up(&initialized, version, rules)?;
    Ok(EglDisplay {
        initialized,
        route,
        setup,
    })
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
    use std::cell::RefCell;
    #[cfg(feature = "sync-request")]
    use std::ffi::CString;
    use std::thread::{self, ThreadId};

    use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, PowerPreference};
    use fandhe_silicon_core::backend_set::BackendSet;
    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::diagnostic_message::LogKind;
    use fandhe_silicon_core::instance::{
        GlDebugFns, GlFenceBehavior, Instance, MemoryBudgetThresholds, ShaderLogOptions,
    };
    #[cfg(feature = "sync-request")]
    use fandhe_silicon_core::{
        adapter::AdapterOptions, diagnostic_message::DiagnosticMessage, instance::SyncInstance,
    };

    use super::super::context::EnterError;
    use super::super::debug::is_registered;
    use super::super::gl::{DebugProc, call_debug_callback, debug_message_callback};
    use super::*;
    use crate::instance::BundledInstance;
    use crate::instance::part::{AdapterPart, PartContext, PartCtor, PartList};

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
        /// 初期化した display の拡張の文字列。
        static DISPLAY_EXTENSIONS: Cell<Option<&'static CStr>> = const { Cell::new(Some(c"")) };
        /// `initialize_of`・`terminate_of`・`choose_of` の戻り値。
        static DONE: Cell<u32> = const { Cell::new(1) };
        /// `choose_of` が書く config と個数。
        static CHOSEN: Cell<(*mut c_void, i32)> = const { Cell::new((ptr::null_mut(), 0)) };
        /// 初期化と終了の呼び出しと、受けた属性の並び。
        static LIFE: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static ATTRIBUTES: RefCell<Vec<Vec<i32>>> = const { RefCell::new(Vec::new()) };
        /// `eglBindAPI` が受けた値と、`eglCreateContext` が受けた config の番地・共有の番地・属性の並び。
        static BOUND: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        static CREATED: RefCell<Vec<(usize, usize, Vec<i32>)>> = const { RefCell::new(Vec::new()) };
        /// `create_of` が返す context。
        static CONTEXT: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
        static CLIENT_APIS: Cell<&'static CStr> = const { Cell::new(c"OpenGL OpenGL_ES") };
        /// `destroy_of` を失敗させるか。ほかの呼び出しの成否は `DONE` が決める。
        static DESTROY_FAILS: Cell<bool> = const { Cell::new(false) };
        /// `pbuffer_of` が返す surface。
        static SURFACE: Cell<*mut c_void> = const { Cell::new(ptr::null_mut()) };
        /// `current_of` が受けた draw と read の surface の番地。
        static DRAWN: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
        static CURRENT_FAILS: Cell<bool> = const { Cell::new(false) };
        static BIND_FAILS: Cell<bool> = const { Cell::new(false) };
        static RELEASE_FAILS: Cell<bool> = const { Cell::new(false) };
        static SURFACE_DESTROY_FAILS: Cell<bool> = const { Cell::new(false) };
        static TERMINATE_FAILS: Cell<bool> = const { Cell::new(false) };
        static GL_VERSION_TEXT: Cell<&'static CStr> = const { Cell::new(c"3.3") };
        static SHADING_TEXT: Cell<&'static CStr> = const { Cell::new(c"3.30") };
        static ENABLED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
        static ENABLE_BREAKS_RELEASE: Cell<bool> = const { Cell::new(false) };
        static CURRENT_FAILS_AFTER_RELEASE: Cell<bool> = const { Cell::new(false) };
        static DEBUG_CALLBACKS: RefCell<Vec<(Option<DebugProc>, usize)>> =
            const { RefCell::new(Vec::new()) };
        static DEBUG_CALLBACK_BREAKS_RELEASE: Cell<bool> = const { Cell::new(false) };
    }

    /// `DONE` を返す。失敗なら `EGL_BAD_ALLOC` を立てる。
    fn done() -> u32 {
        if DONE.get() == 0 {
            ERROR.set(EGL_BAD_ALLOC);
        }
        DONE.get()
    }

    /// `eglInitialize` の模擬。
    ///
    /// # Safety
    ///
    /// `major` と `minor` は、書き込める `i32` を指すこと。
    unsafe extern "system" fn initialize_of(
        display: *mut c_void,
        major: *mut i32,
        minor: *mut i32,
    ) -> u32 {
        assert_eq!(display, DISPLAY.as_ptr());
        LIFE.with_borrow_mut(|life| life.push("initialize"));
        if DONE.get() != 0 {
            // SAFETY: 呼び出し側が、書き込めることを保証している。
            unsafe {
                major.write(1);
                minor.write(4);
            }
        }
        done()
    }

    extern "system" fn terminate_of(display: *mut c_void) -> u32 {
        assert_eq!(display, DISPLAY.as_ptr());
        LIFE.with_borrow_mut(|life| life.push("terminate"));
        if TERMINATE_FAILS.get() {
            ERROR.set(EGL_BAD_ALLOC);
            return 0;
        }
        done()
    }

    /// `eglChooseConfig` の模擬。受けた属性を控え、`CHOSEN` を書く。
    ///
    /// # Safety
    ///
    /// `attributes` は `EGL_NONE` で終わる並びを、`configs` と `count` は書き込める値を指すこと。
    unsafe extern "system" fn choose_of(
        display: *mut c_void,
        attributes: *const i32,
        configs: *mut *mut c_void,
        size: i32,
        count: *mut i32,
    ) -> u32 {
        assert_eq!((display, size), (DISPLAY.as_ptr(), 1));
        let mut values = vec![];
        while values.last() != Some(&EGL_CONFIG_NONE) {
            // SAFETY: `EGL_NONE` を読んだら止まるので、並びの中だけを読む。
            values.push(unsafe { attributes.add(values.len()).read() });
        }
        ATTRIBUTES.with_borrow_mut(|received| received.push(values));
        let (config, found) = CHOSEN.get();
        if DONE.get() != 0 {
            // SAFETY: 呼び出し側が、書き込めることを保証している。
            unsafe {
                configs.write(config);
                count.write(found);
            }
        }
        done()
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
        if !display.is_null() {
            assert_eq!(display, DISPLAY.as_ptr());
            return match name {
                0x3053 => c"vendor".as_ptr(),
                EGL_CLIENT_APIS => CLIENT_APIS.get().as_ptr(),
                EGL_EXTENSIONS => DISPLAY_EXTENSIONS.get().map_or(ptr::null(), CStr::as_ptr),
                other => panic!("{other:#X}"),
            };
        }
        assert_eq!(name, EGL_EXTENSIONS);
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

    extern "system" fn bind_of(api: u32) -> u32 {
        BOUND.with_borrow_mut(|bound| bound.push(api));
        if BIND_FAILS.get() {
            ERROR.set(EGL_BAD_ALLOC);
            return 0;
        }
        done()
    }

    /// `eglCreateContext` の模擬。受けた値を控え、`CONTEXT` を返す。
    ///
    /// # Safety
    ///
    /// `attributes` は `EGL_NONE` で終わる並びを指すこと。
    unsafe extern "system" fn create_of(
        display: *mut c_void,
        config: *mut c_void,
        share: *mut c_void,
        attributes: *const i32,
    ) -> *mut c_void {
        assert_eq!(display, DISPLAY.as_ptr());
        let mut values = vec![];
        while values.last() != Some(&EGL_CONFIG_NONE) {
            // SAFETY: `EGL_NONE` を読んだら止まるので、並びの中だけを読む。
            values.push(unsafe { attributes.add(values.len()).read() });
        }
        CREATED.with_borrow_mut(|created| created.push((config.addr(), share.addr(), values)));
        LIFE.with_borrow_mut(|life| life.push("create"));
        if CONTEXT.get().is_null() {
            ERROR.set(EGL_BAD_ALLOC);
        }
        CONTEXT.get()
    }

    extern "system" fn destroy_of(display: *mut c_void, context: *mut c_void) -> u32 {
        assert_eq!((display, context), (DISPLAY.as_ptr(), CONTEXT.get()));
        LIFE.with_borrow_mut(|life| life.push("destroy"));
        if DESTROY_FAILS.get() {
            ERROR.set(EGL_BAD_ALLOC);
            return 0;
        }
        done()
    }

    const SURFACE_AT: NonNull<c_void> = NonNull::<u128>::dangling().cast();

    /// `eglCreatePbufferSurface` の模擬。
    ///
    /// # Safety
    ///
    /// `attributes` は `EGL_NONE` で終わる並びを指すこと。
    unsafe extern "system" fn pbuffer_of(
        display: *mut c_void,
        config: *mut c_void,
        attributes: *const i32,
    ) -> *mut c_void {
        assert_eq!((display, config), (DISPLAY.as_ptr(), CONFIG.as_ptr()));
        let mut values = vec![];
        while values.last() != Some(&EGL_CONFIG_NONE) {
            // SAFETY: `EGL_NONE` を読んだら止まるので、並びの中だけを読む。
            values.push(unsafe { attributes.add(values.len()).read() });
        }
        assert_eq!(values, [0x3057, 1, 0x3056, 1, EGL_CONFIG_NONE]);
        LIFE.with_borrow_mut(|life| life.push("pbuffer"));
        if SURFACE.get().is_null() {
            ERROR.set(EGL_BAD_ALLOC);
        }
        SURFACE.get()
    }

    extern "system" fn destroy_surface_of(display: *mut c_void, surface: *mut c_void) -> u32 {
        assert_eq!((display, surface), (DISPLAY.as_ptr(), SURFACE.get()));
        LIFE.with_borrow_mut(|life| life.push("destroy surface"));
        if SURFACE_DESTROY_FAILS.get() {
            ERROR.set(EGL_BAD_ALLOC);
            return 0;
        }
        done()
    }

    extern "system" fn current_of(
        display: *mut c_void,
        draw: *mut c_void,
        read: *mut c_void,
        context: *mut c_void,
    ) -> u32 {
        assert_eq!(display, DISPLAY.as_ptr());
        if context.is_null() {
            assert!(draw.is_null() && read.is_null());
            LIFE.with_borrow_mut(|life| life.push("release"));
            if CURRENT_FAILS_AFTER_RELEASE.get() {
                CURRENT_FAILS.set(true);
            }
            if RELEASE_FAILS.get() {
                ERROR.set(EGL_BAD_ALLOC);
                return 0;
            }
            return done();
        }
        assert_eq!(context, CONTEXT.get());
        DRAWN.with_borrow_mut(|drawn| drawn.push((draw.addr(), read.addr())));
        LIFE.with_borrow_mut(|life| life.push("current"));
        if CURRENT_FAILS.get() {
            ERROR.set(EGL_BAD_ALLOC);
            return 0;
        }
        done()
    }

    /// `glGetString` の模擬。GL の版とシェーダー言語の版だけを答える。
    extern "system" fn gl_string_of(name: u32) -> *const u8 {
        match name {
            0x1F02 => GL_VERSION_TEXT.get().as_ptr().cast(),
            0x8B8C => SHADING_TEXT.get().as_ptr().cast(),
            _ => ptr::null(),
        }
    }

    /// `glEnable` の模擬。受けた値を記録する。
    extern "system" fn enable_of(capability: u32) {
        ENABLED.with_borrow_mut(|enabled| enabled.push(capability));
        if ENABLE_BREAKS_RELEASE.get() {
            RELEASE_FAILS.set(true);
        }
    }

    /// `glDebugMessageCallback` の模擬。受けた関数と利用者データを記録する。
    extern "system" fn debug_callback_of(callback: Option<DebugProc>, user: *const c_void) {
        DEBUG_CALLBACKS.with_borrow_mut(|calls| calls.push((callback, user.addr())));
        if callback.is_none() {
            LIFE.with_borrow_mut(|life| life.push("unregister"));
        }
        if DEBUG_CALLBACK_BREAKS_RELEASE.get() {
            RELEASE_FAILS.set(true);
        }
    }

    extern "system" fn gl_stringi_of(_: u32, _: u32) -> *const u8 {
        ptr::null()
    }

    /// `glGetIntegerv` の模擬。拡張の数を 0 と答える。
    ///
    /// # Safety
    ///
    /// `data` は、書き込める `i32` を指すこと。
    unsafe extern "system" fn gl_integer_of(_: u32, data: *mut i32) {
        // SAFETY: 呼び出し側が、書き込めることを保証している。
        unsafe { data.write(0) };
    }

    /// `eglGetProcAddress` の模擬。版と拡張を読む 3 つと、メッセージの登録以外の番地は、呼ばれない目印。
    ///
    /// # Safety
    ///
    /// `name` は、読める NUL 終端の文字列を指すこと。
    unsafe extern "system" fn proc_of(name: *const c_char) -> *const c_void {
        // SAFETY: 呼び出し側が、NUL 終端の文字列を指すことを保証している。
        let name = unsafe { CStr::from_ptr(name) };
        match name.to_bytes() {
            b"glGetString" => gl_string_of as *const c_void,
            b"glGetStringi" => gl_stringi_of as *const c_void,
            b"glGetIntegerv" => gl_integer_of as *const c_void,
            b"glEnable" => enable_of as *const c_void,
            b"glDebugMessageCallback" => debug_callback_of as *const c_void,
            b"eglDebugMessageControlKHR" => control_of as *const c_void,
            _ => ptr::without_provenance(0x1000),
        }
    }

    fn functions(get_platform_display: Option<GetPlatformDisplay>) -> Functions {
        // SAFETY: どれも同じ署名の、プロセスが終わるまで在る関数。
        unsafe {
            Functions::new(FunctionPointers {
                get_error: error_of,
                query_string: string_of,
                get_display: display_of,
                get_platform_display,
                initialize: initialize_of,
                terminate: terminate_of,
                choose_config: choose_of,
                bind_api: bind_of,
                create_context: create_of,
                destroy_context: destroy_of,
                create_pbuffer_surface: pbuffer_of,
                destroy_surface: destroy_surface_of,
                make_current: current_of,
                get_proc_address: proc_of,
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
            assert_eq!(display.raw, Handle(DISPLAY));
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

    const DESKTOP: TierRules = TierRules::new(false, false);
    const CONFIG: NonNull<c_void> = NonNull::<u32>::dangling().cast();

    /// 既定の経路で得た display を用意する。
    fn prepared<'f>(
        functions: &'f Functions,
        uses: &'f DisplayUses,
    ) -> Result<EglDisplay<'f, 'static>, SetupFailure> {
        let display = Display {
            raw: Handle(DISPLAY),
            _connection: PhantomData,
        };
        prepare(
            functions,
            uses,
            Route::Default,
            display,
            DESKTOP,
            leaked_store(),
        )
    }

    #[test]
    fn a_display_is_initialized_for_each_value_and_terminated_with_the_last() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        CHOSEN.set((CONFIG.as_ptr(), 1));
        let first = prepared(&functions, &uses).unwrap();
        let second = prepared(&functions, &uses).unwrap();
        assert_eq!(first.setup.version, (1, 4));
        assert_eq!(first.setup.vendor, "vendor");
        assert_eq!(first.setup.config, Config(Handle(CONFIG)));
        assert_eq!(LIFE.take(), ["initialize", "initialize"]);
        drop(first);
        assert_eq!(LIFE.take(), Vec::<&str>::new());
        // 終了が失敗しても、番号は次の呼び出しへ残らない。
        DONE.set(0);
        drop(second);
        assert_eq!(LIFE.take(), ["terminate"]);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    #[test]
    fn a_failure_after_the_initialization_terminates_the_display() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        // 拡張を読めない。
        DISPLAY_EXTENSIONS.set(None);
        let failure = SetupFailure::Extensions(EGL_SUCCESS);
        assert_eq!(prepared(&functions, &uses).unwrap_err(), failure);
        assert_eq!(LIFE.take(), ["initialize", "terminate"]);
        // config が無い。
        DISPLAY_EXTENSIONS.set(Some(c""));
        let failure = SetupFailure::NoConfig(vec![]);
        assert_eq!(prepared(&functions, &uses).unwrap_err(), failure);
        assert_eq!(LIFE.take(), ["initialize", "terminate"]);
        let tried: Vec<usize> = ATTRIBUTES.take().iter().map(Vec::len).collect();
        assert_eq!(tried, [9, 7, 5]);
    }

    #[test]
    fn a_failed_initialization_is_not_terminated() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        DONE.set(0);
        let failure = SetupFailure::Initialize(EGL_BAD_ALLOC);
        assert_eq!(prepared(&functions, &uses).unwrap_err(), failure);
        assert_eq!(LIFE.take(), ["initialize"]);
    }

    #[test]
    fn only_a_counted_config_that_is_not_null_is_used() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = Display {
            raw: Handle(DISPLAY),
            _connection: PhantomData,
        };
        let (egl, _) = Initialized::new(&functions, &uses, display).unwrap();
        for (chosen, expected) in [
            ((CONFIG.as_ptr(), 1), Some(Config(Handle(CONFIG)))),
            ((CONFIG.as_ptr(), 0), None),
            ((ptr::null_mut(), 1), None),
        ] {
            CHOSEN.set(chosen);
            assert_eq!(egl.choose_config(&[EGL_CONFIG_NONE]), Ok(expected));
        }
        DONE.set(0);
        assert_eq!(egl.choose_config(&[EGL_CONFIG_NONE]), Err(EGL_BAD_ALLOC));
    }

    #[test]
    #[should_panic(expected = "attributes.len() % 2 == 1")]
    fn attributes_that_end_in_the_place_of_a_value_are_not_passed() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = Display {
            raw: Handle(DISPLAY),
            _connection: PhantomData,
        };
        let (egl, _) = Initialized::new(&functions, &uses, display).unwrap();
        let _ = egl.choose_config(&[0x3033, EGL_CONFIG_NONE]);
    }

    #[test]
    #[should_panic(expected = "attributes.last() == Some(&EGL_CONFIG_NONE)")]
    fn attributes_that_do_not_end_in_egl_none_are_not_passed() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = Display {
            raw: Handle(DISPLAY),
            _connection: PhantomData,
        };
        let (egl, _) = Initialized::new(&functions, &uses, display).unwrap();
        // 長さは奇数で、末尾だけが違う。渡す範囲の後の `EGL_NONE` は、検査が抜けても模擬の読み取りが止まる位置。
        let _ = egl.choose_config(&[0x3033, 0x1, 0x3033, EGL_CONFIG_NONE][..3]);
    }

    const CONTEXT_AT: NonNull<c_void> = NonNull::<u16>::dangling().cast();

    /// 既定の経路の display を用意する。版は 1.4 なので、関数の番地を引ける拡張を display に持たせる。
    fn ready<'f>(
        functions: &'f Functions,
        uses: &'f DisplayUses,
        extensions: &'static CStr,
    ) -> EglDisplay<'f, 'static> {
        CHOSEN.set((CONFIG.as_ptr(), 1));
        DISPLAY_EXTENSIONS.set(Some(extensions));
        CONTEXT.set(CONTEXT_AT.as_ptr());
        let display = prepared(functions, uses).unwrap();
        LIFE.take();
        display
    }

    /// 関数の番地を引けて、surface を持たずに current にできる display の拡張。
    const LOOKUP: &CStr = c"EGL_KHR_get_all_proc_addresses EGL_KHR_surfaceless_context";

    // GL-21
    #[test]
    fn a_context_is_created_on_the_chosen_config_and_destroyed_before_the_display() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = ready(&functions, &uses, LOOKUP);
        let context = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        assert_eq!(context.created.context, Handle(CONTEXT_AT));
        assert_eq!(context.created.api, ClientApi::Desktop);
        assert_eq!(BOUND.take(), [EGL_OPENGL_API]);
        assert_eq!(
            CREATED.take(),
            [(
                CONFIG.addr().get(),
                0,
                vec![0x3098, 3, 0x30FB, 3, EGL_CONFIG_NONE]
            )]
        );
        assert_eq!(LIFE.take(), ["create"]);
        drop(context);
        assert_eq!(LIFE.take(), ["destroy", "terminate"]);
    }

    // GL-22
    #[test]
    fn gles_is_bound_when_the_display_has_no_desktop_gl() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        CLIENT_APIS.set(c"OpenGL_ES");
        let display = ready(&functions, &uses, LOOKUP);
        let context = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        assert_eq!(context.created.api, ClientApi::Es);
        assert_eq!(BOUND.take(), [EGL_OPENGL_ES_API]);
    }

    // GL-25
    #[test]
    fn a_display_without_a_context_is_terminated_and_nothing_is_destroyed() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = ready(&functions, &uses, LOOKUP);
        CONTEXT.set(ptr::null_mut());
        let failure = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap_err();
        assert!(failure.to_string().contains("0x3003"), "{failure}");
        assert_eq!(LIFE.take(), ["create", "create", "terminate"]);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    // GL-25
    #[test]
    fn the_client_extensions_decide_whether_a_context_is_asked_for() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let surfaceless = c"EGL_KHR_surfaceless_context";
        for (client, lives) in [
            (c"", &["terminate"][..]),
            (
                c"EGL_KHR_client_get_all_proc_addresses",
                &["create", "destroy", "terminate"][..],
            ),
        ] {
            EXTENSIONS.set(Some(client));
            let display = ready(&functions, &uses, surfaceless);
            let made = display.into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic);
            assert_eq!(made.is_ok(), lives.len() > 1);
            drop(made);
            assert_eq!(LIFE.take(), lives);
        }
        assert_eq!(CREATED.take().len(), 1);
    }

    #[test]
    fn a_failed_destruction_leaves_no_error_behind() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = ready(&functions, &uses, LOOKUP);
        let context = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        // 後の終了は成功するので、番号を読むのは context の破棄だけ。
        DESTROY_FAILS.set(true);
        drop(context);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    #[test]
    #[should_panic(expected = "attributes.len() % 2 == 1")]
    fn context_attributes_that_end_in_the_place_of_a_value_are_not_passed() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let display = ready(&functions, &uses, LOOKUP);
        let driver = ContextDriver {
            initialized: &display.initialized,
            config: display.setup.config,
        };
        // 長さは偶数で、末尾は `EGL_NONE`。
        let _ = driver.create_context(&[0x3098, EGL_CONFIG_NONE]);
    }

    // GL-31
    #[test]
    fn the_context_is_released_before_the_surface_the_context_and_the_display_are_destroyed() {
        GL_VERSION_TEXT.set(c"4.3");
        SURFACE.set(SURFACE_AT.as_ptr());
        let functions = Box::leak(Box::new(functions(None)));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        let display = ready(functions, uses, NEEDS_SURFACE);
        let part = part_from(
            Ok(display),
            InstanceFlags::VALIDATION,
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        LIFE.take();
        drop(part);
        assert_eq!(
            LIFE.take(),
            [
                "current",
                "unregister",
                "release",
                "destroy surface",
                "destroy",
                "terminate"
            ]
        );
    }

    // GL-31
    #[test]
    fn a_failed_destruction_or_termination_is_warned_and_the_rest_still_runs() {
        for (fails, call) in [
            (&SURFACE_DESTROY_FAILS, "eglDestroySurface"),
            (&DESTROY_FAILS, "eglDestroyContext"),
            (&TERMINATE_FAILS, "eglTerminate"),
        ] {
            let (functions, uses) = (functions(None), DisplayUses::new());
            let store = leaked_store();
            SURFACE.set(SURFACE_AT.as_ptr());
            let mut display = ready(&functions, &uses, NEEDS_SURFACE);
            display.initialized.report = Some(store);
            let context = display
                .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
                .unwrap();
            LIFE.take();
            fails.set(true);
            drop(context);
            fails.set(false);
            assert_eq!(LIFE.take(), ["destroy surface", "destroy", "terminate"]);
            assert_eq!(
                store.take(),
                [(LogKind::Warning, format!("{call} failed: 0x3003"))]
            );
            assert_eq!(ERROR.get(), EGL_SUCCESS, "{call}");
        }
    }

    // GL-31
    #[test]
    fn a_failed_termination_is_warned_even_without_a_context() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        let store = leaked_store();
        let display = Display {
            raw: Handle(DISPLAY),
            _connection: PhantomData,
        };
        // config が選べないので、初期化した display をその場で終了する。
        CHOSEN.set((ptr::null_mut(), 0));
        TERMINATE_FAILS.set(true);
        let prepared = prepare(&functions, &uses, Route::Default, display, DESKTOP, store);
        assert!(prepared.is_err());
        let warning = (LogKind::Warning, "eglTerminate failed: 0x3003".to_owned());
        assert_eq!(store.take(), [warning]);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    // GL-31
    #[cfg(feature = "sync-request")]
    #[test]
    fn the_display_is_given_the_store_that_the_part_hands_over() {
        let failures = leaked_store();
        let part = part_with_logs(
            Ok(None),
            |given| {
                given.warn("eglTerminate failed: 0x3003".to_owned());
                Ok(lasting_display())
            },
            InstanceFlags::empty(),
            failures,
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        let warning = (LogKind::Warning, "eglTerminate failed: 0x3003".to_owned());
        assert_eq!(part.take_logs(), [warning]);
    }

    // GL-31
    #[cfg(feature = "sync-request")]
    #[test]
    fn a_part_hands_over_the_teardown_warnings_with_or_without_the_validation_flag() {
        for flags in [
            InstanceFlags::empty(),
            InstanceFlags::DEBUG,
            InstanceFlags::VALIDATION,
        ] {
            let failures = leaked_store();
            failures.warn("eglTerminate failed: 0x3003".to_owned());
            let options = GlBackendOptions::default();
            let part = part_with_logs(
                Ok(None),
                |_| Ok(lasting_display()),
                flags,
                failures,
                &options,
            )
            .map_err(drop)
            .unwrap();
            let warning = (LogKind::Warning, "eglTerminate failed: 0x3003".to_owned());
            assert_eq!(part.take_logs(), [warning], "{flags:?}");
            assert_eq!(part.take_logs(), [], "{flags:?}");
        }
    }

    /// pbuffer が要る display の拡張。
    const NEEDS_SURFACE: &CStr = c"EGL_KHR_get_all_proc_addresses";

    // GL-26
    #[test]
    fn a_display_without_surfaceless_contexts_gets_a_pbuffer() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        SURFACE.set(SURFACE_AT.as_ptr());
        let display = ready(&functions, &uses, NEEDS_SURFACE);
        let context = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        assert_eq!(LIFE.take(), ["create", "pbuffer"]);
        drop(make_current(&context).unwrap());
        let at = SURFACE_AT.addr().get();
        assert_eq!(DRAWN.take(), [(at, at)]);
        assert_eq!(LIFE.take(), ["current", "release"]);
        drop(context);
        assert_eq!(LIFE.take(), ["destroy surface", "destroy", "terminate"]);
    }

    // GL-26
    #[test]
    fn a_pbuffer_that_is_not_created_destroys_the_context() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        SURFACE.set(ptr::null_mut());
        let display = ready(&functions, &uses, NEEDS_SURFACE);
        let failure = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap_err();
        assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
        let text = failure.to_string();
        assert!(text.contains("error in create_pbuffer_surface"), "{text}");
        assert!(text.contains("0x3003"), "{text}");
        assert_eq!(LIFE.take(), ["create", "pbuffer", "destroy", "terminate"]);
    }

    /// `Send` の型には 2 つ目の実装も当たり、下の名前の解決が 1 つに決まらずコンパイルできない。
    trait NotSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> NotSend<()> for T {}
    impl<T: ?Sized + Send> NotSend<u8> for T {}

    // `C` が `Send` でも、current を持つ値は `Send` にならない。
    const _: fn() = || {
        fn send<T: Send>() {}
        type Owned = Box<EglContext<'static, 'static>>;
        send::<Owned>();
        let _ = <Binding<'static, 'static, Owned> as NotSend<_>>::check;
    };

    /// 終了まで残る関数の表と使っている数で、context を作る。
    fn lasting_context() -> EglContext<'static, 'static> {
        let functions = Box::leak(Box::new(functions(None)));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        let context = ready(functions, uses, LOOKUP)
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        LIFE.take();
        BOUND.take();
        context
    }

    /// sRGB の描画先を持つ display の拡張（`LOOKUP` に色空間の拡張を足す）。
    const SRGB_LOOKUP: &CStr =
        c"EGL_KHR_get_all_proc_addresses EGL_KHR_surfaceless_context EGL_KHR_gl_colorspace";

    /// `extensions` の display の context を `into_shared` に渡し、結果と呼び出しの記録を返す。
    fn shared_on(extensions: &'static CStr) -> (Result<(), String>, Vec<&'static str>, Vec<u32>) {
        let functions = Box::leak(Box::new(functions(None)));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        let context = ready(functions, uses, extensions)
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        LIFE.take();
        let shared = context.into_shared();
        let life = LIFE.take();
        let result = shared.map(drop).map_err(|error| error.to_string());
        (result, life, ENABLED.take())
    }

    // GL-28
    #[test]
    fn framebuffer_srgb_is_enabled_for_a_desktop_context_on_an_srgb_display() {
        let (result, life, enabled) = shared_on(SRGB_LOOKUP);
        assert_eq!(result, Ok(()));
        // 読み込みと有効化で、current にして外すのを 2 回。
        assert_eq!(life, ["current", "release", "current", "release"]);
        assert_eq!(enabled, [0x8DB9]);
    }

    // GL-28
    #[test]
    fn framebuffer_srgb_is_left_alone_without_an_srgb_surface_or_on_gles() {
        let (result, life, enabled) = shared_on(LOOKUP);
        assert_eq!(result, Ok(()));
        assert_eq!(life, ["current", "release"]);
        assert_eq!(enabled, [0; 0]);

        CLIENT_APIS.set(c"OpenGL_ES");
        GL_VERSION_TEXT.set(c"OpenGL ES 3.2");
        let (result, life, enabled) = shared_on(SRGB_LOOKUP);
        assert_eq!(result, Ok(()));
        assert_eq!(life, ["current", "release"]);
        assert_eq!(enabled, [0; 0]);
    }

    #[test]
    fn a_context_that_is_not_released_after_enabling_srgb_is_not_shared() {
        ENABLE_BREAKS_RELEASE.set(true);
        let (result, life, enabled) = shared_on(SRGB_LOOKUP);
        let failure = result.unwrap_err();
        assert!(
            failure.contains("failed to release the context"),
            "{failure}"
        );
        assert_eq!(enabled, [0x8DB9]);
        assert_eq!(
            life,
            [
                "current",
                "release",
                "current",
                "release",
                "destroy",
                "terminate"
            ]
        );
    }

    #[test]
    fn a_context_that_cannot_be_made_current_to_enable_srgb_is_not_shared() {
        CURRENT_FAILS_AFTER_RELEASE.set(true);
        let (result, life, enabled) = shared_on(SRGB_LOOKUP);
        let failure = result.unwrap_err();
        assert!(
            failure.contains("failed to make the GL context current"),
            "{failure}"
        );
        assert_eq!(enabled, [0; 0]);
        assert_eq!(
            life,
            ["current", "release", "current", "destroy", "terminate"]
        );
    }

    // GL-30
    #[test]
    fn a_mark_makes_the_context_current_and_releases_it_when_dropped() {
        let shared = lasting_context().into_shared().unwrap();
        // 読み込みの間だけ current にする。
        assert_eq!(LIFE.take(), ["current", "release"]);
        assert_eq!(DRAWN.take(), [(0, 0)]);
        for _ in 0..2 {
            BOUND.take();
            let entered = shared.enter().unwrap();
            assert_eq!(LIFE.take(), ["current"]);
            assert_eq!(BOUND.take(), [EGL_OPENGL_API]);
            drop(entered);
            assert_eq!(LIFE.take(), ["release"]);
            assert_eq!(BOUND.take(), [EGL_OPENGL_API]);
        }
        drop(shared);
        assert_eq!(LIFE.take(), ["destroy", "terminate"]);
    }

    #[test]
    fn a_context_that_cannot_be_made_current_gives_no_mark() {
        let shared = lasting_context().into_shared().unwrap();
        LIFE.take();
        CURRENT_FAILS.set(true);
        let failure = shared.enter().map(drop).unwrap_err();
        assert!(failure.contains("0x3003"), "{failure}");
        assert_eq!(LIFE.take(), ["current"]);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
        // 順番は放している。
        CURRENT_FAILS.set(false);
        drop(shared.enter().unwrap());
        assert_eq!(LIFE.take(), ["current", "release"]);

        CURRENT_FAILS.set(true);
        let failure = lasting_context().into_shared().map(drop).unwrap_err();
        assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
        assert!(failure.to_string().contains("eglMakeCurrent"), "{failure}");
        assert_eq!(LIFE.take(), ["current", "destroy", "terminate"]);
    }

    // GL-30
    #[test]
    fn a_second_context_is_not_made_current_over_the_first() {
        let first = lasting_context().into_shared().unwrap();
        let second = lasting_context().into_shared().unwrap();
        let third = lasting_context();
        LIFE.take();
        let entered = first.enter().unwrap();
        assert_eq!(LIFE.take(), ["current"]);
        let failure = second.enter().map(drop).unwrap_err();
        assert!(failure.contains("another GL context"), "{failure}");
        assert_eq!(LIFE.take(), Vec::<&str>::new());
        let failure = third.into_shared().map(drop).unwrap_err();
        assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
        assert!(
            failure.to_string().contains("another GL context"),
            "{failure}"
        );
        assert_eq!(LIFE.take(), ["destroy", "terminate"]);
        drop(entered);
        drop(second.enter().unwrap());
        assert_eq!(LIFE.take(), ["release", "current", "release"]);
    }

    /// 外すときの失敗の 2 通り。`fail` を立てると、次の外しが失敗し、`calls` が呼ばれる。
    fn a_context_that_is_not_released_is_not_used_again(
        fail: &'static std::thread::LocalKey<Cell<bool>>,
        calls: &[&str],
    ) {
        let shared = lasting_context().into_shared().unwrap();
        LIFE.take();
        let entered = shared.enter().unwrap();
        fail.set(true);
        drop(entered);
        fail.set(false);
        assert_eq!(LIFE.take(), calls);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
        let failure = shared.try_enter().map(drop).unwrap_err();
        assert!(matches!(&failure, EnterError::NoMark(reason) if reason.contains("released")));
        assert_eq!(LIFE.take(), Vec::<&str>::new());
        // このスレッドの控えは残さないので、ほかの context は使える。
        drop(lasting_context().into_shared().unwrap().enter().unwrap());
    }

    // GL-30
    #[test]
    fn a_failed_release_retires_the_context() {
        a_context_that_is_not_released_is_not_used_again(&RELEASE_FAILS, &["current", "release"]);
    }

    // GL-30
    #[test]
    fn the_release_is_not_called_when_the_api_cannot_be_bound() {
        a_context_that_is_not_released_is_not_used_again(&BIND_FAILS, &["current"]);
    }

    // GL-30
    #[test]
    fn a_context_is_not_made_current_when_the_api_cannot_be_bound() {
        let shared = lasting_context().into_shared().unwrap();
        LIFE.take();
        BIND_FAILS.set(true);
        let failure = shared.enter().map(drop).unwrap_err();
        assert!(failure.contains("0x3003"), "{failure}");
        assert_eq!(LIFE.take(), Vec::<&str>::new());
        BIND_FAILS.set(false);
        drop(shared.enter().unwrap());
        assert_eq!(LIFE.take(), ["current", "release"]);
    }

    // GL-30
    #[test]
    fn a_context_that_is_not_released_after_loading_is_not_shared() {
        let context = lasting_context();
        RELEASE_FAILS.set(true);
        let failure = context.into_shared().map(drop).unwrap_err();
        assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
        assert!(failure.to_string().contains("release"), "{failure}");
        assert_eq!(LIFE.take(), ["current", "release", "destroy", "terminate"]);
    }

    // GL-30
    #[test]
    fn a_surface_that_is_not_destroyed_leaves_the_context_destroyed_and_no_error() {
        let (functions, uses) = (functions(None), DisplayUses::new());
        SURFACE.set(SURFACE_AT.as_ptr());
        let display = ready(&functions, &uses, NEEDS_SURFACE);
        let context = display
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        LIFE.take();
        SURFACE_DESTROY_FAILS.set(true);
        drop(context);
        assert_eq!(LIFE.take(), ["destroy surface", "destroy", "terminate"]);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    /// `owned_current` の模擬で、context を current にしているスレッド。
    static OWNER: Mutex<Option<ThreadId>> = Mutex::new(None);

    /// EGL と同じに、ほかのスレッドで current の context は渡さない `eglMakeCurrent` の模擬。
    extern "system" fn owned_current(
        _: *mut c_void,
        _: *mut c_void,
        _: *mut c_void,
        context: *mut c_void,
    ) -> u32 {
        let mut owner = OWNER.lock().unwrap();
        let me = thread::current().id();
        if owner.is_some_and(|owner| owner != me) {
            ERROR.set(0x3002);
            return 0;
        }
        *owner = (!context.is_null()).then_some(me);
        1
    }

    // GL-30
    #[test]
    fn threads_take_turns_making_the_context_current() {
        let mut table = functions(None);
        table.0.make_current = owned_current;
        let functions = Box::leak(Box::new(table));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        let context = ready(functions, uses, LOOKUP)
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap();
        // 別のスレッドへ渡して、そこで読み込む。
        let shared = thread::spawn(move || context.into_shared().unwrap())
            .join()
            .unwrap();
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let entered = shared.enter().unwrap();
                        assert_eq!(*OWNER.lock().unwrap(), Some(thread::current().id()));
                        thread::yield_now();
                        drop(entered);
                    }
                });
            }
        });
        assert_eq!(*OWNER.lock().unwrap(), None);
    }

    // GL-25
    #[test]
    fn a_context_whose_functions_are_not_loaded_is_released_and_destroyed() {
        let context = lasting_context();
        GL_VERSION_TEXT.set(c"3.2");
        let failure = context.into_shared().map(drop).unwrap_err();
        assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
        let text = failure.to_string();
        assert!(
            text.contains("unable to create OpenGL or GLES 3.x context"),
            "{text}"
        );
        // 版の失敗は、値の形でなく文で載せる。
        assert!(text.contains("3.3+"), "{text}");
        assert!(!text.contains("TooOld"), "{text}");
        assert_eq!(LIFE.take(), ["current", "release", "destroy", "terminate"]);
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

    /// 終了まで残る関数の表と使っている数で、初期化した display を作る。
    fn lasting_display() -> EglDisplay<'static, 'static> {
        let functions = Box::leak(Box::new(functions(None)));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        ready(functions, uses, LOOKUP)
    }

    // GL-29
    #[cfg(feature = "sync-request")]
    #[test]
    fn a_gl_debug_message_reaches_the_enumeration_once_through_the_egl_part() {
        GL_VERSION_TEXT.set(c"4.3");
        let store = leaked_store();
        let part = part_with_logs(
            Ok(Some(store)),
            |_| Ok(lasting_display()),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        assert_eq!(ENABLED.take(), [0x92E0]);
        let registered = DEBUG_CALLBACKS.take();
        let [(Some(callback), id)] = registered[..] else {
            panic!("{}", registered.len());
        };
        assert!(id != 0);
        assert_eq!(callback as usize, debug_message_callback() as usize);

        let held = Arc::clone(&part);
        let ctor = move |_: &InstanceDescriptor| Ok(Arc::clone(&held));
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = BackendSet::GL;
        let parts = [(BackendKind::Gl, &ctor as &PartCtor)];
        let instance = BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).unwrap();
        store.warn("egl side".to_owned());
        call_debug_callback(0x9146, 3, Some(b"bad"), id);
        let messages = instance.enumerate_adapters().unwrap().messages;
        let expected = [
            (LogKind::Warning, "egl side"),
            (LogKind::Error, "GL debug message: bad"),
        ]
        .map(|(kind, body)| DiagnosticMessage::from_log(BackendKind::Gl, kind, body));
        assert_eq!(messages, expected);
        assert!(instance.enumerate_adapters().unwrap().messages.is_empty());

        // 部品の最後の持ち主が落ちるときに、同じ context で解除する。
        DEBUG_CALLBACKS.take();
        drop(instance);
        drop(ctor);
        drop(part);
        let released = DEBUG_CALLBACKS.take();
        assert!(matches!(released[..], [(None, 0)]), "{}", released.len());
    }

    #[test]
    fn a_context_that_is_not_released_after_registering_the_debug_callback_gives_no_part() {
        GL_VERSION_TEXT.set(c"4.3");
        DEBUG_CALLBACK_BREAKS_RELEASE.set(true);
        let display = lasting_display();
        LIFE.take();
        let failure = part_from(
            Ok(display),
            InstanceFlags::VALIDATION,
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        assert_eq!(
            failure,
            "unable to create OpenGL or GLES 3.x context: eglMakeCurrent failed to release the context"
        );
        // 読み込みと登録で 2 回 current にする。その後は解除のために入り直さず、context と display を手放す。
        assert_eq!(
            LIFE.take(),
            [
                "create",
                "current",
                "release",
                "current",
                "release",
                "destroy",
                "terminate"
            ]
        );
        let registered = DEBUG_CALLBACKS.take();
        let [(Some(_), id)] = registered[..] else {
            panic!("{}", registered.len());
        };
        assert!(!is_registered(id));
    }

    #[test]
    fn a_display_becomes_a_part_that_lists_one_adapter() {
        let part = part_from(
            Ok(lasting_display()),
            InstanceFlags::empty(),
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        // 作成は、読み込みの間だけ context を current にする。
        assert!(LIFE.take().ends_with(&["current", "release"]));
        let list = Arc::clone(&part).adapters().unwrap();
        assert_eq!(list.adapters.len(), 1);
        assert_eq!(list.adapters[0].info().backend, BackendKind::Gl);
        assert_eq!(LIFE.take(), ["current", "release"]);
        drop(part);
        // adapter が部品を持つ間は、context を壊さない。
        assert!(LIFE.take().is_empty());
        drop(list);
        assert_eq!(LIFE.take(), ["destroy", "terminate"]);
    }

    #[test]
    fn a_holder_dropped_on_another_thread_leaves_a_context_in_use() {
        SURFACE.set(SURFACE_AT.as_ptr());
        let functions = Box::leak(Box::new(functions(None)));
        let uses = Box::leak(Box::new(DisplayUses::new()));
        let shared = ready(functions, uses, NEEDS_SURFACE)
            .into_context(InstanceFlags::empty(), Gles3MinorVersion::Automatic)
            .unwrap()
            .into_shared()
            .unwrap();
        let part = Arc::new(GlPart::new(shared));
        let other = Arc::clone(&part);
        LIFE.take();

        let entered = part.context.enter().unwrap();
        // 呼び出しの記録はスレッドごとなので、落とした側の記録を返して受ける。順は join で決まる。
        let on_the_other_thread = std::thread::spawn(move || {
            drop(other);
            LIFE.take()
        })
        .join()
        .unwrap();
        assert_eq!(on_the_other_thread, Vec::<&str>::new());
        assert_eq!(LIFE.take(), ["current"]);

        drop(entered);
        assert_eq!(LIFE.take(), ["release"]);
        drop(part);
        assert_eq!(LIFE.take(), ["destroy surface", "destroy", "terminate"]);
    }

    #[test]
    fn a_bundled_instance_makes_the_context_current_each_time_it_lists_adapters() {
        fn gl(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
            part_from(
                Ok(lasting_display()),
                descriptor.flags,
                &GlBackendOptions::default(),
            )
        }
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = BackendSet::GL;
        let parts = [(BackendKind::Gl, &gl as &PartCtor)];
        let instance =
            BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).expect("instance");
        LIFE.take();
        let mut options = AdapterOptions::default();
        instance.enumerate_adapters().expect("adapters");
        assert_eq!(LIFE.take(), ["current", "release"]);
        // 条件に合わなくても、列挙はする。
        options.force_fallback_adapter = true;
        assert!(instance.request_adapter(&options).is_err());
        assert_eq!(LIFE.take(), ["current", "release"]);
        instance.request_adapter_then(&options, Box::new(|result| assert!(result.is_err())));
        assert_eq!(LIFE.take(), ["current", "release"]);
    }

    /// EGL のライブラリを開けないときの部品の口。
    fn without_library(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
        let failure = open_library(false, |_| Err::<(), _>("missing")).unwrap_err();
        part_from(
            Err(failure.into()),
            descriptor.flags,
            &GlBackendOptions::default(),
        )
    }

    /// display を得られないときの部品の口。
    fn without_display(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
        let failure = OpenFailure::Display {
            route: Route::Default,
            code: EGL_BAD_ALLOC,
        };
        part_from(
            Err(failure.into()),
            descriptor.flags,
            &GlBackendOptions::default(),
        )
    }

    // GL-8
    #[test]
    fn a_failure_before_the_display_leaves_no_gl_only_instance() {
        for (ctor, reason) in [
            (&without_library as &PartCtor, "Gl: unable to open libEGL"),
            (&without_display, "Gl: failed to get default display"),
        ] {
            let mut descriptor = InstanceDescriptor::default();
            descriptor.backends = BackendSet::GL;
            let parts = [(BackendKind::Gl, ctor)];
            let failure = BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts)
                .map(drop)
                .unwrap_err();
            assert!(matches!(failure, ContractError::DeviceUnavailable(_)));
            let text = failure.to_string();
            assert!(text.contains(reason), "{text}");
        }
    }

    /// adapter を持たない、作れる部品。GL のほかの背後実装に当たる。
    struct Empty;

    impl BackendPart for Empty {
        fn adapters(self: Arc<Self>) -> Result<PartList, String> {
            Ok(PartList::default())
        }
    }

    /// Apple の target で、EGL のライブラリを開かないときの部品の口。
    fn on_an_apple_target(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
        let failure = open_library(true, |name| -> Result<(), ()> {
            panic!("{name} is opened")
        })
        .unwrap_err();
        part_from(
            Err(failure.into()),
            descriptor.flags,
            &GlBackendOptions::default(),
        )
    }

    /// GL でない側の部品。自分と同じ中身の adapter を 1 つ返す。
    struct Other(AdapterInfo);

    impl BackendPart for Other {
        fn adapters(self: Arc<Self>) -> Result<PartList, String> {
            Ok(PartList {
                adapters: vec![Arc::new(Other(self.0.clone()))],
                ..PartList::default()
            })
        }
    }

    impl Capabilities for Other {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            unreachable!()
        }

        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    impl AdapterPart for Other {
        fn info(&self) -> &AdapterInfo {
            &self.0
        }

        fn fits(&self, _: PowerPreference) -> bool {
            unreachable!()
        }

        fn create_device(
            &self,
            _: DeviceRequest,
            _: PartContext,
        ) -> Result<Box<dyn Device>, ContractError> {
            unreachable!()
        }
    }

    // GL-8
    #[test]
    fn a_failure_before_the_display_drops_gl_from_the_bundled_set() {
        let other = |_: &InstanceDescriptor| {
            let info = AdapterInfo::new(BackendKind::Vulkan, DeviceType::DiscreteGpu);
            Ok(Arc::new(Other(info)) as Arc<dyn BackendPart>)
        };
        for (ctor, reason) in [
            (&without_library as &PartCtor, "unable to open libEGL"),
            (&without_display, "failed to get default display"),
            (&on_an_apple_target, "not opened on Apple targets"),
        ] {
            let mut descriptor = InstanceDescriptor::default();
            descriptor.backends = BackendSet::GL.union(BackendSet::VULKAN);
            let parts = [
                (BackendKind::Gl, ctor),
                (BackendKind::Vulkan, &other as &PartCtor),
            ];
            let instance =
                BundledInstance::from_parts(&descriptor, descriptor.backends, &parts).unwrap();
            assert_eq!(instance.backends(), BackendSet::VULKAN);
            let [error] = instance.backend_errors() else {
                panic!("{:?}", instance.backend_errors());
            };
            assert_eq!(error.backend, BackendKind::Gl);
            let text = error.error.to_string();
            assert!(text.contains(reason), "{text}");

            // 列挙に出るのは、GL でない側の 1 つだけ。
            let list = instance.enumerate_adapters().unwrap();
            let backends: Vec<_> = list.adapters.iter().map(|a| a.info().backend).collect();
            assert_eq!(backends, [BackendKind::Vulkan]);
            assert!(list.errors.is_empty(), "{:?}", list.errors);
        }
    }

    thread_local! {
        /// 模擬の `eglDebugMessageControlKHR` が受けた属性と、返す番号。
        static CONTROLLED: RefCell<Vec<Vec<isize>>> = const { RefCell::new(Vec::new()) };
        static CONTROL_CODE: Cell<i32> = const { Cell::new(EGL_SUCCESS) };
    }

    /// # Safety
    ///
    /// `attributes` は、`CONTROL_ATTRIBUTES` と同じ 9 個の値を読める番地であること。
    unsafe extern "system" fn control_of(
        callback: Option<DebugProc>,
        attributes: *const isize,
    ) -> i32 {
        assert!(callback.is_some());
        // SAFETY: 呼び手は、9 個の `EGL_NONE` で終わる並びを渡す。
        let attributes = unsafe { std::slice::from_raw_parts(attributes, 9) };
        CONTROLLED.with_borrow_mut(|received| received.push(attributes.to_vec()));
        CONTROL_CODE.get()
    }

    extern "system" fn lookup_nothing(_: *const c_char) -> *const c_void {
        ptr::null()
    }

    fn debugging(lookup: GetProcAddress) -> Functions {
        let mut functions = functions(None);
        functions.0.get_proc_address = lookup;
        functions
    }

    fn leaked_store() -> &'static MessageStore {
        Box::leak(Box::new(MessageStore::new("EGL")))
    }

    // GL-27
    #[test]
    fn debug_output_is_registered_once_with_all_four_types_enabled() {
        let (functions, registered) = (debugging(proc_of), Mutex::new(false));
        EXTENSIONS.set(Some(c"EGL_EXT_client_extensions EGL_KHR_debug"));
        CONTROL_CODE.set(EGL_SUCCESS);
        let store = leaked_store();
        for _ in 0..2 {
            let logs =
                enable_debug_output(&functions, InstanceFlags::VALIDATION, &registered, store)
                    .unwrap();
            assert!(logs.is_some());
        }
        assert_eq!(store.take(), []);
        assert_eq!(
            CONTROLLED.take(),
            [vec![0x33B9, 1, 0x33BA, 1, 0x33BB, 1, 0x33BC, 1, 0x3038]]
        );
    }

    #[test]
    fn debug_output_is_not_registered_without_the_flag_or_the_extension() {
        let registered = Mutex::new(false);
        let functions = debugging(lookup_nothing);
        for (flags, extensions) in [
            (InstanceFlags::DEBUG, Some(c"EGL_KHR_debug")),
            (InstanceFlags::empty(), None),
            (InstanceFlags::VALIDATION, Some(c"EGL_KHR_debug_x")),
            (InstanceFlags::VALIDATION, None),
        ] {
            EXTENSIONS.set(extensions);
            let store = leaked_store();
            let logs = enable_debug_output(&functions, flags, &registered, store).unwrap();
            // 拡張が無くても、検証の旗があれば置き場は渡す。
            assert_eq!(logs.is_some(), flags.contains(InstanceFlags::VALIDATION));
            assert_eq!(store.take(), []);
        }
        assert!(CONTROLLED.take().is_empty());
    }

    // GL-27
    #[test]
    fn a_missing_control_function_is_a_failure_with_its_reason() {
        EXTENSIONS.set(Some(c"EGL_KHR_debug"));
        let failure = enable_debug_output(
            &debugging(lookup_nothing),
            InstanceFlags::VALIDATION,
            &Mutex::new(false),
            leaked_store(),
        )
        .map(drop)
        .unwrap_err();
        assert!(
            failure
                .to_string()
                .contains("failed to get eglDebugMessageControlKHR proc address"),
            "{failure}"
        );
    }

    #[test]
    fn a_refused_registration_is_tried_again_and_leaves_no_error_behind() {
        let (functions, registered) = (debugging(proc_of), Mutex::new(false));
        EXTENSIONS.set(Some(c"EGL_KHR_debug"));
        CONTROL_CODE.set(EGL_BAD_ALLOC);
        ERROR.set(EGL_BAD_ALLOC);
        let store = leaked_store();
        for _ in 0..2 {
            let logs =
                enable_debug_output(&functions, InstanceFlags::VALIDATION, &registered, store)
                    .unwrap();
            assert!(logs.is_some());
            assert_eq!(
                store.take(),
                [(
                    LogKind::Warning,
                    "eglDebugMessageControlKHR failed: 0x3003; EGL debug messages are not received"
                        .to_owned()
                )]
            );
        }
        assert_eq!(CONTROLLED.take().len(), 2);
        assert_eq!(ERROR.get(), EGL_SUCCESS);
    }

    #[test]
    fn a_text_is_copied_up_to_its_end_or_the_limit() {
        let text = c"abcdef";
        // SAFETY: NUL 終端の定数。
        let cut = unsafe { copy_bounded(text.as_ptr(), 3) };
        // SAFETY: 同じ定数。
        let whole = unsafe { copy_bounded(text.as_ptr(), 64) };
        // SAFETY: null は読まない。
        let missing = unsafe { copy_bounded(ptr::null(), 3) };
        assert_eq!(cut.as_deref(), Some(&b"abc"[..]));
        assert_eq!(whole.as_deref(), Some(&b"abcdef"[..]));
        assert_eq!(missing, None);
    }

    /// プロセスの置き場に書くのは、この試験だけ。
    #[cfg(feature = "sync-request")]
    #[test]
    fn a_received_message_reaches_the_enumeration_once_with_its_kind() {
        let ctor = |_: &InstanceDescriptor| {
            Ok(Arc::new(LoggedPart {
                inner: Arc::new(Empty),
                failures: leaked_store(),
                received: Some(&MESSAGES),
            }) as Arc<dyn BackendPart>)
        };
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = BackendSet::GL;
        let parts = [(BackendKind::Gl, &ctor as &PartCtor)];
        let instance = BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).unwrap();
        // SAFETY: 文字列は NUL 終端の定数。
        unsafe {
            debug_message(
                0x300C,
                c"eglCreateContext".as_ptr(),
                0x33BB,
                ptr::null_mut(),
                ptr::null_mut(),
                c"bad".as_ptr(),
            );
        }
        // adapter を選ぶ道は、ログを受け取らない。
        let selected = instance.request_adapter(&AdapterOptions::default());
        assert!(selected.is_err());
        let messages = instance.enumerate_adapters().unwrap().messages;
        assert_eq!(
            messages,
            [DiagnosticMessage::from_log(
                BackendKind::Gl,
                LogKind::Warning,
                "EGL debug message: eglCreateContext error 0x300C: bad"
            )]
        );
        assert!(instance.enumerate_adapters().unwrap().messages.is_empty());

        // 上限より 1 バイト長い文は、上限で切る。
        let command = CString::new("c".repeat(COMMAND_BYTES + 1)).unwrap();
        let text = CString::new("m".repeat(TEXT_BYTES + 1)).unwrap();
        // SAFETY: 文字列は、呼び出しの間生きている NUL 終端の値。
        unsafe {
            debug_message(
                0x300C,
                command.as_ptr(),
                0x33BB,
                ptr::null_mut(),
                ptr::null_mut(),
                text.as_ptr(),
            );
        }
        let expected = format!(
            "EGL debug message: {} error 0x300C: {}",
            "c".repeat(COMMAND_BYTES),
            "m".repeat(TEXT_BYTES)
        );
        assert_eq!(MESSAGES.take(), [(LogKind::Warning, expected)]);
    }

    // GL-27
    #[cfg(feature = "sync-request")]
    #[test]
    fn a_part_hands_over_the_logs_only_when_it_is_given_a_store() {
        for given in [true, false] {
            let store = leaked_store();
            store.push(0x3000, None, 0x33BB, None);
            let part = part_with_logs(
                Ok(given.then_some(store)),
                |_| Ok(lasting_display()),
                InstanceFlags::VALIDATION,
                leaked_store(),
                &GlBackendOptions::default(),
            )
            .map_err(drop)
            .unwrap();
            assert_eq!(part.take_logs().len(), usize::from(given));
            assert_eq!(Arc::clone(&part).adapters().unwrap().adapters.len(), 1);
        }
    }

    // GL-27
    #[test]
    fn a_failed_registration_opens_no_display_and_gives_its_reason() {
        EXTENSIONS.set(Some(c"EGL_KHR_debug"));
        let logs = enable_debug_output(
            &debugging(lookup_nothing),
            InstanceFlags::VALIDATION,
            &Mutex::new(false),
            leaked_store(),
        );
        let reason = part_with_logs(
            logs,
            |_| panic!("the display is not opened"),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        assert_eq!(
            reason,
            "failed to get eglDebugMessageControlKHR proc address"
        );
    }

    #[test]
    fn a_display_failure_is_returned_as_it_is() {
        let store = leaked_store();
        let reason = part_with_logs(
            Ok(Some(store)),
            |_| Err(ContractError::DeviceUnavailable("no display".into())),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        assert_eq!(reason, "no display");
    }

    #[test]
    fn a_context_that_is_not_created_gives_its_reason_without_a_part() {
        let display = lasting_display();
        CONTEXT.set(ptr::null_mut());
        let reason = part_from(
            Ok(display),
            InstanceFlags::empty(),
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        let failure = ContractError::DeviceUnavailable(reason.clone()).to_string();
        // 理由の文は、種類の名前を重ねて持たない。
        assert_eq!(failure.matches("unavailable").count(), 1, "{failure}");
        assert!(
            reason.contains("unable to create OpenGL or GLES 3.x context"),
            "{reason}"
        );
        assert_eq!(LIFE.take().last(), Some(&"terminate"));
    }

    // GL-24
    #[test]
    fn the_flags_of_the_instance_reach_the_context() {
        // `EGL_CONTEXT_FLAGS_KHR`。1.5 未満で debug の context を求める属性。
        const FLAGS_KHR: i32 = 0x30FC;
        const DEBUGGABLE: &CStr =
            c"EGL_KHR_get_all_proc_addresses EGL_KHR_surfaceless_context EGL_KHR_create_context";
        for (flags, debug) in [
            (InstanceFlags::empty(), false),
            (InstanceFlags::DEBUG, true),
        ] {
            let functions = Box::leak(Box::new(functions(None)));
            let uses = Box::leak(Box::new(DisplayUses::new()));
            let display = ready(functions, uses, DEBUGGABLE);
            CREATED.take();
            part_from(Ok(display), flags, &GlBackendOptions::default())
                .map_err(drop)
                .unwrap();
            let created = CREATED.take();
            assert_eq!(created[0].2.contains(&FLAGS_KHR), debug, "{flags:?}");
        }
    }

    // TASK-2609
    #[test]
    fn the_gles_minor_version_of_the_descriptor_reaches_the_context() {
        const ES_3: [i32; 2] = [0x3098, 3];
        const MINOR: i32 = 0x30FB;
        CLIENT_APIS.set(c"OpenGL_ES");
        GL_VERSION_TEXT.set(c"OpenGL ES 3.2");
        for (version, minor) in [
            (Gles3MinorVersion::Automatic, None),
            (Gles3MinorVersion::Version0, Some(0)),
            (Gles3MinorVersion::Version2, Some(2)),
        ] {
            let mut descriptor = InstanceDescriptor::default();
            descriptor.gl.gles_minor_version = version;
            let display = lasting_display();
            CREATED.take();
            part_from(Ok(display), descriptor.flags, &descriptor.gl)
                .map_err(drop)
                .unwrap();
            let mut expected = ES_3.to_vec();
            if let Some(minor) = minor {
                expected.extend([MINOR, minor]);
            }
            expected.push(EGL_CONFIG_NONE);
            assert_eq!(CREATED.take()[0].2, expected, "{version:?}");
        }
    }

    /// `adapter` に、compute だけの device を作らせる。
    fn create_compute(
        adapter: &dyn AdapterPart,
        flags: InstanceFlags,
    ) -> Result<Box<dyn Device>, ContractError> {
        let request = DeviceRequest {
            backend: BackendKind::Gl,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let context = PartContext {
            flags,
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
            shader_log: ShaderLogOptions::default(),
        };
        adapter.create_device(request, context)
    }

    // TASK-2609
    #[test]
    fn an_auto_finish_fence_of_the_descriptor_opens_no_device() {
        for (apis, gl_version, shading) in [
            (c"OpenGL OpenGL_ES", c"4.3", c"4.30"),
            (c"OpenGL_ES", c"OpenGL ES 3.2", c"OpenGL ES GLSL ES 3.00"),
        ] {
            CLIENT_APIS.set(apis);
            GL_VERSION_TEXT.set(gl_version);
            SHADING_TEXT.set(shading);
            let mut descriptor = InstanceDescriptor::default();
            descriptor.gl.fence_behavior = GlFenceBehavior::AutoFinish;
            let part = part_from(Ok(lasting_display()), descriptor.flags, &descriptor.gl)
                .map_err(drop)
                .unwrap();
            let adapters = part.adapters().unwrap().adapters;
            assert_eq!(adapters.len(), 1, "{apis:?}");
            assert_eq!(
                create_compute(&*adapters[0], descriptor.flags).err(),
                Some(ContractError::Unsupported {
                    op: "request(GL auto finish fence)",
                    backend: BackendKind::Gl,
                }),
                "{apis:?}"
            );
        }
    }

    // TASK-2609
    #[test]
    fn forced_debug_functions_of_the_descriptor_open_no_device_on_an_unnamed_gpu() {
        for (apis, gl_version, shading) in [
            (c"OpenGL OpenGL_ES", c"4.3", c"4.30"),
            (c"OpenGL_ES", c"OpenGL ES 3.2", c"OpenGL ES GLSL ES 3.00"),
        ] {
            CLIENT_APIS.set(apis);
            GL_VERSION_TEXT.set(gl_version);
            SHADING_TEXT.set(shading);
            let mut descriptor = InstanceDescriptor::default();
            descriptor.gl.debug_fns = GlDebugFns::ForceEnabled;
            let part = part_from(Ok(lasting_display()), descriptor.flags, &descriptor.gl)
                .map_err(drop)
                .unwrap();
            let adapters = part.adapters().unwrap().adapters;
            assert_eq!(adapters.len(), 1, "{apis:?}");
            assert_eq!(
                create_compute(&*adapters[0], descriptor.flags).err(),
                Some(ContractError::Unsupported {
                    op: "request(forced GL debug functions)",
                    backend: BackendKind::Gl,
                }),
                "{apis:?}"
            );
        }
    }

    // TASK-2609
    #[cfg(feature = "sync-request")]
    #[test]
    fn the_ignored_minor_version_is_warned_only_on_desktop_gl() {
        let warned = DiagnosticMessage::from_log(
            BackendKind::Gl,
            LogKind::Warning,
            "Ignoring specified GLES minor version as OpenGL is used",
        );
        for (apis, gl_version, version, expected) in [
            (
                c"OpenGL OpenGL_ES",
                c"4.3",
                Gles3MinorVersion::Version0,
                true,
            ),
            (
                c"OpenGL OpenGL_ES",
                c"4.3",
                Gles3MinorVersion::Version2,
                true,
            ),
            (
                c"OpenGL OpenGL_ES",
                c"4.3",
                Gles3MinorVersion::Automatic,
                false,
            ),
            (
                c"OpenGL_ES",
                c"OpenGL ES 3.2",
                Gles3MinorVersion::Version2,
                false,
            ),
        ] {
            CLIENT_APIS.set(apis);
            GL_VERSION_TEXT.set(gl_version);
            fn gl(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
                part_from(Ok(lasting_display()), descriptor.flags, &descriptor.gl)
            }
            let mut descriptor = InstanceDescriptor::default();
            descriptor.backends = BackendSet::GL;
            descriptor.gl.gles_minor_version = version;
            let parts = [(BackendKind::Gl, &gl as &PartCtor)];
            let instance =
                BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).expect("instance");
            let messages = instance.enumerate_adapters().expect("adapters").messages;
            assert_eq!(messages.contains(&warned), expected, "{apis:?} {version:?}");
        }
    }

    #[test]
    fn the_part_has_the_shape_of_a_part_constructor() {
        // 本物の EGL を開くので、呼ばない。
        let _: &PartCtor = &part;
    }

    /// 本物の EGL と GL を開く試験。既定では流さず、名指しで 1 本ずつ別のプロセスで流す。
    #[cfg(not(target_vendor = "apple"))]
    mod real_library {
        use std::sync::{Arc, Barrier, Mutex};
        use std::thread;
        use std::time::{Duration, Instant};

        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
        use fandhe_silicon_core::error::CompletionState;
        use fandhe_silicon_core::instance::Gles3MinorVersion;
        use fandhe_silicon_core::instance::InstanceDescriptor;
        use fandhe_silicon_core::instance_flags::InstanceFlags;
        use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};

        use super::super::{open, part};
        use super::leaked_store;
        use crate::backend_gl::debug;
        use crate::instance::part::{AdapterPart, BackendPart, PartContext, PartList};

        const LEN: u64 = 64;
        const WAIT: Duration = Duration::from_secs(5);

        /// `done` が真になるまで device を進める。上限を過ぎたら失敗。
        fn drive(device: &dyn Device, mut done: impl FnMut() -> bool) {
            let started = Instant::now();
            loop {
                device.poll_device();
                if done() {
                    return;
                }
                assert!(started.elapsed() < WAIT, "timed out");
                thread::sleep(Duration::from_millis(1));
            }
        }

        fn map(device: &dyn Device, buffer: &BufferHandle, mode: MapMode) {
            let seen = Arc::new(Mutex::new(None));
            let slot = Arc::clone(&seen);
            let callback = Box::new(move |result| *slot.lock().unwrap() = Some(result));
            device.memory().map_async(buffer, mode, 0, LEN, callback);
            drive(device, || seen.lock().unwrap().is_some());
            assert_eq!(seen.lock().unwrap().take(), Some(Ok(())), "map_async");
        }

        /// 作った部品と、そこから作った device。欄の順（device・adapter の一覧・部品）に落ちる。
        struct Live {
            device: Box<dyn Device>,
            adapters: Vec<Arc<dyn AdapterPart>>,
            part: Arc<dyn BackendPart>,
        }

        /// 部品を作り、adapter を列挙して device を 1 つ作る。
        fn build(flags: InstanceFlags) -> Live {
            let (adapters, part) = open_part(flags);
            let device = create_device(&*adapters[0], flags);
            Live {
                device,
                adapters,
                part,
            }
        }

        /// 部品を作り、adapter を 1 つ列挙する。
        fn open_part(flags: InstanceFlags) -> (Vec<Arc<dyn AdapterPart>>, Arc<dyn BackendPart>) {
            let mut descriptor = InstanceDescriptor::default();
            descriptor.flags = flags;
            let part = part(&descriptor).expect("part");
            let PartList { adapters, warnings } = Arc::clone(&part).adapters().expect("adapters");
            println!("flags={flags:?} warnings={warnings:?}");
            assert_eq!(adapters.len(), 1);
            println!("adapter={:?}", adapters[0].info());
            (adapters, part)
        }

        /// `adapter` から device を 1 つ作る。
        fn create_device(adapter: &dyn AdapterPart, flags: InstanceFlags) -> Box<dyn Device> {
            let descriptor = InstanceDescriptor::default();
            let context = PartContext {
                flags,
                memory_budget_thresholds: descriptor.memory_budget_thresholds,
                shader_log: descriptor.shader_log,
            };
            let request = DeviceRequest {
                backend: BackendKind::Gl,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            adapter.create_device(request, context).expect("device")
        }

        /// 確保・対応付けの書き込み・コピー・投入・読み戻しの値の照らし・解放を 1 回通す。
        fn copy_and_read_back(device: &dyn Device) {
            let memory = device.memory();

            let mut source = memory
                .allocate(LEN, BufferUsage::MAP_WRITE | BufferUsage::DOWNLOAD)
                .expect("source");
            let middle = memory
                .allocate(LEN, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
                .expect("middle");
            let mut destination = memory
                .allocate(LEN, BufferUsage::UPLOAD | BufferUsage::MAP_READ)
                .expect("destination");
            let pattern: Vec<u8> = (0..LEN as u8).map(|i| i.wrapping_mul(7) ^ 0x5A).collect();
            map(device, &source, MapMode::Write);
            memory
                .mapped_range_mut(&mut source, 0, LEN)
                .expect("write view")
                .copy_from_slice(&pattern)
                .expect("write");
            memory.unmap(&mut source).expect("unmap source");

            let queue = device.queue();
            let mut encoder = queue.create_encoder();
            memory
                .copy_buffer_to_buffer(&mut encoder, &source, 0, &middle, 0, LEN)
                .expect("copy to the middle");
            memory
                .copy_buffer_to_buffer(&mut encoder, &middle, 8, &destination, 4, 32)
                .expect("copy between GL buffers");
            let token = queue.submit(encoder, &[]).expect("submit");
            // 待つ口があるビルドでは、本物の GL の待ちを通す。
            #[cfg(feature = "native-blocking-wait")]
            {
                queue
                    .wait_blocking(token, Some(WAIT))
                    .expect("wait_blocking");
                device.wait_device(Some(WAIT)).expect("wait_device");
                println!("waited");
            }
            drive(device, || queue.poll(token) != CompletionState::Pending);
            assert_eq!(queue.poll(token), CompletionState::Complete);

            map(device, &destination, MapMode::Read);
            let mut expected = vec![0u8; LEN as usize];
            expected[4..36].copy_from_slice(&pattern[8..40]);
            {
                let view = memory
                    .mapped_range(&destination, 0, LEN)
                    .expect("read view");
                assert_eq!(&*view, expected.as_slice());
            }
            memory.unmap(&mut destination).expect("unmap destination");
            memory.free(source);
            memory.free(middle);
            memory.free(destination);
            device.poll_device();
            println!("copied and read back {LEN} bytes");
        }

        /// 部品の作成から全部を落とすまでを 1 回通し、読み戻した値を照らす。
        fn round_trip(flags: InstanceFlags) {
            let live = build(flags);
            copy_and_read_back(&*live.device);
            #[cfg(feature = "sync-request")]
            println!("messages={:?}", live.part.take_logs());
            drop(live);
            println!("dropped");
        }

        /// 2 つの部品を同時に持ち、片方を落とした後も残りで通す。落とす方は両方の順を通す。
        fn keep_working_after_the_other_is_dropped(flags: InstanceFlags) {
            for drop_the_older in [true, false] {
                let older = build(flags);
                let newer = build(flags);
                copy_and_read_back(&*older.device);
                copy_and_read_back(&*newer.device);
                let (dropped, kept) = if drop_the_older {
                    (older, newer)
                } else {
                    (newer, older)
                };
                drop(dropped);
                println!("dropped one, older={drop_the_older}");
                copy_and_read_back(&*kept.device);
                drop(kept);
                println!("dropped both, older={drop_the_older}");
            }
        }

        /// 4 つのスレッドがそろって部品を作り、そろって使い、そろって落とすのを 3 回通す。
        fn build_use_and_drop_from_many_threads(flags: InstanceFlags) {
            const THREADS: usize = 4;
            let barrier = Barrier::new(THREADS);
            thread::scope(|scope| {
                for _ in 0..THREADS {
                    scope.spawn(|| {
                        for _ in 0..3 {
                            barrier.wait();
                            let live = build(flags);
                            barrier.wait();
                            copy_and_read_back(&*live.device);
                            barrier.wait();
                            drop(live);
                        }
                    });
                }
            });
            println!("threads joined");
        }

        /// 部品を作ったスレッドと別のスレッドで、device を作って使い、落とす。作る側と落とす側は両方の向きを通す。
        ///
        /// `dyn Device` は `Send` でないので、スレッドをまたぐのは部品と adapter だけ。
        fn use_and_drop_on_another_thread(flags: InstanceFlags) {
            let Live {
                device,
                adapters,
                part,
            } = build(flags);
            copy_and_read_back(&*device);
            drop(device);
            thread::spawn(move || {
                let device = create_device(&*adapters[0], flags);
                copy_and_read_back(&*device);
                drop(device);
                drop(adapters);
                drop(part);
            })
            .join()
            .expect("use and drop on another thread");
            println!("used and dropped on another thread");

            let (adapters, part) = thread::spawn(move || {
                let live = build(flags);
                copy_and_read_back(&*live.device);
                drop(live.device);
                (live.adapters, live.part)
            })
            .join()
            .expect("build on another thread");
            let device = create_device(&*adapters[0], flags);
            copy_and_read_back(&*device);
            drop(device);
            drop(adapters);
            drop(part);
            println!("built on another thread and dropped here");
            round_trip(flags);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_copies_and_reads_back() {
            round_trip(InstanceFlags::empty());
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_with_validation_copies_and_reads_back() {
            round_trip(InstanceFlags::VALIDATION);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_can_be_built_again_after_it_is_dropped() {
            round_trip(InstanceFlags::empty());
            round_trip(InstanceFlags::empty());
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_with_validation_can_be_built_again_after_it_is_dropped() {
            round_trip(InstanceFlags::VALIDATION);
            round_trip(InstanceFlags::VALIDATION);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_keeps_working_after_another_part_is_dropped() {
            keep_working_after_the_other_is_dropped(InstanceFlags::empty());
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_with_validation_keeps_working_after_another_part_is_dropped() {
            keep_working_after_the_other_is_dropped(InstanceFlags::VALIDATION);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn real_egl_parts_are_built_used_and_dropped_by_many_threads_at_once() {
            build_use_and_drop_from_many_threads(InstanceFlags::empty());
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn real_egl_parts_with_validation_are_built_used_and_dropped_by_many_threads_at_once() {
            build_use_and_drop_from_many_threads(InstanceFlags::VALIDATION);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_is_used_and_dropped_on_another_thread() {
            use_and_drop_on_another_thread(InstanceFlags::empty());
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_egl_part_with_validation_is_used_and_dropped_on_another_thread() {
            use_and_drop_on_another_thread(InstanceFlags::VALIDATION);
        }

        #[test]
        #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
        fn a_real_gl_context_registers_the_debug_callback_and_releases_it() {
            let flags = InstanceFlags::VALIDATION;
            let display = open(None, flags, leaked_store()).expect("display");
            let context = display
                .into_context(flags, Gles3MinorVersion::Automatic)
                .expect("context");
            let mut context = context.into_shared().expect("shared context");
            debug::receive_messages(&mut context, flags).expect("release");
            assert!(context.debug_registration().is_some());
            println!("registered");
            drop(context);
            println!("dropped");
        }
    }
}
