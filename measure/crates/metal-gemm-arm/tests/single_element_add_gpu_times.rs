//! 要素数 1 の加算の投入（`run_single_element_add_gpu_times`）の試験（TASK-2950 のポインタ）。
//!
//! 入力の拒否の試験は device を作る前に返るので `#[ignore]` を付けず、通常の試験として流す。
//! ソースを読む試験と device で投入する試験は `#[ignore]` を付け、専用の実機の回でだけ `--ignored` で流す。
//! 動作の確認だけで、時刻の値は出力しない。標準出力には何も書かない。
#![cfg(target_os = "macos")]

use std::path::Path;

use measure_metal_gemm_arm::source::{
    ELEMENTWISE_SOURCE_SHA256, load_source_against, verify_elementwise_source,
};
use measure_metal_gemm_arm::{ArmError, run_single_element_add_gpu_times};

/// 照合済みのカーネルのソースのパスを渡す環境変数の名前。
const SOURCE_ENV: &str = "FANDHE_SILICON_ELEMENTWISE_SOURCE";

/// 試験の (warmup, 計測) の回数の組。合計が偶数（8）と奇数（7）の両方を流し、
/// 最後の出力が残るバッファが 2 通りに分かれる経路を両方通す。
const COUNTS: [(usize, usize); 2] = [(3, 5), (3, 4)];

/// 拒否の試験に使う warmup の回数。
const WARMUP: usize = 3;

/// 拒否の試験に使う計測の回数。
const MEASURED: usize = 5;

/// 環境変数が指す、固定の sha256 に合うソースを読む。環境変数が無い・照合が通らないときは panic する。
fn load_pinned_source() -> String {
    let path = std::env::var_os(SOURCE_ENV).filter(|v| !v.is_empty());
    let Some(path) = path else {
        panic!("kernel source path env is not set");
    };
    match load_source_against(Path::new(&path), &ELEMENTWISE_SOURCE_SHA256) {
        Ok(s) => s,
        Err(e) => panic!("kernel source rejected: {e}"),
    }
}

#[test]
#[ignore = "reads the kernel source file named by the environment; run only in a dedicated device session"]
fn pinned_source_is_accepted_without_a_device() {
    let source = load_pinned_source();
    assert!(verify_elementwise_source(source.as_bytes()).is_ok());
}

/// device を作る前に返る拒否。ソースが固定の sha256 に合わないと `SourceMismatch`、計測の回数が 0 だと `LengthMismatch`。
#[test]
fn invalid_inputs_are_rejected_before_the_device() {
    assert_eq!(
        run_single_element_add_gpu_times("kernel void k() {}\n", WARMUP, MEASURED).err(),
        Some(ArmError::SourceMismatch)
    );
    assert_eq!(
        run_single_element_add_gpu_times("", WARMUP, 0).err(),
        Some(ArmError::LengthMismatch)
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn single_element_add_returns_one_time_per_launch() {
    let source = load_pinned_source();
    for (warmup, measured) in COUNTS {
        let times = match run_single_element_add_gpu_times(&source, warmup, measured) {
            Ok(t) => t,
            Err(e) => panic!("single element add failed: {e}"),
        };
        assert_eq!(times.warmup.len(), warmup);
        assert_eq!(times.measured.len(), measured);
        assert!(times.max_total_threads_per_threadgroup >= 1);
        // 開始と終了を取り違える退行を検出するため、全投入のうち少なくとも 1 回は GPU の時間が 0 より大きい。
        // 短い投入が 0 ns になりうるので、1 回ごとには求めない。値は出力しない。
        assert!(
            times
                .warmup
                .iter()
                .chain(times.measured.iter())
                .any(|t| t.gpu_ns > 0),
            "no launch reported a positive GPU time"
        );
    }
}
