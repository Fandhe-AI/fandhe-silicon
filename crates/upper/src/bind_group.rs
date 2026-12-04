//! 上の層の束縛の組（`lib.rs` から `pub use` される）。
//!
//! バッファと定数の束縛を契約の `Binding`・`ConstantBinding`（`fandhe-silicon-core`）の列に写して持つ。
//! 照らすのは `ComputePassReady::dispatch_workgroups` が呼ぶ契約の `dispatch_checked` で、ここでは何も照らさない。

use fandhe_silicon_core::execution::{Binding, ConstantBinding};

use crate::buffer::Buffer;

/// `BindGroup::new` に渡すバッファの束縛 1 件。バッファを借りる。
#[derive(Debug, Clone, Copy)]
pub struct BindGroupEntry<'a> {
    /// 束縛先のスロット番号。
    pub slot: u32,
    /// 束縛するバッファ。
    pub buffer: &'a Buffer,
    /// バッファの先頭からの byte オフセット。
    pub offset: u64,
}

/// `BindGroup::new` に渡す定数の束縛 1 件。bytes を借りる。
#[derive(Debug, Clone, Copy)]
pub struct BindGroupConst<'a> {
    /// 束縛先のスロット番号。
    pub slot: u32,
    /// 定数の bytes。
    pub bytes: &'a [u8],
}

/// バッファと定数の束縛の組。持つのは契約の `Binding`・`ConstantBinding` の写しだけ。
///
/// `fandhe_silicon_core::binding::BindGroup`（配置から作る束縛の組）とは別の型。
///
/// 束縛の組が生きている間は、束縛したバッファを取り出せない。
///
/// ```compile_fail,E0505
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer};
///
/// fn probe(buffer: Buffer) -> BufferHandle {
///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
///     let handle = buffer.into_handle();
///     drop(group);
///     handle
/// }
/// ```
///
/// 束縛の組を落とした後は取り出せる。
///
/// ```no_run
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer};
///
/// fn probe(buffer: Buffer) -> BufferHandle {
///     let group = BindGroup::new(&[BindGroupEntry { slot: 0, buffer: &buffer, offset: 0 }], &[]);
///     drop(group);
///     buffer.into_handle()
/// }
/// ```
#[derive(Debug)]
pub struct BindGroup<'a> {
    pub(crate) bindings: Vec<Binding<'a>>,
    pub(crate) consts: Vec<ConstantBinding<'a>>,
}

impl<'a> BindGroup<'a> {
    /// 渡された並びのまま写す。検査をせず、契約の操作は呼ばず、失敗しない。
    pub fn new(entries: &[BindGroupEntry<'a>], consts: &[BindGroupConst<'a>]) -> Self {
        Self {
            bindings: entries
                .iter()
                .map(|e| Binding::new(e.slot, e.buffer.handle(), e.offset))
                .collect(),
            consts: consts
                .iter()
                .map(|c| ConstantBinding::new(c.slot, c.bytes))
                .collect(),
        }
    }
}
