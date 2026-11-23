//! 要素数 1 の加算の投入（`run_single_element_add_gpu_times`）を device で 1 回流す試験（TASK-2950 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、専用の実機の回でだけ `--ignored` で流す。
//! 動作の確認だけで、時刻の値は出力しない。標準出力には何も書かない。
#![cfg(target_os = "macos")]

use std::path::Path;

use measure_metal_gemm_arm::source::{ELEMENTWISE_SOURCE_SHA256, load_source_against};
use measure_metal_gemm_arm::{ArmError, run_single_element_add_gpu_times};

/// 照合済みのカーネルのソースのパスを渡す環境変数の名前。
const SOURCE_ENV: &str = "FANDHE_SILICON_ELEMENTWISE_SOURCE";

/// 試験の warmup の回数。
const WARMUP: usize = 3;

/// 試験の計測の回数。
const MEASURED: usize = 5;

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn single_element_add_returns_one_time_per_launch() {
    // device を作る前に済む拒否。ソースが固定の sha256 に合わないと `SourceMismatch`、計測の回数が 0 だと `LengthMismatch`。
    assert_eq!(
        run_single_element_add_gpu_times("kernel void k() {}\n", WARMUP, MEASURED).err(),
        Some(ArmError::SourceMismatch)
    );
    assert_eq!(
        run_single_element_add_gpu_times("", WARMUP, 0).err(),
        Some(ArmError::LengthMismatch)
    );

    let path = std::env::var_os(SOURCE_ENV).filter(|v| !v.is_empty());
    let Some(path) = path else {
        panic!("kernel source path env is not set");
    };
    let source = match load_source_against(Path::new(&path), &ELEMENTWISE_SOURCE_SHA256) {
        Ok(s) => s,
        Err(e) => panic!("kernel source rejected: {e}"),
    };
    let times = match run_single_element_add_gpu_times(&source, WARMUP, MEASURED) {
        Ok(t) => t,
        Err(e) => panic!("single element add failed: {e}"),
    };
    assert_eq!(times.warmup.len(), WARMUP);
    assert_eq!(times.measured.len(), MEASURED);
    assert!(times.max_total_threads_per_threadgroup >= 1);
}
