//! `validation-cost` の入口。引数を `measure_validation_cost::run` に渡して終了コードを返す。
//! 失敗は標準エラーに英語 1 行を出す（値とパスは出さない）。

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match measure_validation_cost::run(&args, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}
