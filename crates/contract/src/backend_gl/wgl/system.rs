//! WGL と Win32 の関数の宣言と、番地の読み込み（TASK-2601・TASK-2602 のポインタ）。Windows の target だけでコンパイルする。
//!
//! ライブラリはリンクせず、System32 だけを探して実行時に開く。番地が全部そろったライブラリは閉じないので、
//! 引いた番地はプロセスの終わりまで使える。

use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::mem::transmute_copy;
use std::num::NonZeroUsize;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::InstanceDescriptor;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use libloading::Library;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library as WindowsLibrary};

use super::super::context::{Held, MarkSource, SharedContext};
use super::super::gl::{self, Current, HoldsCurrent, load::is_function_address};
use super::super::message_store::MessageStore;
use super::super::version::enable_framebuffer_srgb;
use super::context::{
    ContextCalls, DESCRIPTOR_SIZE, ExtensionCalls, PixelFormatDescriptor, PooledContext,
    create_initial_context, make_current, settle_context,
};
use super::open_libraries;
use super::window::{HiddenWindow, WindowCalls, WindowClass, class_name, nul_terminated};
use crate::instance::part::BackendPart;

/// Win32 と WGL のハンドル。中身は OS のもので、ここでは読まない。
pub(super) type Handle = *mut c_void;

/// ウィンドウの手続き。
type WindowProcedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

/// `wglGetExtensionsStringARB`。
type GetExtensionsString = unsafe extern "system" fn(dc: Handle) -> *const c_char;
/// `wglCreateContextAttribsARB`。
type CreateContextAttribs =
    unsafe extern "system" fn(dc: Handle, share: Handle, attributes: *const i32) -> Handle;

/// Win32 の `WNDCLASSEXW`。欄の順と型は Win32 の宣言のとおり。
#[repr(C)]
pub(super) struct WindowClassEx {
    pub(super) size: u32,
    pub(super) style: u32,
    pub(super) procedure: WindowProcedure,
    pub(super) class_extra: i32,
    pub(super) window_extra: i32,
    pub(super) instance: Handle,
    pub(super) icon: Handle,
    pub(super) cursor: Handle,
    pub(super) background: Handle,
    pub(super) menu_name: *const u16,
    pub(super) class_name: *const u16,
    pub(super) small_icon: Handle,
}

// OS が `size` の値のぶんだけ読むので、大きさと位置がずれるとビルドを止める（4 バイトの欄が 4 つと、番地の欄が 8 つ）。
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<WindowClassEx>() == 16 + size_of::<[usize; 8]>());
    assert!(offset_of!(WindowClassEx, procedure) == 8);
    assert!(offset_of!(WindowClassEx, class_extra) == 8 + size_of::<usize>());
    assert!(offset_of!(WindowClassEx, instance) == 16 + size_of::<usize>());
    assert!(offset_of!(WindowClassEx, small_icon) == 16 + 7 * size_of::<usize>());
};

/// 実行時に引いた関数の番地。引数と戻り値の型は Win32 と WGL の宣言のとおり。
pub(super) struct Functions {
    pub(super) create_context: unsafe extern "system" fn(dc: Handle) -> Handle,
    pub(super) make_current: unsafe extern "system" fn(dc: Handle, context: Handle) -> i32,
    pub(super) delete_context: unsafe extern "system" fn(context: Handle) -> i32,
    pub(super) choose_pixel_format:
        unsafe extern "system" fn(dc: Handle, request: *const PixelFormatDescriptor) -> i32,
    pub(super) set_pixel_format: unsafe extern "system" fn(
        dc: Handle,
        index: i32,
        request: *const PixelFormatDescriptor,
    ) -> i32,
    pub(super) get_pixel_format: unsafe extern "system" fn(dc: Handle) -> i32,
    pub(super) describe_pixel_format: unsafe extern "system" fn(
        dc: Handle,
        index: i32,
        bytes: u32,
        format: *mut PixelFormatDescriptor,
    ) -> i32,
    pub(super) register_class: unsafe extern "system" fn(class: *const WindowClassEx) -> u16,
    pub(super) create_window: unsafe extern "system" fn(
        extended_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle,
    pub(super) destroy_window: unsafe extern "system" fn(window: Handle) -> i32,
    pub(super) get_dc: unsafe extern "system" fn(window: Handle) -> Handle,
    pub(super) release_dc: unsafe extern "system" fn(window: Handle, dc: Handle) -> i32,
    pub(super) default_window_procedure: WindowProcedure,
    pub(super) get_module_handle: unsafe extern "system" fn(name: *const u16) -> Handle,
    pub(super) wgl_get_proc_address:
        unsafe extern "system" fn(name: *const c_char) -> *const c_void,
    pub(super) get_proc_address:
        unsafe extern "system" fn(module: Handle, name: *const c_char) -> *const c_void,
    /// `load` で開いた `opengl32.dll` のハンドルの値。閉じないので、プロセスの終わりまで使える。
    opengl32: NonZeroUsize,
}

/// `library` の `name` の番地を、関数ポインタの型 `T` にする。
///
/// # Safety
///
/// `T` は、`name` の関数の宣言と一致する関数ポインタの型であること。戻り値は、`library` を閉じない間だけ呼べる。
unsafe fn symbol<T: Copy>(library: &Library, name: &str) -> Result<T, ContractError> {
    // SAFETY: 型が宣言と一致することは、呼ぶ側の約束。
    match unsafe { library.get::<T>(name) } {
        Ok(found) => Ok(*found),
        Err(error) => Err(ContractError::DeviceUnavailable(format!(
            "unable to load a WGL function: {name}: {error}"
        ))),
    }
}

/// 関数の番地。最初に成功した読み込みの値を、プロセスの終わりまで使う。失敗は控えない。
pub(super) fn functions() -> Result<&'static Functions, ContractError> {
    static FUNCTIONS: OnceLock<Functions> = OnceLock::new();
    if let Some(functions) = FUNCTIONS.get() {
        return Ok(functions);
    }
    let loaded = load()?;
    // 別のスレッドが先に入れていたら、そちらを使う。どちらの番地も、閉じないライブラリのもの。
    Ok(FUNCTIONS.get_or_init(|| loaded))
}

fn load() -> Result<Functions, ContractError> {
    let [gl, gdi, user, kernel] = open_libraries(|name| {
        // SAFETY: 名前は OS の持つ 4 つのライブラリで、探す場所は System32 だけ。同じ名前のモジュールがプロセスに
        // 読み込み済みなら、OS は探さずにそれを返す（Microsoft の `LoadLibraryExW` の頁）。どちらでも、読み込みで走る
        // 初期化は、OS の DLL か、このプロセスがすでに読み込んだモジュールのもの。番地の引き方が途中で失敗すると
        // 閉じる（`FreeLibrary`）が、そこで走る終了の処理も同じモジュールのもので、引いた番地はまだ呼んでいない。
        unsafe { WindowsLibrary::load_with_flags(name, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map(Library::from)
            .map_err(|error| error.to_string())
    })?;
    // 下で引く番地は、4 つのライブラリを閉じないと決める（`forget`）まで呼ばない。
    // SAFETY: `wglCreateContext` は `HDC` を受けて `HGLRC` を返す。欄の型はこの宣言のとおり。
    let create_context = unsafe { symbol(&gl, "wglCreateContext") }?;
    // SAFETY: `wglMakeCurrent` は `HDC` と `HGLRC` を受けて `BOOL` を返す。欄の型はこの宣言のとおり。
    let make_current = unsafe { symbol(&gl, "wglMakeCurrent") }?;
    // SAFETY: `wglDeleteContext` は `HGLRC` を受けて `BOOL` を返す。欄の型はこの宣言のとおり。
    let delete_context = unsafe { symbol(&gl, "wglDeleteContext") }?;
    // SAFETY: `ChoosePixelFormat` は `HDC` と `const PIXELFORMATDESCRIPTOR *` を受けて `int` を返す。欄の型はこの宣言のとおり。
    let choose_pixel_format = unsafe { symbol(&gdi, "ChoosePixelFormat") }?;
    // SAFETY: `SetPixelFormat` は `HDC`・`int`・`const PIXELFORMATDESCRIPTOR *` を受けて `BOOL` を返す。欄の型はこの宣言のとおり。
    let set_pixel_format = unsafe { symbol(&gdi, "SetPixelFormat") }?;
    // SAFETY: `GetPixelFormat` は `HDC` を受けて `int` を返す。欄の型はこの宣言のとおり。
    let get_pixel_format = unsafe { symbol(&gdi, "GetPixelFormat") }?;
    // SAFETY: `DescribePixelFormat` は `HDC`・`int`・`UINT`・`PIXELFORMATDESCRIPTOR *` を受けて `int` を返す。欄の型はこの宣言のとおり。
    let describe_pixel_format = unsafe { symbol(&gdi, "DescribePixelFormat") }?;
    // SAFETY: `RegisterClassExW` は `const WNDCLASSEXW *` を受けて `ATOM`（16 ビット）を返す。欄の型はこの宣言のとおり。
    let register_class = unsafe { symbol(&user, "RegisterClassExW") }?;
    // SAFETY: `CreateWindowExW` は 拡張の形式、2 つの UTF-16 の文字列、形式、位置と大きさの 4 つの `int`、親・menu・module のハンドル、追加の値の順で受けて `HWND` を返す。欄の型はこの宣言のとおり。
    let create_window = unsafe { symbol(&user, "CreateWindowExW") }?;
    // SAFETY: `DestroyWindow` は `HWND` を受けて `BOOL` を返す。欄の型はこの宣言のとおり。
    let destroy_window = unsafe { symbol(&user, "DestroyWindow") }?;
    // SAFETY: `GetDC` は `HWND` を受けて `HDC` を返す。欄の型はこの宣言のとおり。
    let get_dc = unsafe { symbol(&user, "GetDC") }?;
    // SAFETY: `ReleaseDC` は `HWND` と `HDC` を受けて `int` を返す。欄の型はこの宣言のとおり。
    let release_dc = unsafe { symbol(&user, "ReleaseDC") }?;
    // SAFETY: `DefWindowProcW` は `HWND`・`UINT`・`WPARAM`・`LPARAM` を受けて `LRESULT` を返す（番地の大きさの整数）。欄の型はこの宣言のとおり。
    let default_window_procedure = unsafe { symbol(&user, "DefWindowProcW") }?;
    // SAFETY: `GetModuleHandleW` は `LPCWSTR` を受けて `HMODULE` を返す。欄の型はこの宣言のとおり。
    let get_module_handle = unsafe { symbol(&kernel, "GetModuleHandleW") }?;
    // SAFETY: `wglGetProcAddress` は `LPCSTR` を受けて `PROC`（関数の番地）を返す。欄の型は番地の大きさで受ける。
    let wgl_get_proc_address = unsafe { symbol(&gl, "wglGetProcAddress") }?;
    // SAFETY: `GetProcAddress` は `HMODULE` と `LPCSTR` を受けて `FARPROC`（関数の番地）を返す。欄の型は番地の大きさで受ける。
    let get_proc_address = unsafe { symbol(&kernel, "GetProcAddress") }?;
    // 途中で失敗したときは、番地がどこにも出ていないので、上の 4 つは閉じる。そろったら、番地が使えるように閉じない。
    // `opengl32.dll` は、GL の関数を引くためにハンドルの値を控える。`into_raw` は閉じない。読み込めたライブラリの
    // ハンドルは 0 でないので、下の失敗の枝へは来ない。
    let opengl32 = NonZeroUsize::new(WindowsLibrary::from(gl).into_raw().cast_unsigned())
        .ok_or_else(|| {
            ContractError::DeviceUnavailable("unable to load the OpenGL library".into())
        })?;
    [gdi, user, kernel].into_iter().for_each(std::mem::forget);
    Ok(Functions {
        create_context,
        make_current,
        delete_context,
        choose_pixel_format,
        set_pixel_format,
        get_pixel_format,
        describe_pixel_format,
        register_class,
        create_window,
        destroy_window,
        get_dc,
        release_dc,
        default_window_procedure,
        get_module_handle,
        wgl_get_proc_address,
        get_proc_address,
        opengl32,
    })
}

/// `CS_OWNDC`。ウィンドウごとに device context を 1 つ持つ。
const CLASS_STYLE_OWN_DC: u32 = 0x0020;

/// OS の番地の値をハンドルに戻す。Rust の物は指さない。
fn handle(value: NonZeroUsize) -> Handle {
    ptr::without_provenance_mut(value.get())
}

/// 直前の呼び出しの OS のエラー。呼び出しが失敗した直後に読む。
fn os_error() -> String {
    io::Error::last_os_error().to_string()
}

fn non_null(value: Handle) -> Result<NonZeroUsize, String> {
    NonZeroUsize::new(value.addr()).ok_or_else(os_error)
}

fn succeeded(result: i32) -> Result<(), String> {
    match result {
        0 => Err(os_error()),
        _ => Ok(()),
    }
}

fn format_index(result: i32) -> Result<NonZeroUsize, String> {
    usize::try_from(result)
        .ok()
        .and_then(NonZeroUsize::new)
        .ok_or_else(os_error)
}

fn index_argument(index: NonZeroUsize) -> Result<i32, String> {
    i32::try_from(index.get()).map_err(|error| error.to_string())
}

/// 読み込んだ番地で呼ぶ実装。渡すハンドルは、この実装の呼び出しが返した値だけ。
#[derive(Clone, Copy)]
pub(super) struct SystemCalls(&'static Functions);

impl WindowCalls for SystemCalls {
    fn register_class(&self, name: &[u16]) -> Result<(), String> {
        let name = nul_terminated(name)?;
        // SAFETY: 名前を渡さない呼び出しは、この実行ファイルのモジュールを返すだけ。
        let instance = unsafe { (self.0.get_module_handle)(ptr::null()) };
        let class = WindowClassEx {
            // 大きさは上の表明で 80 か 48 なので、u32 に収まる。
            size: size_of::<WindowClassEx>() as u32,
            style: CLASS_STYLE_OWN_DC,
            procedure: self.0.default_window_procedure,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: ptr::null_mut(),
            cursor: ptr::null_mut(),
            background: ptr::null_mut(),
            menu_name: ptr::null(),
            class_name: name.as_ptr(),
            small_icon: ptr::null_mut(),
        };
        // SAFETY: `class` と `name`（上で NUL で終わると確かめた）は呼び出しの間生きていて、OS は写して持つ。ウィンドウの手続きは
        // 閉じないライブラリの `DefWindowProcW`。
        let atom = unsafe { (self.0.register_class)(&class) };
        succeeded(i32::from(atom))
    }

    fn create_window(&self, class_name: &[u16]) -> Result<NonZeroUsize, String> {
        let class_name = nul_terminated(class_name)?;
        let title = [0_u16];
        // SAFETY: 名前を渡さない呼び出しは、この実行ファイルのモジュールを返すだけ。
        let instance = unsafe { (self.0.get_module_handle)(ptr::null()) };
        // SAFETY: 2 つの文字列は NUL で終わり（`class_name` は上で確かめた）、呼び出しの間生きている。親と menu と追加の値は渡さない。
        let window = unsafe {
            (self.0.create_window)(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        };
        non_null(window)
    }

    fn device_context(&self, window: NonZeroUsize) -> Result<NonZeroUsize, String> {
        // SAFETY: `window` は `create_window` が返した値で、壊すまで生きている。
        non_null(unsafe { (self.0.get_dc)(handle(window)) })
    }

    fn release_device_context(&self, window: NonZeroUsize, dc: NonZeroUsize) {
        // SAFETY: どちらもこの実装が返した値で、取ったのと同じスレッドから 1 回だけ返す（`HiddenWindow`）。
        unsafe { (self.0.release_dc)(handle(window), handle(dc)) };
    }

    fn destroy_window(&self, window: NonZeroUsize) {
        // SAFETY: `window` はこの実装が作った値で、作ったスレッドから 1 回だけ壊す（`HiddenWindow`）。
        unsafe { (self.0.destroy_window)(handle(window)) };
    }
}

impl ContextCalls for SystemCalls {
    fn choose_pixel_format(
        &self,
        dc: NonZeroUsize,
        request: &PixelFormatDescriptor,
    ) -> Result<NonZeroUsize, String> {
        // SAFETY: `dc` は生きているウィンドウの device context。`request` は呼び出しの間生きている。
        format_index(unsafe { (self.0.choose_pixel_format)(handle(dc), request) })
    }

    fn pixel_format(&self, dc: NonZeroUsize) -> Result<NonZeroUsize, String> {
        // SAFETY: `dc` は生きているウィンドウの device context。
        format_index(unsafe { (self.0.get_pixel_format)(handle(dc)) })
    }

    fn set_pixel_format(
        &self,
        dc: NonZeroUsize,
        index: NonZeroUsize,
        request: &PixelFormatDescriptor,
    ) -> Result<(), String> {
        let index = index_argument(index)?;
        // SAFETY: `dc` は生きているウィンドウの device context。`request` は呼び出しの間生きている。
        succeeded(unsafe { (self.0.set_pixel_format)(handle(dc), index, request) })
    }

    fn describe_pixel_format(
        &self,
        dc: NonZeroUsize,
        index: NonZeroUsize,
    ) -> Result<PixelFormatDescriptor, String> {
        let index = index_argument(index)?;
        let mut format = PixelFormatDescriptor::default();
        // SAFETY: `format` は渡す大きさ（`DESCRIPTOR_SIZE`。型の大きさと同じ）の書き込める領域。
        let result = unsafe {
            (self.0.describe_pixel_format)(
                handle(dc),
                index,
                u32::from(DESCRIPTOR_SIZE),
                &mut format,
            )
        };
        succeeded(result).map(|()| format)
    }

    fn create_context(&self, dc: NonZeroUsize) -> Result<NonZeroUsize, String> {
        // SAFETY: `dc` は pixel format を設定した、生きている device context。
        non_null(unsafe { (self.0.create_context)(handle(dc)) })
    }

    fn make_current(&self, dc: NonZeroUsize, context: NonZeroUsize) -> Result<(), String> {
        // SAFETY: どちらも生きていて、この実装が返した値。
        succeeded(unsafe { (self.0.make_current)(handle(dc), handle(context)) })
    }

    fn failures(&self) -> &'static MessageStore {
        &super::FAILURES
    }

    fn delete_context(&self, context: NonZeroUsize) -> Result<(), String> {
        // SAFETY: `context` はこの実装が作った値で、1 回だけ消す（`OwnedContext`）。ほかのスレッドで current の context を
        // 渡した場合は、失敗が返る（Microsoft の `wglDeleteContext` の頁）。
        succeeded(unsafe { (self.0.delete_context)(handle(context)) })
    }
}

impl SystemCalls {
    /// `wglGetProcAddress` の番地。このスレッドで context が current の間だけ引ける。引けなければ `None`。
    fn extension_address(&self, name: &CStr) -> Option<*const c_void> {
        // SAFETY: `name` は NUL で終わり、呼び出しの間生きている。番地を返すだけで、呼ばない。
        let address = unsafe { (self.0.wgl_get_proc_address)(name.as_ptr()) };
        is_function_address(address).then_some(address)
    }

    /// `name` の拡張の関数。このスレッドで context が current の間だけ引け、その context で呼ぶ。
    ///
    /// # Safety
    ///
    /// `F` は、`name` の関数の宣言と同じ署名の関数ポインタであること。
    unsafe fn extension<F: Copy>(&self, name: &CStr) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        let address = self.extension_address(name)?;
        // SAFETY: 番地は失敗の値でなく、`F` は呼ぶ側が保証する署名の関数ポインタで、大きさは番地と同じ。
        Some(unsafe { transmute_copy::<*const c_void, F>(&address) })
    }

    /// GL の関数の番地。`wglGetProcAddress` が返さない関数（1.1 までの関数）は、`opengl32.dll` から引く
    /// （`wgpu-hal` 30.0.1 の `src/gles/wgl.rs` の `load_gl_func` と同じ順）。引けなければ null。
    fn gl_address(&self, name: &CStr) -> *const c_void {
        self.extension_address(name).unwrap_or_else(|| {
            // SAFETY: ハンドルは `load` で開いて閉じないモジュールのもので、`name` は NUL で終わる。
            unsafe { (self.0.get_proc_address)(handle(self.0.opengl32), name.as_ptr()) }
        })
    }

    /// current の context の GL の関数の表を読み込む。
    ///
    /// # Safety
    ///
    /// このスレッドで context が current で、返す表はその context の印にだけ使うこと。
    unsafe fn load_table(&self) -> Result<gl::Functions, ContractError> {
        let mut address = |name: &CStr| self.gl_address(name);
        // SAFETY: context が current であることは呼ぶ側の約束。番地は、閉じない `opengl32.dll` と、context の実装のもの。
        unsafe { gl::load::load(&mut address) }.map_err(|error| {
            ContractError::DeviceUnavailable(format!(
                "unable to load OpenGL functions: {}",
                error.cause()
            ))
        })
    }
}

impl ExtensionCalls for SystemCalls {
    fn extensions(&self, dc: NonZeroUsize) -> String {
        // SAFETY: `GetExtensionsString` は、拡張の宣言 `const char *wglGetExtensionsStringARB(HDC)` と同じ署名。
        let Some(read) =
            (unsafe { self.extension::<GetExtensionsString>(c"wglGetExtensionsStringARB") })
        else {
            return String::new();
        };
        // SAFETY: context は current で、`dc` は生きているウィンドウの device context。
        let names = unsafe { read(handle(dc)) };
        if names.is_null() {
            return String::new();
        }
        // SAFETY: null でない戻り値は、NUL で終わる文字列。呼び出しの直後に写す。
        unsafe { CStr::from_ptr(names) }
            .to_string_lossy()
            .into_owned()
    }

    fn creates_with_attributes(&self) -> bool {
        self.extension_address(c"wglCreateContextAttribsARB")
            .is_some()
    }

    fn create_context_with_attributes(
        &self,
        dc: NonZeroUsize,
        attributes: &[i32],
    ) -> Result<NonZeroUsize, String> {
        // 呼び先は終わりの 0 まで読むので、組の後に 0 がある形だけを渡す。
        if attributes.len() % 2 != 1 || attributes.last() != Some(&0) {
            return Err("context attributes are not zero-terminated pairs".into());
        }
        // SAFETY: `CreateContextAttribs` は、拡張の宣言
        // `HGLRC wglCreateContextAttribsARB(HDC, HGLRC, const int *)` と同じ署名。
        let create =
            unsafe { self.extension::<CreateContextAttribs>(c"wglCreateContextAttribsARB") }
                .ok_or("wglCreateContextAttribsARB is not available")?;
        // SAFETY: context は current で、`dc` は pixel format を設定した device context。属性の並びは上で確かめた形で、
        // 呼び出しの間生きている。共有する context は渡さない。
        non_null(unsafe { create(handle(dc), ptr::null_mut(), attributes.as_ptr()) })
    }

    fn release_current(&self) -> Result<(), String> {
        // SAFETY: device context も context も渡さず、このスレッドの current を外す。
        succeeded(unsafe { (self.0.make_current)(ptr::null_mut(), ptr::null_mut()) })
    }
}

/// 非表示のウィンドウの context と、その GL の関数の表。
///
/// 欄の順に落ちるので、context を消してから、ウィンドウを壊す。鍵は `Sync` を得るためのもの。取るのは、
/// 順番（`Held`）を取った側と、`release_failed` だけ。`release_failed` は作成の途中に呼ぶもので、待たない。
struct WglSource {
    context: Mutex<PooledContext<SystemCalls>>,
    functions: gl::Functions,
    _window: HiddenWindow,
}

impl MarkSource for WglSource {
    fn release_failed(&self) -> bool {
        let context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        context.is_broken()
    }

    fn mark(&self, _turn: &Held<'_>) -> Result<Current<'_>, String> {
        let context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        let binding = make_current(context)
            .map_err(|cause| format!("failed to make the GL context current: {cause}"))?;
        // SAFETY: `functions` はこの context で読み込んだ表で、ほかの context には使わない。`binding` が在る間、context は
        // このスレッドで current で、順番があるのでほかのスレッドは current にしない。`binding` が在る間の同じスレッドの
        // 部品の作成は、context を作る前に断る（`create_initial_context`・`settle_context`）ので、置き換わらない。
        Ok(unsafe { Current::new(&self.functions, Box::new(binding)) })
    }
}

/// 読み込みの間の印が持つ値。context を current から外すのは `settle_context` なので、何も持たない。
struct Loading;

impl HoldsCurrent for Loading {}

/// ウィンドウクラスの登録の印。番地はクラスの名前にも使う。
static CLASS: WindowClass = WindowClass::new();

/// 非表示のウィンドウに context を作り、GL の関数の表を読み込んで、順番に並べて使う値にする。
fn open_shared_context(flags: InstanceFlags) -> Result<SharedContext, ContractError> {
    let calls = SystemCalls(functions()?);
    let name = class_name(ptr::from_ref(&CLASS).addr());
    // `window` は最初に作るので、この後の失敗では context より後に落ちる。
    let window = HiddenWindow::create(calls, &CLASS, name)?;
    let dc = window.device_context();
    let initial = create_initial_context(calls, dc)?;
    let load = || {
        // SAFETY: `settle_context` は、使う context が current の間に読み込みを呼ぶ。表はその context の値と組にする。
        let functions = unsafe { calls.load_table() }?;
        // SAFETY: `functions` は、このスレッドで current の context で今読み込んだ表。`gl` を落とすまで context は
        // current のままで、この context はまだほかのスレッドへ渡っていない。
        let gl = unsafe { Current::new(&functions, Box::new(Loading)) };
        // 有効にした状態は context に残る。外す前に済ませるので、外せなければ作成は失敗になる。
        enable_framebuffer_srgb(&gl);
        drop(gl);
        Ok(functions)
    };
    let (owned, functions) = settle_context(initial, dc, flags, load)?;
    Ok(SharedContext::new(Arc::new(WglSource {
        context: Mutex::new(PooledContext::new(owned, dc)),
        functions,
        _window: window,
    })))
}

/// GL の部品を作る。束ねた instance が部品を作る口（`PartCtor`）の形。
///
/// 失敗は理由の文だけを返し、束ねた instance が GL を外して理由を残す。
///
/// 呼んだ側のスレッドと、このプロセスには、次のことが残る。
///
/// - 作成は、呼んだスレッドの current の context を置き換えて、戻さない。前に current だった context は外れる。
///   GL の操作も、呼んだスレッドの current の context を置き換える。終わった後は current の context が無い。
///   検証の旗で受け取りを登録した部品は、最後の持ち主が落ちるときにも、解除のために context を current にする。
/// - 受け取りは解除できないことがあるので、この crate を含むライブラリは途中で外せない。
pub(in super::super) fn part(
    descriptor: &InstanceDescriptor,
) -> Result<Arc<dyn BackendPart>, String> {
    let context = open_shared_context(descriptor.flags);
    super::part_of(context, descriptor.flags, &super::FAILURES, &descriptor.gl)
}
