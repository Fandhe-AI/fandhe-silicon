//! `cuda-code` の入口。引数を `measure_cuda_code::run` に渡して終了コードを返す。
//! 失敗したときは `ToolError` の表示を 1 行だけ標準エラーへ書く。

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match measure_cuda_code::run(&args, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}
