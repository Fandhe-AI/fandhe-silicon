//! 参照の書き出しと一覧の読み込みの試験（TASK-1065 のポインタ）。device には触れない。
//! 参照を計算するのは小さい行 `odd37x41x53` だけ。

mod common;

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};

use common::work_dir;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::{
    GemmGateRow, GemmInputDtype, generate_f32, reference_for,
};
use fandhe_silicon_core::parity::gemm_perf::read_reference;
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::reference::{load_manifest, write_references};

const ROW: GemmGateRow = GemmGateRow::Odd37x41x53;
const MANIFEST: &str = "reference-manifest.json";

#[test]
fn reference_round_trips_through_the_cell_reader() {
    let dir = work_dir("round-trip");
    let written = write_references(&dir, &[ROW]).unwrap();
    let loaded = load_manifest(&dir).unwrap();
    assert_eq!(loaded, written);
    let file = &loaded[0];
    let values = read_reference(&file.path, ROW, file.sha256).unwrap();
    let inputs = generate_f32(ROW).unwrap();
    let expected = reference_for(ROW, GemmInputDtype::F16Acc, &inputs).unwrap();
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&values), bits(expected.values()));
}

#[test]
fn existing_reference_is_not_overwritten() {
    for name in ["odd37x41x53.f32le", MANIFEST] {
        let dir = work_dir("existing-reference");
        std::fs::write(dir.join(name), "kept").unwrap();
        let result = write_references(&dir, &[ROW]);
        assert!(matches!(result, Err(ToolError::Io(_))), "{name}");
        assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), "kept");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
    // 切れたシンボリックリンクも「在る」に数える。
    #[cfg(unix)]
    {
        let dir = work_dir("dangling");
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("odd37x41x53.f32le")).unwrap();
        assert!(write_references(&dir, &[ROW]).is_err());
        assert!(!dir.join("nowhere").exists());
    }
}

#[test]
fn manifest_is_written_last() {
    let dir = work_dir("manifest-last");
    let written = write_references(&dir, &[ROW]).unwrap();
    let bytes = std::fs::read(&written[0].path).unwrap();
    assert_eq!(sha256_bytes(&bytes), written[0].sha256);
    let modified = |path| std::fs::metadata(path).unwrap().modified().unwrap();
    assert!(modified(dir.join(MANIFEST)) >= modified(written[0].path.clone()));

    let refused = work_dir("manifest-refused");
    assert!(write_references(&refused, &[ROW, ROW]).is_err());
    assert!(write_references(&refused, &[]).is_err());
    assert!(!refused.join(MANIFEST).exists());
}

#[test]
fn manifest_loads_without_checking_reference_files() {
    let dir = work_dir("unchecked-reference");
    let written = write_references(&dir, &[ROW]).unwrap();
    std::fs::write(&written[0].path, "zzq9").unwrap();
    assert_eq!(load_manifest(&dir).unwrap(), written);
    std::fs::remove_file(&written[0].path).unwrap();
    assert_eq!(load_manifest(&dir).unwrap(), written);
}

#[test]
fn edited_manifest_is_rejected() {
    let dir = work_dir("edited-manifest");
    write_references(&dir, &[ROW]).unwrap();
    let path = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&path).unwrap();
    let entry = &text[text.find("[{").unwrap() + 1..text.len() - 2];
    let edits = [
        text.replacen("reference/1", "reference/2", 1),
        text.replacen("odd37x41x53", "odd", 1),
        text.replacen(r#""elements":1517"#, r#""elements":1516"#, 1),
        text.replacen(r#""sha256":""#, r#""sha256":"A"#, 1),
        text.replacen('{', r#"{"extra":1,"#, 1),
        text.replacen(entry, &format!("{entry},{entry}"), 1),
        text.replacen(entry, "", 1),
        " ".repeat(70_000) + &text,
    ];
    for edited in edits {
        assert_ne!(edited, text);
        std::fs::write(&path, &edited).unwrap();
        assert!(
            matches!(load_manifest(&dir), Err(ToolError::Reference(_))),
            "{}",
            edited.trim_start()
        );
    }
}

#[test]
fn missing_or_non_directory_out_dir_is_rejected() {
    let dir = work_dir("bad-out-dir");
    let missing = dir.join("missing");
    assert_eq!(
        write_references(&missing, &[ROW]),
        Err(ToolError::Io("the output directory does not exist"))
    );
    assert!(!missing.exists());

    let file = dir.join("file");
    std::fs::write(&file, "kept").unwrap();
    assert_eq!(
        write_references(&file, &[ROW]),
        Err(ToolError::Io("the output path is not a directory"))
    );
    // 親がファイルのパスは、不在とは別の失敗にする。
    assert_eq!(
        write_references(&file.join("below"), &[ROW]),
        Err(ToolError::Io("cannot inspect the output directory"))
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
}

fn run_reference(arguments: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gemm-perf"))
        .arg("reference")
        .args(arguments)
        .output()
        .unwrap()
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

#[test]
fn bin_reference_prints_a_line_for_each_row() {
    let dir = work_dir("bin-reference");
    let output = run_reference(&[
        "--rows".as_ref(),
        ROW.name().as_ref(),
        "--out-dir".as_ref(),
        dir.as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    let digest: String = sha256_bytes(&read(&dir.join("odd37x41x53.f32le")))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("row=odd37x41x53 sha256={digest}\n")
    );
    assert!(dir.join(MANIFEST).is_file());
}

#[test]
fn bin_reference_argument_errors_exit_with_two() {
    let dir = work_dir("bin-reference-usage");
    let out = dir.as_os_str();
    let twice = format!("{0},{0}", ROW.name());
    let cases: [&[&OsStr]; 4] = [
        &["--rows".as_ref(), ROW.name().as_ref()],
        &["--out-dir".as_ref(), out],
        &["--rows".as_ref(), "odd".as_ref(), "--out-dir".as_ref(), out],
        &["--rows".as_ref(), twice.as_ref(), "--out-dir".as_ref(), out],
    ];
    for arguments in cases {
        let output = run_reference(arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}
