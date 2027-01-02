//! 描画の比較の全部の行を Metal を直に呼ぶ腕で描き、1 フレーム 1 行の記録を標準出力に出す bin
//! （TASK-855 のポインタ）。
//!
//! 使い方: `draw-gate-metal <D-plain|D-ind|D-icb>`。終了コードは、全部が正解と一致すれば 0、行を全部出して
//! 不一致があれば 1、使い方・検証の指定・実行の失敗と macOS の外は 2。出力は記録の行と固定の英語の文だけ。

use std::io::Write;
use std::process::ExitCode;

use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_VALIDATION_ENVS, DrawGateValidation,
};
use measure_metal_gemm_arm::draw_gate::MetalDrawArm;

const USAGE: &str = "usage: draw-gate-metal <D-plain|D-ind|D-icb>";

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
        (Some(name), None) => name.to_str().and_then(MetalDrawArm::from_name),
        _ => None,
    }
    .ok_or_else(|| USAGE.to_owned())?;
    let validation =
        DrawGateValidation::from_values(&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os))
            .map_err(|e| format!("error: {e}"))?;
    report(arm, validation)
}

/// 全部の行を描き終えてから、記録の行をまとめて標準出力に出す。途中の失敗では 1 行も出さない。
#[cfg(target_os = "macos")]
fn report(arm: MetalDrawArm, validation: DrawGateValidation) -> Result<bool, String> {
    use fandhe_silicon_core::parity::draw_gate_inputs::{DrawGateRecord, DrawGateRow};
    use measure_metal_gemm_arm::run_draw_gate_row;

    let mut records = Vec::new();
    let mut matched = true;
    for row in DrawGateRow::ALL {
        let images = run_draw_gate_row(arm, row).map_err(|e| format!("error: {e}"))?;
        // 画像は行ごとに記録にして、次の行まで持たない。
        for (frame, image) in (0..).zip(images) {
            let (record, comparison) =
                DrawGateRecord::new(arm.arm(), row, frame, validation, &image)
                    .map_err(|e| format!("error: {e}"))?;
            matched &= comparison.is_match();
            records.push(record);
        }
    }
    let failed = || "error: failed to write the report".to_owned();
    let mut out = std::io::stdout().lock();
    for record in &records {
        writeln!(out, "{record}").map_err(|_| failed())?;
    }
    out.flush().map_err(|_| failed())?;
    Ok(matched)
}

/// Metal の無い環境では、引数と検証の指定を確かめた後に断る。
#[cfg(not(target_os = "macos"))]
fn report(_arm: MetalDrawArm, _validation: DrawGateValidation) -> Result<bool, String> {
    Err("error: this command runs only on macOS".to_owned())
}
