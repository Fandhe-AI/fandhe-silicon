//! `cuda-code record` の試験（TASK-2972 のポインタ）。bin を起動し、`nvdisasm` の代わりに
//! `tests/fake/nvdisasm` を渡す。代役には cubin と同じ置き場のファイルで振る舞いを指示する。入力は作り物。
#![cfg(unix)]

mod common;

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::{WorkDir, function, listing, replaced};
use measure_cuda_code::error::ToolError;
use measure_cuda_code::record::Record;
use measure_perf::jsonread;

const CUBIN: &[u8] = b"\x7fELFexample";
const SOURCE: &[u8] = b"example source";
const RECIPE: &str = include_str!("../../../../docs/cuda-machine-code-recipe.example.json");

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake/nvdisasm")
}

/// 作り方の見本に合う出力。
fn good_listing() -> String {
    listing(
        "0.0.1",
        (12, 1),
        &[
            function("example_helper", &["BBB"], None),
            function(
                "example_entry",
                &["AAA.X", "AAA.Y", "", "LDL.Z", "STL"],
                Some(8),
            ),
        ],
    )
}

/// 1 つの試験の入力の置き場。
struct Case {
    work: WorkDir,
    nvdisasm: PathBuf,
}

impl Case {
    fn new(tag: &str) -> Self {
        let case = Case {
            work: WorkDir::new(tag),
            nvdisasm: fake(),
        };
        case.write("recipe.json", RECIPE.as_bytes());
        case.write("example.cu", SOURCE);
        case.write("x.cubin", CUBIN);
        case.write("x.cubin.stdout", good_listing().as_bytes());
        case
    }

    fn path(&self, name: &str) -> PathBuf {
        self.work.path().join(name)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        fs::write(self.path(name), bytes).unwrap();
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cuda-code"));
        command
            .arg("record")
            .arg("--recipe")
            .arg(self.path("recipe.json"))
            .arg("--cubin")
            .arg(self.path("x.cubin"))
            .arg("--sources-dir")
            .arg(self.work.path())
            .arg("--nvdisasm")
            .arg(&self.nvdisasm)
            .arg("--out")
            .arg(self.path("record.json"));
        command
    }

    fn run(&self) -> Output {
        self.command().output().unwrap()
    }

    fn record(&self) -> Vec<u8> {
        fs::read(self.path("record.json")).unwrap()
    }

    /// 固定の 1 行と終了コードで断り、記録を作らないこと。
    fn refuses(&self, code: i32, message: &str) {
        let output = self.run();
        assert_refusal(&output, code, message);
        assert!(!self.path("record.json").exists());
    }
}

fn assert_refusal(output: &Output, code: i32, message: &str) {
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("error: {message}\n")
    );
    assert_eq!(output.status.code(), Some(code));
    assert!(output.stdout.is_empty());
}

fn assert_recorded(output: &Output) {
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    assert_eq!(output.stdout, b"recorded\n");
    assert_eq!(output.status.code(), Some(0));
}

fn sha256(bytes: &[u8]) -> String {
    fandhe_silicon_core::hash::sha256_bytes(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn writes_the_record() {
    let case = Case::new("cuda-code-write-record");
    assert_recorded(&case.run());
    let first = case.record();
    let record = Record::parse(&first).unwrap();
    assert_eq!(record.target.as_str(), "sm_121");
    assert_eq!(record.compile_steps.len(), 1);
    let source = record.source_sha256.iter().next().unwrap();
    assert_eq!(
        (source.0.as_str(), source.1.as_str()),
        ("example.cu", sha256(SOURCE).as_str())
    );
    assert_eq!(record.cubin_sha256.as_str(), sha256(CUBIN));
    assert_eq!(record.cubin_bytes, CUBIN.len() as u64);
    assert_eq!(record.nvdisasm_version.as_str(), "0.0.1");
    assert_eq!(record.nvdisasm_schema_version.as_str(), "0.0.1");
    assert!(record.annotations);
    let entry = &record.entries[0];
    assert_eq!(entry.name, "example_entry");
    assert_eq!((entry.code_bytes, entry.gap_count), (80, 1));
    assert_eq!(entry.instruction_count(), Some(4));
    assert_eq!(entry.local_load_count(), 1);
    assert_eq!(entry.local_store_count(), 1);
    assert_eq!(entry.register_count, Some(8));
    assert_eq!(record.other_functions[0].name, "example_helper");
    assert_eq!(record.other_functions[0].register_count, None);

    fs::remove_file(case.path("record.json")).unwrap();
    assert_recorded(&case.run());
    assert_eq!(case.record(), first);
}

#[test]
fn passes_the_documented_arguments_and_no_environment() {
    let case = Case::new("cuda-code-arguments");
    let output = case
        .command()
        .env("CUDA_CODE_TEST_MARKER", "1")
        .output()
        .unwrap();
    assert_recorded(&output);
    let args = fs::read_to_string(case.path("x.cubin.args")).unwrap();
    let cubin = case.path("x.cubin");
    assert_eq!(
        args,
        format!("--emit-json\n--annotate\n{}\n", cubin.to_str().unwrap())
    );
    let env = fs::read_to_string(case.path("x.cubin.env")).unwrap();
    assert!(!env.contains("CUDA_CODE_TEST_MARKER"), "{env}");
    assert!(!env.lines().any(|l| l.starts_with("HOME=")), "{env}");
}

#[test]
fn a_relative_cubin_path_is_passed_as_absolute() {
    let case = Case::new("cuda-code-relative-cubin");
    let output = Command::new(env!("CARGO_BIN_EXE_cuda-code"))
        .current_dir(case.work.path())
        .args(["record", "--recipe", "recipe.json", "--cubin", "x.cubin"])
        .args(["--sources-dir", ".", "--out", "record.json", "--nvdisasm"])
        .arg(fake())
        .output()
        .unwrap();
    assert_recorded(&output);
    let args = fs::read_to_string(case.path("x.cubin.args")).unwrap();
    assert!(Path::new(args.lines().last().unwrap()).is_absolute());
}

#[test]
fn annotate_is_passed_only_when_declared() {
    let case = Case::new("cuda-code-no-annotate");
    let recipe = replaced(RECIPE, "\"annotations\": true", "\"annotations\": false");
    case.write("recipe.json", recipe.as_bytes());
    assert_recorded(&case.run());
    let args = fs::read_to_string(case.path("x.cubin.args")).unwrap();
    assert!(!args.contains("--annotate"), "{args}");
    let record = Record::parse(&case.record()).unwrap();
    assert!(!record.annotations);
    assert_eq!(record.entries[0].register_count, None);
}

#[test]
fn a_missing_annotation_is_refused_for_an_entry() {
    let case = Case::new("cuda-code-no-registers");
    let listing = replaced(
        &good_listing(),
        "\"R-regs\":8}",
        "\"R-regs\":8},{\"type\":\"x\"}",
    );
    let listing = replaced(&listing, "\"type\":\"register\"", "\"type\":\"other\"");
    case.write("x.cubin.stdout", listing.as_bytes());
    case.refuses(1, "listing: register annotation");
}

#[test]
fn a_missing_tool_is_refused() {
    let mut case = Case::new("cuda-code-no-tool");
    case.nvdisasm = case.path("absent");
    case.refuses(1, "nvdisasm: not found");
    case.nvdisasm = case.work.path().to_owned();
    case.refuses(1, "nvdisasm: not found");
}

#[test]
fn a_tool_without_the_execute_bit_is_refused() {
    let mut case = Case::new("cuda-code-no-exec");
    case.write("plain", b"#!/bin/sh\n");
    fs::set_permissions(case.path("plain"), fs::Permissions::from_mode(0o600)).unwrap();
    case.nvdisasm = case.path("plain");
    case.refuses(1, "nvdisasm: not executable");
}

#[test]
fn a_relative_tool_path_is_refused() {
    let mut case = Case::new("cuda-code-relative-tool");
    case.nvdisasm = PathBuf::from("nvdisasm");
    case.refuses(2, "usage: --nvdisasm is not an absolute path");
}

#[test]
fn a_bad_recipe_exits_with_two() {
    let case = Case::new("cuda-code-bad-recipe");
    case.write("recipe.json", b"{}");
    case.refuses(2, "recipe: the recipe is invalid");
}

#[test]
fn another_version_is_refused() {
    let case = Case::new("cuda-code-version");
    let listing = replaced(&good_listing(), "nvdisasm V0.0.1", "nvdisasm V0.0.2");
    case.write("x.cubin.stdout", listing.as_bytes());
    case.refuses(1, "mismatch: nvdisasm version");
}

#[test]
fn another_target_is_refused() {
    let case = Case::new("cuda-code-target");
    for (from, to) in [
        ("\"major\":12", "\"major\":9"),
        ("\"minor\":1}", "\"minor\":0}"),
    ] {
        let listing = replaced(&good_listing(), from, to);
        case.write("x.cubin.stdout", listing.as_bytes());
        case.refuses(1, "mismatch: target");
    }
}

#[test]
fn a_missing_entry_is_refused() {
    let case = Case::new("cuda-code-entry");
    let listing = replaced(&good_listing(), "\"example_entry\"", "\"example_other\"");
    case.write("x.cubin.stdout", listing.as_bytes());
    case.refuses(1, "mismatch: entry missing");
}

#[test]
fn a_length_that_disagrees_is_refused() {
    let case = Case::new("cuda-code-length");
    let listing = replaced(&good_listing(), "\"length\":80", "\"length\":96");
    case.write("x.cubin.stdout", listing.as_bytes());
    case.refuses(1, "listing: length differs");
}

#[test]
fn a_nonzero_exit_is_refused() {
    let case = Case::new("cuda-code-exit");
    case.write("x.cubin.code", b"3");
    case.refuses(1, "nvdisasm: failed");
}

#[test]
fn a_tool_killed_by_a_signal_is_refused() {
    let case = Case::new("cuda-code-signal");
    case.write("x.cubin.signal", b"");
    case.refuses(1, "nvdisasm: failed");
}

#[test]
fn a_tool_that_cannot_start_is_refused() {
    let mut case = Case::new("cuda-code-no-start");
    // 実行ビットはあるが、指している解釈系が無い。
    case.nvdisasm = fake().with_file_name("no-interpreter");
    case.refuses(1, "nvdisasm: cannot start");
}

#[test]
fn anything_on_standard_error_is_refused() {
    let case = Case::new("cuda-code-stderr");
    case.write("x.cubin.stderr", b"\n");
    case.refuses(1, "nvdisasm: wrote to standard error");
}

#[test]
fn output_over_the_limit_is_refused() {
    let case = Case::new("cuda-code-limit");
    let mut output = good_listing().into_bytes();
    output.resize(jsonread::MAX_BYTES + 1, b' ');
    case.write("x.cubin.stdout", &output);
    case.refuses(1, "nvdisasm: output too large");
}

#[test]
fn a_cubin_that_changes_is_refused() {
    let case = Case::new("cuda-code-replace");
    case.write("x.cubin.replace", b"\x7fELFchanged");
    case.refuses(1, "mismatch: cubin changed while reading");
}

#[test]
fn a_cubin_without_the_elf_mark_is_refused() {
    let case = Case::new("cuda-code-elf");
    case.write("x.cubin", b"example");
    case.refuses(1, "mismatch: cubin is not an ELF file");
    assert!(!case.path("x.cubin.args").exists());
}

#[test]
fn a_missing_or_oversized_input_is_refused() {
    let case = Case::new("cuda-code-inputs");
    let large = vec![0; measure_cuda_code::MAX_INPUT_BYTES + 1];
    case.write("example.cu", &large);
    case.refuses(1, "io: a file is too large");
    fs::remove_file(case.path("example.cu")).unwrap();
    case.refuses(1, "io: cannot read a file");
}

#[test]
fn a_function_name_outside_the_rule_leaves_no_record() {
    let case = Case::new("cuda-code-name");
    let listing = replaced(&good_listing(), "\"example_helper\"", "\"/dir/name\"");
    case.write("x.cubin.stdout", listing.as_bytes());
    case.refuses(1, "listing: function name");
}

#[test]
fn an_oversized_recipe_exits_with_two() {
    let case = Case::new("cuda-code-large-recipe");
    case.write("recipe.json", &vec![b' '; 2 * 64 * 1024]);
    case.refuses(2, "recipe: the recipe is invalid");
}

/// FIFO を開くと書き手が来るまで戻らないので、時間を区切って待つ。
#[test]
fn a_fifo_is_refused_without_blocking() {
    let case = Case::new("cuda-code-fifo");
    fs::remove_file(case.path("example.cu")).unwrap();
    let made = Command::new("mkfifo").arg(case.path("example.cu")).status();
    assert!(made.unwrap().success());
    let mut child = case
        .command()
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("cuda-code did not return");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert_refusal(&output, 1, "io: not a regular file");
    assert!(!case.path("record.json").exists());
}

#[test]
fn the_record_stays_when_the_success_line_cannot_be_written() {
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let case = Case::new("cuda-code-closed-stdout");
    let command = case.command();
    let args: Vec<OsString> = command.get_args().map(OsString::from).collect();
    let result = measure_cuda_code::run(&args, &mut Closed);
    assert_eq!(
        result,
        Err(ToolError::Io("cannot write to standard output"))
    );
    assert!(Record::parse(&case.record()).is_ok());
}

#[test]
fn an_existing_output_is_kept() {
    let case = Case::new("cuda-code-existing");
    case.write("record.json", b"before");
    assert_refusal(&case.run(), 1, "io: the output file already exists");
    assert_eq!(case.record(), b"before");
    assert!(!case.path("x.cubin.args").exists());
}

#[test]
fn wrong_arguments_exit_with_two() {
    for (args, message) in [
        (
            &[][..],
            "usage: expected record, match-run or match-records",
        ),
        (&["record"], "usage: missing required argument"),
        (&["record", "--x", "y"], "usage: unknown argument"),
        (&["match-run", "--run"], "usage: missing value"),
        (
            &["match-run", "--run", "a", "--run", "a"],
            "usage: duplicate argument",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cuda-code"))
            .args(args)
            .output()
            .unwrap();
        assert_refusal(&output, 2, message);
    }
}

#[test]
fn nothing_from_the_listing_reaches_the_record_or_the_messages() {
    let case = Case::new("cuda-code-secret-path-marker");
    let listing = replaced(
        &good_listing(),
        "{\"opcode\":\"AAA.X\"}",
        "{\"opcode\":\"AAA.X\",\"operands\":\"OPERAND_MARKER\",\"source-file-id\":0}",
    );
    case.write("x.cubin.stdout", listing.as_bytes());
    let output = case.run();
    assert_recorded(&output);
    let record = String::from_utf8(case.record()).unwrap();
    for marker in ["OPERAND_MARKER", "secret-path-marker", "source-file-id"] {
        assert!(!record.contains(marker), "{marker}");
    }
    fs::remove_file(case.path("record.json")).unwrap();
    case.write("x.cubin.stderr", b"STDERR_MARKER");
    // 固定の 1 行だけなので、標準エラーの目印も作業のパスも出ない。
    case.refuses(1, "nvdisasm: wrote to standard error");
}
