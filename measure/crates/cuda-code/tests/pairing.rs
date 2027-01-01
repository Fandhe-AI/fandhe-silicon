//! 記録と run の記録の結び付け、記録どうしの比べの試験（TASK-2972 のポインタ）。値は作り物。

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::process::{Command, Output};

use common::WorkDir;
use measure_cuda_code::error::ToolError;
use measure_cuda_code::pairing::{match_records, match_run};
use measure_cuda_code::recipe::{CompilerTool, Target};
use measure_cuda_code::record::Record;
use measure_perf::record::*;
use measure_perf::sample::{PhaseSamples, SampleCounts, SubmissionSample};

const RECORD: &str = include_str!("../../../../docs/cuda-machine-code-record.example.json");

fn record() -> Record {
    Record::parse(RECORD.as_bytes()).unwrap()
}

fn name(s: &str) -> Name {
    Name::parse(s).unwrap()
}

fn hash(digit: &str) -> Sha256 {
    Sha256::parse(&digit.repeat(64)).unwrap()
}

fn time() -> UtcTime {
    UtcTime::parse("2000-01-01T00:00:00Z").unwrap()
}

/// 見本の記録の cubin を読み込んだ run の証拠。
fn evidence() -> Evidence {
    let record = record();
    Evidence {
        adapter_backend: Some(AdapterBackend::Cuda),
        adapter_name: None,
        kernel_sha256: Some(record.source_sha256.clone()),
        artifact_sha256: Some(BTreeMap::from([(name("cubin"), record.cubin_sha256)])),
        input_sha256: None,
        output_sha256: OutputHash::NoOutput,
    }
}

fn run_record(label: Label, evidence: Evidence) -> String {
    let samples = PhaseSamples {
        cold: vec![],
        warmup: vec![],
        measured: vec![SubmissionSample {
            cpu_ns: 10,
            gpu_ns: None,
        }],
    };
    let counts = SampleCounts {
        cold: 0,
        warmup: 0,
        measured: 1,
    };
    let environment = Environment {
        gpu: None,
        cpu: None,
        os_name: None,
        os_version: None,
        rustc_version: None,
        repo_commit: None,
        cargo_lock_sha256: None,
        build_profile: None,
        feature_set: None,
        target_features: None,
        shader_compile_options: None,
        library_versions: None,
        validation_layers: None,
        backend_env: BackendEnv::Cuda {
            driver_version: None,
            sdk_versions: None,
        },
        before: EnvSnapshot::default(),
        after: EnvSnapshot::default(),
    };
    let envelope = Envelope {
        run_id: Id::parse("run-1").unwrap(),
        task_ids: vec![RefId::parse("TASK-2972").unwrap()],
        behavior_ids: vec![],
        machine_combination: MachineCombination::CudaNodeB,
        machine: Machine::NodeB,
        label,
        started_utc: time(),
        ended_utc: time(),
        session_ref: SessionRef::NoSession,
        evidence,
        environment,
        wgpu_baseline: None,
    };
    let body = PerfSamplesBody::new(counts, samples, 1, 1).unwrap();
    let record = RunRecord::new(envelope, Body::PerfSamples(body)).unwrap();
    record.to_json().unwrap() + "\n"
}

fn matched(evidence: Evidence) -> Result<(), ToolError> {
    match_run(&record(), run_record(Label::Ok, evidence).as_bytes())
}

#[test]
fn the_same_cubin_is_matched() {
    assert_eq!(matched(evidence()), Ok(()));
}

#[test]
fn an_empty_kernel_table_is_matched() {
    let mut e = evidence();
    e.kernel_sha256 = Some(BTreeMap::new());
    assert_eq!(matched(e), Ok(()));
}

#[test]
fn another_cubin_is_refused() {
    let mut e = evidence();
    e.artifact_sha256 = Some(BTreeMap::from([(name("cubin"), hash("2"))]));
    assert_eq!(matched(e), Err(ToolError::Differs("cubin")));
}

#[test]
fn a_run_without_the_cubin_key_is_refused() {
    for artifact in [
        Some(BTreeMap::from([(name("metallib"), record().cubin_sha256)])),
        None,
    ] {
        let mut e = evidence();
        e.artifact_sha256 = artifact;
        assert_eq!(matched(e), Err(ToolError::Differs("cubin")));
    }
}

#[test]
fn a_run_with_ptx_is_refused() {
    let mut e = evidence();
    e.artifact_sha256
        .as_mut()
        .unwrap()
        .insert(name("ptx"), hash("2"));
    assert_eq!(matched(e), Err(ToolError::Differs("ptx")));
}

#[test]
fn a_run_of_another_backend_is_refused() {
    for backend in [Some(AdapterBackend::Metal), None] {
        let mut e = evidence();
        e.adapter_backend = backend;
        assert_eq!(matched(e), Err(ToolError::Differs("adapter_backend")));
    }
}

#[test]
fn another_source_is_refused() {
    let mut e = evidence();
    e.kernel_sha256
        .as_mut()
        .unwrap()
        .insert(name("other"), hash("2"));
    assert_eq!(matched(e), Err(ToolError::Differs("kernel_sha256")));
}

#[test]
fn an_unavailable_kernel_table_is_refused() {
    let mut e = evidence();
    e.kernel_sha256 = None;
    assert_eq!(matched(e), Err(ToolError::Differs("kernel_sha256")));
}

#[test]
fn a_run_that_was_not_measured_is_refused() {
    let run = run_record(Label::NotRun(NotRunReason::NotConfigured), evidence());
    assert_eq!(
        match_run(&record(), run.as_bytes()),
        Err(ToolError::Record("a run record was not measured"))
    );
    assert_eq!(
        match_run(&record(), b"{}"),
        Err(ToolError::Record("a run record is invalid"))
    );
}

fn compared(change: impl FnOnce(&mut Record)) -> Result<(), ToolError> {
    let mut after = record();
    change(&mut after);
    match_records(&record(), &after)
}

#[test]
fn each_condition_is_refused_by_name() {
    let differs = |name| Err(ToolError::Differs(name));
    assert_eq!(
        compared(|r| r.target = Target::parse("sm_121a").unwrap()),
        differs("target")
    );
    assert_eq!(
        compared(|r| r.compile_steps[0].version = SemVer::parse("0.0.2").unwrap()),
        differs("compile_steps")
    );
    assert_eq!(
        compared(|r| r.compile_steps[0].tool = CompilerTool::Nvrtc),
        differs("compile_steps")
    );
    assert_eq!(
        compared(|r| r.nvdisasm_version = SemVer::parse("0.0.2").unwrap()),
        differs("nvdisasm_version")
    );
    assert_eq!(
        compared(|r| r.annotations = false),
        differs("nvdisasm_options")
    );
    assert_eq!(
        compared(|r| r.entries[0].name = "example_other".to_owned()),
        differs("entries")
    );
}

#[test]
fn options_and_the_same_cubin_are_comparable() {
    assert_eq!(compared(|_| {}), Ok(()));
    assert_eq!(
        compared(|r| {
            r.compile_steps[0].options.clear();
            r.cubin_sha256 = hash("2");
        }),
        Ok(())
    );
}

fn cuda_code(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cuda-code"))
        .args(args)
        .output()
        .unwrap()
}

fn assert_output(output: Output, code: i32, stdout: &str, stderr: &str) {
    assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
    assert_eq!(String::from_utf8_lossy(&output.stdout), stdout);
    assert_eq!(output.status.code(), Some(code));
}

#[test]
fn the_subcommands_print_one_line() {
    let work = WorkDir::new("cuda-code-pairing");
    let write = |name: &str, text: &str| {
        let path = work.path().join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let before = write("before.json", RECORD);
    let run = write("run.json", &run_record(Label::Ok, evidence()));
    let mut other = record();
    other.target = Target::parse("sm_90").unwrap();
    let after = write("after.json", &(other.to_json().unwrap() + "\n"));

    let output = cuda_code(&["match-run", "--record", &before, "--run", &run]);
    assert_output(output, 0, "matched\n", "");
    let output = cuda_code(&["match-records", "--before", &before, "--after", &before]);
    assert_output(output, 0, "comparable\n", "");
    let output = cuda_code(&["match-records", "--before", &before, "--after", &after]);
    assert_output(output, 1, "", "error: differs: target\n");
    let output = cuda_code(&["match-run", "--record", &run, "--run", &run]);
    assert_output(
        output,
        1,
        "",
        "error: record: a machine code record is invalid\n",
    );
}
