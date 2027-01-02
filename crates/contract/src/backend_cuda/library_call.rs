//! CUDA のライブラリの関数を、状態の値を整数（`u32`）で受けて呼ぶ部品（TASK-2882）。
//!
//! 束縛の関数は状態を Rust の enum で返すので呼ばず、同じ引数で戻り値が `u32` の関数の番地を
//! ライブラリから引く。引数の型は束縛の関数とコンパイルのときに照らす。

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no product code calls a CUDA library function yet"
    )
)]

use std::ffi::{CStr, c_char, c_void};
use std::panic::catch_unwind;
use std::ptr::NonNull;
use std::sync::OnceLock;

use super::library_status::cublas_status_name;

/// `library_function!` の戻り値に書ける型の目印。番地の先の戻り値を `u32` で読む根拠になる。
/// 付けてよいのは、C の関数が状態の enum として返し、束縛が `#[repr(u32)]` の enum にした型だけ。
trait LibraryStatus {}

impl LibraryStatus for cudarc::cublas::sys::cublasStatus_t {}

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
#[cfg_attr(
    not(test),
    expect(
        unused_macros,
        reason = "only test code declares functions with it yet"
    )
)]
macro_rules! library_function {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident($($arg:ident: $ty:ty),*) -> $status:ty;
        address: $address:ident,
        binding: $($sys:ident)::+
    ) => {
        $(#[$meta])*
        ///
        /// # Safety
        ///
        /// ポインタとハンドルの引数は、同じ名前のライブラリの関数の条件を満たすこと。
        $vis unsafe fn $name($($arg: $ty),*) -> Option<u32> {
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
            type Function = unsafe extern "C" fn($($ty),*) -> u32;
            static ADDRESS: std::sync::OnceLock<Option<Function>> = std::sync::OnceLock::new();
            let function = ADDRESS.get_or_init(|| {
                $address(stringify!($name)).map(|address| {
                    // SAFETY: 番地は束縛の関数と同じ記号の null でない値。引数の型の並びは束縛の
                    // 関数とコンパイルのときに照らす。戻り値は、`$status` を `LibraryStatus` の
                    // 状態の enum に限り大きさ・整列も照らすので、`u32` で読める。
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

/// 状態の値から文字列を返す cuBLAS の関数。署名が同じものだけを並べる。
#[derive(Debug, Clone, Copy)]
pub(super) enum StatusText {
    Description,
    #[cfg(test)]
    Name,
}

impl StatusText {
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
