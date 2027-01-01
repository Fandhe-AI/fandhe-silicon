//! 描画の参照の画像と、使った入力のバイト列を、引数のディレクトリへ書く bin（TASK-164 のポインタ）。
//!
//! 使い方: `scene-reference <既にあるディレクトリ> [--vulkan]`。背後実装は Metal で、
//! `--vulkan` は Metal の無い環境で経路が動くことを確かめるための指定。
//! 出力は固定の英語の文だけ（パス・アダプタの名前を出さない）。

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use baseline_wgpu_gemm_arm::scene::{SceneBackend, write_scene_reference};

const USAGE: &str = "usage: scene-reference <output-dir> [--vulkan]";

/// 引数（プログラム名を除く）を書き出す先と背後実装にする。形が違えば `None`。
fn parse_args(args: impl Iterator<Item = OsString>) -> Option<(PathBuf, SceneBackend)> {
    let mut dir = None;
    let mut backend = SceneBackend::Metal;
    for arg in args {
        if arg == "--vulkan" && backend == SceneBackend::Metal {
            backend = SceneBackend::Vulkan;
        } else if dir.is_none() && !arg.is_empty() && !arg.as_encoded_bytes().starts_with(b"-") {
            dir = Some(PathBuf::from(arg));
        } else {
            return None;
        }
    }
    dir.map(|d| (d, backend))
}

fn main() -> ExitCode {
    let Some((dir, backend)) = parse_args(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match write_scene_reference(&dir, backend) {
        Ok(()) => {
            println!("ok: wrote the scene reference files");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Option<(PathBuf, SceneBackend)> {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn accepts_a_directory_and_the_backend_flag() {
        let metal = Some((PathBuf::from("out"), SceneBackend::Metal));
        let vulkan = Some((PathBuf::from("out"), SceneBackend::Vulkan));
        assert_eq!(parse(&["out"]), metal);
        assert_eq!(parse(&["out", "--vulkan"]), vulkan);
        assert_eq!(parse(&["--vulkan", "out"]), vulkan);
    }

    #[test]
    fn rejects_other_shapes() {
        for args in [
            &[][..],
            &[""],
            &["--vulkan"],
            &["a", "b"],
            &["--help"],
            &["out", "--vulkan", "--vulkan"],
        ] {
            assert_eq!(parse(args), None, "{args:?}");
        }
    }
}
