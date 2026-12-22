//! cooperative matrix の GEMM の MSL と起動の形の試験（TASK-1009・TASK-1013 のポインタ）。device と外部コマンドは使わない。

use std::ffi::OsString;
use std::path::Path;

use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype};
use fandhe_silicon_core::parity::gemm_population::{GemmGateArm, gate_cells};
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::coopmat::{
    COOPMAT_F16ACC, COOPMAT_F32, COOPMAT_THREADS, CoopmatKernel, compile_commands,
    coopmat_launch_for,
};
use measure_metal_gemm_arm::launch::pad8_dim;

#[test]
fn only_g7_cells_have_a_coopmat_launch_with_the_kernel_of_their_dtype() {
    let mut some = 0;
    for cell in gate_cells() {
        let launch = coopmat_launch_for(cell);
        if cell.arm() == GemmGateArm::G7 {
            let want = match cell.dtype() {
                GemmInputDtype::F32 => COOPMAT_F32,
                GemmInputDtype::F16Acc => COOPMAT_F16ACC,
            };
            assert_eq!(launch.expect("launch").kernel, want);
            some += 1;
        } else {
            assert!(launch.is_none());
        }
    }
    assert_eq!(some, 10);
}

#[test]
fn effective_dims_are_pad8_of_the_row() {
    for cell in gate_cells() {
        let Some(l) = coopmat_launch_for(cell) else {
            continue;
        };
        for eff in [l.eff_m, l.eff_n, l.eff_k] {
            assert_eq!(eff % 8, 0);
        }
        let orig = match cell.row() {
            GemmGateRow::Sq512 => (512, 512, 512),
            GemmGateRow::Sq2048 => (2048, 2048, 2048),
            GemmGateRow::Sq4096 => (4096, 4096, 4096),
            GemmGateRow::Rect4096x1024x4096 => (4096, 1024, 4096),
            GemmGateRow::Odd37x41x53 => (37, 41, 53),
        };
        assert_eq!(pad8_dim(orig.0).unwrap(), l.eff_m);
        assert_eq!(pad8_dim(orig.1).unwrap(), l.eff_n);
        assert_eq!(pad8_dim(orig.2).unwrap(), l.eff_k);
        assert!(l.eff_m >= orig.0 && l.eff_n >= orig.1 && l.eff_k >= orig.2);
        if cell.row() == GemmGateRow::Odd37x41x53 {
            assert_eq!((l.eff_m, l.eff_n, l.eff_k), (40, 48, 56));
        } else {
            assert_eq!((l.eff_m, l.eff_n, l.eff_k), orig);
        }
    }
}

#[test]
fn groups_and_threads_follow_the_formula() {
    for cell in gate_cells() {
        let Some(l) = coopmat_launch_for(cell) else {
            continue;
        };
        assert_eq!(l.groups_width * 8, l.eff_n);
        assert_eq!(l.groups_height * 8, l.eff_m);
        assert_eq!(l.threads, 32);
        assert_eq!(l.threads, COOPMAT_THREADS);
    }
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

#[test]
fn compile_commands_match_the_fixed_shape() {
    let dir = Path::new("/nonexistent/coopmat-dir");
    for (kernel, stem) in [
        (COOPMAT_F32, "coopmat_gemm_f32"),
        (COOPMAT_F16ACC, "coopmat_gemm_f16acc"),
    ] {
        check_commands(dir, &kernel, stem);
    }
}

fn check_commands(dir: &Path, kernel: &CoopmatKernel, stem: &str) {
    let [first, second] = compile_commands(dir, kernel);
    let msl = dir.join(kernel.msl_file);
    let air = dir.join(kernel.air_file);
    let lib = dir.join(kernel.metallib_file);
    let mut want_first = os(&[
        "-sdk",
        "macosx",
        "metal",
        "-c",
        "-fmetal-math-mode=safe",
        "-o",
    ]);
    want_first.push(air.clone().into_os_string());
    want_first.push(msl.into_os_string());
    let mut want_second = os(&["-sdk", "macosx", "metallib", "-o"]);
    want_second.push(lib.into_os_string());
    want_second.push(air.into_os_string());
    assert_eq!(first, want_first);
    assert_eq!(second, want_second);

    for arg in first.iter().chain(second.iter()) {
        let text = arg.to_string_lossy();
        assert_ne!(text, "xcrun");
        assert!(!text.starts_with("-std"));
        assert!(!text.starts_with("-O"));
        assert!(!text.starts_with("-fmetal-math-fp32-functions"));
    }
    for path_arg in [&first[6], &first[7], &second[4], &second[5]] {
        assert!(Path::new(path_arg).starts_with(dir));
    }
    assert_eq!(kernel.msl_file, format!("{stem}.metal"));
    assert_eq!(kernel.air_file, format!("{stem}.air"));
    assert_eq!(kernel.metallib_file, format!("{stem}.metallib"));
}

#[test]
fn msl_has_the_entry_and_bindings() {
    for (kernel, entry, input) in [
        (COOPMAT_F32, "coopmat_gemm_f32", "float"),
        (COOPMAT_F16ACC, "coopmat_gemm_f16acc", "half"),
    ] {
        assert_eq!(kernel.entry, entry);
        for part in [
            format!("kernel void {entry}("),
            format!("device const {input}* a [[buffer(0)]]"),
            format!("device const {input}* b [[buffer(1)]]"),
            "device float* c [[buffer(2)]]".to_owned(),
            "constant Dims& dims [[buffer(3)]]".to_owned(),
            "#include <metal_simdgroup_matrix>".to_owned(),
        ] {
            assert_eq!(kernel.msl.matches(&part).count(), 1, "{entry}: {part}");
        }
    }
}

/// 2 つのカーネルの本文は、入口の名前と、A・B の要素の型だけが違う。
#[test]
fn the_two_kernels_differ_only_in_the_entry_name_and_the_input_type() {
    let code = |msl: &str| {
        msl.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut from_f16 = code(COOPMAT_F16ACC.msl);
    for (half, full, count) in [
        ("coopmat_gemm_f16acc", "coopmat_gemm_f32", 1),
        ("device const half*", "device const float*", 2),
        ("simdgroup_half8x8", "simdgroup_float8x8", 2),
    ] {
        assert_eq!(from_f16.matches(half).count(), count, "{half}");
        from_f16 = from_f16.replace(half, full);
    }
    assert_eq!(from_f16, code(COOPMAT_F32.msl));
}

#[test]
fn new_errors_display_fixed_english() {
    for (err, text) in [
        (ArmError::ToolFailed, "offline shader compiler failed"),
        (ArmError::WorkDirFailed, "work directory operation failed"),
        (ArmError::LibraryLoadFailed, "metallib loading failed"),
    ] {
        let shown = err.to_string();
        assert_eq!(shown, text);
        assert!(shown.is_ascii());
        assert!(!shown.chars().any(|c| c.is_ascii_digit()));
    }
}
