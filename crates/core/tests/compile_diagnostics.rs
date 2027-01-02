//! コンパイルの診断の型と `ComputeOps::compile_diagnostics` の確認（TASK-504）。
//!
//! 既定の本体が入力を読まずに拒むこと、上書きした値がそのまま戻ること、
//! 型の形と `offset_of_line_column` の境界を固定する。feature も機材も要らない。

use std::sync::Mutex;

use fandhe_silicon_core::compile_diagnostic::{
    CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity, offset_of_line_column,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};

/// `create_pipeline` の呼び出しを数えるだけで、診断は上書きしない実装。
struct Counting {
    creates: Mutex<u32>,
}

impl ComputeOps for Counting {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        *self.creates.lock().unwrap() += 1;
        Ok(PipelineHandle::__backend_new(1, 1))
    }
}

/// 診断を上書きし、渡された入力と layout を写して決めた結果を返す実装。
struct Overriding {
    seen: Mutex<Vec<(String, Vec<u32>)>>,
    result: fn() -> Result<Vec<CompileDiagnostic>, ContractError>,
}

impl ComputeOps for Overriding {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        Ok(PipelineHandle::__backend_new(1, 1))
    }

    fn compile_diagnostics(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<Vec<CompileDiagnostic>, ContractError> {
        let src = match input {
            PipelineInput::Msl { source, .. } => source.to_string(),
            other => panic!("unexpected input: {other:?}"),
        };
        self.seen.lock().unwrap().push((src, layout.slots.clone()));
        (self.result)()
    }
}

fn overriding(result: fn() -> Result<Vec<CompileDiagnostic>, ContractError>) -> Overriding {
    Overriding {
        seen: Mutex::new(Vec::new()),
        result,
    }
}

fn msl() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "kernel void k() {}",
        entry_point: "k",
    }
}

fn mixed() -> Vec<CompileDiagnostic> {
    vec![
        CompileDiagnostic::new(DiagnosticSeverity::Error, "e")
            .with_location(DiagnosticLocation::new(1, 2, 1, 3)),
        CompileDiagnostic::new(DiagnosticSeverity::Warning, "w"),
    ]
}

#[test]
fn default_body_rejects_without_reading_input() {
    let c = Counting {
        creates: Mutex::new(0),
    };
    let words = [0x0723_0203_u32];
    let make = |i: usize| match i {
        0 => msl(),
        1 => PipelineInput::Wgsl {
            source: "",
            entry_point: "main",
        },
        _ => PipelineInput::SpirV {
            words: &words,
            entry_point: "main",
        },
    };
    for i in 0..3 {
        for layout in [BindingLayout::new(vec![]), BindingLayout::new(vec![0, 2])] {
            let r = c.compile_diagnostics(make(i), &layout);
            assert!(matches!(
                r,
                Err(ContractError::UnsupportedExtensionDefault {
                    op: "compile_diagnostics"
                })
            ));
        }
    }
    assert_eq!(*c.creates.lock().unwrap(), 0);
}

#[test]
fn override_passes_input_and_returns_values_unchanged() {
    let layout = BindingLayout::new(vec![3, 1]);
    let o = overriding(|| Ok(mixed()));
    assert_eq!(o.compile_diagnostics(msl(), &layout).unwrap(), mixed());
    assert_eq!(
        *o.seen.lock().unwrap(),
        vec![("kernel void k() {}".to_string(), vec![3, 1])]
    );

    let empty = overriding(|| Ok(vec![]));
    assert!(
        empty
            .compile_diagnostics(msl(), &layout)
            .unwrap()
            .is_empty()
    );

    let err = overriding(|| Err(ContractError::InvalidArgument("bad".into())));
    assert!(matches!(
        err.compile_diagnostics(msl(), &layout),
        Err(ContractError::InvalidArgument(_))
    ));
}

#[test]
fn callable_through_dyn() {
    let layout = BindingLayout::new(vec![]);
    let c = Counting {
        creates: Mutex::new(0),
    };
    let o = overriding(|| Ok(mixed()));
    let ops: [&dyn ComputeOps; 2] = [&c, &o];
    assert!(ops[0].compile_diagnostics(msl(), &layout).is_err());
    assert_eq!(ops[1].compile_diagnostics(msl(), &layout).unwrap(), mixed());
}

#[test]
fn type_shapes() {
    let d = mixed();
    let copy = d.clone();
    assert_eq!(d, copy);
    let mut changed = copy.clone();
    changed[1].message = "x".into();
    assert_ne!(d, changed);
    assert!(!format!("{:?}", d[0]).is_empty());

    let (a, b, c) = (
        DiagnosticSeverity::Error,
        DiagnosticSeverity::Warning,
        DiagnosticSeverity::Info,
    );
    let a2 = a;
    assert_eq!(a, a2);
    assert!(a != b && b != c && a != c);

    assert!(d[1].location.is_none());
    let loc = d[0].location.unwrap();
    assert_eq!((loc.line, loc.column, loc.offset, loc.length), (1, 2, 1, 3));
    assert_eq!(d[0].severity, DiagnosticSeverity::Error);
    assert_eq!(d[0].message, "e");
}

#[test]
fn offset_boundaries() {
    assert_eq!(offset_of_line_column("ab\ncd", 0, 1), None);
    assert_eq!(offset_of_line_column("ab\ncd", 1, 0), None);
    assert_eq!(offset_of_line_column("ab\ncd", 1, 1), Some(0));
    assert_eq!(offset_of_line_column("ab\ncd", 1, 3), Some(2));
    assert_eq!(offset_of_line_column("ab\ncd", 1, 4), None);
    assert_eq!(offset_of_line_column("ab\ncd", 2, 1), Some(3));
    assert_eq!(offset_of_line_column("ab\ncd", 2, 3), Some(5));
    assert_eq!(offset_of_line_column("ab\ncd", 3, 1), None);

    assert_eq!(offset_of_line_column("", 1, 1), Some(0));
    assert_eq!(offset_of_line_column("", 2, 1), None);
    assert_eq!(offset_of_line_column("a\n", 2, 1), Some(2));
    assert_eq!(offset_of_line_column("a\n", 3, 1), None);

    // `\r` は行の一部として数える。
    assert_eq!(offset_of_line_column("ab\r\ncd", 1, 4), Some(3));
    assert_eq!(offset_of_line_column("ab\r\ncd", 1, 5), None);
    assert_eq!(offset_of_line_column("ab\r\ncd", 2, 1), Some(4));

    // "aé b": a(1) é(2) ' '(1) b(1)
    assert_eq!(offset_of_line_column("aé b", 1, 2), Some(1));
    assert_eq!(offset_of_line_column("aé b", 1, 3), None);
    assert_eq!(offset_of_line_column("aé b", 1, 4), Some(3));

    assert_eq!(offset_of_line_column("ab", u32::MAX, 1), None);
    assert_eq!(offset_of_line_column("ab", 1, u32::MAX), None);
}
