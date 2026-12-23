//! CUDA の背後実装で、公開の `Device` の `compute()` 越しに `compile_diagnostics` を呼ぶ試験と、
//! 結果を名前に変える部品の試験（TASK-541 のポインタ）。
//!
//! device に触る試験は `#[ignore]` を付け、`--ignored` を付けたときだけ走る。
//! 本体は別のスレッドで流し、上限の時間を過ぎたら失敗とする。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::compile_diagnostic::{
    CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity,
};
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, DeviceLostReason};
use fandhe_silicon_core::execution::{BindingLayout, CudaCOptions, PipelineInput};
use fandhe_silicon_core::fault::{HookFault, inject};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

const KERNEL: &str = "extern \"C\" __global__ void k(unsigned int* out) { out[0] = 1u; }";

const SYNTAX_ERROR: &str = "extern \"C\" __global__ void k( {";

const UNDECLARED: &str =
    "extern \"C\" __global__ void k(unsigned int* out) { out[0] = undeclared_value; }";

const MISSING_HEADER: &str =
    "#include <mma.h>\nextern \"C\" __global__ void k(unsigned int* out) { out[0] = 1u; }";

type Outcome = Result<Vec<CompileDiagnostic>, ContractError>;

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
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

fn cuda_c(source: &'static str) -> PipelineInput<'static> {
    PipelineInput::CudaC {
        source,
        entry_point: "k",
    }
}

fn diagnose(device: &dyn Device, input: PipelineInput<'_>, layout: &BindingLayout) -> Outcome {
    device
        .compute()
        .expect("compute ops")
        .compile_diagnostics(input, layout)
}

/// 正しいカーネルのパイプラインを作り、そのハンドルの番号を返す。
fn pipeline_id(device: &dyn Device) -> u64 {
    device
        .compute()
        .expect("compute ops")
        .create_pipeline(cuda_c(KERNEL), &BindingLayout::new(vec![0]))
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
            backend: BackendKind::Cuda,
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
/// コンパイルできない CUDA C は `Ok` の空でない一覧になり、重大度 `Error` を含む。
#[test]
#[ignore = "requires a CUDA device"]
fn uncompilable_cuda_c_returns_error_diagnostics() {
    within(|| {
        let device = new_device();
        let layout = BindingLayout::new(vec![0]);
        for (label, source) in [("syntax", SYNTAX_ERROR), ("undeclared", UNDECLARED)] {
            let result = diagnose(device.as_ref(), cuda_c(source), &layout);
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
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn missing_header_returns_error_diagnostics() {
    within(|| {
        let device = new_device();
        let result = diagnose(
            device.as_ref(),
            cuda_c(MISSING_HEADER),
            &BindingLayout::new(vec![0]),
        );
        println!("case=missing-header outcome={}", outcome_name(&result));
        let list = result.expect("a missing header is reported as a list");
        print_diagnostics("missing-header", &list);
        assert!(list.iter().any(|d| d.severity == DiagnosticSeverity::Error));
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn valid_cuda_c_returns_an_empty_list() {
    within(|| {
        let device = new_device();
        let result = diagnose(
            device.as_ref(),
            cuda_c(KERNEL),
            &BindingLayout::new(vec![0]),
        );
        println!("case=valid outcome={}", outcome_name(&result));
        assert_eq!(result.expect("valid CUDA C"), Vec::new());
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn header_with_include_path_returns_an_empty_list() {
    within(|| {
        let dir = std::env::var("FANDHE_CUDA_INCLUDE_DIR")
            .expect("FANDHE_CUDA_INCLUDE_DIR must name the directory that holds mma.h");
        let paths = [dir.as_str()];
        let device = new_device();
        let input = PipelineInput::CudaCWithOptions {
            source: MISSING_HEADER,
            entry_point: "k",
            options: CudaCOptions::new().with_include_paths(&paths),
        };
        let result = diagnose(device.as_ref(), input, &BindingLayout::new(vec![0]));
        println!("case=include-path outcome={}", outcome_name(&result));
        assert_eq!(result.expect("header found"), Vec::new());
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn nul_bytes_are_invalid_argument() {
    within(|| {
        let device = new_device();
        let layout = BindingLayout::new(vec![0]);
        let entry = PipelineInput::CudaC {
            source: KERNEL,
            entry_point: "k\0x",
        };
        let result = diagnose(device.as_ref(), entry, &layout);
        println!("case=nul-entry outcome={}", outcome_name(&result));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        let source = PipelineInput::CudaC {
            source: "extern \"C\" __global__ void k() {}\0",
            entry_point: "k",
        };
        let result = diagnose(device.as_ref(), source, &layout);
        println!("case=nul-source outcome={}", outcome_name(&result));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn empty_wgsl_returns_one_error() {
    within(|| {
        let device = new_device();
        let layout = BindingLayout::new(vec![0]);
        let wgsl = diagnose(
            device.as_ref(),
            PipelineInput::Wgsl {
                source: "",
                entry_point: "k",
            },
            &layout,
        );
        println!("case=wgsl outcome={}", outcome_name(&wgsl));
        let list = wgsl.expect("a validation failure is reported as a list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].severity, DiagnosticSeverity::Error);
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn unsupported_inputs_are_rejected_without_a_list() {
    within(|| {
        let device = new_device();
        let layout = BindingLayout::new(vec![0]);
        let ptx = diagnose(
            device.as_ref(),
            PipelineInput::Ptx {
                source: "",
                entry_point: "k",
            },
            &layout,
        );
        println!("case=ptx outcome={}", outcome_name(&ptx));
        assert!(matches!(
            ptx,
            Err(ContractError::Unsupported {
                op: "compile_diagnostics",
                backend: BackendKind::Cuda,
            })
        ));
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
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn duplicate_slots_are_invalid_argument() {
    within(|| {
        let device = new_device();
        let result = diagnose(
            device.as_ref(),
            cuda_c(KERNEL),
            &BindingLayout::new(vec![0, 0]),
        );
        println!("case=duplicate-slot outcome={}", outcome_name(&result));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn lost_device_returns_device_lost() {
    within(|| {
        let device = new_device();
        lose(device.as_ref());
        let layout = BindingLayout::new(vec![0]);
        for (label, source) in [("valid", KERNEL), ("broken", SYNTAX_ERROR)] {
            let result = diagnose(device.as_ref(), cuda_c(source), &layout);
            println!("case=lost-{label} outcome={}", outcome_name(&result));
            match result {
                Err(ContractError::DeviceLost { generation }) => {
                    assert_eq!(generation, device.generation(), "{label}: generation");
                }
                other => panic!("{label}: unexpected {other:?}"),
            }
        }
        // `Wgsl` の入口名の NUL より先に、ロストを返す。
        let input = PipelineInput::Wgsl {
            source: "",
            entry_point: "k\0x",
        };
        let result = diagnose(device.as_ref(), input, &layout);
        println!("case=lost-wgsl outcome={}", outcome_name(&result));
        match result {
            Err(ContractError::DeviceLost { generation }) => {
                assert_eq!(generation, device.generation(), "wgsl: generation");
            }
            other => panic!("wgsl: unexpected {other:?}"),
        }
    });
}

#[test]
#[ignore = "requires a CUDA device"]
fn diagnostics_leave_no_handle_behind() {
    within(|| {
        let baseline = pipeline_id(new_device().as_ref());
        let device = new_device();
        let layout = BindingLayout::new(vec![0]);
        for source in [SYNTAX_ERROR, KERNEL] {
            let result = diagnose(device.as_ref(), cuda_c(source), &layout);
            println!("case=no-handle outcome={}", outcome_name(&result));
            assert!(result.is_ok());
        }
        assert_eq!(pipeline_id(device.as_ref()), baseline);
    });
}
