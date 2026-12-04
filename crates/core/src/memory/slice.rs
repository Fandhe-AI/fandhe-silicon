//! バッファの部分範囲の値の型と、それを作る・読む口の置き場。
//!
//! `memory` から再公開される（TASK-311 のポインタ）。範囲の検査は
//! `validate_buffer_range` に委ね、背後実装の API は呼ばない。
//! 範囲と全体を `binding` の束縛の値へ写す口も置く。

use core::num::NonZeroU64;

use super::{BufferHandle, validate_buffer_range};
use crate::binding::{BindingResource, BufferBinding};
use crate::error::ContractError;

/// 元の [`BufferHandle`] を共有で借りるバッファの部分範囲（MEM-41 のポインタ）。
///
/// 開始位置は元のバッファの先頭からのバイト数。欄は非公開で、
/// 範囲は [`BufferHandle::slice`]・[`BufferHandle::as_entire_slice`]・[`BufferSlice::slice`]
/// からだけ作れる。
///
/// 範囲が生きている間は、元のハンドルを `MemoryOps::free` に渡すコードはコンパイルが通らない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
///     let s = buffer.as_entire_slice();
///     ops.free(buffer);
///     let _ = s.size();
/// }
/// ```
///
/// `free` に渡した後のハンドルからは範囲を作れない。
///
/// ```compile_fail,E0382
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
///     ops.free(buffer);
///     let _ = buffer.slice(0, 4);
/// }
/// ```
///
/// 範囲を使い終えた後は `free` に渡せる。
///
/// ```
/// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
///
/// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
///     let size = buffer.as_entire_slice().size();
///     ops.free(buffer);
///     let _ = size;
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct BufferSlice<'a> {
    buffer: &'a BufferHandle,
    offset: u64,
    size: u64,
}

impl BufferHandle {
    /// 開始位置 `offset`・大きさ `size` の部分範囲を作る（MEM-41 のポインタ）。
    ///
    /// 検査は [`validate_buffer_range`] を使い、確保長ちょうどと長さ 0 は受理する。
    ///
    /// # Errors
    ///
    /// 終端 `offset + size` が `u64` であふれるか [`BufferHandle::size`] を超えるとき、
    /// [`ContractError::InvalidArgument`] を返す。
    ///
    /// # Examples
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    ///
    /// # let h = BufferHandle::__backend_new(0, 1, 1, 16, BufferUsage::STORAGE);
    /// let s = h.slice(4, 8).unwrap();
    /// assert_eq!(s.offset(), 4);
    /// assert_eq!(s.size(), 8);
    /// assert!(matches!(h.slice(8, 9), Err(ContractError::InvalidArgument(_))));
    ///
    /// let e = h.as_entire_slice();
    /// assert_eq!((e.offset(), e.size()), (0, 16));
    /// ```
    pub fn slice(&self, offset: u64, size: u64) -> Result<BufferSlice<'_>, ContractError> {
        validate_buffer_range(offset, size, self.size())?;
        Ok(BufferSlice {
            buffer: self,
            offset,
            size,
        })
    }

    /// バッファ全体の範囲（開始位置 0・大きさ [`BufferHandle::size`]）を返す（MEM-38 のポインタ）。
    ///
    /// 失敗しない。
    pub fn as_entire_slice(&self) -> BufferSlice<'_> {
        BufferSlice {
            buffer: self,
            offset: 0,
            size: self.size(),
        }
    }

    /// バッファ全体をバッファの束縛の値として取り出す（MEM-39 のポインタ）。
    ///
    /// 全体の範囲（[`BufferHandle::as_entire_slice`]）に [`BufferSlice::to_buffer_binding`] を
    /// 当てた値と同じで、開始位置は 0、大きさは `Some`（[`BufferHandle::size`]）になる。
    ///
    /// # Errors
    ///
    /// 確保長が 0 のとき [`ContractError::InvalidArgument`] を返す。
    ///
    /// # Examples
    ///
    /// ```
    /// use core::num::NonZeroU64;
    /// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    ///
    /// # let h = BufferHandle::__backend_new(0, 1, 1, 16, BufferUsage::STORAGE);
    /// let b = h.as_entire_buffer_binding().unwrap();
    /// assert_eq!((b.offset, b.size), (0, NonZeroU64::new(16)));
    /// ```
    pub fn as_entire_buffer_binding(&self) -> Result<BufferBinding<'_>, ContractError> {
        self.as_entire_slice().to_buffer_binding()
    }

    /// バッファ全体を束縛の資源にする（MEM-38 のポインタ）。
    ///
    /// [`BufferHandle::as_entire_buffer_binding`] の値を [`BindingResource::Buffer`] に包む。
    /// 束縛の組へは `BindGroupEntry` の資源として渡す。
    ///
    /// # Errors
    ///
    /// 確保長が 0 のとき [`ContractError::InvalidArgument`] を返す。
    ///
    /// # Examples
    ///
    /// ```
    /// use fandhe_silicon_core::binding::BindGroupEntry;
    /// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    ///
    /// # let h = BufferHandle::__backend_new(0, 1, 1, 16, BufferUsage::STORAGE);
    /// let entry = BindGroupEntry::new(0, h.as_entire_binding().unwrap());
    /// assert_eq!(entry.binding, 0);
    /// ```
    ///
    /// 束縛の資源が生きている間は、元のハンドルを `MemoryOps::free` に渡すコードは
    /// コンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let resource = buffer.as_entire_binding();
    ///     ops.free(buffer);
    ///     let _ = resource.is_ok();
    /// }
    /// ```
    pub fn as_entire_binding(&self) -> Result<BindingResource<'_>, ContractError> {
        self.as_entire_buffer_binding().map(BindingResource::Buffer)
    }
}

impl<'a> BufferSlice<'a> {
    /// この範囲の先頭からの相対で、さらに絞った範囲を作る（MEM-54 のポインタ）。
    ///
    /// 検査は親の大きさに対して行い、返す範囲の開始位置は元のバッファの先頭からになる。
    ///
    /// # Errors
    ///
    /// 終端 `offset + size` が `u64` であふれるか親の大きさを超えるとき、または
    /// 元のバッファからの開始位置が `u64` であふれるとき、[`ContractError::InvalidArgument`] を返す。
    pub fn slice(&self, offset: u64, size: u64) -> Result<BufferSlice<'a>, ContractError> {
        validate_buffer_range(offset, size, self.size)?;
        let start = self.offset.checked_add(offset).ok_or_else(|| {
            ContractError::InvalidArgument(format!(
                "buffer slice start overflows u64 (parent offset {}, offset {offset})",
                self.offset
            ))
        })?;
        Ok(BufferSlice {
            buffer: self.buffer,
            offset: start,
            size,
        })
    }

    /// 範囲を作った元のハンドルを返す（MEM-55 のポインタ）。
    pub fn buffer(&self) -> &'a BufferHandle {
        self.buffer
    }

    /// 元のバッファの先頭からの開始位置（バイト）を返す（MEM-56 のポインタ）。
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// 範囲の大きさ（バイト）を返す（MEM-57 のポインタ）。
    pub fn size(&self) -> u64 {
        self.size
    }

    /// 範囲をバッファの束縛の値へ写す（MEM-39 のポインタ）。
    ///
    /// 元のハンドル・元のバッファの先頭からの開始位置・大きさをそのまま写し、
    /// `BufferBinding` の `size` は常に `Some` になる。返す値は範囲ではなく元のハンドルを借りるので、
    /// 範囲の値より長く持てる。整列や用途は照らさない。
    ///
    /// # Errors
    ///
    /// 範囲の長さが 0 のとき [`ContractError::InvalidArgument`] を返す。
    ///
    /// # Examples
    ///
    /// ```
    /// use core::num::NonZeroU64;
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    ///
    /// # let h = BufferHandle::__backend_new(0, 1, 1, 16, BufferUsage::STORAGE);
    /// let b = h.slice(4, 8).unwrap().to_buffer_binding().unwrap();
    /// assert_eq!((b.offset, b.size), (4, NonZeroU64::new(8)));
    ///
    /// let empty = h.slice(4, 0).unwrap();
    /// assert!(matches!(
    ///     empty.to_buffer_binding(),
    ///     Err(ContractError::InvalidArgument(_))
    /// ));
    /// ```
    ///
    /// 束縛の値が生きている間は、元のハンドルを `MemoryOps::free` に渡すコードは
    /// コンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let binding = buffer.as_entire_slice().to_buffer_binding();
    ///     ops.free(buffer);
    ///     let _ = binding.is_ok();
    /// }
    /// ```
    ///
    /// 束縛の値を使い終えた後は `free` に渡せる。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let binding = buffer.as_entire_slice().to_buffer_binding();
    ///     let _ = binding.is_ok();
    ///     ops.free(buffer);
    /// }
    /// ```
    pub fn to_buffer_binding(&self) -> Result<BufferBinding<'a>, ContractError> {
        // `BufferBinding` の `size` は 0 を表せず、`None` は末尾までを意味する。
        let size = NonZeroU64::new(self.size).ok_or_else(|| {
            ContractError::InvalidArgument(format!(
                "buffer range of length 0 cannot be bound (offset {})",
                self.offset
            ))
        })?;
        Ok(BufferBinding::new(self.buffer, self.offset, Some(size)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::BufferUsage;

    fn handle(len: u64) -> BufferHandle {
        BufferHandle::__backend_new(0, 1, 1, len, BufferUsage::STORAGE)
    }

    fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn accepts_up_to_allocation_length() {
        let h = handle(16);
        for (o, s) in [(0, 16), (8, 8), (16, 0), (3, 5)] {
            let sl = h.slice(o, s).expect("in range");
            assert_eq!((sl.offset(), sl.size()), (o, s));
        }
    }

    #[test]
    fn rejects_one_past_the_end() {
        let h = handle(16);
        for (o, s) in [(0, 17), (8, 9), (17, 0), (16, 1)] {
            assert!(is_invalid(&h.slice(o, s)), "({o}, {s})");
        }
    }

    #[test]
    fn zero_length_ranges() {
        let h = handle(16);
        for o in [0, 16] {
            assert_eq!(h.slice(o, 0).expect("ok").size(), 0);
        }
        assert!(is_invalid(&h.slice(17, 0)));
    }

    #[test]
    fn rejects_u64_overflow() {
        let h = handle(u64::MAX);
        assert!(is_invalid(&h.slice(u64::MAX, 1)));
        assert!(h.slice(u64::MAX, 0).is_ok());
    }

    #[test]
    fn buffer_is_the_source_handle() {
        let h = handle(16);
        let s = h.slice(2, 4).expect("ok");
        assert!(core::ptr::eq(s.buffer(), &h));
    }

    #[test]
    fn entire_slice_covers_whole_buffer() {
        for len in [0, 1, 16, u64::MAX] {
            let h = handle(len);
            let s = h.as_entire_slice();
            assert_eq!((s.offset(), s.size()), (0, h.size()));
            assert!(core::ptr::eq(s.buffer(), &h));
        }
    }

    #[test]
    fn nested_slice_is_relative_to_parent() {
        let h = handle(16);
        let p = h.slice(4, 8).expect("ok");
        let n = p.slice(2, 2).expect("ok");
        assert_eq!((n.offset(), n.size()), (6, 2));
        let e = p.slice(8, 0).expect("ok");
        assert_eq!((e.offset(), e.size()), (12, 0));
        assert!(core::ptr::eq(n.buffer(), &h));
    }

    #[test]
    fn nested_slice_is_checked_against_parent_size() {
        let h = handle(16);
        let p = h.slice(4, 8).expect("ok");
        assert!(is_invalid(&p.slice(2, 7)));
        assert!(is_invalid(&p.slice(9, 0)));
    }

    #[test]
    fn nested_offsets_accumulate() {
        let h = handle(16);
        let a = h.slice(1, 14).expect("ok");
        let b = a.slice(2, 10).expect("ok");
        let c = b.slice(3, 4).expect("ok");
        assert_eq!((a.offset(), a.size()), (1, 14));
        assert_eq!((b.offset(), b.size()), (3, 10));
        assert_eq!((c.offset(), c.size()), (6, 4));
        assert!(core::ptr::eq(c.buffer(), &h));
    }
}
