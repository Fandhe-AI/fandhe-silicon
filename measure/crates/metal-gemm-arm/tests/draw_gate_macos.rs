//! 描画の比較の Metal を直に呼ぶ腕を、device で 1 行描いて正解と照らす試験（TASK-855 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、device の要る専用の回でだけ `--ignored` で流す。
//! 照らし方は bin `draw-gate-metal` と同じで、検証の指定は同じ環境変数から決める。標準出力には何も書かない。
#![cfg(target_os = "macos")]

use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_FRAME_COUNT, DRAW_GATE_VALIDATION_ENVS, DrawGateRecord, DrawGateRow,
    DrawGateValidation,
};
use measure_metal_gemm_arm::draw_gate::MetalDrawArm;
use measure_metal_gemm_arm::run_draw_gate_row;

/// 流す行。描画の数が最小で、組の切り替えと動的な更新の両方がある。
const ROW: &str = "n1000_s1_d10";

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn every_arm_matches_the_reference_on_one_row() {
    let row = DrawGateRow::from_name(ROW).expect("row");
    let validation =
        DrawGateValidation::from_values(&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os))
            .expect("validation");
    for arm in MetalDrawArm::ALL {
        let name = arm.arm().name();
        let images = run_draw_gate_row(arm, row).expect(name);
        assert_eq!(images.len(), DRAW_GATE_FRAME_COUNT as usize, "{name}");
        for (frame, image) in (0..).zip(images) {
            let (_, comparison) =
                DrawGateRecord::new(arm.arm(), row, frame, validation, &image).expect(name);
            assert!(comparison.is_match(), "{name} frame {frame}");
        }
    }
}
