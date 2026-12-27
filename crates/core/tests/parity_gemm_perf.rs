//! 行列積の性能の run の 1 セルの枠の確認（spec TASK-1065）。腕は偽の腕で、device には触れない。
//!
//! 枠は 1 プロセスで 1 回しか流せないので、セルの識別名が通る場合は 1 件ごとに子プロセスで確かめる。

use std::cell::Cell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_gate::{DEBUG_LAYER_ENV, GateInputs, SHADER_VALIDATION_ENV};
use fandhe_silicon_core::parity::gemm_inputs::{
    GemmGateRow, GemmInputDtype, generate_f32, reference_for,
};
use fandhe_silicon_core::parity::gemm_perf::{
    MAX_PERF_SUBMISSIONS, PERF_CELL_ENV, PERF_COUNTS_ENV, PERF_OUTPUT_ENV, PERF_REFERENCE_ENV,
    PERF_REFERENCE_SHA256_ENV, PerfBuild, PerfCellError, PerfCellReport, PerfCounts, PerfSeries,
    PerfSubmission, ReferenceReadError, read_reference, run_perf_selected_from_env,
    run_perf_selected_from_lookup,
};
use fandhe_silicon_core::parity::gemm_population::gate_cells;

const CHILD_ENV: &str = "FANDHE_SILICON_GEMM_PERF_TEST_CHILD";
const CELL: &str = "g1-odd37x41x53-f16acc";
const ROW: GemmGateRow = GemmGateRow::Odd37x41x53;
const ELEMENTS: usize = 37 * 41;

/// 子なら場合の番号を返す。
fn child_case() -> Option<usize> {
    std::env::var(CHILD_ENV).ok().and_then(|v| v.parse().ok())
}

/// 同じ試験を新しいプロセスで流し、1 件が通ったことを求める。
fn run_child(name: &str, case: usize) {
    let out = Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", name, "--test-threads=1"])
        .env(CHILD_ENV, case.to_string())
        .env_remove(PERF_CELL_ENV)
        .output()
        .expect("spawn the child test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{name} case {case} failed\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 子では `body` に場合の番号を渡し、親では `0..cases` を順に起動する。
fn in_children(name: &str, cases: usize, body: impl FnOnce(usize)) {
    match child_case() {
        Some(case) => body(case),
        None => (0..cases).for_each(|case| run_child(name, case)),
    }
}

/// 試験ごとの作業のディレクトリ。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "gemm-perf-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("create a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn f32_le(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn u16_le(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn reference_values() -> Vec<f32> {
    let inputs = generate_f32(ROW).unwrap();
    reference_for(ROW, GemmInputDtype::F16Acc, &inputs)
        .unwrap()
        .values()
        .to_vec()
}

/// 通る指定の一式。各試験は 1 つだけを崩して使う。
struct Fixture {
    scratch: Scratch,
    reference: Vec<f32>,
    vars: HashMap<&'static str, OsString>,
}

impl Fixture {
    fn new() -> Self {
        let scratch = Scratch::new();
        let reference = reference_values();
        let bytes = f32_le(&reference);
        let path = scratch.0.join("reference.bin");
        fs::write(&path, &bytes).unwrap();
        let vars = HashMap::from([
            (PERF_CELL_ENV, OsString::from(CELL)),
            (PERF_COUNTS_ENV, "1,2,3".into()),
            (PERF_REFERENCE_ENV, path.into_os_string()),
            (PERF_REFERENCE_SHA256_ENV, hex(&sha256_bytes(&bytes)).into()),
            (PERF_OUTPUT_ENV, scratch.0.join("out.json").into_os_string()),
        ]);
        Self {
            scratch,
            reference,
            vars,
        }
    }

    fn set(&mut self, name: &'static str, value: Option<OsString>) {
        match value {
            Some(v) => self.vars.insert(name, v),
            None => self.vars.remove(name),
        };
    }

    fn output(&self) -> PathBuf {
        self.scratch.0.join("out.json")
    }

    /// 指定どおりの回数と参照どおりの出力を返す偽の腕の結果。
    fn series(&self, counts: PerfCounts, gpu: bool) -> PerfSeries {
        let submissions = (0..counts.total() as u64)
            .map(|i| PerfSubmission {
                submit_complete_ns: 100 + i,
                encode_ns: 10 + i,
                gpu_ns: gpu.then_some(50 + i),
            })
            .collect();
        PerfSeries {
            submissions,
            readback_ns: 7,
            output: self.reference.clone(),
            kernel_sha256: sha256_bytes(b"kernel"),
            device_name: "stub device".to_owned(),
        }
    }

    /// release で流す。`edit` は腕の戻り値を崩す。戻り値の 2 つ目は腕の呼び出しの回数。
    fn run(
        &self,
        edit: impl FnOnce(&mut PerfSeries),
    ) -> (Result<PerfCellReport, PerfCellError<String>>, usize) {
        self.run_as(PerfBuild::Release, edit)
    }

    fn run_as(
        &self,
        build: PerfBuild,
        edit: impl FnOnce(&mut PerfSeries),
    ) -> (Result<PerfCellReport, PerfCellError<String>>, usize) {
        let calls = Cell::new(0);
        let result = run_perf_selected_from_lookup(
            |name| self.vars.get(name).cloned(),
            build,
            |_, _, counts| {
                calls.set(calls.get() + 1);
                let mut series = self.series(counts, true);
                edit(&mut series);
                Ok(series)
            },
        );
        (result, calls.get())
    }
}

/// 環境変数の名前を受けて、セルの識別名だけを返す。
fn only_cell(value: OsString) -> impl Fn(&str) -> Option<OsString> {
    move |name| (name == PERF_CELL_ENV).then(|| value.clone())
}

fn never(
    _: fandhe_silicon_core::parity::gemm_population::GemmGateCell,
    _: &GateInputs,
    _: PerfCounts,
) -> Result<PerfSeries, Infallible> {
    panic!("the arm must not be called")
}

#[test]
fn unselected_does_not_call_arm() {
    if child_case().is_some() {
        let e = run_perf_selected_from_env(PerfBuild::Release, never).unwrap_err();
        assert!(matches!(e, PerfCellError::NotSelected));
        return;
    }
    let e = run_perf_selected_from_lookup(|_| None, PerfBuild::Release, never).unwrap_err();
    assert!(matches!(e, PerfCellError::NotSelected));
    run_child("unselected_does_not_call_arm", 0);
}

#[test]
fn invalid_selection_does_not_echo_value() {
    let long = "x".repeat(65);
    let values: Vec<OsString> = vec!["".into(), "secret-cell".into(), long.into()];
    #[cfg(unix)]
    let values = {
        let mut values = values;
        values.push(std::os::unix::ffi::OsStringExt::from_vec(vec![0xff, b'z']));
        values
    };
    for value in values {
        let e =
            run_perf_selected_from_lookup(only_cell(value), PerfBuild::Release, never).unwrap_err();
        assert!(matches!(e, PerfCellError::InvalidSelection));
        for text in [e.to_string(), format!("{e:?}")] {
            assert!(!text.contains("secret") && !text.contains("xxx"));
        }
    }
}

#[test]
fn only_the_twenty_cells_are_accepted() {
    let cells = gate_cells();
    if child_case().is_none() {
        assert_eq!(cells.iter().filter(|c| c.is_supplementary()).count(), 20);
    }
    in_children("only_the_twenty_cells_are_accepted", cells.len(), |case| {
        let cell = cells[case];
        // debug を渡すので、当たるセルは次の検査で止まる。
        let e = run_perf_selected_from_lookup(only_cell(cell.id().into()), PerfBuild::Debug, never)
            .unwrap_err();
        let arm = ["g1", "g2", "g5", "g7"].contains(&cell.arm().name());
        if arm && cell.dtype() == GemmInputDtype::F16Acc {
            assert!(matches!(e, PerfCellError::DebugBuild), "{}", cell.id());
        } else {
            assert!(matches!(e, PerfCellError::UnsupportedCell), "{}", cell.id());
        }
    });
}

#[test]
fn debug_build_is_rejected() {
    in_children("debug_build_is_rejected", 1, |_| {
        let f = Fixture::new();
        let (r, calls) = f.run_as(PerfBuild::Debug, |_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::DebugBuild));
        assert_eq!(calls, 0);
        assert!(!f.output().exists());
    });
}

#[test]
fn validation_layer_must_be_off() {
    let values: [(Option<&str>, bool); 5] = [
        (None, true),
        (Some("0"), true),
        (Some("1"), false),
        (Some("00"), false),
        (Some(""), false),
    ];
    let names = [DEBUG_LAYER_ENV, SHADER_VALIDATION_ENV];
    let cases = names.len() * values.len();
    in_children("validation_layer_must_be_off", cases, |case| {
        let name = names[case / values.len()];
        let (value, passes) = values[case % values.len()];
        let mut f = Fixture::new();
        f.set(name, value.map(OsString::from));
        // 回数を不正にして、この検査を通ったかを次の検査の結果で見る。
        f.set(PERF_COUNTS_ENV, Some("bad".into()));
        let (r, calls) = f.run(|_| {});
        match r.unwrap_err() {
            PerfCellError::InvalidCounts => assert!(passes),
            PerfCellError::ValidationLayerEnabled => assert!(!passes),
            other => panic!("unexpected: {other:?}"),
        }
        assert_eq!(calls, 0);
    });
}

#[test]
fn counts_are_parsed_strictly() {
    if child_case().is_some() {
        let mut f = Fixture::new();
        f.set(PERF_COUNTS_ENV, None);
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::InvalidCounts));
        assert_eq!(calls, 0);
        return;
    }
    let c = PerfCounts::parse("1,20,30").unwrap();
    assert_eq!(
        (c.cold(), c.warmup(), c.measured(), c.total()),
        (1, 20, 30, 51)
    );
    assert!(PerfCounts::parse("0,0,1").is_some());
    assert!(PerfCounts::parse("0,0,4096").is_some());
    for bad in [
        "",
        "1,2",
        "1,2,3,4",
        "1,2,3,",
        " 1,2,3",
        "1, 2,3",
        "+1,2,3",
        "-1,2,3",
        "01,2,3",
        "1,00,3",
        "1,2,00003",
        "1,2,0",
        "1,0,4096",
        "a,2,3",
        "１,2,3",
    ] {
        assert!(PerfCounts::parse(bad).is_none(), "{bad:?}");
    }
    assert!(PerfCounts::new(0, 0, MAX_PERF_SUBMISSIONS).is_some());
    assert!(PerfCounts::new(1, 0, MAX_PERF_SUBMISSIONS).is_none());
    assert!(PerfCounts::new(1, 1, 0).is_none());
    assert!(PerfCounts::new(usize::MAX, 1, 1).is_none());
    run_child("counts_are_parsed_strictly", 0);
}

#[test]
fn relative_paths_are_rejected() {
    let names = [PERF_REFERENCE_ENV, PERF_OUTPUT_ENV];
    let values = [Some("relative.bin"), Some(""), None];
    let cases = names.len() * values.len();
    in_children("relative_paths_are_rejected", cases, |case| {
        let mut f = Fixture::new();
        f.set(
            names[case / values.len()],
            values[case % values.len()].map(OsString::from),
        );
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::InvalidPath));
        assert_eq!(calls, 0);
    });
}

#[test]
fn existing_output_is_not_overwritten() {
    let cases = if cfg!(unix) { 2 } else { 1 };
    in_children("existing_output_is_not_overwritten", cases, |case| {
        let f = Fixture::new();
        let target = f.scratch.0.join("absent");
        if case == 0 {
            fs::write(f.output(), "keep").unwrap();
        } else {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, f.output()).unwrap();
        }
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::OutputExists));
        assert_eq!(calls, 0);
        if case == 0 {
            assert_eq!(fs::read_to_string(f.output()).unwrap(), "keep");
        }
        assert!(!target.exists());
    });
}

#[test]
fn reference_length_is_checked_before_digest() {
    let f = Fixture::new();
    let path = f.scratch.0.join("short.bin");
    fs::write(&path, [0_u8; 8]).unwrap();
    if child_case().is_some() {
        let mut f = f;
        f.set(PERF_REFERENCE_ENV, Some(path.into_os_string()));
        f.set(PERF_REFERENCE_SHA256_ENV, Some("not-hex".into()));
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::ReferenceLength));
        assert_eq!(calls, 0);
        return;
    }
    assert_eq!(
        read_reference(&path, ROW, [0; 32]),
        Err(ReferenceReadError::Length)
    );
    let mut long = f32_le(&f.reference);
    long.push(0);
    fs::write(&path, long).unwrap();
    assert_eq!(
        read_reference(&path, ROW, [0; 32]),
        Err(ReferenceReadError::Length)
    );
    assert_eq!(
        read_reference(&f.scratch.0, ROW, [0; 32]),
        Err(ReferenceReadError::Unreadable)
    );
    assert_eq!(
        read_reference(&f.scratch.0.join("absent"), ROW, [0; 32]),
        Err(ReferenceReadError::Unreadable)
    );
    run_child("reference_length_is_checked_before_digest", 0);
}

#[test]
fn reference_digest_mismatch_is_rejected() {
    if let Some(case) = child_case() {
        let mut f = Fixture::new();
        let good = f.vars[PERF_REFERENCE_SHA256_ENV]
            .to_str()
            .unwrap()
            .to_owned();
        let wrong = [
            Some("0".repeat(64)),
            Some(good.to_uppercase()),
            Some(good[..63].to_owned()),
            None,
        ];
        f.set(
            PERF_REFERENCE_SHA256_ENV,
            wrong[case].clone().map(OsString::from),
        );
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::ReferenceDigest));
        assert_eq!(calls, 0);
        assert!(!f.output().exists());
        return;
    }
    let f = Fixture::new();
    let path = f.scratch.0.join("reference.bin");
    assert_eq!(
        read_reference(&path, ROW, [0; 32]),
        Err(ReferenceReadError::Digest)
    );
    let digest = sha256_bytes(&f32_le(&f.reference));
    let got = read_reference(&path, ROW, digest).unwrap();
    assert_eq!(f32_le(&got), f32_le(&f.reference));
    (0..4).for_each(|case| run_child("reference_digest_mismatch_is_rejected", case));
}

#[test]
fn arm_error_is_propagated_and_no_file_is_written() {
    in_children("arm_error_is_propagated_and_no_file_is_written", 1, |_| {
        let f = Fixture::new();
        let e = run_perf_selected_from_lookup(
            |name| f.vars.get(name).cloned(),
            PerfBuild::Release,
            |_, _, _| Err::<PerfSeries, _>("boom".to_owned()),
        )
        .unwrap_err();
        assert!(matches!(e, PerfCellError::Arm(ref m) if m == "boom"));
        assert!(!f.output().exists());
    });
}

#[test]
fn file_created_while_arm_runs_is_not_overwritten() {
    in_children("file_created_while_arm_runs_is_not_overwritten", 1, |_| {
        let f = Fixture::new();
        let (r, calls) = f.run(|_| fs::write(f.output(), "keep").unwrap());
        assert!(matches!(r.unwrap_err(), PerfCellError::WriteFailed));
        assert_eq!(calls, 1);
        assert_eq!(fs::read_to_string(f.output()).unwrap(), "keep");
    });
}

/// 腕の戻り値を崩した場合の結果を返し、ファイルが無いことを確かめる。
fn rejected(edit: impl FnOnce(&mut PerfSeries)) -> PerfCellError<String> {
    let f = Fixture::new();
    let (r, calls) = f.run(edit);
    assert_eq!(calls, 1);
    assert!(!f.output().exists());
    r.unwrap_err()
}

#[test]
fn submission_count_must_match() {
    in_children("submission_count_must_match", 2, |case| {
        let e = rejected(|s| {
            if case == 0 {
                s.submissions.pop();
            } else {
                s.submissions.push(s.submissions[0]);
            }
        });
        assert!(matches!(e, PerfCellError::SubmissionCount));
    });
}

#[test]
fn mixed_gpu_times_are_rejected() {
    in_children("mixed_gpu_times_are_rejected", 1, |_| {
        let e = rejected(|s| s.submissions[1].gpu_ns = None);
        assert!(matches!(e, PerfCellError::GpuTimeMixed));
    });
}

#[test]
fn wrong_output_length_is_rejected() {
    in_children("wrong_output_length_is_rejected", 2, |case| {
        let e = rejected(|s| {
            if case == 0 {
                s.output.pop();
            } else {
                s.output.push(0.0);
            }
        });
        assert!(matches!(e, PerfCellError::OutputLength));
    });
}

#[test]
fn perturbed_output_is_reported_not_rejected() {
    in_children("perturbed_output_is_reported_not_rejected", 1, |_| {
        let f = Fixture::new();
        let (r, _) = f.run(|s| s.output[0] += 1.0);
        let r = r.unwrap();
        assert_eq!(r.comparison().compared(), ELEMENTS);
        assert_eq!(r.comparison().exceeded(), 1);
        assert_eq!(r.bit_mismatches(), 1);
        assert_ne!(r.output_sha256(), r.reference_sha256());
        assert!(f.output().exists());
    });
}

/// 期待の 1 行を、枠と別に組み立てる。
fn expected_line(f: &Fixture, gpu: bool, device_name: &str) -> String {
    let half = generate_f32(ROW).unwrap().to_binary16().unwrap();
    let rows: Vec<String> = (0..6)
        .map(|i| {
            let gpu = if gpu {
                (50 + i).to_string()
            } else {
                "null".to_owned()
            };
            format!("[{},{},{gpu}]", 100 + i, 10 + i)
        })
        .collect();
    let output = hex(&sha256_bytes(&f32_le(&f.reference)));
    [
        r#"{"schema":"gemm-perf-cell/1","cell":""#,
        CELL,
        r#"","build":"release","counts":{"cold":1,"warmup":2,"measured":3},"submissions":["#,
        &rows.join(","),
        r#"],"readback_ns":7,"compared":1517,"exceeded":0,"non_finite":0,"bit_mismatches":0,"output_sha256":""#,
        &output,
        r#"","reference_sha256":""#,
        &output,
        r#"","input_a_sha256":""#,
        &hex(&sha256_bytes(&u16_le(half.a()))),
        r#"","input_b_sha256":""#,
        &hex(&sha256_bytes(&u16_le(half.b()))),
        r#"","kernel_sha256":""#,
        &hex(&sha256_bytes(b"kernel")),
        r#"","device_name":""#,
        device_name,
        r#""}"#,
    ]
    .concat()
}

#[test]
fn json_line_has_the_fixed_keys_in_order() {
    let longest = "d".repeat(128);
    let accepted = [(true, "stub device"), (false, longest.as_str())];
    let too_long = "d".repeat(129);
    let refused = ["", too_long.as_str(), "a\"b", "a\\b", "a\nb", "é"];
    let cases = accepted.len() + refused.len();
    in_children("json_line_has_the_fixed_keys_in_order", cases, |case| {
        let Some(&(gpu, name)) = accepted.get(case) else {
            let name = refused[case - accepted.len()];
            let e = rejected(|s| s.device_name = name.to_owned());
            assert!(matches!(e, PerfCellError::DeviceName));
            return;
        };
        let f = Fixture::new();
        let (r, _) = f.run(|s| {
            s.device_name = name.to_owned();
            if !gpu {
                s.submissions.iter_mut().for_each(|x| x.gpu_ns = None);
            }
        });
        let line = r.unwrap().to_json_line();
        assert_eq!(line, expected_line(&f, gpu, name));
        assert!(line.is_ascii());
        assert_eq!(fs::read_to_string(f.output()).unwrap(), format!("{line}\n"));
    });
}

#[test]
fn unreadable_reference_is_rejected() {
    in_children("unreadable_reference_is_rejected", 1, |_| {
        let mut f = Fixture::new();
        let absent = f.scratch.0.join("absent.bin");
        f.set(PERF_REFERENCE_ENV, Some(absent.into_os_string()));
        let (r, calls) = f.run(|_| {});
        assert!(matches!(r.unwrap_err(), PerfCellError::ReferenceUnreadable));
        assert_eq!(calls, 0);
        assert!(!f.output().exists());
    });
}

/// 2 つの検査に同時に落ちる指定で、`docs/gemm-perf.md` の順の先の検査が返ることを確かめる。
#[test]
fn earlier_check_wins() {
    in_children("earlier_check_wins", 7, |case| {
        let mut f = Fixture::new();
        let mut build = PerfBuild::Release;
        match case {
            // 2 度目の拒否と、受けるセルか。
            0 => {
                f.run(|_| {}).0.unwrap();
                fs::remove_file(f.output()).unwrap();
                let other = gate_cells()
                    .iter()
                    .find(|c| !c.is_supplementary())
                    .unwrap()
                    .id();
                f.set(PERF_CELL_ENV, Some(other.into()));
            }
            // ビルドの種類と、検証レイヤー。
            1 => {
                build = PerfBuild::Debug;
                f.set(DEBUG_LAYER_ENV, Some("1".into()));
            }
            // 回数と、パス。
            2..=4 => {
                f.set(PERF_COUNTS_ENV, Some("bad".into()));
                match case {
                    2 => f.set(PERF_REFERENCE_ENV, Some("relative.bin".into())),
                    3 => f.set(PERF_OUTPUT_ENV, Some("relative.json".into())),
                    _ => fs::write(f.output(), "keep").unwrap(),
                }
            }
            // 結果のパスと、参照の読み込み。
            _ => {
                let absent = f.scratch.0.join("absent.bin");
                f.set(PERF_REFERENCE_ENV, Some(absent.into_os_string()));
                if case == 5 {
                    f.set(PERF_OUTPUT_ENV, Some("relative.json".into()));
                } else {
                    fs::write(f.output(), "keep").unwrap();
                }
            }
        }
        let (r, calls) = f.run_as(build, |_| {});
        let e = r.unwrap_err();
        let expected = match case {
            0 => matches!(e, PerfCellError::AlreadyRanInProcess),
            1 => matches!(e, PerfCellError::DebugBuild),
            2..=4 => matches!(e, PerfCellError::InvalidCounts),
            5 => matches!(e, PerfCellError::InvalidPath),
            _ => matches!(e, PerfCellError::OutputExists),
        };
        assert!(expected, "case {case}: {e:?}");
        assert_eq!(calls, 0);
    });
}

#[test]
fn second_run_in_process_is_rejected() {
    in_children("second_run_in_process_is_rejected", 1, |_| {
        let f = Fixture::new();
        let (first, first_calls) = f.run(|_| {});
        first.unwrap();
        fs::remove_file(f.output()).unwrap();
        let (second, second_calls) = f.run(|_| {});
        assert!(matches!(
            second.unwrap_err(),
            PerfCellError::AlreadyRanInProcess
        ));
        assert_eq!(first_calls + second_calls, 1);
        assert!(!f.output().exists());
    });
}
