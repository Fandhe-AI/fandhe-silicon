//! 性能の run の 1 セルを `run_g1_perf`・`run_g2_perf` で流す device の試験（TASK-1065 のポインタ）。
//!
//! device の要る専用の回でだけ `--ignored` で流す。既定の `cargo test` では流れない。
//! 枠の入口はテストのバイナリにつき 1 回なので、試験は 1 本だけにする。
//! セルが選ばれていないときは失敗する。許容差の外れは失敗にせず、枠が件数を結果に書く。

// `run_g2_perf` は `unsafe fn`。
#![allow(unsafe_code)]

use baseline_wgpu_gemm_arm::device::{ArmError, run_g1_perf};
use baseline_wgpu_gemm_arm::run_g2_perf;
use fandhe_silicon_core::parity::gemm_perf::{PerfBuild, run_perf_selected_from_env};
use fandhe_silicon_core::parity::gemm_population::GemmGateArm;

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn perf_external_cell() {
    let build = if cfg!(debug_assertions) {
        PerfBuild::Debug
    } else {
        PerfBuild::Release
    };
    let outcome = run_perf_selected_from_env(build, |cell, inputs, counts| match cell.arm() {
        GemmGateArm::G1 => run_g1_perf(cell, inputs, counts),
        GemmGateArm::G2 => {
            // SAFETY: この試験は ignore の属性付きで、専用の回の手順でだけ流す。起動側は、門の run の
            // sha256 とソースの sha256 を照らした後にだけこの試験を起動する。その手順が渡すソースは
            // `run_g2_perf` の `# Safety` の条件を満たすと確かめたものだけ。
            unsafe { run_g2_perf(cell, inputs, counts) }
        }
        _ => Err(ArmError::WrongArm),
    });
    if let Err(e) = outcome {
        panic!("perf cell failed: {e}");
    }
}
