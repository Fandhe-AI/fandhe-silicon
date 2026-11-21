//! `options` の純粋な部品の試験（TASK-486 のポインタ）。値はすべて試験の中で計算した合成のもの。

use fandhe_silicon_core::execution::{
    FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode, PipelineInput,
};
use fandhe_silicon_core::hash::sha256_bytes;
use measure_kernel_accept::manifest::{Manifest, parse};
use measure_kernel_accept::options::pipeline_input_with_options;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn manifest() -> Manifest {
    let r = &hex(&sha256_bytes(b"rev"))[..40];
    let a = hex(&sha256_bytes(b"a"));
    let text = [
        format!("{r} src/a.metal {a} msl alpha"),
        format!("{r} src/a.metal {a} specialized beta"),
    ]
    .join("\n");
    parse(&text).expect("manifest")
}

fn constants() -> [FunctionConstant; 2] {
    [
        FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(7),
        },
        FunctionConstant {
            index: 1,
            value: FunctionConstantValue::Bool(true),
        },
    ]
}

#[test]
fn msl_row_becomes_msl_with_safe_math() {
    let m = manifest();
    let row = m.find("alpha").expect("row");
    let constants = constants();
    match pipeline_input_with_options(row, "src-text", &constants) {
        PipelineInput::MslWithOptions {
            source,
            entry_point,
            math_mode,
        } => {
            assert_eq!(source, "src-text");
            assert_eq!(entry_point, "alpha");
            assert_eq!(math_mode, MslMathMode::Safe);
        }
        other => panic!("unexpected input: {other:?}"),
    }
}

#[test]
fn specialized_row_becomes_specialized_with_safe_math_and_precise_functions() {
    let m = manifest();
    let row = m.find("beta").expect("row");
    let constants = constants();
    match pipeline_input_with_options(row, "src-text", &constants) {
        PipelineInput::MslSpecializedWithOptions {
            source,
            entry_point,
            function_constants,
            math_mode,
            float_functions,
        } => {
            assert_eq!(source, "src-text");
            assert_eq!(entry_point, "beta");
            // 渡した並びをそのまま指す（写し・並べ替えをしない）。
            assert!(std::ptr::eq(function_constants, &constants[..]));
            assert_eq!(math_mode, MslMathMode::Safe);
            assert_eq!(float_functions, MslFloatFunctions::Precise);
        }
        other => panic!("unexpected input: {other:?}"),
    }
}
