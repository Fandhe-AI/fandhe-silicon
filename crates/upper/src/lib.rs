//! fandhe-silicon の上 crate（wgpu 風の層）。
//!
//! 上位ライブラリ（fandhe-ai・vector-db・fandhe-3d）が使う入口。`fandhe-silicon-core` の
//! 契約の型と操作の上に組み立て、チップ固有の型は公開面へ出さない（`UpperExec` は
//! `fandhe-silicon-exec` の `Exec` を持つ）。`unsafe` は使わない（spec BUILD-56）。
//!
//! 公開の型: `UpperDevice`・`Queue`（device と投入の窓口。device の破棄は `UpperDevice::destroy`）、`UpperAdapter`（adapter の能力・上限・情報の問合せ）、`CommandEncoder`・`CommandBuffer`（記録先と投入前の値。バッファのコピーとクリアは `CommandEncoder::copy_buffer_to_buffer`・`CommandEncoder::clear_buffer`）、
//! `QuerySet`（問合せの組の包み。解決の記録は `CommandEncoder::resolve_query_set`、タイムスタンプの書き込みの記録は `CommandEncoder` と compute のパスの 3 つの型の `write_timestamp`）、
//! `SubmitId`（投入の印）、`ComputePass`・`ComputePassWithPipeline`・`ComputePassReady`（compute のパスの 3 つの段）、
//! `ComputePipeline`（compute のパイプライン）、`BindGroup`・`BindGroupEntry`・`BindGroupConst`（束縛の組と、作るときに渡す束縛）、
//! `Buffer`（バッファの包み。作るのは `UpperDevice::create_buffer`、読み戻しは `Buffer::read_async`・`Buffer::read_blocking`（feature `native-blocking-wait`）、書き込みは `Queue::write_buffer`・`Queue::write_buffer_with`、対応付けと解除は `Buffer::map_write_async`・`Buffer::unmap`、書き込み用のビューは `Buffer::mapped_range_mut`、破棄は `Buffer::destroy`）、`UpperExec`（下-2 の窓口）、`UpperInstance`（instance の窓口。feature `sync-request`）。
//! `Queue` は投入の印ごとの完了状態の問合せ（`poll`・`poll_ex`）と完了通知の登録（`on_submitted_work_done`）も持つ。
//! 値の切り上げ（`align_to`・`AlignTo`）と、形式の型（`StorageFormat`・`TextureFormat`）と、SPIR-V の語の列を作る操作
//! （`SpirvModule`・`spirv_words_from_bytes`・`spirv_words_const!`）の再公開は `util` モジュール。
//!
//! `UpperInstance` は feature `sync-request` を有効にしないビルドには無い。
//!
#![cfg_attr(not(feature = "sync-request"), doc = "```compile_fail,E0432")]
#![cfg_attr(feature = "sync-request", doc = "```")]
#![doc = "use fandhe_silicon_upper::UpperInstance;"]
#![doc = "```"]
#![forbid(unsafe_code)]

mod adapter;
mod bind_group;
mod buffer;
mod device;
mod encoder;
#[cfg(feature = "sync-request")]
mod instance;
mod pass;
mod pipeline;
mod query_set;

pub use adapter::UpperAdapter;
pub use bind_group::{BindGroup, BindGroupConst, BindGroupEntry};
pub use buffer::Buffer;
pub use device::{Queue, UpperDevice};
pub use encoder::{CommandBuffer, CommandEncoder, SubmitId};
#[cfg(feature = "sync-request")]
pub use instance::UpperInstance;
pub use pass::{ComputePass, ComputePassReady, ComputePassWithPipeline};
pub use pipeline::ComputePipeline;
pub use query_set::QuerySet;

mod exec_ops;

pub use exec_ops::UpperExec;

pub mod util;
