//! 検証を通した入口点から、変換へ渡す材料（TASK-1629）。所有する値だけを持つ。

use super::check::CheckedModule;
use super::override_expressions::OverrideEvaluation;

/// 検証を通した入口点 1 つ分の材料。段には依らない。
#[derive(Clone)]
pub(super) struct EntryProgram {
    /// 検査を通したモジュール。
    pub(super) module: CheckedModule,
    /// `override` を代入して評価した結果。描画の段では `workgroup_size` は `[1, 1, 1]` で、意味を持たない。
    pub(super) evaluation: OverrideEvaluation,
    /// 入口点の宣言の添字。
    pub(super) entry: u32,
    /// 届く関数の宣言の添字（昇順。入口点を含む）。
    pub(super) functions: Vec<u32>,
    /// 届く `var` の宣言の添字（昇順）。
    pub(super) variables: Vec<u32>,
}
