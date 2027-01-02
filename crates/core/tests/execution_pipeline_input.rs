//! `execution` のパイプライン生成の入力の型を外の crate から組み立てて読み出す試験（TASK-470 のポインタ）。
//!
//! feature なしで動く。`#[non_exhaustive]` の型の `match` には `_` の腕が要る。

use fandhe_silicon_core::execution::{
    CudaCOptions, CudaDefine, FunctionConstant, FunctionConstantValue, MslFloatFunctions,
    MslMathMode, PipelineInput,
};
use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

/// variant ごとに入口名を取り出す（外の crate からの見え方の確認）。
fn entry_of<'a>(input: &PipelineInput<'a>) -> &'a str {
    match input {
        PipelineInput::Msl { entry_point, .. }
        | PipelineInput::SpirV { entry_point, .. }
        | PipelineInput::CudaC { entry_point, .. }
        | PipelineInput::Ptx { entry_point, .. }
        | PipelineInput::Dxil { entry_point, .. }
        | PipelineInput::Wgsl { entry_point, .. }
        | PipelineInput::MslSpecialized { entry_point, .. }
        | PipelineInput::MslWithOptions { entry_point, .. }
        | PipelineInput::MslSpecializedWithOptions { entry_point, .. }
        | PipelineInput::CudaCWithOptions { entry_point, .. }
        | PipelineInput::WgslWithOptions { entry_point, .. }
        | PipelineInput::Metallib { entry_point, .. } => entry_point,
        _ => "",
    }
}

#[test]
fn execution_source_variants_keep_fields() {
    let words = [0x0723_0203_u32, 1, 2];
    let bytes = *b"DXIL";
    let library = *b"MTLB";
    let inputs = [
        PipelineInput::Msl {
            source: "m",
            entry_point: "e0",
        },
        PipelineInput::SpirV {
            words: &words,
            entry_point: "e1",
        },
        PipelineInput::CudaC {
            source: "c",
            entry_point: "e2",
        },
        PipelineInput::Ptx {
            source: "p",
            entry_point: "e3",
        },
        PipelineInput::Dxil {
            bytes: &bytes,
            entry_point: "e4",
        },
        PipelineInput::Wgsl {
            source: "w",
            entry_point: "e5",
        },
        PipelineInput::CudaCWithOptions {
            source: "o",
            entry_point: "e6",
            options: CudaCOptions::new(),
        },
        PipelineInput::WgslWithOptions {
            source: "x",
            entry_point: "e7",
            options: WgslOptions::new(),
        },
        PipelineInput::Metallib {
            bytes: &library,
            entry_point: "e8",
        },
    ];
    for (i, input) in inputs.iter().enumerate() {
        assert_eq!(entry_of(input), format!("e{i}"));
    }
    match &inputs[1] {
        PipelineInput::SpirV { words: w, .. } => assert_eq!(*w, &words[..]),
        _ => panic!("unexpected variant"),
    }
    match &inputs[4] {
        PipelineInput::Dxil { bytes: b, .. } => assert_eq!(*b, &bytes[..]),
        _ => panic!("unexpected variant"),
    }
    match &inputs[8] {
        PipelineInput::Metallib { bytes: b, .. } => assert_eq!(*b, &library[..]),
        _ => panic!("unexpected variant"),
    }
    match &inputs[0] {
        PipelineInput::Msl { source, .. } => assert_eq!(*source, "m"),
        _ => panic!("unexpected variant"),
    }
}

#[test]
fn execution_mode_enums_are_copy_and_eq() {
    let a = MslMathMode::Safe;
    let b = a;
    assert_eq!(a, b);
    assert_ne!(MslMathMode::Safe, MslMathMode::Fast);
    let c = MslFloatFunctions::Precise;
    let d = c;
    assert_eq!(c, d);
    assert_ne!(MslFloatFunctions::Fast, MslFloatFunctions::Precise);
}

#[test]
fn execution_function_constants_keep_count_and_values() {
    let constants = [
        FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(7),
        },
        FunctionConstant {
            index: 3,
            value: FunctionConstantValue::Bool(true),
        },
    ];
    let copied = constants[0];
    assert_eq!(copied.index, 0);

    let specialized = PipelineInput::MslSpecialized {
        source: "m",
        entry_point: "k",
        function_constants: &constants,
    };
    match specialized {
        PipelineInput::MslSpecialized {
            function_constants, ..
        } => {
            assert_eq!(function_constants.len(), 2);
            assert_eq!(function_constants[1].index, 3);
            assert!(matches!(
                function_constants[0].value,
                FunctionConstantValue::U32(7)
            ));
            assert!(matches!(
                function_constants[1].value,
                FunctionConstantValue::Bool(true)
            ));
        }
        _ => panic!("unexpected variant"),
    }
}

#[test]
fn execution_msl_option_variants_keep_fields() {
    let with_options = PipelineInput::MslWithOptions {
        source: "m",
        entry_point: "k",
        math_mode: MslMathMode::Fast,
    };
    match with_options {
        PipelineInput::MslWithOptions { math_mode, .. } => {
            assert_eq!(math_mode, MslMathMode::Fast);
        }
        _ => panic!("unexpected variant"),
    }

    let constants = [FunctionConstant {
        index: 1,
        value: FunctionConstantValue::Bool(false),
    }];
    let full = PipelineInput::MslSpecializedWithOptions {
        source: "m",
        entry_point: "k",
        function_constants: &constants,
        math_mode: MslMathMode::Safe,
        float_functions: MslFloatFunctions::Precise,
    };
    match full {
        PipelineInput::MslSpecializedWithOptions {
            function_constants,
            math_mode,
            float_functions,
            ..
        } => {
            assert_eq!(function_constants.len(), 1);
            assert_eq!(math_mode, MslMathMode::Safe);
            assert_eq!(float_functions, MslFloatFunctions::Precise);
        }
        _ => panic!("unexpected variant"),
    }
}

#[test]
fn execution_cuda_c_options_defaults_and_setters() {
    let d = CudaCOptions::new();
    let e = CudaCOptions::default();
    assert!(d.include_paths.is_empty() && e.include_paths.is_empty());
    assert!(d.fmad && e.fmad);
    assert_eq!((d.seed, e.seed), (None, None));

    let paths = ["a", "b"];
    let o = CudaCOptions::new()
        .with_include_paths(&paths)
        .with_fmad(false)
        .with_seed(7);
    assert_eq!(o.include_paths, &["a", "b"]);
    assert!(!o.fmad);
    assert_eq!(o.seed, Some(7));

    let input = PipelineInput::CudaCWithOptions {
        source: "src",
        entry_point: "main",
        options: o,
    };
    match &input {
        PipelineInput::CudaCWithOptions {
            source,
            entry_point,
            options,
        } => {
            assert_eq!(*source, "src");
            assert_eq!(*entry_point, "main");
            assert_eq!(options.include_paths, &["a", "b"]);
            assert!(!options.fmad);
            assert_eq!(options.seed, Some(7));
        }
        _ => panic!("unexpected variant"),
    }
}

#[test]
fn cuda_c_options_carry_defines() {
    assert!(CudaCOptions::new().defines.is_empty());
    let defs = [
        CudaDefine {
            name: "A",
            value: FunctionConstantValue::U32(1),
        },
        CudaDefine {
            name: "B",
            value: FunctionConstantValue::Bool(false),
        },
    ];
    let o = CudaCOptions::new().with_defines(&defs).with_seed(3);
    assert_eq!(o.defines.len(), 2);
    assert_eq!(o.defines[0].name, "A");
    assert_eq!(o.defines[1].name, "B");
    assert!(matches!(o.defines[0].value, FunctionConstantValue::U32(1)));
    assert!(matches!(
        o.defines[1].value,
        FunctionConstantValue::Bool(false)
    ));
    assert!(o.include_paths.is_empty());
    assert!(o.fmad);
    assert_eq!(o.seed, Some(3));
}
