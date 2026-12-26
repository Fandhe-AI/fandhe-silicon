//! Metal の背後実装で、公開の `Device` の `compute()` 越しに `compile_diagnostics` を呼ぶ試験と、
//! 結果を名前に変える部品の試験（TASK-504 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compile_diagnostic::{
    CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use fandhe_silicon_core::fault::{HookFault, inject};

const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device uint* out [[buffer(0)]],\n\
        uint tid [[thread_position_in_grid]]) {\n\
        out[tid] = tid;\n\
    }\n";

const SYNTAX_ERROR: &str = "kernel void k( {";

const UNDECLARED: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device uint* out [[buffer(0)]],\n\
        uint tid [[thread_position_in_grid]]) {\n\
        out[tid] = undeclared_value;\n\
    }\n";

type Outcome = Result<Vec<CompileDiagnostic>, ContractError>;

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn lose(device: &dyn Device) {
    inject(
        device.fault_hooks(),
        HookFault::DeviceLost(DeviceLostReason::Unknown),
    )
    .expect("loss");
}

fn msl(source: &'static str) -> PipelineInput<'static> {
    PipelineInput::Msl {
        source,
        entry_point: "k",
    }
}

/// 空の WGSL。
fn wgsl(entry_point: &'static str) -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "",
        entry_point,
    }
}

fn diagnose(device: &dyn Device, input: PipelineInput<'_>, layout: &BindingLayout) -> Outcome {
    device
        .compute()
        .expect("compute ops")
        .compile_diagnostics(input, layout)
}

/// 正しい kernel のパイプラインを作り、そのハンドルの番号を返す。
fn pipeline_id(device: &dyn Device) -> u64 {
    device
        .compute()
        .expect("compute ops")
        .create_pipeline(msl(KERNEL), &BindingLayout::new(vec![0]))
        .expect("a valid kernel must be accepted")
        .__backend_id()
}

/// 結果の形を名前にする。
fn outcome_name(result: &Outcome) -> &'static str {
    match result {
        Ok(list) if list.is_empty() => "ok-empty",
        Ok(_) => "ok-nonempty",
        Err(ContractError::InvalidArgument(_)) => "invalid-argument",
        Err(ContractError::Unsupported { .. }) => "unsupported",
        Err(ContractError::ArtifactRejected { .. }) => "artifact-rejected",
        Err(ContractError::DeviceLost { .. }) => "device-lost",
        Err(_) => "other",
    }
}

/// 診断 1 件を 1 行にする。メッセージは最初の行の頭 80 文字。
fn diagnostic_line(index: usize, d: &CompileDiagnostic) -> String {
    let severity = match d.severity {
        DiagnosticSeverity::Error => "Error",
        DiagnosticSeverity::Warning => "Warning",
        DiagnosticSeverity::Info => "Info",
        _ => "Other",
    };
    let location = match d.location {
        Some(l) => format!("{}:{}:{}:{}", l.line, l.column, l.offset, l.length),
        None => "none".to_string(),
    };
    let message: String = d
        .message
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(80)
        .collect();
    format!("diagnostic={index} severity={severity} location={location} message={message}")
}

fn print_diagnostics(label: &str, list: &[CompileDiagnostic]) {
    println!("label={label} count={}", list.len());
    for (i, d) in list.iter().enumerate() {
        println!("{}", diagnostic_line(i, d));
    }
}

#[test]
fn outcome_name_maps_each_result_shape() {
    let one = vec![CompileDiagnostic::new(DiagnosticSeverity::Error, "x")];
    assert_eq!(outcome_name(&Ok(one)), "ok-nonempty");
    assert_eq!(outcome_name(&Ok(Vec::new())), "ok-empty");
    assert_eq!(
        outcome_name(&Err(ContractError::InvalidArgument("x".into()))),
        "invalid-argument"
    );
    assert_eq!(
        outcome_name(&Err(ContractError::Unsupported {
            op: "compile_diagnostics",
            backend: BackendKind::Metal,
        })),
        "unsupported"
    );
    assert_eq!(
        outcome_name(&Err(ContractError::ArtifactRejected {
            kind: "unsupported-input",
            reason: String::new(),
        })),
        "artifact-rejected"
    );
    assert_eq!(
        outcome_name(&Err(ContractError::DeviceLost { generation: 1 })),
        "device-lost"
    );
    assert_eq!(
        outcome_name(&Err(ContractError::UnsupportedExtensionDefault {
            op: "compile_diagnostics",
        })),
        "other"
    );
}

#[test]
fn diagnostic_line_handles_location_and_multibyte_messages() {
    let located = CompileDiagnostic::new(DiagnosticSeverity::Warning, "w")
        .with_location(DiagnosticLocation::new(2, 3, 14, 5));
    assert_eq!(
        diagnostic_line(0, &located),
        "diagnostic=0 severity=Warning location=2:3:14:5 message=w"
    );
    let long = "あ".repeat(200);
    let d = CompileDiagnostic::new(DiagnosticSeverity::Info, format!("{long}\nsecond"));
    let line = diagnostic_line(1, &d);
    assert!(line.ends_with(&format!("message={}", "あ".repeat(80))));
    assert!(line.contains("location=none"));
}

// ART-75
/// コンパイルできない MSL は `Ok` の空でない一覧になり、重大度 `Error` を含む。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn uncompilable_msl_returns_error_diagnostics() {
    let device = new_device();
    let layout = BindingLayout::new(vec![0]);
    for (label, source) in [("syntax", SYNTAX_ERROR), ("undeclared", UNDECLARED)] {
        let result = diagnose(device.as_ref(), msl(source), &layout);
        println!("case={label} outcome={}", outcome_name(&result));
        let list = result.expect("a compile failure is reported as a list");
        print_diagnostics(label, &list);
        assert!(!list.is_empty(), "{label}: list must not be empty");
        assert!(
            list.iter().any(|d| d.severity == DiagnosticSeverity::Error),
            "{label}: an Error must be present"
        );
        assert!(
            list.iter().all(|d| !d.message.is_empty()),
            "{label}: messages must not be empty"
        );
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn valid_msl_returns_an_empty_list() {
    let device = new_device();
    let result = diagnose(device.as_ref(), msl(KERNEL), &BindingLayout::new(vec![0]));
    println!("case=valid outcome={}", outcome_name(&result));
    assert_eq!(result.expect("valid MSL"), Vec::new());
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn entry_point_with_nul_is_invalid_argument() {
    let device = new_device();
    let input = PipelineInput::Msl {
        source: KERNEL,
        entry_point: "k\0x",
    };
    let result = diagnose(device.as_ref(), input, &BindingLayout::new(vec![0]));
    println!("case=nul outcome={}", outcome_name(&result));
    assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
}

/// 空の WGSL は、検証の拒否として `Error` 1 件の一覧になる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn empty_wgsl_returns_one_error() {
    let device = new_device();
    let result = diagnose(device.as_ref(), wgsl("k"), &BindingLayout::new(vec![0]));
    println!("case=wgsl outcome={}", outcome_name(&result));
    let list = result.expect("a validation failure is reported as a list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].severity, DiagnosticSeverity::Error);
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unsupported_inputs_are_rejected_without_a_list() {
    let device = new_device();
    let layout = BindingLayout::new(vec![0]);
    let spirv = diagnose(
        device.as_ref(),
        PipelineInput::SpirV {
            words: &[],
            entry_point: "k",
        },
        &layout,
    );
    println!("case=spirv outcome={}", outcome_name(&spirv));
    assert!(matches!(
        spirv,
        Err(ContractError::ArtifactRejected {
            kind: "unsupported-input",
            ..
        })
    ));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn duplicate_slots_are_invalid_argument() {
    let device = new_device();
    let result = diagnose(
        device.as_ref(),
        msl(KERNEL),
        &BindingLayout::new(vec![0, 0]),
    );
    println!("case=duplicate-slot outcome={}", outcome_name(&result));
    assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn lost_device_returns_device_lost() {
    let device = new_device();
    lose(device.as_ref());
    let layout = BindingLayout::new(vec![0]);
    for (label, input) in [
        ("valid", msl(KERNEL)),
        ("broken", msl(SYNTAX_ERROR)),
        ("wgsl", wgsl("k\0")),
    ] {
        let result = diagnose(device.as_ref(), input, &layout);
        println!("case=lost-{label} outcome={}", outcome_name(&result));
        match result {
            Err(ContractError::DeviceLost { generation }) => {
                assert_eq!(generation, device.generation(), "{label}: generation");
            }
            other => panic!("{label}: unexpected {other:?}"),
        }
    }
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn diagnostics_leave_no_handle_behind() {
    let baseline = pipeline_id(new_device().as_ref());
    let device = new_device();
    let layout = BindingLayout::new(vec![0]);
    for source in [SYNTAX_ERROR, KERNEL] {
        let result = diagnose(device.as_ref(), msl(source), &layout);
        println!("case=no-handle outcome={}", outcome_name(&result));
        assert!(result.is_ok());
    }
    assert_eq!(pipeline_id(device.as_ref()), baseline);
}
