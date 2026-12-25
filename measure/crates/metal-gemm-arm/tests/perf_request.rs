//! 性能の run の入口が使う G5 の形の検査と、門の入口の検証レイヤーの必須の試験（TASK-1065 のポインタ）。
//!
//! どの OS でも流れ、device には触れない。環境変数は書き換えず、検証レイヤーに依る試験は
//! 検証レイヤーの環境変数を外した子プロセスで流す。

use std::process::{Command, Stdio};

use fandhe_silicon_core::parity::gemm_gate::{DEBUG_LAYER_ENV, GateInputs, SHADER_VALIDATION_ENV};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype, generate_f32};
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, GemmGateCell, gate_cells};
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::external::{check_g5_request, check_g5_shape};

const CHILD_MARK: &str = "METAL_GEMM_ARM_PERF_REQUEST_CHILD";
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

/// 検証レイヤーの環境変数を外した子プロセスで、`test` を流す。
fn spawn_child(test: &str) -> bool {
    Command::new(std::env::current_exe().expect("exe"))
        .args(["--exact", test])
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
fn g5_shape_check_does_not_need_the_validation_layer() {
    if std::env::var_os(CHILD_MARK).is_some() {
        let result = check_g5_shape(cell(GemmGateArm::G5, ROW), &binary16_inputs(ROW));
        assert_eq!(result, Ok(()));
        return;
    }
    assert!(spawn_child(
        "g5_shape_check_does_not_need_the_validation_layer"
    ));
}

#[test]
fn g5_gate_check_still_needs_it() {
    if std::env::var_os(CHILD_MARK).is_some() {
        let result = check_g5_request(cell(GemmGateArm::G5, ROW), &binary16_inputs(ROW));
        assert_eq!(result, Err(ArmError::ValidationLayerRequired));
        return;
    }
    assert!(spawn_child("g5_gate_check_still_needs_it"));
}

#[test]
fn g5_shape_check_rejects_other_cells() {
    let other_arm = check_g5_shape(cell(GemmGateArm::G7, ROW), &binary16_inputs(ROW));
    assert_eq!(other_arm, Err(ArmError::UnsupportedCell));
    let f32s = GateInputs::F32(generate_f32(ROW).expect("inputs"));
    let other_dtype = check_g5_shape(cell(GemmGateArm::G5, ROW), &f32s);
    assert_eq!(other_dtype, Err(ArmError::DtypeMismatch));
    let other_row = check_g5_shape(
        cell(GemmGateArm::G5, GemmGateRow::Sq512),
        &binary16_inputs(ROW),
    );
    assert_eq!(other_row, Err(ArmError::LengthMismatch));
}
