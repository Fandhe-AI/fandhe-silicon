//! 上の層の問合せの組の包み（`lib.rs` から `pub use` される）。
//!
//! 契約の `QuerySetHandle`（`fandhe-silicon-core`）を値で持つ。作成と破棄は、引数の
//! `QuerySetOps` の操作を値のまま呼ぶ。解決の記録は `encoder.rs` の `CommandEncoder`、
//! タイムスタンプの書き込みの記録は `CommandEncoder` と `pass.rs` のパスの型が持つ。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};

/// 契約の `QuerySetHandle` を所有で包む値。
///
/// 複製できない。`Drop` を実装しないので、落としても契約の操作は呼ばれない。`destroy` で破棄する。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_upper::QuerySet;
///
/// fn probe(s: QuerySet) {
///     let _c = s.clone();
/// }
/// ```
///
/// 作成、タイムスタンプの書き込みと解決の記録、投入の順に使う。例は組を破棄せず、投入の印と一緒に呼び出し元へ返す。
///
/// ```no_run
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetOps, QueryType};
/// use fandhe_silicon_upper::{Buffer, Queue, QuerySet, SubmitId};
///
/// fn probe(
///     ops: &dyn QuerySetOps,
///     queue: &Queue<'_>,
///     dst: &Buffer,
/// ) -> Result<(QuerySet, SubmitId), ContractError> {
///     let set = QuerySet::create(ops, &QuerySetDescriptor::new(QueryType::Timestamp, 8))?;
///     let mut encoder = queue.create_command_encoder();
///     encoder.write_timestamp(ops, &set, 0)?;
///     encoder.resolve_query_set(ops, &set, 0, 1, dst, 0)?;
///     let id = queue.submit(encoder.finish())?;
///     Ok((set, id))
/// }
/// ```
#[derive(Debug)]
pub struct QuerySet {
    handle: QuerySetHandle,
}

impl QuerySet {
    /// 契約の `create_query_set` を 1 回呼び、結果を値のまま返す。
    ///
    /// # Errors
    ///
    /// 契約の操作が返した値。
    pub fn create(
        query_sets: &dyn QuerySetOps,
        desc: &QuerySetDescriptor<'_>,
    ) -> Result<Self, ContractError> {
        query_sets
            .create_query_set(desc)
            .map(|handle| Self { handle })
    }

    /// 作ったときの組の種類。
    pub fn ty(&self) -> QueryType {
        self.handle.ty()
    }

    /// 作ったときの問合せの個数。
    pub fn count(&self) -> u32 {
        self.handle.count()
    }

    /// 契約の `destroy` に、包んだ handle を値のまま渡す。別の device の組を渡すと何も起きない。
    ///
    /// 自身を消費するので 1 回だけ呼べる。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::query_set::QuerySetOps;
    /// use fandhe_silicon_upper::QuerySet;
    ///
    /// fn probe(ops: &dyn QuerySetOps, s: QuerySet) {
    ///     s.destroy(ops);
    ///     s.destroy(ops);
    /// }
    /// ```
    ///
    /// 破棄した後は、読み出しにも記録にも使えない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::query_set::QuerySetOps;
    /// use fandhe_silicon_upper::QuerySet;
    ///
    /// fn probe(ops: &dyn QuerySetOps, s: QuerySet) {
    ///     s.destroy(ops);
    ///     let _ = s.count();
    /// }
    /// ```
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::query_set::QuerySetOps;
    /// use fandhe_silicon_upper::{CommandEncoder, QuerySet};
    ///
    /// fn probe(ops: &dyn QuerySetOps, s: QuerySet, encoder: &mut CommandEncoder<'_>) {
    ///     s.destroy(ops);
    ///     let _ = encoder.write_timestamp(ops, &s, 0);
    /// }
    /// ```
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::query_set::QuerySetOps;
    /// use fandhe_silicon_upper::{Buffer, CommandEncoder, QuerySet};
    ///
    /// fn probe(ops: &dyn QuerySetOps, s: QuerySet, encoder: &mut CommandEncoder<'_>, dst: &Buffer) {
    ///     s.destroy(ops);
    ///     let _ = encoder.resolve_query_set(ops, &s, 0, 1, dst, 0);
    /// }
    /// ```
    pub fn destroy(self, query_sets: &dyn QuerySetOps) {
        query_sets.destroy(self.handle);
    }

    /// 包んだ handle を借りる。`CommandEncoder::resolve_query_set` と `encoder.rs` の `Recording::write_timestamp` から呼ぶ。
    pub(crate) fn handle(&self) -> &QuerySetHandle {
        &self.handle
    }
}
