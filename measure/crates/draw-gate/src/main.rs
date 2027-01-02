//! `draw-gate` の入口。引数を `measure_draw_gate::run` に渡して終了コードを返す。
//! 終了コードは、全部の組が合格で 0、不合格の組があれば 1、判定できなければ 2。

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match measure_draw_gate::run(&args, &mut std::io::stdout().lock()) {
        Ok(verdict) if verdict.all_passed() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
