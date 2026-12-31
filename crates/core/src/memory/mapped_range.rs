//! 書き込み用のビューの型と、その長さ・空の判定・範囲の絞り・書く口の置き場。
//!
//! `memory` から再公開される（TASK-312 のポインタ）。背後実装の API は呼ばない。
//! 範囲の検査は `validate_buffer_range`（TASK-309）に委ねる。

use core::fmt;
use core::mem::MaybeUninit;
use core::slice;
use std::sync::Arc;

use super::validate_buffer_range;
use crate::error::ContractError;

/// 貸し出した領域を戻すときに呼ばれる後始末の hook。背後実装が実装する。
///
/// ビューを落とすと、共通の crate が渡された番号で `release` を 1 回呼ぶ。実装する側に求める条件は 4 点。
///
/// - `release` は panic しない。
/// - 知らない番号と、すでに戻した番号では何もしない。
/// - 番号を使い回さない。
/// - どのスレッドから呼ばれても正しく戻す。
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub trait __BackendMapLender: Send + Sync {
    /// 番号 `loan` の貸し出しを戻す。
    fn release(&self, loan: u64);
}

/// 戻し先と貸し出しの番号の組。複製できないので、1 つのビューからは 1 回しか戻せない。
struct MapLender {
    lender: Arc<dyn __BackendMapLender>,
    loan: u64,
}

/// 読み出し用のビューの型。バイト列を共有で借り、`Deref<Target = [u8]>` で読む。
///
/// 欄は非公開。借りた領域より長く生きられない。
///
/// ```compile_fail,E0597
/// use fandhe_silicon_core::memory::MappedRange;
/// let view = {
///     let bytes = [1u8, 2, 3, 4];
///     MappedRange::__backend_new(&bytes)
/// };
/// let _ = view.len();
/// ```
///
/// ブロックの中で使い切る形は通る。
///
/// ```
/// use fandhe_silicon_core::memory::MappedRange;
/// let n = {
///     let bytes = [1u8, 2, 3, 4];
///     let view = MappedRange::__backend_new(&bytes);
///     assert_eq!(view[0], 1);
///     assert_eq!(&view[1..3], &[2, 3]);
///     view.len()
/// };
/// assert_eq!(n, 4);
/// ```
///
/// ビューを落とすと、戻し先つきで作ったときだけ、戻し先の `release` が渡した番号で 1 回呼ばれる。
/// `mem::forget` したビューは戻さない。
pub struct MappedRange<'a> {
    /// 参照を直接の欄に置かない。値で受けた関数の中で落とした後も、直接の欄の参照は関数が戻るまで有効と
    /// 扱われるので、戻し先が領域を先に解放すると食い違う。
    #[expect(
        clippy::redundant_allocation,
        reason = "the reference must not be a direct field"
    )]
    bytes: Box<&'a [u8]>,
    lender: Option<MapLender>,
}

impl<'a> MappedRange<'a> {
    /// 背後実装がビューを作る（戻し先なし）。`bytes` を共有で借りる。
    #[doc(hidden)]
    pub fn __backend_new(bytes: &'a [u8]) -> Self {
        Self {
            bytes: Box::new(bytes),
            lender: None,
        }
    }

    /// 背後実装が戻し先つきでビューを作る。落とすと `lender.release(loan)` が 1 回呼ばれる。
    ///
    /// このビューは、自分の借用（`&self`）より長く生きる参照を外へ渡さない。背後実装の `unsafe` は、`release` が
    /// 呼ばれた後に中身への参照が残らないことをここに拠るので、`'a` を返す口をこの型に足さないこと。
    ///
    /// ```compile_fail,E0505
    /// use std::sync::Arc;
    /// use fandhe_silicon_core::memory::{__BackendMapLender, MappedRange};
    /// struct Lender;
    /// impl __BackendMapLender for Lender {
    ///     fn release(&self, _loan: u64) {}
    /// }
    /// let bytes = [1u8; 4];
    /// let view = MappedRange::__backend_new_lent(&bytes, Arc::new(Lender), 1);
    /// let first = &view[0];
    /// drop(view);
    /// assert_eq!(*first, 1);
    /// ```
    #[doc(hidden)]
    pub fn __backend_new_lent(
        bytes: &'a [u8],
        lender: Arc<dyn __BackendMapLender>,
        loan: u64,
    ) -> Self {
        Self {
            bytes: Box::new(bytes),
            lender: Some(MapLender { lender, loan }),
        }
    }
}

impl core::ops::Deref for MappedRange<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for MappedRange<'_> {
    /// 戻し先があれば外して `release` を 1 回呼ぶ。
    fn drop(&mut self) {
        if let Some(MapLender { lender, loan }) = self.lender.take() {
            lender.release(loan);
        }
    }
}

impl fmt::Debug for MappedRange<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedRange")
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// 書き込み用のビューの型。バイト列を排他で借り、長さと空の判定・範囲の絞りの口を持つ。
///
/// 欄は非公開。長さは [`MappedRangeMut::len`]、空かどうかは [`MappedRangeMut::is_empty`] で読み、
/// 範囲は [`MappedRangeMut::slice`] で絞る。絞ったビューが生きている間は、同じビューから
/// 次のビューを絞れない。
///
/// ```compile_fail,E0499
/// use fandhe_silicon_core::memory::MappedRangeMut;
/// fn f(view: &mut MappedRangeMut<'_>) {
///     let a = view.slice(0, 4).unwrap();
///     let b = view.slice(4, 4).unwrap();
///     let _ = (a.len(), b.len());
/// }
/// ```
///
/// 使い切ってから次を絞る形は通る。
///
/// ```
/// use fandhe_silicon_core::memory::MappedRangeMut;
/// fn f(view: &mut MappedRangeMut<'_>) {
///     let a = view.slice(0, 4).unwrap().len();
///     let b = view.slice(4, 4).unwrap().len();
///     let _ = (a, b);
/// }
/// ```
///
/// ```
/// # use core::mem::MaybeUninit;
/// # use fandhe_silicon_core::memory::MappedRangeMut;
/// # let mut bytes = [MaybeUninit::<u8>::uninit(); 16];
/// # let view = MappedRangeMut::__backend_new(&mut bytes);
/// assert_eq!(view.len(), 16);
/// assert!(!view.is_empty());
/// ```
///
/// 戻し先つきで作ったビューを落とすと、戻し先の `release` が渡した番号で 1 回呼ばれる。
/// [`MappedRangeMut::slice`] の子は戻し先を持たず、落としても呼ばれない。
/// `mem::forget` したビューは戻さない。
///
/// 借りた領域より長く生きられない。
///
/// ```compile_fail,E0597
/// use core::mem::MaybeUninit;
/// use fandhe_silicon_core::memory::MappedRangeMut;
/// let view = {
///     let mut bytes = [MaybeUninit::<u8>::uninit(); 4];
///     MappedRangeMut::__backend_new(&mut bytes)
/// };
/// let _ = view.len();
/// ```
///
/// ブロックの中で使い切る形は通る。
///
/// ```
/// use core::mem::MaybeUninit;
/// use fandhe_silicon_core::memory::MappedRangeMut;
/// let n = {
///     let mut bytes = [MaybeUninit::<u8>::uninit(); 4];
///     let view = MappedRangeMut::__backend_new(&mut bytes);
///     view.len()
/// };
/// assert_eq!(n, 4);
/// ```
pub struct MappedRangeMut<'a> {
    /// 参照を直接の欄に置かない理由は [`MappedRange`] の欄と同じ。
    #[expect(
        clippy::redundant_allocation,
        reason = "the reference must not be a direct field"
    )]
    bytes: Box<&'a mut [MaybeUninit<u8>]>,
    lender: Option<MapLender>,
}

impl<'a> MappedRangeMut<'a> {
    /// 背後実装がビューを作る。`bytes` を排他で借りる。
    #[doc(hidden)]
    pub fn __backend_new(bytes: &'a mut [MaybeUninit<u8>]) -> Self {
        Self {
            bytes: Box::new(bytes),
            lender: None,
        }
    }

    /// 背後実装が戻し先つきでビューを作る。落とすと `lender.release(loan)` が 1 回呼ばれる。
    ///
    /// このビューは、自分の借用（`&self`・`&mut self`）より長く生きる参照を外へ渡さない。背後実装の `unsafe` は、
    /// `release` が呼ばれた後に中身への参照が残らないことをここに拠るので、`'a` を返す口をこの型に足さないこと。
    ///
    /// ```compile_fail,E0505
    /// use core::mem::MaybeUninit;
    /// use std::sync::Arc;
    /// use fandhe_silicon_core::memory::{__BackendMapLender, MappedRangeMut};
    /// struct Lender;
    /// impl __BackendMapLender for Lender {
    ///     fn release(&self, _loan: u64) {}
    /// }
    /// let mut bytes = [MaybeUninit::<u8>::uninit(); 4];
    /// let mut view = MappedRangeMut::__backend_new_lent(&mut bytes, Arc::new(Lender), 1);
    /// let part = view.slice(0, 4).unwrap();
    /// drop(view);
    /// assert_eq!(part.len(), 4);
    /// ```
    #[doc(hidden)]
    pub fn __backend_new_lent(
        bytes: &'a mut [MaybeUninit<u8>],
        lender: Arc<dyn __BackendMapLender>,
        loan: u64,
    ) -> Self {
        Self {
            bytes: Box::new(bytes),
            lender: Some(MapLender { lender, loan }),
        }
    }

    /// ビューのバイト数。背後実装を呼ばず、失敗しない（MEM-59 のポインタ）。
    pub fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// 長さが 0 のとき真（MEM-60 のポインタ）。
    ///
    /// ```
    /// # use core::mem::MaybeUninit;
    /// # use fandhe_silicon_core::memory::MappedRangeMut;
    /// # let mut bytes: [MaybeUninit<u8>; 0] = [];
    /// # let view = MappedRangeMut::__backend_new(&mut bytes);
    /// assert!(view.is_empty());
    /// assert_eq!(view.len(), 0);
    /// ```
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// このビューの先頭からの相対で `offset` から `len` バイトを絞ったビューを返す。
    /// 元のビューを排他で借りる（MEM-61 のポインタ）。長さちょうど・長さ 0 も受理する。
    ///
    /// ```
    /// # use core::mem::MaybeUninit;
    /// # use fandhe_silicon_core::error::ContractError;
    /// # use fandhe_silicon_core::memory::MappedRangeMut;
    /// # let mut bytes = [MaybeUninit::<u8>::uninit(); 16];
    /// # let mut view = MappedRangeMut::__backend_new(&mut bytes);
    /// assert_eq!(view.slice(4, 8).unwrap().len(), 8);
    /// assert!(view.slice(16, 0).unwrap().is_empty());
    /// assert!(matches!(view.slice(8, 9), Err(ContractError::InvalidArgument(_))));
    /// ```
    ///
    /// # Errors
    ///
    /// 終端 `offset + len` が `u64` であふれるか、このビューの長さを超えるとき
    /// `ContractError::InvalidArgument`（`validate_buffer_range` の値のまま）。
    pub fn slice(&mut self, offset: u64, len: u64) -> Result<MappedRangeMut<'_>, ContractError> {
        validate_buffer_range(offset, len, self.len())?;
        let narrowed = usize::try_from(offset).ok().and_then(|start| {
            let n = usize::try_from(len).ok()?;
            let end = start.checked_add(n)?;
            self.bytes.get_mut(start..end)
        });
        match narrowed {
            Some(bytes) => Ok(MappedRangeMut {
                bytes: Box::new(bytes),
                lender: None,
            }),
            None => Err(ContractError::InvalidArgument(format!(
                "mapped range (offset {offset}, len {len}) does not fit in usize"
            ))),
        }
    }

    /// `src` をビュー全体へ先頭から書く。整列は求めない。
    ///
    /// ```
    /// # use core::mem::MaybeUninit;
    /// # use fandhe_silicon_core::error::ContractError;
    /// # use fandhe_silicon_core::memory::MappedRangeMut;
    /// # let mut bytes = [MaybeUninit::<u8>::uninit(); 8];
    /// # let mut view = MappedRangeMut::__backend_new(&mut bytes);
    /// assert!(view.copy_from_slice(&[1; 8]).is_ok());
    /// assert!(matches!(view.copy_from_slice(&[1; 7]), Err(ContractError::InvalidArgument(_))));
    /// assert!(view.write_at(7, 9).is_ok());
    /// assert!(matches!(view.write_at(8, 9), Err(ContractError::InvalidArgument(_))));
    /// assert!(view.slice(2, 4).unwrap().write_at(3, 5).is_ok());
    /// let mut it = view.iter_mut();
    /// assert_eq!(it.len(), 8);
    /// it.next().unwrap().write(0);
    /// assert_eq!(it.len(), 7);
    /// ```
    ///
    /// # Errors
    ///
    /// `src` の長さがビューの長さと異なるとき `ContractError::InvalidArgument`。
    /// このとき何も書かない。
    pub fn copy_from_slice(&mut self, src: &[u8]) -> Result<(), ContractError> {
        if src.len() != self.bytes.len() {
            return Err(ContractError::InvalidArgument(format!(
                "mapped range copy length mismatch: view len {}, source len {}",
                self.bytes.len(),
                src.len()
            )));
        }
        for (dst, &b) in self.bytes.iter_mut().zip(src) {
            dst.write(b);
        }
        Ok(())
    }

    /// 先頭から `index` 番目の 1 バイトへ `value` を書く。
    ///
    /// # Errors
    ///
    /// `index` がビューの長さ以上のとき `ContractError::InvalidArgument`。
    pub fn write_at(&mut self, index: u64, value: u8) -> Result<(), ContractError> {
        match usize::try_from(index)
            .ok()
            .and_then(|i| self.bytes.get_mut(i))
        {
            Some(slot) => {
                slot.write(value);
                Ok(())
            }
            None => Err(ContractError::InvalidArgument(format!(
                "mapped range index {index} out of bounds for len {}",
                self.len()
            ))),
        }
    }

    /// 1 バイトずつの書き口を先頭から順に返す列を作る。
    ///
    /// ビューの型にも列の要素にも、中身を返す口は無い。次の書き方はどれも型の段階で落ちる。
    ///
    /// ```compile_fail,E0608
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     let _ = view[0];
    /// }
    /// ```
    ///
    /// ```compile_fail,E0608
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     let _ = &view[..];
    /// }
    /// ```
    ///
    /// ```compile_fail,E0614
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     let _ = *view;
    /// }
    /// ```
    ///
    /// ```compile_fail,E0599
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     let _ = view.as_ref();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0308
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     let s: &[u8] = &view;
    ///     let _ = s;
    /// }
    /// ```
    ///
    /// ```compile_fail,E0614
    /// use fandhe_silicon_core::memory::MappedRangeMut;
    /// fn f(mut view: MappedRangeMut<'_>) {
    ///     for b in view.iter_mut() {
    ///         let _ = *b;
    ///     }
    /// }
    /// ```
    pub fn iter_mut(&mut self) -> MappedRangeMutIter<'_> {
        MappedRangeMutIter {
            inner: IterInner::Mapped(self.bytes.iter_mut()),
        }
    }
}

/// [`MappedRangeMut::iter_mut`] と [`StagingSlice::iter_mut`](super::StagingSlice::iter_mut) が返す、
/// 1 バイトずつの書き口の列。
///
/// 要素は [`MappedByteMut`]。残りの数は [`ExactSizeIterator::len`] で分かる。
pub struct MappedRangeMutIter<'a> {
    inner: IterInner<'a>,
}

/// 列の元の領域。`&mut [u8]` は safe のまま `MaybeUninit<u8>` の借用に変えられないので、2 通りを持つ。
enum IterInner<'a> {
    /// 対応付けの領域。初期化済みとは限らない。
    Mapped(slice::IterMut<'a, MaybeUninit<u8>>),
    /// 初期化済みのホストの領域。
    Init(slice::IterMut<'a, u8>),
}

impl<'a> MappedRangeMutIter<'a> {
    /// 初期化済みの領域の列を作る。`memory` の中の書き込み専用の値が使う。
    pub(super) fn from_init(bytes: &'a mut [u8]) -> Self {
        Self {
            inner: IterInner::Init(bytes.iter_mut()),
        }
    }
}

impl<'a> Iterator for MappedRangeMutIter<'a> {
    type Item = MappedByteMut<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let byte = match &mut self.inner {
            IterInner::Mapped(it) => ByteInner::Mapped(it.next()?),
            IterInner::Init(it) => ByteInner::Init(it.next()?),
        };
        Some(MappedByteMut { byte })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.inner {
            IterInner::Mapped(it) => it.size_hint(),
            IterInner::Init(it) => it.size_hint(),
        }
    }
}

impl ExactSizeIterator for MappedRangeMutIter<'_> {}

impl fmt::Debug for MappedRangeMutIter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedRangeMutIter")
            .field("remaining", &self.len())
            .finish()
    }
}

/// ビューの 1 バイトへ書く口。書く以外の口を持たない。
pub struct MappedByteMut<'a> {
    byte: ByteInner<'a>,
}

/// 書き先の 1 バイト。区分は [`IterInner`] と同じ。
enum ByteInner<'a> {
    Mapped(&'a mut MaybeUninit<u8>),
    Init(&'a mut u8),
}

impl MappedByteMut<'_> {
    /// このバイトへ `value` を書く。
    pub fn write(self, value: u8) {
        match self.byte {
            ByteInner::Mapped(byte) => {
                byte.write(value);
            }
            ByteInner::Init(byte) => *byte = value,
        }
    }
}

impl fmt::Debug for MappedByteMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedByteMut").finish_non_exhaustive()
    }
}

impl Drop for MappedRangeMut<'_> {
    /// 戻し先があれば外して `release` を 1 回呼ぶ。
    fn drop(&mut self) {
        if let Some(MapLender { lender, loan }) = self.lender.take() {
            lender.release(loan);
        }
    }
}

impl fmt::Debug for MappedRangeMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedRangeMut")
            .field("len", &self.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_length_array_is_empty() {
        let mut bytes: [MaybeUninit<u8>; 0] = [];
        let view = MappedRangeMut::__backend_new(&mut bytes);
        assert_eq!(view.len(), 0);
        assert!(view.is_empty());
        assert_eq!(format!("{view:?}"), "MappedRangeMut { len: 0 }");
    }

    #[test]
    fn zero_length_vec_is_empty() {
        let mut bytes: Vec<MaybeUninit<u8>> = Vec::new();
        let view = MappedRangeMut::__backend_new(&mut bytes);
        assert_eq!(view.len(), 0);
        assert!(view.is_empty());
    }

    #[test]
    fn len_follows_backing_length() {
        for n in [1usize, 16, 4096] {
            let mut bytes = vec![MaybeUninit::<u8>::uninit(); n];
            let view = MappedRangeMut::__backend_new(&mut bytes);
            assert_eq!(view.len(), n as u64);
            assert!(!view.is_empty());
            assert_eq!(
                format!("{view:?}"),
                format!("MappedRangeMut {{ len: {n} }}")
            );
        }
    }

    fn addrs(v: &MappedRangeMut<'_>) -> (usize, usize) {
        let r = v.bytes.as_ptr_range();
        (r.start.addr(), r.end.addr())
    }

    #[test]
    fn slice_boundaries() {
        let n = 16u64;
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); n as usize];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        assert_eq!(view.slice(0, n).unwrap().len(), n);
        assert!(view.slice(n, 0).unwrap().is_empty());
        for (o, l) in [(0, n + 1), (n, 1), (n + 1, 0), (u64::MAX, 1), (1, u64::MAX)] {
            let got = view.slice(o, l).map(|v| v.len());
            assert!(matches!(got, Err(ContractError::InvalidArgument(_))));
            assert_eq!(got.map(|_| ()), validate_buffer_range(o, l, n));
        }
        assert_eq!(view.len(), n);
        assert!(!view.is_empty());
    }

    #[test]
    fn slice_of_empty_view() {
        let mut bytes: [MaybeUninit<u8>; 0] = [];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        assert!(view.slice(0, 0).unwrap().is_empty());
        assert!(matches!(
            view.slice(0, 1).map(|v| v.len()),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn slice_stays_inside_parent() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 32];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        let (ps, pe) = addrs(&view);
        let (cs, ce) = {
            let mut child = view.slice(4, 20).unwrap();
            let (cs, ce) = addrs(&child);
            let (gs, ge) = {
                let grand = child.slice(3, 10).unwrap();
                addrs(&grand)
            };
            assert_eq!((gs, ge), (cs + 3, cs + 13));
            (cs, ce)
        };
        assert_eq!((cs, ce), (ps + 4, ps + 24));
        assert!(ce <= pe);
        assert_eq!(view.len(), 32);
    }

    fn is_invalid<T: core::fmt::Debug>(r: Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn copy_from_slice_on_empty_view() {
        let mut bytes: [MaybeUninit<u8>; 0] = [];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        assert_eq!(view.copy_from_slice(&[]), Ok(()));
        assert!(is_invalid(view.copy_from_slice(&[1])));
        assert!(is_invalid(view.write_at(0, 1)));
        assert_eq!(view.iter_mut().len(), 0);
        assert!(view.iter_mut().next().is_none());
    }

    #[test]
    fn copy_from_slice_rejects_length_mismatch() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 4];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        assert!(is_invalid(view.copy_from_slice(&[0; 5])));
        assert!(is_invalid(view.copy_from_slice(&[0; 3])));
        assert!(is_invalid(view.copy_from_slice(&[])));
        assert_eq!(view.copy_from_slice(&[9; 4]), Ok(()));
        assert_eq!(view.len(), 4);
    }

    #[test]
    fn write_at_rejects_out_of_bounds_index() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 4];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        assert_eq!(view.write_at(0, 1), Ok(()));
        assert_eq!(view.write_at(3, 1), Ok(()));
        assert!(is_invalid(view.write_at(4, 1)));
        assert!(is_invalid(view.write_at(u64::MAX, 1)));
    }

    #[test]
    fn iter_mut_remaining_count_shrinks_to_zero() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 3];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        let mut it = view.iter_mut();
        assert_eq!(it.len(), 3);
        assert_eq!(it.size_hint(), (3, Some(3)));
        for expected in [2usize, 1, 0] {
            it.next().unwrap().write(7);
            assert_eq!(it.len(), expected);
        }
        assert!(it.next().is_none());
        assert_eq!(it.len(), 0);
    }

    #[test]
    fn write_side_debug_hides_byte_values() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 2];
        let mut view = MappedRangeMut::__backend_new(&mut bytes);
        view.copy_from_slice(&[0xAB, 0xCD]).unwrap();
        let mut it = view.iter_mut();
        assert_eq!(format!("{it:?}"), "MappedRangeMutIter { remaining: 2 }");
        let byte = it.next().unwrap();
        assert_eq!(format!("{byte:?}"), "MappedByteMut { .. }");
        byte.write(0xEF);
        assert_eq!(format!("{it:?}"), "MappedRangeMutIter { remaining: 1 }");
        assert_eq!(format!("{view:?}"), "MappedRangeMut { len: 2 }");
    }

    struct Recorder(std::sync::Mutex<Vec<u64>>);

    impl Recorder {
        fn new() -> Arc<Self> {
            Arc::new(Self(std::sync::Mutex::new(Vec::new())))
        }
        fn calls(&self) -> Vec<u64> {
            self.0.lock().unwrap().clone()
        }
    }

    impl __BackendMapLender for Recorder {
        fn release(&self, loan: u64) {
            self.0.lock().unwrap().push(loan);
        }
    }

    #[test]
    fn write_view_releases_once_on_drop() {
        let rec = Recorder::new();
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 4];
        let view = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 7);
        assert!(rec.calls().is_empty());
        drop(view);
        assert_eq!(rec.calls(), vec![7]);
    }

    #[test]
    fn read_view_releases_once_on_drop() {
        let rec = Recorder::new();
        let bytes = [1u8, 2, 3];
        let view = MappedRange::__backend_new_lent(&bytes, rec.clone(), 9);
        assert_eq!(&view[..], &[1, 2, 3]);
        assert!(rec.calls().is_empty());
        drop(view);
        assert_eq!(rec.calls(), vec![9]);
    }

    #[test]
    fn slice_child_does_not_release() {
        let rec = Recorder::new();
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 8];
        let mut view = MappedRangeMut::__backend_new_lent(&mut bytes, rec.clone(), 3);
        drop(view.slice(2, 4).unwrap());
        assert!(rec.calls().is_empty());
        drop(view);
        assert_eq!(rec.calls(), vec![3]);
    }

    #[test]
    fn plain_views_call_nothing() {
        let mut bytes = vec![MaybeUninit::<u8>::uninit(); 2];
        drop(MappedRangeMut::__backend_new(&mut bytes));
        drop(MappedRange::__backend_new(&[1u8, 2]));
    }

    #[test]
    fn debug_shows_length_only() {
        let rec = Recorder::new();
        let bytes = [5u8; 3];
        let view = MappedRange::__backend_new_lent(&bytes, rec.clone(), 123);
        assert_eq!(format!("{view:?}"), "MappedRange { len: 3 }");
        let mut mem = vec![MaybeUninit::<u8>::uninit(); 3];
        let wview = MappedRangeMut::__backend_new_lent(&mut mem, rec, 456);
        assert_eq!(format!("{wview:?}"), "MappedRangeMut { len: 3 }");
    }
}
