//! 描画の比較の全部の行を wgpu の腕で描き、1 フレーム 1 行の記録を標準出力に出す bin（TASK-855 のポインタ）。
//!
//! 使い方: `draw-gate-wgpu <W1|W2|W3>`。終了コードは、全部が正解と一致すれば 0、行を全部出して
//! 不一致があれば 1、使い方・環境・実行の失敗は 2。出力は記録の行と固定の英語の文だけ。

use std::io::Write;
use std::process::ExitCode;

use baseline_wgpu_gemm_arm::draw_gate::{WgpuDrawArm, run_draw_gate};
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_VALIDATION_ENVS, DrawGateRow, DrawGateValidation,
};

const USAGE: &str = "usage: draw-gate-wgpu <W1|W2|W3>";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            // 標準エラーにも書けないときは、終了コードだけで知らせる。
            let _ = writeln!(std::io::stderr(), "{message}");
            ExitCode::from(2)
        }
    }
}

/// 戻りは全部が正解と一致したか。引数、検証の指定の順に確かめてから device に触れる。
fn run() -> Result<bool, String> {
    let mut args = std::env::args_os().skip(1);
    let arm = match (args.next(), args.next()) {
        (Some(name), None) => name.to_str().and_then(WgpuDrawArm::from_name),
        _ => None,
    }
    .ok_or_else(|| USAGE.to_owned())?;
    let validation =
        DrawGateValidation::from_values(&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os))
            .map_err(|e| format!("error: {e}"))?;
    let results =
        run_draw_gate(arm, validation, &DrawGateRow::ALL).map_err(|e| format!("error: {e}"))?;

    let mut out = std::io::stdout().lock();
    let mut matched = true;
    for (record, comparison) in &results {
        writeln!(out, "{record}").map_err(|_| "error: failed to write the report".to_owned())?;
        matched &= comparison.is_match();
    }
    out.flush()
        .map_err(|_| "error: failed to write the report".to_owned())?;
    Ok(matched)
}
