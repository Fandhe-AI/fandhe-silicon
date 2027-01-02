//! CUDA のライブラリの関数を、状態の値を整数（`u32`）で受けて呼ぶ部品（TASK-2882）。
//!
//! 束縛の関数は状態を Rust の enum で返すので呼ばず、同じ引数で戻り値が `u32` の関数の番地を
//! ライブラリから引く。引数の型は束縛の関数とコンパイルのときに照らす。

use std::ffi::{CStr, c_char, c_void};
use std::panic::catch_unwind;
use std::ptr::NonNull;
use std::sync::OnceLock;

use super::library_status::cublas_status_name;

/// `library_function!` の戻り値に書ける型の目印。番地の先の戻り値を `u32` で読む根拠になる。
/// 付けてよいのは、C の関数が状態の enum として返し、束縛が `#[repr(u32)]` の enum にした型だけ。
trait LibraryStatus {}

impl LibraryStatus for cudarc::cublas::sys::cublasStatus_t {}
impl LibraryStatus for cudarc::driver::sys::CUresult {}
impl LibraryStatus for cudarc::nvrtc::sys::nvrtcResult {}

/// `library_function!` の `=>` の後ろに書ける型の目印。状態の引数を渡すときの整数の型。
trait StatusInteger {}

impl StatusInteger for u32 {}

/// `library_function!` の引数を渡すときの型。`=>` を書いた引数は、その後ろの型になる。
macro_rules! passed_type {
    ($binding:ty) => {
        $binding
    };
    ($binding:ty, $passed:ty) => {
        $passed
    };
}

/// 束縛の module の共有ライブラリから、記号の番地を引く safe な関数を作る。
/// 作る関数は、ライブラリが無い・取り出しが panic する・記号が無い・番地が null のとき `None`。
macro_rules! library_address {
    ($(#[$meta:meta])* fn $name:ident($($sys:ident)::+)) => {
        $(#[$meta])*
        fn $name(symbol: &'static str) -> Option<NonNull<c_void>> {
            let library = catch_unwind(|| {
                // SAFETY: ポインタを受けず、呼び出しの前に満たす不変条件は無い。走るのは、
                // このライブラリとその依存の初期化子と終了処理（読み込めたものは閉じる）。
                // 読み込み先は OS の検索規則で決まるので、検索パスの内容をプロセスの環境が
                // 信頼している前提に立つ。
                let present = unsafe { $($sys::)+is_culib_present() };
                // SAFETY: ポインタを受けず、呼び出しの前に満たす不変条件は無い。読み込んで保つので、
                // このライブラリとその依存の初期化子が走る。読み込み先の前提は上と同じ。
                present.then(|| unsafe { $($sys::)+culib() })
            })
            .ok()
            .flatten()?;
            // SAFETY: 番地の値を生のポインタとして取り出すだけで、呼ばず、指す先の型を主張しない。
            // `library` は `'static` なので、番地は呼ぶ時点でも読み込まれた中を指す。
            let address = unsafe { library.get::<*mut c_void>(symbol.as_bytes()) }.ok()?;
            NonNull::new(*address)
        }
    };
}

/// 束縛の関数と同じ名前・引数で、状態を `u32` で返す `unsafe fn` を作る。
/// 作る関数は、ライブラリか関数が無ければ `None` を返し、最初の呼び出しの結果を使い続ける。
///
/// 引数を `型 => u32` と書くと、束縛の型が `LibraryStatus` の状態の引数を整数で渡す。
macro_rules! library_function {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident($($arg:ident: $ty:ty $(=> $passed:ty)?),*) -> $status:ty;
        address: $address:ident,
        binding: $($sys:ident)::+
    ) => {
        $(#[$meta])*
        #[allow(
            clippy::too_many_arguments,
            reason = "the arguments are those of the C function"
        )]
        ///
        /// # Safety
        ///
        /// ポインタとハンドルの引数は、同じ名前のライブラリの関数の条件を満たすこと。
        $vis unsafe fn $name($($arg: passed_type!($ty $(, $passed)?)),*) -> Option<u32> {
            // この代入は、束縛の関数の引数がマクロの引数の並びと一致するときだけ型が合う。
            const _: unsafe fn($($ty),*) -> $status = $($sys::)+$name;
            // 戻り値を `u32` で受けるので、`$status` は目印を付けた状態の enum に限る。
            const _: () = {
                const fn status_type<T: LibraryStatus>() {}
                status_type::<$status>()
            };
            const _: () = assert!(
                size_of::<$status>() == size_of::<u32>()
                    && align_of::<$status>() == align_of::<u32>()
            );
            // `=>` を書いた引数は、束縛の型が状態の enum で、渡す整数と大きさ・整列が同じことを照らす。
            $($(
                const _: () = {
                    const fn status_argument<T: LibraryStatus, U: StatusInteger>() {}
                    status_argument::<$ty, $passed>();
                    assert!(
                        size_of::<$ty>() == size_of::<$passed>()
                            && align_of::<$ty>() == align_of::<$passed>()
                    );
                };
            )?)*
            type Function =
                unsafe extern "C" fn($(passed_type!($ty $(, $passed)?)),*) -> u32;
            static ADDRESS: std::sync::OnceLock<Option<Function>> = std::sync::OnceLock::new();
            let function = ADDRESS.get_or_init(|| {
                $address(stringify!($name)).map(|address| {
                    // SAFETY: 番地は束縛の関数と同じ記号の null でない値。引数の型の並びは束縛の
                    // 関数とコンパイルのときに照らす。戻り値と `=>` を書いた引数は、束縛の型を
                    // `LibraryStatus` の状態の enum に限り大きさ・整列も照らすので、`u32` で読み書きできる。
                    unsafe { std::mem::transmute::<*mut c_void, Function>(address.as_ptr()) }
                })
            });
            // SAFETY: 引数の値の条件は、この関数の呼び出し側が満たす（上の `# Safety`）。
            // 番地の指すライブラリは `'static` で閉じない。
            function.map(|function| unsafe { function($($arg),*) })
        }
    };
}

library_address!(
    fn cublas_address(cudarc::cublas::sys)
);

library_address!(
    fn driver_address(cudarc::driver::sys)
);

library_address!(
    fn nvrtc_address(cudarc::nvrtc::sys)
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuInit(flags: std::ffi::c_uint) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuDriverGetVersion(
        driverVersion: *mut std::ffi::c_int
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuGetErrorString(
        error: cudarc::driver::sys::CUresult => u32,
        pStr: *mut *const c_char
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuCtxGetCurrent(
        pctx: *mut cudarc::driver::sys::CUcontext
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuCtxSetCurrent(
        ctx: cudarc::driver::sys::CUcontext
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuDeviceGetAttribute(
        pi: *mut std::ffi::c_int,
        attrib: cudarc::driver::sys::CUdevice_attribute,
        dev: cudarc::driver::sys::CUdevice
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuDeviceGetName(
        name: *mut std::ffi::c_char,
        len: std::ffi::c_int,
        dev: cudarc::driver::sys::CUdevice
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuDeviceTotalMem_v2(
        bytes: *mut usize,
        dev: cudarc::driver::sys::CUdevice
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

#[cfg(feature = "ext-interop")]
library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuDeviceGetUuid(
        uuid: *mut cudarc::driver::sys::CUuuid,
        dev: cudarc::driver::sys::CUdevice
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventCreate(
        phEvent: *mut cudarc::driver::sys::CUevent,
        Flags: std::ffi::c_uint
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventRecord(
        hEvent: cudarc::driver::sys::CUevent,
        hStream: cudarc::driver::sys::CUstream
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventSynchronize(
        hEvent: cudarc::driver::sys::CUevent
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventQuery(
        hEvent: cudarc::driver::sys::CUevent
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventDestroy_v2(
        hEvent: cudarc::driver::sys::CUevent
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuArray3DCreate_v2(
        pHandle: *mut cudarc::driver::sys::CUarray,
        pAllocateArray: *const cudarc::driver::sys::CUDA_ARRAY3D_DESCRIPTOR
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuArrayDestroy(
        hArray: cudarc::driver::sys::CUarray
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuFuncGetParamInfo(
        func: cudarc::driver::sys::CUfunction,
        param_index: usize,
        param_offset: *mut usize,
        param_size: *mut usize
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuLaunchKernel(
        f: cudarc::driver::sys::CUfunction,
        gridDimX: std::ffi::c_uint,
        gridDimY: std::ffi::c_uint,
        gridDimZ: std::ffi::c_uint,
        blockDimX: std::ffi::c_uint,
        blockDimY: std::ffi::c_uint,
        blockDimZ: std::ffi::c_uint,
        sharedMemBytes: std::ffi::c_uint,
        hStream: cudarc::driver::sys::CUstream,
        kernelParams: *mut *mut c_void,
        extra: *mut *mut c_void
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuLaunchKernelEx(
        config: *const cudarc::driver::sys::CUlaunchConfig,
        f: cudarc::driver::sys::CUfunction,
        kernelParams: *mut *mut c_void,
        extra: *mut *mut c_void
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuEventElapsedTime(
        pMilliseconds: *mut f32,
        hStart: cudarc::driver::sys::CUevent,
        hEnd: cudarc::driver::sys::CUevent
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuMemAdvise_v2(
        devPtr: cudarc::driver::sys::CUdeviceptr,
        count: usize,
        advice: cudarc::driver::sys::CUmem_advise,
        location: cudarc::driver::sys::CUmemLocation
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuMemPrefetchAsync_v2(
        devPtr: cudarc::driver::sys::CUdeviceptr,
        count: usize,
        location: cudarc::driver::sys::CUmemLocation,
        flags: std::ffi::c_uint,
        hStream: cudarc::driver::sys::CUstream
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuMemHostGetDevicePointer_v2(
        pdptr: *mut cudarc::driver::sys::CUdeviceptr,
        p: *mut c_void,
        Flags: std::ffi::c_uint
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

#[cfg(feature = "fault-injection")]
library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cuLaunchHostFunc(
        hStream: cudarc::driver::sys::CUstream,
        r#fn: cudarc::driver::sys::CUhostFn,
        userData: *mut c_void
    ) -> cudarc::driver::sys::CUresult;
    address: driver_address,
    binding: cudarc::driver::sys
);

library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn nvrtcVersion(
        major: *mut std::ffi::c_int,
        minor: *mut std::ffi::c_int
    ) -> cudarc::nvrtc::sys::nvrtcResult;
    address: nvrtc_address,
    binding: cudarc::nvrtc::sys
);

#[cfg(test)]
library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cublasCreate_v2(
        handle: *mut cudarc::cublas::sys::cublasHandle_t
    ) -> cudarc::cublas::sys::cublasStatus_t;
    address: cublas_address,
    binding: cudarc::cublas::sys
);

#[cfg(test)]
library_function!(
    #[allow(non_snake_case, reason = "the name of the C function")]
    pub(super) fn cublasGetProperty(
        property: cudarc::cublas::sys::libraryPropertyType,
        value: *mut std::ffi::c_int
    ) -> cudarc::cublas::sys::cublasStatus_t;
    address: cublas_address,
    binding: cudarc::cublas::sys
);

/// 読み込んだ cuBLAS に関数が在るか。
#[cfg(test)]
pub(super) fn has_cublas_function(symbol: &'static str) -> bool {
    cublas_address(symbol).is_some()
}

/// 読み込んだ driver に関数が在るか。
#[cfg(test)]
pub(super) fn has_driver_function(symbol: &'static str) -> bool {
    driver_address(symbol).is_some()
}

/// 読み込んだ NVRTC に関数が在るか。
#[cfg(test)]
pub(super) fn has_nvrtc_function(symbol: &'static str) -> bool {
    nvrtc_address(symbol).is_some()
}

/// 状態の値から文字列を返す cuBLAS の関数。署名が同じものだけを並べる。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code reads a cuBLAS status yet")
)]
#[derive(Debug, Clone, Copy)]
pub(super) enum StatusText {
    Description,
    #[cfg(test)]
    Name,
}

impl StatusText {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "no product code reads a cuBLAS status yet")
    )]
    fn symbol(self) -> &'static str {
        match self {
            StatusText::Description => "cublasGetStatusString",
            #[cfg(test)]
            StatusText::Name => "cublasGetStatusName",
        }
    }
}

// `status_text` は状態を `u32` で渡すので、大きさと整列が同じことを照らす。
const _: () = assert!(
    size_of::<cudarc::cublas::sys::cublasStatus_t>() == size_of::<u32>()
        && align_of::<cudarc::cublas::sys::cublasStatus_t>() == align_of::<u32>()
);

/// 状態の値の文字列を読む。表に無い値はライブラリに渡さず `None`。
/// ライブラリか関数が無いとき、返るポインタが null のときも `None`。
/// 番地は `StatusText` ごとに、最初の呼び出しの結果（無かったことを含む）を使い続ける。
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code reads a cuBLAS status yet")
)]
pub(super) fn status_text(text: StatusText, status: u32) -> Option<String> {
    cublas_status_name(status)?;
    // この代入は、束縛の関数が状態 1 つを受けて文字列のポインタを返すときだけ型が合う。
    type Binding = unsafe fn(cudarc::cublas::sys::cublasStatus_t) -> *const c_char;
    const _: Binding = cudarc::cublas::sys::cublasGetStatusString;
    const _: Binding = cudarc::cublas::sys::cublasGetStatusName;
    type Function = unsafe extern "C" fn(u32) -> *const c_char;
    static DESCRIPTION: OnceLock<Option<Function>> = OnceLock::new();
    #[cfg(test)]
    static NAME: OnceLock<Option<Function>> = OnceLock::new();
    let cache = match text {
        StatusText::Description => &DESCRIPTION,
        #[cfg(test)]
        StatusText::Name => &NAME,
    };
    let function = cache.get_or_init(|| {
        cublas_address(text.symbol()).map(|address| {
            // SAFETY: 番地は束縛の関数と同じ記号の null でない値。署名は束縛の関数とコンパイルの
            // ときに照らした。束縛の状態の型は `#[repr(u32)]` の enum なので、引数は `u32` で渡せる。
            unsafe { std::mem::transmute::<*mut c_void, Function>(address.as_ptr()) }
        })
    });
    // SAFETY: 引数の値は、上で表に在ると確かめた状態の値。番地の指すライブラリは `'static` で閉じない。
    let pointer = function.map(|function| unsafe { function(status) })?;
    if pointer.is_null() {
        return None;
    }
    // SAFETY: null でないことを上で確かめた。指す先は cuBLAS が NUL 終端で持つ定数の文字列で、
    // 借用はこの関数の中の `String` への変換で終わる。
    let string = unsafe { CStr::from_ptr(pointer) };
    Some(string.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ライブラリを模す。番地は記号の名前で決める。
    mod symbols {
        use std::ffi::c_void;
        use std::ptr::NonNull;

        pub(super) trait Address: Sized {
            fn of(symbol: &[u8]) -> Result<Box<Self>, ()>;
        }

        impl Address for *mut c_void {
            fn of(symbol: &[u8]) -> Result<Box<Self>, ()> {
                match symbol {
                    b"present" => Ok(Box::new(NonNull::<u8>::dangling().as_ptr().cast())),
                    b"null" => Ok(Box::new(std::ptr::null_mut())),
                    _ => Err(()),
                }
            }
        }

        pub(super) struct Library;

        impl Library {
            pub(super) fn get<T: Address>(&self, symbol: &[u8]) -> Result<Box<T>, ()> {
                T::of(symbol)
            }
        }

        pub(super) fn is_culib_present() -> bool {
            true
        }

        pub(super) fn culib() -> &'static Library {
            &Library
        }
    }

    mod absent {
        pub(super) fn is_culib_present() -> bool {
            false
        }

        pub(super) fn culib() -> &'static super::symbols::Library {
            &super::symbols::Library
        }
    }

    mod vanished {
        pub(super) fn is_culib_present() -> bool {
            true
        }

        pub(super) fn culib() -> &'static super::symbols::Library {
            panic!("the library is gone")
        }
    }

    library_address!(
        #[allow(unused_unsafe, reason = "the mock functions are safe")]
        fn in_symbols(symbols)
    );
    library_address!(
        #[allow(unused_unsafe, reason = "the mock functions are safe")]
        fn in_absent(absent)
    );
    library_address!(
        #[allow(unused_unsafe, reason = "the mock functions are safe")]
        fn in_vanished(vanished)
    );

    // TASK-2882
    #[test]
    fn a_missing_library_or_function_is_a_value() {
        assert!(in_symbols("present").is_some());
        assert_eq!(in_symbols("missing"), None);
        assert_eq!(in_symbols("null"), None);
        assert_eq!(in_absent("present"), None);
        assert_eq!(in_vanished("present"), None);
    }

    // TASK-2882: ライブラリの在る計算機でも無い計算機でも同じ結果になる。
    #[test]
    fn a_function_that_does_not_exist_is_none() {
        assert_eq!(cublas_address("fandhe_no_such_function"), None);
    }

    // TASK-2882
    #[test]
    fn a_number_outside_the_table_has_no_text() {
        for status in [2, 999, u32::MAX] {
            assert_eq!(status_text(StatusText::Description, status), None);
        }
    }
}
