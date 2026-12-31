//! バッファ・メモリ操作の共通のトレイト。
//!
//! 背後実装（下-1）が実装し、下-2・上が `&dyn MemoryOps` 越しに呼ぶ（TASK-308 のポインタ）。
//! 引数の範囲の検査には `validate_buffer_range`・`validate_allocation_size`（TASK-309）を使える。

use super::{
    __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferRequirements, BufferUsage,
    DedicatedRequirement, HeapDescriptor, HeapHandle, MapMode, MappedRange, MappedRangeMut,
    MemoryAdvice, MemoryEvents, MemoryLocation, MemoryReport, PurgeableState, ResidencyPriority,
    ResidencySetHandle, StagingWrite,
};
use crate::error::ContractError;
use crate::execution::CommandEncoder;

/// バッファの確保・書き込み・読み出し・解放の口。
pub trait MemoryOps {
    /// `byte_len` バイトのバッファを `usage` の用途で確保する。
    ///
    /// 返すハンドルは、受けた `byte_len`・`usage` を `BufferHandle::__backend_new` にそのまま渡して作る。
    /// 呼び出し側は返ったハンドルの `size()`・`usage()` で同じ値を読める（TASK-310・MEM-44・MEM-45 のポインタ）。
    /// `size()` は範囲の検査の正にしない。
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError>;

    /// 一時資源として `byte_len` バイトのバッファを `usage` の用途で確保する（TASK-326 のポインタ）。
    ///
    /// 返すのはふつうのハンドルで、[`allocate`](Self::allocate) の戻り値と同じ操作で使い、`free` か `destroy` で手放す。
    /// 背後実装は、手放し終えた一時資源のメモリを、次の一時資源に使ってよい。呼び出し側は場所を選べず、同じメモリかを知る口も無い。
    ///
    /// - 生きている 2 つのハンドルが同じメモリを指すことは無い
    /// - 使った投入が終わる前のメモリは、手放した後でも次へ渡らない
    /// - 渡るメモリは全バイトが 0 で、前の内容は読めない。`destroy` で手放した一時資源でも同じ
    ///
    /// 既定の実装は無い。対応しない背後実装は `Unsupported` を返す（ふつうの確保に黙って替えない）。
    ///
    /// # Errors
    ///
    /// - 一時資源の確保に対応しない背後実装は `Unsupported`
    /// - 長さと用途の拒み方は `allocate` と同じ
    ///
    /// 手放した後のハンドルは使えない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps) -> Result<(), ContractError> {
    ///     let first = ops.allocate_transient(64, BufferUsage::UPLOAD)?;
    ///     ops.free(first);
    ///     ops.upload(&first, 0, &[0])
    /// }
    /// ```
    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError>;

    /// `bytes` を `dst` の `dst_offset` から書き込む。
    fn upload(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError>;

    /// `dst` の `dst_offset` から `size` バイトへ書く値を返す。宛先へは [`StagingWrite::finish`] を呼んだときだけ書く。
    ///
    /// 値は、確定するか手放すまで、`size` バイトのホストのメモリを持つ。領域は 0 で始まる。
    /// この操作を持たない実装は `Unsupported`（`op` は `"write_buffer_with"`）を返す。
    ///
    /// この操作を持つ実装は次の順に照らし、最初に当たった拒否を返す。長さ 0 でも照らし、確定のときにも照らし直す。
    ///
    /// 1. 別の device のハンドルは `DeviceMismatch`。払い出していない・手放したハンドルは `InvalidArgument`。
    /// 2. 用途に `UPLOAD` の申告が無ければ `InvalidArgument`。
    /// 3. 問合せの解決先で中身がまだ確かでないか、対応付け中なら `InvalidArgument`。
    /// 4. 範囲がバッファの外なら `InvalidArgument`。続けて `validate_copy_alignment` の整列に照らす。
    ///
    /// 通った後にホストのメモリを確保できなければ `AllocationFailed`。
    ///
    /// 値は、この口の持ち主とハンドルの両方を借りる。値が生きている間にハンドルを手放すコードと、device を手放すコードは、
    /// コンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let write = ops.write_buffer_with(&buffer, 0, 4).unwrap();
    ///     ops.free(buffer);
    ///     let _ = write.finish();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let write = ops.write_buffer_with(&buffer, 0, 4).unwrap();
    ///     ops.destroy(buffer);
    ///     let _ = write.finish();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::memory::BufferHandle;
    ///
    /// fn f(device: Box<dyn Device>, buffer: &BufferHandle) {
    ///     let write = device.memory().write_buffer_with(buffer, 0, 4).unwrap();
    ///     device.destroy();
    ///     let _ = write.finish();
    /// }
    /// ```
    ///
    /// 確定した後は手放せる。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::memory::BufferHandle;
    ///
    /// fn f(device: Box<dyn Device>, buffer: BufferHandle) {
    ///     let write = device.memory().write_buffer_with(&buffer, 0, 4).unwrap();
    ///     let _ = write.finish();
    ///     device.memory().free(buffer);
    ///     device.destroy();
    /// }
    /// ```
    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError>;

    /// [`StagingWrite::finish`] が呼ぶ、`region` の全体を `dst` の `dst_offset` から書く口。
    ///
    /// 値を作らずに直に呼べるので、実装は引数を信じず、[`write_buffer_with`](Self::write_buffer_with) と同じ照らしを
    /// `region` の大きさで全部やり直す。失敗のとき宛先を変えない。操作を持たない実装の返しも同じにする。
    #[doc(hidden)]
    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        dst_offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError>;

    /// `src` の `src_offset` から `byte_len` バイトを、完了まで待って読み出す。native 向けで feature `native-blocking-wait` の裏にある。
    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
    ) -> Result<Vec<u8>, ContractError>;

    /// `src` の `src_offset` から `byte_len` バイトを読み出し、完了したら `callback` に渡す。
    ///
    /// native では callback が `Send` でなければならない（BUILD-27 のポインタ）。`Send` でない値を持つ callback は渡せない:
    ///
    /// ```compile_fail
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    /// fn f(ops: &dyn MemoryOps, buffer: &BufferHandle) {
    ///     let not_send = std::rc::Rc::new(0);
    ///     ops.download_async(
    ///         buffer,
    ///         0,
    ///         4,
    ///         Box::new(move |_: Result<Vec<u8>, ContractError>| drop(not_send)),
    ///     );
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    );

    /// `download_async` の wasm32 版。単一スレッドなので `Send` を要求しない。
    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        src_offset: u64,
        byte_len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    );

    /// `buffer` の `offset` から `len` バイトを `mode` の向きで CPU に対応付け、済んだら `callback` に 1 回だけ結果を渡す。
    ///
    /// 対応付けを持たない実装は、呼び出しの中で `Unsupported`（`op` は `"map_async"`）を渡す。
    ///
    /// 対応付けを持つ実装は次の順に照らし、最初に当たった拒否を渡す。拒んだときは、対応付けの状態を変えない。
    ///
    /// 1. 別の device のハンドルは `DeviceMismatch`。払い出していない・手放したハンドルは `InvalidArgument`。
    /// 2. 向きに要る用途（読み出しは `MAP_READ`、書き込みは `MAP_WRITE`）の申告が無ければ `InvalidArgument`。
    /// 3. 範囲がバッファの外なら `InvalidArgument`。続けて `validate_map_alignment` の整列に照らす。
    /// 4. もう対応付け中なら `InvalidArgument`。
    ///
    /// 対応付け中のバッファへの `upload`・`download_*` は、対応付けた範囲の外でも `InvalidArgument`。
    ///
    /// 投入の完了を待つ実装では、待ちの間も対応付け中と同じに扱う。そのバッファを使う記録と投入は
    /// `InvalidArgument`。待ちの間の `unmap`・`free`・`destroy` は待ちを取り消し、`callback` に
    /// `InvalidArgument` を渡す。対応付け中の `free`・`destroy` は解除を兼ねる。ビューを貸している間の
    /// `free`・`destroy` は受けるが、貸しているメモリは、ビューが戻るまで解放せず、ほかの確保にも渡さない。
    ///
    /// native では callback が `Send` でなければならない。`Send` でない値を持つ callback は渡せない:
    ///
    /// ```compile_fail,E0277
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::memory::{BufferHandle, MapMode, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &BufferHandle) {
    ///     let not_send = std::rc::Rc::new(0);
    ///     ops.map_async(
    ///         buffer,
    ///         MapMode::Read,
    ///         0,
    ///         8,
    ///         Box::new(move |_: Result<(), ContractError>| drop(not_send)),
    ///     );
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    );

    /// `map_async` の wasm32 版。単一スレッドなので `Send` を要求しない。
    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    );

    /// `buffer` の対応付けを解く。対応付けを持たない実装は `Unsupported` を返す。
    ///
    /// 対応付けていないバッファでは何もせず `Ok(())` を返し、何度呼んでもよい。
    /// ビューが戻っていない（`mem::forget` したビューを含む）間は `InvalidArgument` で、対応付けは変わらない。
    ///
    /// 写しを貸す実装では、書き込みの向きの写しをここでバッファへ戻し、終わるまで待つ。戻せなければその失敗を返し、
    /// 対応付けは残る。そのとき対応付けた範囲の、バッファの側の中身は決まらない。
    ///
    /// ハンドルを排他で借りるので、範囲・束縛の値・ビューが生きている間に呼ぶコードはコンパイルが通らない。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let s = buffer.as_entire_slice();
    ///     let _ = ops.unmap(buffer);
    ///     let _ = s.size();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let binding = buffer.as_entire_slice().to_buffer_binding();
    ///     let _ = ops.unmap(buffer);
    ///     let _ = binding.is_ok();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let view = ops.mapped_range(buffer, 0, 4);
    ///     let _ = ops.unmap(buffer);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0499
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let view = ops.mapped_range_mut(buffer, 0, 4);
    ///     let _ = ops.unmap(buffer);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 使い終えた後は呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let size = buffer.as_entire_slice().size();
    ///     let binding_ok = buffer.as_entire_slice().to_buffer_binding().is_ok();
    ///     drop(ops.mapped_range(buffer, 0, 4));
    ///     drop(ops.mapped_range_mut(buffer, 0, 4));
    ///     let _ = ops.unmap(buffer);
    ///     let _ = (size, binding_ok);
    /// }
    /// ```
    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError>;

    /// `buffer` の対応付けた範囲のうち `offset` から `len` バイトの、読み取り用のビューを返す。
    /// 対応付けを持たない実装は `Unsupported` を返す。
    ///
    /// `offset` はバッファの先頭から数える。対応付けていない・書き込みの向きで対応付けた・対応付けた範囲の外・
    /// `validate_map_alignment` の整列に合わない、のどれかなら `InvalidArgument`。
    ///
    /// ビューは、この口の持ち主とハンドルの両方を借りる。ビューが生きている間に device を手放すコードと、
    /// ハンドルを `free` に渡すコードは、コンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::memory::BufferHandle;
    ///
    /// fn f(device: Box<dyn Device>, buffer: &BufferHandle) {
    ///     let view = device.memory().mapped_range(buffer, 0, 4);
    ///     device.destroy();
    ///     drop(view);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let view = ops.mapped_range(&buffer, 0, 4);
    ///     ops.free(buffer);
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 読み取り用のビューは同時に複数持てる。落とした後は手放せる。
    ///
    /// ```
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::memory::BufferHandle;
    ///
    /// fn f(device: Box<dyn Device>, buffer: BufferHandle) {
    ///     let a = device.memory().mapped_range(&buffer, 0, 4);
    ///     let b = device.memory().mapped_range(&buffer, 0, 4);
    ///     drop((a, b));
    ///     device.memory().free(buffer);
    ///     device.destroy();
    /// }
    /// ```
    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError>;

    /// `buffer` の対応付けた範囲のうち `offset` から `len` バイトの、書き込み用のビューを返す。
    /// 対応付けを持たない実装は `Unsupported` を返す。
    ///
    /// `offset` の数え方と拒む条件は `mapped_range` と同じで、求める向きだけが書き込みになる。
    /// 同じバッファの書き込み用のビューが戻っていなければ、写したハンドルから呼んでも `InvalidArgument`。
    ///
    /// ハンドルを排他で借りるので、範囲・束縛の値・ほかのビューが生きている間に呼ぶコードはコンパイルが通らない。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let s = buffer.as_entire_slice();
    ///     let view = ops.mapped_range_mut(buffer, 0, 4);
    ///     let _ = (s.size(), view.is_ok());
    /// }
    /// ```
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let binding = buffer.as_entire_slice().to_buffer_binding();
    ///     let view = ops.mapped_range_mut(buffer, 0, 4);
    ///     let _ = (binding.is_ok(), view.is_ok());
    /// }
    /// ```
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let read = ops.mapped_range(buffer, 0, 4);
    ///     let write = ops.mapped_range_mut(buffer, 0, 4);
    ///     drop((read, write));
    /// }
    /// ```
    ///
    /// ```compile_fail,E0499
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let a = ops.mapped_range_mut(buffer, 0, 4);
    ///     let b = ops.mapped_range_mut(buffer, 0, 4);
    ///     drop((a, b));
    /// }
    /// ```
    ///
    /// この口の持ち主も借りるので、ビューが生きている間に device を手放すコードもコンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::device::Device;
    /// use fandhe_silicon_core::memory::BufferHandle;
    ///
    /// fn f(device: Box<dyn Device>, buffer: &mut BufferHandle) {
    ///     let view = device.memory().mapped_range_mut(buffer, 0, 4);
    ///     device.destroy();
    ///     drop(view);
    /// }
    /// ```
    ///
    /// 使い終えた後は呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: &mut BufferHandle) {
    ///     let size = buffer.as_entire_slice().size();
    ///     drop(ops.mapped_range(buffer, 0, 4));
    ///     drop(ops.mapped_range_mut(buffer, 0, 4));
    ///     drop(ops.mapped_range_mut(buffer, 0, 4));
    ///     let _ = size;
    /// }
    /// ```
    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError>;

    /// ハンドルを値で受け取って解放する。呼んだ後に同じハンドルは使えない。
    fn free(&self, buffer: BufferHandle);

    /// ハンドルを値で受け取って破棄する。呼んだ後に同じハンドルは使えない（TASK-324）。
    ///
    /// `Result` を返さない。使用中（終わっていない投入が参照している）でも待たず、拒まない。
    /// 戻った時点でネイティブの資源の手放しが済んだとは限らず、使用中だったときは、
    /// そのバッファを使った投入が終わった後の回収で手放す。
    /// `free` と違い、再利用の一覧へ回さず、0 埋めもしない。
    /// [`allocate_transient`](Self::allocate_transient) の一時資源は別で、`free` と同じく、使った投入が終わった後に場所を 0 で埋め、
    /// 次の一時資源に使ってよい。
    ///
    /// 範囲・束縛の値が生きている間は、元のハンドルを渡すコードはコンパイルが通らない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let s = buffer.as_entire_slice();
    ///     ops.destroy(buffer);
    ///     let _ = s.size();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let binding = buffer.as_entire_slice().to_buffer_binding();
    ///     ops.destroy(buffer);
    ///     let _ = binding.is_ok();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let resource = buffer.as_entire_binding();
    ///     ops.destroy(buffer);
    ///     let _ = resource.is_ok();
    /// }
    /// ```
    ///
    /// 渡した後のハンドルは、もう一度渡すことも使うこともできない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     ops.destroy(buffer);
    ///     ops.free(buffer);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     ops.destroy(buffer);
    ///     let _ = ops.upload(&buffer, 0, &[0]);
    /// }
    /// ```
    ///
    /// 範囲・束縛の値を使い終えた後は渡せる。
    ///
    /// ```
    /// use fandhe_silicon_core::memory::{BufferHandle, MemoryOps};
    ///
    /// fn f(ops: &dyn MemoryOps, buffer: BufferHandle) {
    ///     let size = buffer.as_entire_slice().size();
    ///     let binding_ok = buffer.as_entire_binding().is_ok();
    ///     ops.destroy(buffer);
    ///     let _ = (size, binding_ok);
    /// }
    /// ```
    fn destroy(&self, buffer: BufferHandle);

    /// `src` の `src_offset` から `size` バイトを `dst` の `dst_offset` へ写す操作を `encoder` に記録する。記録は投入まで効かない。
    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError>;

    /// `buffer` の `offset` から `size` バイトを 0 で埋める操作を `encoder` に記録する。記録は投入まで効かない。
    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError>;

    /// 常駐の集合を作る。
    ///
    /// 提供しない背後実装は `Unsupported { op: "create_residency_set", backend }` を返す。
    fn create_residency_set(&self) -> Result<ResidencySetHandle, ContractError>;

    /// `set` に `buffer` を足す。
    ///
    /// 提供しない背後実装は `Unsupported { op: "residency_set_add", backend }` を返す。
    fn residency_set_add(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError>;

    /// `set` から `buffer` を外す。
    ///
    /// 提供しない背後実装は `Unsupported { op: "residency_set_remove", backend }` を返す。
    fn residency_set_remove(
        &self,
        set: &ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError>;

    /// `set` に足した・外した変更を確定する。
    ///
    /// 提供しない背後実装は `Unsupported { op: "residency_set_commit", backend }` を返す。
    fn residency_set_commit(&self, set: &ResidencySetHandle) -> Result<(), ContractError>;

    /// `set` を解放する。値で受けるので、解放した集合はもう渡せない。
    ///
    /// 提供しない背後実装は何もしない。
    fn release_residency_set(&self, set: ResidencySetHandle);

    /// `buffer` の常駐の優先度を設定する。
    ///
    /// 提供しない背後実装は `Unsupported { op: "set_residency_priority", backend }` を返す。
    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: ResidencyPriority,
    ) -> Result<(), ContractError>;

    /// 常駐の集合の中身の合計の上限をバイト数で設定する。`None` は上限なし。
    ///
    /// 提供しない背後実装は `None` にも `Unsupported { op: "set_residency_limit", backend }` を返す。
    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError>;

    /// 解放待ちの個数。観測できない背後実装は既定の `None` を返す（MEM-82 のポインタ）。
    ///
    /// 数えるのは、`free` と `destroy` が手放しを遅らせたバッファの合計で、回収の点で外れるまで数える。
    /// 投入が終わった後も外れるまでは数え、数えを読んでも外れない。
    /// Vulkan の背後実装は、`GraphicsOps::destroy_offscreen_target` が手放しを遅らせた描画先も足す。
    fn pending_release_count(&self) -> Option<u64> {
        None
    }

    /// 置き場を指定してバッファを確保する。
    ///
    /// 返すのは `allocate` と同じハンドルで、新しいバッファの全バイトは 0。置き場を指定しない `allocate` は変わらず、
    /// どの置き場になるかは約束しない。
    ///
    /// # Errors
    ///
    /// 大きさの拒否は `allocate` と同じ値。置き場と、write-combined の指定・用途の組の誤りは `InvalidArgument`
    /// （[`validate_placement`](super::validate_placement)）。`TileOnly` と、背後実装か device が扱わない指定は
    /// `Unsupported` で、ほかの置き場に替えて確保しない。指定を扱えるかを背後実装が判断できないとき（Metal の `Unified` で
    /// 統合メモリかを読めないとき）は `BackendFailure`。どの拒否も、何も変えない。
    ///
    /// 使用量の上限（`set_memory_limit`）を超えるときと、バッファを確保できないときは `AllocationFailed`。
    ///
    /// 予算の指定（`with_within_budget`）があるときは、使用量の上限の次に
    /// [`check_memory_budget`](super::check_memory_budget) の値で照らす。予算を超えれば `AllocationFailed`、
    /// 予算か使用量を読めなければ `BackendFailure` か `Unsupported`。どれも何も変えない。
    ///
    /// 置き場を指定した確保を扱わない背後実装は、どの指定にも `Unsupported` を返す。
    /// device を失った後は `DeviceLost` で、何も変えない。
    fn allocate_placed(&self, desc: &AllocationDescriptor) -> Result<BufferHandle, ContractError>;

    /// `allocate_placed` で確保したバッファへの CPU からの書き込みが write-combined か。
    ///
    /// # Errors
    ///
    /// 置き場が `CpuVisible`・`Unified` でないバッファと、置き場を指定せずに確保したバッファは `InvalidArgument`。
    /// `allocate_placed` を扱わない背後実装は `Unsupported`。device を失った後は `DeviceLost`。
    fn is_write_combined(&self, buffer: &BufferHandle) -> Result<bool, ContractError>;

    /// `Unified` の置き場のバッファの範囲を、`to` の側へ先に移すよう求める口。
    ///
    /// 扱う実装は、中身を変えない。扱わない実装は何も変えずに `Unsupported` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装と、移せない device は `Unsupported`。扱う実装では、
    /// `Unified` でないバッファ、範囲の外、解決の結果や読み戻しを待つバッファは `InvalidArgument`、移せる device かを
    /// 読めないときと下位の呼び出しが失敗したときは `BackendFailure`。
    fn prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError>;

    /// `Unified` の置き場のバッファの範囲の、使われ方を助言する口。
    ///
    /// 扱う実装は、中身を変えない。扱わない実装は何も変えずに `Unsupported` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。扱う実装では、`Unified` でないバッファと
    /// 範囲の外は `InvalidArgument`、下位の呼び出しが失敗したときは `BackendFailure`。
    fn advise_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        advice: MemoryAdvice,
    ) -> Result<(), ContractError>;

    /// `Unified` の置き場のバッファの範囲の内容が要らないことを知らせる口。
    ///
    /// この crate の試験用の device と、契約の crate の背後実装は、どれも何も変えずに `Unsupported` を返す。
    /// ただし、device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    fn discard_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError>;

    /// `discard_buffer` と `prefetch_buffer` を 1 つにまとめて求める口。
    ///
    /// この crate の試験用の device と、契約の crate の背後実装は、どれも何も変えずに `Unsupported` を返す。
    /// ただし、device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    fn discard_and_prefetch_buffer(
        &self,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
        to: MemoryLocation,
    ) -> Result<(), ContractError>;

    /// device のメモリの使用量・予算・上限の報告。
    ///
    /// 失敗しない。device を失った後も呼べる。読むだけで回収しない。
    /// 下位の API から取る値（heap の大きさ・予算・使用量）は、失った後と、値を読む手段をつないでいない
    /// 背後実装では `MemoryValue::QueryFailed`。`held()` の量は、どの背後実装でも値を返す。
    fn memory_report(&self) -> MemoryReport;

    /// `memory_report` の `held().peak_bytes()` を、いまの使用中と再利用の空きの和にする。失敗しない。
    fn reset_peak_memory(&self);

    /// 使用量の上限を設ける。`None` は上限なしで、device を作ったときの値。
    ///
    /// 上限があるとき、使用中と再利用の空きの和に増える量を足して上限を超える `allocate`・`allocate_placed` は、何も変えずに
    /// `AllocationFailed` を返す（[`check_memory_limit`](super::check_memory_limit)）。いまの量より小さい上限も受け、
    /// 持っているバッファは手放さない。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、上限を扱わない背後実装は `Unsupported`。どちらも上限を変えない。
    fn set_memory_limit(&self, limit: Option<u64>) -> Result<(), ContractError>;

    /// 再利用の空きを下位へ返し、返した大きさの和を返す。`memory_report` の `held().cached_bytes()` と同じ数え方。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、手放しを扱わない背後実装は `Unsupported`。
    /// 返せたことを確かめられなければ `BackendFailure`。先に返した分は戻らず、残りは再利用の空きのまま。
    fn release_cached_memory(&self) -> Result<u64, ContractError>;

    /// 溜めてあるメモリの出来事を取り出す。
    ///
    /// # Errors
    ///
    /// 下位の API から出来事を受けない device は `Unsupported`。
    fn take_memory_events(&self) -> Result<MemoryEvents, ContractError>;

    /// 明示のヒープを `desc` の指定で作るよう求める口。
    ///
    /// 契約の crate の Metal の背後実装は、ヒープを作る。大きさはヒープの全長で、使用量にはこの全長を数える。
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何も変えずに `Unsupported` を返す。
    /// device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    /// Metal の背後実装は、大きさが 0 か `max_buffer_bytes` 超えなら `InvalidArgument`、export の用途を含めば
    /// `Unsupported`、使用量の上限かリソースの作成の閾値を超えれば `AllocationFailed`。
    fn create_heap(&self, desc: &HeapDescriptor) -> Result<HeapHandle, ContractError>;

    /// `heap` の `offset` の位置に、`byte_len` バイトのバッファを `usage` の用途で置くよう求める口。
    ///
    /// 契約の crate の Metal の背後実装は、バッファを置く。返すバッファは全バイトが 0 で、`size()` は `byte_len`。
    /// ヒープの中で占める範囲は [`Self::buffer_requirements`] の大きさ。`free` か `destroy` で手放した場所は、
    /// 使った投入が終わって 0 で埋めた後に空きへ戻る。使用量は配置では増えない。
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何も変えずに `Unsupported` を返す。
    /// device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    /// Metal の背後実装は、別の device のヒープなら `DeviceMismatch`。この device に無いヒープ、長さが 0 か
    /// `max_buffer_bytes` 超え、ヒープの用途に無い用途、整列に合わない位置、ヒープからはみ出す位置、空きでない
    /// 範囲と重なる位置は `InvalidArgument`。どれも何も変えない。
    fn place_buffer(
        &self,
        heap: &HeapHandle,
        offset: u64,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError>;

    /// ヒープを手放す。ハンドルは値で受けて消費する。戻り値は無い。
    ///
    /// 契約の crate の Metal の背後実装では、置いたバッファはこの後も使え、ヒープはその場所が全部片づいた後に
    /// 手放して使用量から外す。別の device のヒープと、device を失った後は何もせず、ヒープは device を落とすときに
    /// 手放す。
    ///
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何もしない。
    fn release_heap(&self, heap: HeapHandle);

    /// `heap` に `alignment` の整列で置ける、続いた空きの最大の大きさを問う口。
    ///
    /// 契約の crate の Metal の背後実装は、値を返す。手放したがまだ空きに戻っていない場所は、空きに数えない。
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何も変えずに `Unsupported` を返す。
    /// device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    /// Metal の背後実装は、別の device のヒープなら `DeviceMismatch`、この device に無いヒープと、0 か 2 の冪で
    /// ない整列は `InvalidArgument`。
    fn heap_max_available(&self, heap: &HeapHandle, alignment: u64) -> Result<u64, ContractError>;

    /// `heap` の purgeable の状態を問う口。
    ///
    /// 契約の crate の Metal の背後実装は、状態を変えずに今の状態を返す。
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何も変えずに `Unsupported` を返す。
    /// device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    /// Metal の背後実装は、別の device のヒープなら `DeviceMismatch`、この device に無いヒープは
    /// `InvalidArgument`、Metal が 3 つの状態のどれでもない値を返せば `BackendFailure`。
    fn heap_purgeable_state(&self, heap: &HeapHandle) -> Result<PurgeableState, ContractError>;

    /// `byte_len` バイトで `usage` の用途のバッファに要る大きさと整列を問う口。
    ///
    /// 契約の crate の Metal の背後実装は、確保せず状態も変えずに、`byte_len` 以上の大きさと 2 の冪の整列を返す。
    /// 値は `usage` によらない。
    /// 契約の crate のほかの背後実装と、この crate の試験用の device は、何も変えずに `Unsupported` を返す。
    /// device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    /// Metal の背後実装は、長さが 0 か `max_buffer_bytes` 超えなら `InvalidArgument`。
    fn buffer_requirements(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferRequirements, ContractError>;

    /// `byte_len` バイトで `usage` の用途のバッファに、専用の確保が要るかを問う口。
    ///
    /// この crate の試験用の device と、契約の crate の背後実装は、どれも何も変えずに `Unsupported` を返す。
    /// ただし、device を失った後の契約の crate の背後実装は `DeviceLost` を返す。
    ///
    /// # Errors
    ///
    /// device を失った後は `DeviceLost`、扱わない背後実装は `Unsupported`。
    fn dedicated_requirement(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<DedicatedRequirement, ContractError>;
}
