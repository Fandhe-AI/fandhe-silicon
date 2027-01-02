//! 入力の種類の型と受け付けの表の公開のパスからの試験（TASK-1706）。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CudaCOptions, MslFloatFunctions, MslMathMode, PipelineInput};
use fandhe_silicon_core::pipeline_input_kind::{
    __backend_check_pipeline_input, PipelineInputKind as K, PipelineInputKinds,
    accepted_pipeline_inputs,
};
use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 宣言の順の 12 種。
const ALL: [K; 12] = [
    K::Msl,
    K::SpirV,
    K::CudaC,
    K::Ptx,
    K::Dxil,
    K::Wgsl,
    K::MslSpecialized,
    K::MslWithOptions,
    K::MslSpecializedWithOptions,
    K::CudaCWithOptions,
    K::WgslWithOptions,
    K::Metallib,
];

/// 宣言の順の 12 入力。ソースと入口名は `src`・`entry` を使う。
fn inputs<'a>(src: &'a str, entry: &'a str) -> [PipelineInput<'a>; 12] {
    [
        PipelineInput::Msl {
            source: src,
            entry_point: entry,
        },
        PipelineInput::SpirV {
            words: &[],
            entry_point: entry,
        },
        PipelineInput::CudaC {
            source: src,
            entry_point: entry,
        },
        PipelineInput::Ptx {
            source: src,
            entry_point: entry,
        },
        PipelineInput::Dxil {
            bytes: &[],
            entry_point: entry,
        },
        PipelineInput::Wgsl {
            source: src,
            entry_point: entry,
        },
        PipelineInput::MslSpecialized {
            source: src,
            entry_point: entry,
            function_constants: &[],
        },
        PipelineInput::MslWithOptions {
            source: src,
            entry_point: entry,
            math_mode: MslMathMode::Safe,
        },
        PipelineInput::MslSpecializedWithOptions {
            source: src,
            entry_point: entry,
            function_constants: &[],
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Fast,
        },
        PipelineInput::CudaCWithOptions {
            source: src,
            entry_point: entry,
            options: CudaCOptions::new(),
        },
        PipelineInput::WgslWithOptions {
            source: src,
            entry_point: entry,
            options: WgslOptions::new(),
        },
        PipelineInput::Metallib {
            bytes: &[],
            entry_point: entry,
        },
    ]
}

fn listed(kinds: PipelineInputKinds) -> Vec<K> {
    kinds.iter().collect()
}

#[test]
fn kind_is_one_to_one_with_input() {
    let all = inputs("s", "e");
    for (input, expected) in all.iter().zip(ALL) {
        assert_eq!(input.kind(), expected);
    }
    for (i, a) in ALL.iter().enumerate() {
        for b in &ALL[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn set_basics() {
    assert_eq!(PipelineInputKinds::new(), PipelineInputKinds::default());
    assert!(PipelineInputKinds::new().is_empty());
    assert_eq!(PipelineInputKinds::new().iter().count(), 0);
    for kind in ALL {
        assert!(!PipelineInputKinds::new().contains(kind));
        let one = PipelineInputKinds::new().with(kind);
        assert!(!one.is_empty());
        assert_eq!(listed(one), vec![kind]);
        assert_eq!(one.with(kind), one);
        for other in ALL {
            assert_eq!(one.contains(other), other == kind);
        }
    }
}

#[test]
fn iteration_follows_declaration_order() {
    let mut set = PipelineInputKinds::new();
    for kind in ALL.into_iter().rev() {
        set = set.with(kind);
    }
    assert_eq!(listed(set), ALL.to_vec());
}

#[test]
fn table_values() {
    assert_eq!(
        listed(accepted_pipeline_inputs(BackendKind::Metal)),
        vec![
            K::Msl,
            K::Wgsl,
            K::MslSpecialized,
            K::MslWithOptions,
            K::MslSpecializedWithOptions,
            K::Metallib
        ]
    );
    assert_eq!(
        listed(accepted_pipeline_inputs(BackendKind::Cuda)),
        vec![K::CudaC, K::Ptx, K::Wgsl, K::CudaCWithOptions]
    );
    assert!(accepted_pipeline_inputs(BackendKind::Vulkan).is_empty());
    assert!(accepted_pipeline_inputs(BackendKind::Dx12Compute).is_empty());
    assert!(accepted_pipeline_inputs(BackendKind::Gl).is_empty());
}

#[test]
fn table_is_const() {
    const METAL: PipelineInputKinds = accepted_pipeline_inputs(BackendKind::Metal);
    assert!(METAL.contains(K::Msl));
    assert!(!METAL.contains(K::Ptx));
}

fn tail(backend: BackendKind) -> &'static str {
    match backend {
        BackendKind::Metal => {
            "accepted inputs are Msl, Wgsl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions, Metallib"
        }
        BackendKind::Cuda => "accepted inputs are CudaC, Ptx, Wgsl, CudaCWithOptions",
        _ => "it accepts no inputs",
    }
}

// ART-156: 関門は表と一致し、拒否の値が決まっている
#[test]
fn gate_matches_table_for_all_pairs() {
    let all = inputs("s", "e");
    for backend in BACKENDS {
        for (input, kind) in all.iter().zip(ALL) {
            let result = __backend_check_pipeline_input(backend, input);
            if accepted_pipeline_inputs(backend).contains(kind) {
                assert_eq!(result, Ok(()));
            } else if matches!(kind, K::Wgsl | K::WgslWithOptions) {
                assert_eq!(
                    result,
                    Err(ContractError::Unsupported {
                        op: "create_pipeline",
                        backend,
                    })
                );
            } else {
                let expected = format!(
                    "pipeline input {kind:?} is not accepted by the {backend:?} backend; {}",
                    tail(backend)
                );
                assert_eq!(
                    result,
                    Err(ContractError::ArtifactRejected {
                        kind: "unsupported-input",
                        reason: expected,
                    })
                );
            }
        }
    }
}

#[test]
fn gate_does_not_read_contents() {
    let all = inputs("SECRET_SRC", "SECRET_ENTRY");
    for backend in BACKENDS {
        for input in &all {
            if let Err(ContractError::ArtifactRejected { reason, .. }) =
                __backend_check_pipeline_input(backend, input)
            {
                assert!(!reason.contains("SECRET"));
            }
        }
    }
    let empty = inputs("", "");
    for backend in BACKENDS {
        for (input, kind) in empty.iter().zip(ALL) {
            if accepted_pipeline_inputs(backend).contains(kind) {
                assert_eq!(__backend_check_pipeline_input(backend, input), Ok(()));
            }
        }
    }
}
