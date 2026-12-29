//! GL（GLES）の背後実装のモジュール（TASK-2583 のポインタ）。公開の項目を持たない。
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

#[cfg(test)]
mod checks;

#[cfg(test)]
mod simulation;

#[cfg(test)]
mod values;
