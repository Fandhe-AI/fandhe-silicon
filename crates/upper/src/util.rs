//! 上の層の補助の口。値の切り上げ（[`AlignTo`]・[`align_to`]）と、形式の型の再公開と、
//! SPIR-V のバイト列から語の列を作る操作（[`SpirvModule`]・[`spirv_words_from_bytes`]・[`spirv_words_const!`]）の再公開（TASK-2401 のポインタ）。
//!
//! 再公開する型・関数・マクロは core のものをそのまま出す。上の層で定義し直さないので、下の段へ渡すときの写しは要らず、
//! 利用側は core の crate の名前を書かずに使える。

pub use fandhe_silicon_core::spirv::{SpirvModule, spirv_words_from_bytes};
/// 上の層の道だけで、`const` の文脈で語の列を作る例。
///
/// ```
/// use fandhe_silicon_upper::util::{spirv_words_const, spirv_words_from_bytes};
///
/// // 展開が呼び出し側の crate の名前に頼らないことを見るために、同じ名前の空のモジュールで隠す。
/// mod fandhe_silicon_core {}
///
/// const BYTES: [u8; 4] = 0x0723_0203u32.to_ne_bytes();
/// const WORDS: [u32; 1] = spirv_words_const!(&BYTES);
/// assert_eq!(spirv_words_from_bytes(&BYTES), Ok(WORDS.to_vec()));
/// ```
pub use fandhe_silicon_core::spirv_words_const;
pub use fandhe_silicon_core::storage_format::StorageFormat;
pub use fandhe_silicon_core::texture_format::TextureFormat;

mod sealed {
    /// [`super::AlignTo`] を外の crate が実装できないようにする印。
    pub trait Sealed {}
}

/// `alignment` の倍数へ切り上げる。実装するのは `u32`・`u64`・`usize` だけで、外の crate は実装できない。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_upper::util::AlignTo;
///
/// #[derive(Clone, Copy)]
/// struct Mine;
///
/// impl AlignTo for Mine {
///     fn align_to(self, _alignment: Self) -> Option<Self> {
///         None
///     }
/// }
/// ```
pub trait AlignTo: Copy + sealed::Sealed {
    /// `self` 以上で最も小さい `alignment` の倍数を返す。`alignment` は 2 の冪でなくてよい。
    ///
    /// `alignment` が 0 のとき（`self` が 0 でも）と、結果が型の上限を超えるときは `None`。
    #[must_use]
    fn align_to(self, alignment: Self) -> Option<Self>;
}

macro_rules! impl_align_to {
    ($($t:ty),*) => {$(
        impl sealed::Sealed for $t {}

        impl AlignTo for $t {
            fn align_to(self, alignment: Self) -> Option<Self> {
                self.checked_next_multiple_of(alignment)
            }
        }
    )*};
}

impl_align_to!(u32, u64, usize);

/// [`AlignTo::align_to`] を関数の形で呼ぶ。
///
/// ```
/// use fandhe_silicon_upper::util::align_to;
///
/// assert_eq!(align_to(253u32, 16), Some(256));
/// assert_eq!(align_to(1u32, 0), None);
/// ```
#[must_use]
pub fn align_to<T: AlignTo>(value: T, alignment: T) -> Option<T> {
    value.align_to(alignment)
}
