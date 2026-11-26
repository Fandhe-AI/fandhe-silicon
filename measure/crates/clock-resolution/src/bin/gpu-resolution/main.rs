//! `gpu-resolution` の入口（TASK-2950・Issue #8400 のポインタ）。
//!
//! GPU の時計の分解能を測って run ごとの記録を書く処理は、この bin の中の module（`gpu`・`process`）だけに置き、
//! lib の公開面には出さない。標準出力と標準エラーを [`gpu::run_main`] に渡し、返った終了コードで終える。
//! 引数の解析・測定・probe・記録の書き出し・結果の 1 行・失敗の 1 行と終了コード（引数の誤りは 2、ほかの失敗は 1）は
//! `run_main` が受け持つ（値を黙って採らない）。
//!
//! この処理は **1 回の実行で終わる CLI のプロセスの中だけ**で使う。同じプロセスにほかの子の回収処理は無い。
//! 失敗するとプロセスが終わるので、切り離した読み取りスレッドと開いたままの FD はそこで解放される
//! （`main` は失敗のあと、切り離したスレッドを待たずに終わる）。

// 非 macOS の構成では測定の経路が無く、試験だけが使う項目がある。
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

// `build.rs` と共有する純粋な関数。bin の本体は使わず、試験だけが呼ぶ。
#[cfg(test)]
mod build_inputs;
mod gpu;
// 試験と、Unix のファイルシステムに頼る部品（出力先の安全確認・記録の公開）は Unix だけ。Unix 以外では測定の経路が無く、
// `run_device` が非対応を返す。
#[cfg(all(test, unix))]
mod gpu_tests;
#[cfg(unix)]
mod outdir;
mod process;
#[cfg(all(test, unix))]
mod process_tests;
#[cfg(unix)]
mod publish;
#[cfg(all(test, unix))]
mod test_dir;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr().lock();
    ExitCode::from(gpu::run_main(
        std::env::args_os().skip(1),
        &mut stdout,
        &mut stderr,
    ))
}
