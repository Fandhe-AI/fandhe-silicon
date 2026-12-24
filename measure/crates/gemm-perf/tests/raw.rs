//! 1 セルの結果の 1 行の読みの試験（TASK-1065 のポインタ）。腕は参照を返す偽の腕で、device には触れない。

mod common;

use std::convert::Infallible;
use std::ffi::OsString;
use std::sync::OnceLock;

use common::work_dir;
use fandhe_silicon_core::parity::gemm_inputs::GemmGateRow;
use fandhe_silicon_core::parity::gemm_perf::{
    PERF_CELL_ENV, PERF_COUNTS_ENV, PERF_OUTPUT_ENV, PERF_REFERENCE_ENV, PERF_REFERENCE_SHA256_ENV,
    PerfBuild, PerfCellReport, PerfSeries, PerfSubmission, read_reference,
    run_perf_selected_from_lookup,
};
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::raw::parse;
use measure_gemm_perf::reference::write_references;

const CELL: &str = "g1-odd37x41x53-f16acc";

/// 枠は 1 プロセスに 1 回だけ流せるので、書いた行と結果を共有する。
fn written() -> &'static (String, PerfCellReport) {
    static WRITTEN: OnceLock<(String, PerfCellReport)> = OnceLock::new();
    WRITTEN.get_or_init(|| {
        let dir = work_dir("raw");
        let row = GemmGateRow::ALL
            .into_iter()
            .find(|r| r.name() == "odd37x41x53")
            .unwrap();
        let file = write_references(&dir, &[row]).unwrap().remove(0);
        let output = dir.join("cell.json");
        let digest: String = file.sha256.iter().map(|b| format!("{b:02x}")).collect();
        let pairs: [(&str, OsString); 5] = [
            (PERF_CELL_ENV, CELL.into()),
            (PERF_COUNTS_ENV, "1,2,3".into()),
            (PERF_REFERENCE_ENV, file.path.clone().into_os_string()),
            (PERF_REFERENCE_SHA256_ENV, digest.into()),
            (PERF_OUTPUT_ENV, output.clone().into_os_string()),
        ];
        let lookup = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.clone())
        };
        let report = run_perf_selected_from_lookup(lookup, PerfBuild::Release, |_, _, counts| {
            Ok::<_, Infallible>(PerfSeries {
                submissions: (0..counts.total() as u64)
                    .map(|i| PerfSubmission {
                        submit_complete_ns: 100 + i,
                        encode_ns: 10 + i,
                        gpu_ns: None,
                    })
                    .collect(),
                readback_ns: 7,
                output: read_reference(&file.path, row, file.sha256).unwrap(),
                kernel_sha256: [0x5a; 32],
                device_name: "fake device".to_owned(),
            })
        })
        .unwrap();
        (std::fs::read_to_string(output).unwrap(), report)
    })
}

fn assert_rejected(line: &str) {
    assert_ne!(line, written().0, "the edit did not apply");
    assert!(
        matches!(parse(line.as_bytes()), Err(ToolError::Record(_))),
        "{line}"
    );
}

#[test]
fn raw_line_round_trips_from_the_core_report() {
    let (line, report) = written();
    let raw = parse(line.as_bytes()).unwrap();
    assert_eq!(raw.cell, report.cell());
    assert_eq!(raw.counts, report.counts());
    assert_eq!(raw.submissions, report.submissions());
    assert_eq!(raw.readback_ns, report.readback_ns());
    assert_eq!(raw.compared, report.comparison().compared() as u64);
    assert_eq!(raw.exceeded, 0);
    assert_eq!(raw.non_finite, 0);
    assert_eq!(raw.bit_mismatches, 0);
    assert_eq!(raw.output_sha256, report.output_sha256());
    assert_eq!(raw.reference_sha256, report.reference_sha256());
    assert_eq!(
        [raw.input_a_sha256, raw.input_b_sha256],
        report.input_sha256()
    );
    assert_eq!(raw.kernel_sha256, report.kernel_sha256());
    assert_eq!(raw.device_name, report.device_name());
    // GPU の時間が全部の投入にある形も読める。
    let timed = parse(line.replace(",null]", ",5]").as_bytes()).unwrap();
    assert!(timed.submissions.iter().all(|s| s.gpu_ns == Some(5)));
}

#[test]
fn raw_line_with_a_changed_key_is_rejected() {
    let line = &written().0;
    for key in [
        "schema",
        "cell",
        "build",
        "counts",
        "cold",
        "warmup",
        "measured",
        "submissions",
        "readback_ns",
        "compared",
        "exceeded",
        "non_finite",
        "bit_mismatches",
        "output_sha256",
        "reference_sha256",
        "input_a_sha256",
        "input_b_sha256",
        "kernel_sha256",
        "device_name",
    ] {
        assert_rejected(&line.replacen(&format!("\"{key}\":"), &format!("\"{key}_\":"), 1));
    }
    let edits = [
        (
            "\"exceeded\":0,\"non_finite\":0",
            "\"non_finite\":0,\"exceeded\":0",
        ),
        ("\"compared\":", "\"extra\":0,\"compared\":"),
        ("gemm-perf-cell/1", "gemm-perf-cell/2"),
        ("\"release\"", "\"debug\""),
        (CELL, "g1-odd37x41x53-f32"),
        ("\"measured\":3", "\"measured\":4"),
        ("\"measured\":3", "\"measured\":0"),
        ("[100,10,null]", "[100,10,1]"),
        ("[100,10,null]", "[100,10]"),
        ("\"readback_ns\":7", "\"readback_ns\":7.5"),
        ("fake device", "fake \\u0022device"),
        ("\"fake device\"", "\"\""),
        ("\"kernel_sha256\":\"5a", "\"kernel_sha256\":\"5A"),
    ];
    for (from, to) in edits {
        assert_rejected(&line.replacen(from, to, 1));
    }
    assert_rejected(&line.replace("fake device", &"d".repeat(129)));
}

#[test]
fn compared_count_other_than_the_output_size_is_rejected() {
    let (line, report) = written();
    let size = report.comparison().compared();
    for count in [0, size - 1, size + 1] {
        assert_rejected(&line.replacen(
            &format!("\"compared\":{size},"),
            &format!("\"compared\":{count},"),
            1,
        ));
    }
}
