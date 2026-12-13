//! G4・G8 の pipeline の作成を device で流す試験と、device に触れない試験（TASK-1012 のポインタ）。
//!
//! device の要る試験は専用の回でだけ `--ignored` で流す。既定の `cargo test` では流れない。
//! pipeline を作って捨てるだけで、投入はしない。
//! 標準出力には結果の行だけを出し、標準エラーには何も書かない。
//! `#[ignore]` なしの試験は safe な呼び出しだけを使う。

// `run_g4_pipeline`・`run_g8_pipeline` は `unsafe fn`。この許可は `#[ignore]` 付きの device の試験のため。
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::sync::Mutex;

use baseline_wgpu_gemm_arm::passthrough::{
    ConstantValue, FunctionConstants, PASSTHROUGH_CONSTANT_COUNT, PassthroughArm, PassthroughMsl,
    PipelineFailure, PipelineOutcome, PipelineReport,
};
use baseline_wgpu_gemm_arm::{run_g4_pipeline, run_g8_pipeline};
use fandhe_silicon_core::parity::gemm_gate::GateInputs;
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype, generate_f32};

/// 値は measure の `launch.rs` の odd の行の組と同じ。
const ODD_ROW_CONSTANTS: [(u32, ConstantValue); 18] = [
    (0, ConstantValue::UInt(8)),
    (1, ConstantValue::UInt(8)),
    (2, ConstantValue::UInt(8)),
    (3, ConstantValue::UInt(1)),
    (4, ConstantValue::UInt(1)),
    (5, ConstantValue::Bool(false)),
    (6, ConstantValue::UInt(0)),
    (7, ConstantValue::Bool(false)),
    (8, ConstantValue::Bool(false)),
    (9, ConstantValue::Bool(false)),
    (10, ConstantValue::Bool(false)),
    (11, ConstantValue::Bool(false)),
    (12, ConstantValue::Bool(false)),
    (13, ConstantValue::UInt(1)),
    (14, ConstantValue::UInt(0)),
    (15, ConstantValue::UInt(0)),
    (16, ConstantValue::Bool(false)),
    (17, ConstantValue::UInt(0)),
];

/// 同じ行の threads の組。
const WORKGROUP_SIZE: [u32; 3] = [32, 1, 1];

/// device の試験を直列にする。
static DEVICE_LOCK: Mutex<()> = Mutex::new(());

fn load_msl<F: Fn(&str) -> Option<OsString>>(lookup: F) -> PassthroughMsl {
    match PassthroughMsl::from_lookup(lookup) {
        Ok(msl) => msl,
        Err(e) => panic!("kernel source was not accepted: {e}"),
    }
}

fn constants() -> FunctionConstants {
    FunctionConstants::new(&ODD_ROW_CONSTANTS).expect("constants")
}

fn f32_inputs() -> GateInputs {
    GateInputs::F32(generate_f32(GemmGateRow::Odd37x41x53).expect("inputs"))
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn g4_passthrough_pipeline() {
    let _guard = DEVICE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let msl = load_msl(|n| std::env::var_os(n));
    let inputs = f32_inputs();
    let constants = constants();
    // SAFETY: この試験は `#[ignore]` 付きで、専用の device の回の手順でだけ流す。
    // その手順が環境変数で渡すソースは、固定の sha256 で照らした、入口が束縛を宣言どおりにだけ使うと確かめたカーネルだけ。
    // `PassthroughMsl` は sha256 と入口名の字句を照らしてから作られる。
    // 入口は device を作る前に腕・dtype・検証レイヤーを確かめ、pipeline を作って捨てるだけで投入しない。
    let result = unsafe {
        run_g4_pipeline(
            PassthroughArm::G4,
            GemmInputDtype::F32,
            &inputs,
            &msl,
            &constants,
            WORKGROUP_SIZE,
        )
    };
    let report = match result {
        Ok(report) => report,
        Err(e) => panic!("passthrough pipeline failed: {e}"),
    };
    assert_eq!(report.arm(), PassthroughArm::G4);
    println!("{report}");
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn g8_hal_pipeline() {
    let _guard = DEVICE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let msl = load_msl(|n| std::env::var_os(n));
    let inputs = f32_inputs();
    let constants = constants();
    // SAFETY: この試験は `#[ignore]` 付きで、専用の device の回の手順でだけ流す。
    // その手順が環境変数で渡すソースは、固定の sha256 で照らした、入口が束縛を宣言どおりにだけ使うと確かめたカーネルだけ。
    // `PassthroughMsl` は sha256 と入口名の字句を照らしてから作られる。
    // 入口は device を作る前に腕・dtype・検証レイヤーを確かめ、pipeline を作って捨てるだけで投入しない。
    let result = unsafe {
        run_g8_pipeline(
            PassthroughArm::G8,
            GemmInputDtype::F32,
            &inputs,
            &msl,
            &constants,
            WORKGROUP_SIZE,
        )
    };
    let report = match result {
        Ok(report) => report,
        Err(e) => panic!("passthrough pipeline failed: {e}"),
    };
    assert_eq!(report.arm(), PassthroughArm::G8);
    println!("{report}");
}

#[test]
fn odd_row_constants_cover_every_index() {
    let c = constants();
    assert_eq!(c.entries().len(), PASSTHROUGH_CONSTANT_COUNT);
    let pairs = c.override_pairs();
    for i in 0..PASSTHROUGH_CONSTANT_COUNT {
        let name = i.to_string();
        let hits: Vec<_> = pairs.iter().filter(|(n, _)| *n == name).collect();
        assert_eq!(hits.len(), 1, "index {i}");
    }
    for ((index, value), (_, v)) in ODD_ROW_CONSTANTS.iter().zip(pairs.iter()) {
        let expected = match value {
            ConstantValue::UInt(u) => f64::from(*u),
            ConstantValue::Bool(b) => f64::from(u8::from(*b)),
        };
        assert_eq!(*v, expected, "index {index}");
    }
}

#[test]
#[should_panic(expected = "kernel source was not accepted")]
fn missing_source_fails_before_device() {
    let _ = load_msl(|_| None);
}

#[test]
fn report_line_has_fixed_names_only() {
    let created = PipelineReport::new(PassthroughArm::G4, PipelineOutcome::Created).to_string();
    assert!(created.starts_with("arm=g4 pipeline=created "), "{created}");
    let failed = PipelineReport::new(
        PassthroughArm::G8,
        PipelineOutcome::NotCreated(PipelineFailure::Pipeline),
    )
    .to_string();
    assert!(
        failed.starts_with("arm=g8 pipeline=not-created(pipeline) "),
        "{failed}"
    );
    for line in [&created, &failed] {
        assert!(
            line.contains(
                "not-passed=function-constants,threadgroup-memory,math-mode,function-precision"
            ),
            "{line}"
        );
    }
}
