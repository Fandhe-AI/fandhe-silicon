//! 上の層の補助の口。値の切り上げ（[`AlignTo`]・[`align_to`]）と、形式の型の再公開（TASK-2401 のポインタ）。
//!
//! 形式の型は core のものをそのまま出す。型を上の層で定義し直さないので、下の段へ渡すときの写しは要らない。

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
