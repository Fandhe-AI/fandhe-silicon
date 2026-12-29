//! WGL と Win32 の関数の宣言と、番地の読み込み（TASK-2601 のポインタ）。Windows の target だけでコンパイルする。
//!
//! ライブラリはリンクせず、System32 だけを探して実行時に開く。番地が全部そろったライブラリは閉じないので、
//! 引いた番地はプロセスの終わりまで使える。

use std::ffi::c_void;
use std::io;
use std::num::NonZeroUsize;
use std::ptr;
use std::sync::OnceLock;

use fandhe_silicon_core::error::ContractError;
use libloading::Library;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library as WindowsLibrary};

use super::context::{
    ContextCalls, DESCRIPTOR_SIZE, InitialContext, PixelFormatDescriptor, create_initial_context,
};
use super::open_libraries;
use super::window::{HiddenWindow, WindowCalls, WindowClass, class_name, nul_terminated};

/// Win32 と WGL のハンドル。中身は OS のもので、ここでは読まない。
pub(super) type Handle = *mut c_void;

/// ウィンドウの手続き。
type WindowProcedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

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
    // 途中で失敗したときは、番地がどこにも出ていないので、上の 4 つは閉じる。そろったら、番地が使えるように閉じない。
    [gl, gdi, user, kernel]
        .into_iter()
        .for_each(std::mem::forget);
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

    fn delete_context(&self, context: NonZeroUsize) -> Result<(), String> {
        // SAFETY: `context` はこの実装が作った値で、1 回だけ消す。作ったスレッドから呼ぶ（`InitialContext` は
        // ほかのスレッドへ渡せない）。
        succeeded(unsafe { (self.0.delete_context)(handle(context)) })
    }
}

/// 非表示のウィンドウと、その上の最初の context。
///
/// 欄の順に落ちるので、context を消してから、ウィンドウを壊す。
pub(super) struct HiddenContext {
    _context: InitialContext<SystemCalls>,
    _window: HiddenWindow,
}

/// ウィンドウクラスの登録の印。番地はクラスの名前にも使う。
static CLASS: WindowClass = WindowClass::new();

/// ライブラリを開き、非表示のウィンドウに最初の context を作って、このスレッドで current にする。
pub(super) fn open_hidden_context() -> Result<HiddenContext, ContractError> {
    let calls = SystemCalls(functions()?);
    let name = class_name(ptr::from_ref(&CLASS).addr());
    let window = HiddenWindow::create(calls, &CLASS, name)?;
    // `window` はこの後の失敗でも `context` より後に落ちるので、device context は先に無効にならない。
    let context = create_initial_context(calls, window.device_context())?;
    Ok(HiddenContext {
        _context: context,
        _window: window,
    })
}
