//! 門の run の結果の読みと照らしの試験（TASK-1065 のポインタ）。腕は参照を返す偽の腕で、device には触れない。

use std::convert::Infallible;
use std::ffi::OsString;

use fandhe_silicon_core::parity::gemm_gate::{GateOutput, ValidationLayerSetting, run_cell};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32, reference_for};
use fandhe_silicon_core::parity::gemm_population::GemmGateCell;
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::gatelog::{GateEntry, KernelDigests, parse, require_all};

const BASE: &str = "g1-odd37x41x53-f16acc";
const ARM_NAMES: [&str; 4] = ["g1", "g2", "g5", "g7"];
const ROW: &str = "odd37x41x53";
const OTHER_ROW: &str = "sq512";
const DIGESTS: KernelDigests = KernelDigests {
    wgsl: [0x11; 32],
    msl: [0x22; 32],
};
const METALLIB: u8 = 0x33;

fn cell(id: &str) -> GemmGateCell {
    GemmGateCell::from_id(id).expect("known cell id")
}

fn row(name: &str) -> GemmGateRow {
    GemmGateRow::ALL
        .into_iter()
        .find(|r| r.name() == name)
        .expect("known row")
}

/// core の枠を偽の腕で流した結果の行。
fn result_line(validation: bool) -> String {
    let c = cell(BASE);
    let inputs = generate_f32(c.row()).unwrap();
    let reference = reference_for(c.row(), c.dtype(), &inputs)
        .unwrap()
        .values()
        .to_vec();
    let setting = ValidationLayerSetting::from_lookup(|_| validation.then(|| OsString::from("1")));
    run_cell(c, setting, |_| {
        Ok::<_, Infallible>(GateOutput::F32(reference.clone()))
    })
    .unwrap()
    .to_string()
}

fn digest_line(prefix: &str, byte: u8) -> String {
    format!("{prefix}_sha256={}", format!("{byte:02x}").repeat(32))
}

/// 腕に合う種類のカーネルの行。
fn kernel_line(arm: &str) -> String {
    match arm {
        "g1" | "g2" => digest_line("source", 0x11),
        "g5" => digest_line("source", 0x22),
        _ => digest_line("metallib", METALLIB),
    }
}

/// 行の出力の要素数の `compared` の字句。
fn compared(name: &str) -> String {
    let r = row(name);
    format!("compared={} ", r.m() * r.n())
}

/// 識別名と比べた件数を置き換えた 1 セル分の 2 行。
fn block(arm: &str, row: &str) -> String {
    let line = result_line(true)
        .replace(BASE, &format!("{arm}-{row}-f16acc"))
        .replace(&compared(ROW), &compared(row));
    format!("{line}\n{}\n", kernel_line(arm))
}

fn blocks(rows: &[&str]) -> String {
    rows.iter()
        .flat_map(|row| ARM_NAMES.map(|arm| block(arm, row)))
        .collect()
}

fn entries(text: &str) -> Vec<GateEntry> {
    parse(text.as_bytes()).unwrap()
}

fn assert_parse_rejected(text: &str) {
    assert!(
        matches!(parse(text.as_bytes()), Err(ToolError::Gate(_))),
        "{text}"
    );
}

fn assert_not_required(entries: &[GateEntry], rows: &[GemmGateRow]) {
    let result = require_all(entries, rows, &DIGESTS);
    assert!(matches!(result, Err(ToolError::Gate(_))));
}

#[test]
fn result_after_the_test_name_is_parsed() {
    let text = format!(
        "\nrunning 1 test\ntest external_gate_cell ... {}\n{}\nmax_total_threads_per_threadgroup=1024\nok\n",
        result_line(true),
        kernel_line("g1"),
    );
    let found = entries(&text);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].cell, cell(BASE));
    assert_eq!(found[0].kernel_sha256, DIGESTS.wgsl);
    assert!(found[0].matched);
}

#[test]
fn gate_lines_are_parsed() {
    // ほかのセルの行は、カーネルの行が無くても飛ばす。
    let skipped = result_line(true).replace(BASE, "g1-odd37x41x53-f32");
    let text = format!("{skipped}\n{}", blocks(&[ROW]));
    let found = entries(&text);
    assert_eq!(found.len(), 4);
    let line = result_line(true);
    let output = line.split("sha256=").nth(1).unwrap();
    let output = output.split(' ').next().unwrap();
    let hex: String = found[0]
        .output_sha256
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hex, output);
    let table = require_all(&found, &[row(ROW)], &DIGESTS).unwrap();
    assert_eq!(table.get(cell(BASE)), Some(&found[0]));
    assert_eq!(table.get(cell("g7-odd37x41x53-f16acc")), Some(&found[3]));
    assert_eq!(table.get(cell("g1-sq512-f16acc")), None);
}

#[test]
fn malformed_lines_are_rejected() {
    let line = result_line(true);
    let kernel = kernel_line("g1");
    let bad_results = [
        format!("{line} extra=1"),
        format!("{line} "),
        line.replace(" exceeded=0", "  exceeded=0"),
        line.replace("exceeded=0", "exceeded=00"),
        line.replace("max_abs_diff=0e0", "max_abs_diff=0.0"),
        line.replace("max_abs_diff=0e0", "max_abs_diff=-0e0"),
        line.replace("max_abs_diff=0e0", "max_abs_diff=inf"),
        line.replace("validation=on", "validation=yes"),
        line.replace("non_finite=0", "nonfinite=0"),
        line.replace(BASE, "g1-unknown-f16acc"),
        format!("{line} {line}"),
    ];
    for bad in bad_results {
        assert_parse_rejected(&format!("{bad}\n{kernel}\n"));
    }
    // カーネルの行の欠け・順の違い・種類の違い・綴りの誤り。
    assert_parse_rejected(&format!("{line}\nok\n"));
    assert_parse_rejected(&format!("{line}\n{}", block("g2", ROW)));
    assert_parse_rejected(&format!("{line}\n{}\n", digest_line("metallib", 0x11)));
    assert_parse_rejected(&format!("{}\n{kernel}\n", line.replace("g1-", "g7-")));
    assert_parse_rejected(&format!("{line}\n{}\n", &kernel[..kernel.len() - 1]));
    assert_parse_rejected(&format!("{line}\n{kernel}\r\n"));
}

#[test]
fn compared_count_other_than_the_output_size_is_rejected() {
    let line = result_line(true);
    let right = compared(ROW);
    assert!(line.contains(&right), "{line}");
    let elements = row(ROW).m() * row(ROW).n();
    let kernel = kernel_line("g1");
    for wrong in [0, elements - 1, elements + 1] {
        let bad = line.replace(&right, &format!("compared={wrong} "));
        assert_parse_rejected(&format!("{bad}\n{kernel}\n"));
    }
}

#[test]
fn validation_off_is_not_a_match() {
    let kernel = kernel_line("g1");
    let off = result_line(false);
    let exceeded = result_line(true).replace("exceeded=0", "exceeded=1");
    let non_finite = result_line(true).replace("non_finite=0", "non_finite=1");
    for line in [off, exceeded, non_finite] {
        let found = entries(&format!("{line}\n{kernel}\n"));
        assert!(!found[0].matched, "{line}");
        let mut all = entries(&blocks(&[ROW]));
        all[0] = found[0];
        assert_not_required(&all, &[row(ROW)]);
    }
}

#[test]
fn missing_cell_is_rejected() {
    let all = entries(&blocks(&[ROW]));
    for skip in 0..all.len() {
        let mut some = all.clone();
        some.remove(skip);
        assert_not_required(&some, &[row(ROW)]);
    }
    assert_not_required(&all, &[row(ROW), row(OTHER_ROW)]);
    assert_not_required(&all, &[]);
}

#[test]
fn mismatched_kernel_digest_is_rejected() {
    let all = entries(&blocks(&[ROW]));
    for index in 0..3 {
        let mut changed = all.clone();
        changed[index].kernel_sha256 = [0x44; 32];
        assert_not_required(&changed, &[row(ROW)]);
    }
}

#[test]
fn duplicate_cell_is_rejected() {
    assert_parse_rejected(&format!("{}{}", block("g1", ROW), block("g1", ROW)));
    let mut all = entries(&blocks(&[ROW]));
    all.push(all[0]);
    assert_not_required(&all, &[row(ROW)]);
}

#[test]
fn differing_metallib_digests_are_rejected() {
    let rows = [row(ROW), row(OTHER_ROW)];
    let mut all = entries(&blocks(&[ROW, OTHER_ROW]));
    require_all(&all, &rows, &DIGESTS).unwrap();
    all[7].kernel_sha256 = [0x44; 32];
    assert_not_required(&all, &rows);
}
