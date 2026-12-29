//! WGL と Win32 の関数の宣言と、番地の読み込み（TASK-2601 のポインタ）。Windows の target だけでコンパイルする。
//!
//! ライブラリはリンクせず、System32 だけを探して実行時に開く。番地が全部そろったライブラリは閉じないので、
//! 引いた番地はプロセスの終わりまで使える。

use std::ffi::c_void;
use std::sync::OnceLock;

use fandhe_silicon_core::error::ContractError;
use libloading::Library;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library as WindowsLibrary};

use super::context::PixelFormatDescriptor;
use super::open_libraries;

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
