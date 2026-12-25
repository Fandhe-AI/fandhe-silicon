//! 繰り返しの入口が device に届く前に `Err` を返す入力と、門の入口の検証レイヤーの必須の試験（TASK-1065 のポインタ）。
//!
//! どの試験も device を作る前に返る入力だけを渡す。環境変数は書き換えず、
//! 形の正しい入力は、カーネルの環境変数を外した子プロセスで流す。

use std::process::{Command, Stdio};

use baseline_wgpu_gemm_arm::device::{ArmError, check_g2_request, run_g1, run_g1_perf};
use baseline_wgpu_gemm_arm::external::{ExternalWgslError, KERNEL_SHA256_ENV, KERNEL_SOURCE_ENV};
use fandhe_silicon_core::parity::gemm_gate::{DEBUG_LAYER_ENV, GateInputs, SHADER_VALIDATION_ENV};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype, generate_f32};
use fandhe_silicon_core::parity::gemm_perf::PerfCounts;
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell, gate_cells};

const CHILD_MARK: &str = "GEMM_ARM_PERF_REQUEST_CHILD";
const ROW: GemmGateRow = GemmGateRow::Odd37x41x53;

fn cell(arm: GemmGateArm, row: GemmGateRow) -> GemmGateCell {
    gate_cells()
        .into_iter()
        .find(|c| c.arm() == arm && c.row() == row && c.dtype() == GemmInputDtype::F16Acc)
        .expect("cell")
}

fn binary16_inputs(row: GemmGateRow) -> GateInputs {
    let inputs = generate_f32(row).expect("inputs");
    GateInputs::Binary16(inputs.to_binary16().expect("binary16"))
}

fn counts() -> PerfCounts {
    PerfCounts::new(1, 1, 1).expect("counts")
}

/// カーネルと検証レイヤーの環境変数を外した子プロセスで、`test` を流す。
fn spawn_child(test: &str) -> bool {
    Command::new(std::env::current_exe().expect("exe"))
        .args(["--exact", test])
        .env_remove(KERNEL_SOURCE_ENV)
        .env_remove(KERNEL_SHA256_ENV)
        .env_remove(DEBUG_LAYER_ENV)
        .env_remove(SHADER_VALIDATION_ENV)
        .env(CHILD_MARK, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn")
        .success()
}

#[test]
fn perf_entry_rejects_other_arms() {
    let result = run_g1_perf(cell(GemmGateArm::G2, ROW), &binary16_inputs(ROW), counts());
    assert!(matches!(result, Err(ArmError::WrongArm)));
}

#[test]
fn perf_entry_rejects_mismatched_inputs() {
    let c = cell(GemmGateArm::G1, GemmGateRow::Sq512);
    let f32s = GateInputs::F32(generate_f32(GemmGateRow::Sq512).expect("inputs"));
    assert!(matches!(
        run_g1_perf(c, &f32s, counts()),
        Err(ArmError::InputMismatch)
    ));
    assert!(matches!(
        run_g1_perf(c, &binary16_inputs(ROW), counts()),
        Err(ArmError::LengthMismatch)
    ));
}

#[test]
fn gate_entry_still_requires_the_validation_layer() {
    if std::env::var_os(CHILD_MARK).is_some() {
        let inputs = binary16_inputs(ROW);
        assert!(matches!(
            run_g1(cell(GemmGateArm::G1, ROW), &inputs),
            Err(ArmError::ValidationLayerRequired)
        ));
        assert!(matches!(
            check_g2_request(cell(GemmGateArm::G2, ROW), &inputs),
            Err(ArmError::ValidationLayerRequired)
        ));
        return;
    }
    assert!(spawn_child(
        "gate_entry_still_requires_the_validation_layer"
    ));
}

#[test]
fn missing_kernel_settings_fail_before_the_device() {
    if std::env::var_os(CHILD_MARK).is_some() {
        let result = run_g1_perf(cell(GemmGateArm::G1, ROW), &binary16_inputs(ROW), counts());
        assert!(matches!(
            result,
            Err(ArmError::Source(ExternalWgslError::Missing))
        ));
        return;
    }
    assert!(spawn_child(
        "missing_kernel_settings_fail_before_the_device"
    ));
}
