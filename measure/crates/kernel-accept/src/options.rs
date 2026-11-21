//! bin `accept-kernel-with-options` が組むパイプラインの入力（TASK-486 のポインタ）。
//!
//! 一覧の行の種類ごとに、数学モードと関数の精度を付けた入力を組む純粋な部品で、どの OS でも試験する。
//! `msl` の行は `MslWithOptions`（数学モード `Safe`）、`specialized` の行は `MslSpecializedWithOptions`
//! （数学モード `Safe`・関数の精度 `Precise`）にする。一覧の読み取り・ソースの照合・device の手順は
//! `accept` の部品をそのまま使う。

use fandhe_silicon_core::execution::{
    FunctionConstant, MslFloatFunctions, MslMathMode, PipelineInput,
};

use crate::manifest::{ManifestEntry, Mode};

/// 行の種類に合う、オプション付きのパイプラインの入力を組む。`constants` は `specialized` の行だけが使う。
pub fn pipeline_input_with_options<'a>(
    row: &'a ManifestEntry,
    source: &'a str,
    constants: &'a [FunctionConstant],
) -> PipelineInput<'a> {
    match row.mode() {
        Mode::Msl => PipelineInput::MslWithOptions {
            source,
            entry_point: row.entry(),
            math_mode: MslMathMode::Safe,
        },
        Mode::Specialized => PipelineInput::MslSpecializedWithOptions {
            source,
            entry_point: row.entry(),
            function_constants: constants,
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        },
    }
}
