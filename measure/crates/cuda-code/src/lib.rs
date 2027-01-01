//! CUDA の機械語の記録（spec TASK-2972 のポインタ）を扱う道具。作り方のファイルを読み（[`recipe`]）、
//! 逆アセンブラの返す JSON を関数ごとの件数に畳み（[`listing`]）、件数だけを持つ記録にする（[`record`]）。
//!
//! 記録が持つのは件数・名前・版・ハッシュで、命令の要素から読むのは `opcode` だけ。失敗の表示は固定の字句。
//! 本 crate は device に触れない。手順は `docs/cuda-machine-code-record.md`。

pub mod error;
pub mod listing;
pub mod recipe;
pub mod record;
