//! GL（GLES）の背後実装のモジュール（TASK-2583 のポインタ）。公開の項目を持たず、束ねた instance は `part` で部品を受け取る。
//!
//! 子は OS の target で切り替わる。Windows では `wgl`、それ以外では `egl` をコンパイルし（試験のビルドは、どの target でも `wgl` もコンパイルする）、`adapter`・`bind_group`・`binding`・`buffer`・`clear`・`context`・`debug`・`device`・`encoder`・`fence`・`format`・`gl`・`info`・`map_views`・`mapping`・`message_store`・`pipeline_input`・`query`・`sampler`・`texture`・`transition`・`version` は両方で使う。

#[cfg(not(target_os = "windows"))]
mod egl;

#[cfg(any(target_os = "windows", test))]
mod wgl;

mod adapter;
mod bind_group;
mod binding;
mod buffer;
mod clear;
mod context;
mod debug;
mod device;
mod encoder;
mod fence;
mod format;
mod gl;
mod info;
mod map_views;
mod mapping;
mod message_store;
mod pipeline_input;
mod query;
mod sampler;
mod texture;
mod transition;
mod version;

use std::sync::Arc;

use fandhe_silicon_core::instance::InstanceDescriptor;

use crate::instance::part::BackendPart;

/// 束ねた instance が GL の部品を作る口（`PartCtor` の形）。Windows では WGL、それ以外では EGL の部品を作る。
///
/// 端末のライブラリを開いて初期化する。呼んだスレッドの current の context を置き換えて、戻さない。
/// 失敗は理由の文だけを返し、束ねた instance が GL を外して理由を残す。
pub(crate) fn part(descriptor: &InstanceDescriptor) -> Result<Arc<dyn BackendPart>, String> {
    #[cfg(target_os = "windows")]
    let create = wgl::part;
    #[cfg(not(target_os = "windows"))]
    let create = egl::part;
    create(descriptor)
}

#[cfg(test)]
mod checks;

#[cfg(test)]
mod simulation;

#[cfg(test)]
mod values;
