//! 回の流れの試験の用意。偽の子と偽の probe は `/bin/sh` のスクリプトで、device には触れない。

use std::convert::Infallible;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_gate::{GateOutput, ValidationLayerSetting, run_cell};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, generate_f32, reference_for};
use fandhe_silicon_core::parity::gemm_perf::{
    PERF_CELL_ENV, PERF_COUNTS_ENV, PERF_OUTPUT_ENV, PERF_REFERENCE_ENV, PERF_REFERENCE_SHA256_ENV,
    PerfBuild, PerfCounts, PerfSeries, PerfSubmission, read_reference,
    run_perf_selected_from_lookup,
};
use fandhe_silicon_core::parity::gemm_population::GemmGateCell;
use measure_gemm_perf::error::ToolError;
use measure_gemm_perf::plan::{PlanKind, PlanSpec, build_plan};
use measure_gemm_perf::reference::write_references;
use measure_gemm_perf::session::{SessionConfig, SessionSummary, run_session};

use crate::common::work_dir;

pub const ROW: &str = "odd37x41x53";
pub const ARM_NAMES: [&str; 4] = ["g1", "g2", "g5", "g7"];
const METALLIB: [u8; 32] = [0x33; 32];

/// 書いた直後のスクリプトの起動がぶつからないよう、全部の試験を直列にする。
static SERIAL: Mutex<()> = Mutex::new(());

pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn hex(digest: &[u8; 32]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn cell_id(arm: &str) -> String {
    format!("{arm}-{ROW}-f16acc")
}

fn row() -> GemmGateRow {
    GemmGateRow::ALL
        .into_iter()
        .find(|r| r.name() == ROW)
        .unwrap()
}

/// core の枠を偽の腕で 1 回だけ流して書いた `g1` の行（枠は 1 プロセスに 1 回）。
fn template() -> &'static str {
    static TEMPLATE: OnceLock<String> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let dir = work_dir("template");
        let file = write_references(&dir, &[row()]).unwrap().remove(0);
        let output = dir.join("cell.json");
        let pairs: [(&str, OsString); 5] = [
            (PERF_CELL_ENV, cell_id("g1").into()),
            (PERF_COUNTS_ENV, "1,2,3".into()),
            (PERF_REFERENCE_ENV, file.path.clone().into_os_string()),
            (PERF_REFERENCE_SHA256_ENV, hex(&file.sha256).into()),
            (PERF_OUTPUT_ENV, output.clone().into_os_string()),
        ];
        let lookup = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.clone())
        };
        run_perf_selected_from_lookup(lookup, PerfBuild::Release, |_, _, counts| {
            Ok::<_, Infallible>(PerfSeries {
                submissions: (0..counts.total() as u64)
                    .map(|i| PerfSubmission {
                        submit_complete_ns: 100 + i,
                        encode_ns: 10 + i,
                        gpu_ns: None,
                    })
                    .collect(),
                readback_ns: 7,
                output: read_reference(&file.path, row(), file.sha256).unwrap(),
                kernel_sha256: [0x5a; 32],
                device_name: "fake device".to_owned(),
            })
        })
        .unwrap();
        fs::read_to_string(output).unwrap()
    })
}

/// 腕の名前の行の結果の行。カーネルの sha256 と `gpu_ns` の有無を腕に合わせる。
fn cell_line(arm: &str, kernel: &[u8; 32]) -> String {
    let line = template()
        .replace(&cell_id("g1"), &cell_id(arm))
        .replace(&hex(&[0x5a; 32]), &hex(kernel));
    if arm == "g5" || arm == "g7" {
        line.replace(",null]", ",5]")
    } else {
        line
    }
}

/// 門の run の 1 セル分の 2 行。
pub fn gate_block(arm: &str, kernel: &[u8; 32]) -> String {
    let cell = GemmGateCell::from_id(&cell_id("g1")).unwrap();
    let inputs = generate_f32(cell.row()).unwrap();
    let reference = reference_for(cell.row(), cell.dtype(), &inputs)
        .unwrap()
        .values()
        .to_vec();
    let setting = ValidationLayerSetting::from_lookup(|_| Some(OsString::from("1")));
    let line = run_cell(cell, setting, |_| {
        Ok::<_, Infallible>(GateOutput::F32(reference.clone()))
    })
    .unwrap()
    .to_string()
    .replace(&cell_id("g1"), &cell_id(arm));
    let prefix = if arm == "g7" { "metallib" } else { "source" };
    format!("{line}\n{prefix}_sha256={}\n", hex(kernel))
}

fn write_script(path: &Path, body: &str) {
    let _ = fs::remove_file(path);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(path)
        .unwrap()
        .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .unwrap();
}

/// 断面を 1 つ出す本文。
pub fn probe_output(power: &str, low_power: bool, thermal: bool) -> String {
    format!(
        r#"printf '{{"utc":"%s","power_source":"{power}","low_power_mode":{low_power},"thermal_warning":{thermal},"loadavg":[1.5,0.25,0.5],"unavailable":[]}}\n' "$(/bin/date -u +%Y-%m-%dT%H:%M:%SZ)""#
    )
}

/// 1 回の流れの用意。行は [`ROW`] だけ。
pub struct Fixture {
    pub dir: PathBuf,
    pub config: SessionConfig,
}

impl Fixture {
    pub fn new(tag: &str, kind: PlanKind) -> Self {
        let dir = work_dir(tag);
        for name in ["session", "session/runs", "reference", "lines"] {
            fs::create_dir(dir.join(name)).unwrap();
        }
        write_references(&dir.join("reference"), &[row()]).unwrap();
        fs::write(dir.join("one.src"), "first source\n").unwrap();
        fs::write(dir.join("two.src"), "second source\n").unwrap();
        let wgsl_sha256 = sha256_bytes(b"first source\n");
        let msl_sha256 = sha256_bytes(b"second source\n");
        let mut log = String::new();
        for (arm, kernel) in
            ARM_NAMES
                .into_iter()
                .zip([wgsl_sha256, wgsl_sha256, msl_sha256, METALLIB])
        {
            log.push_str(&gate_block(arm, &kernel));
            fs::write(Self::line_path(&dir, arm), cell_line(arm, &kernel)).unwrap();
        }
        fs::write(dir.join("gate.log"), log).unwrap();
        let config = SessionConfig {
            session_dir: dir.join("session"),
            plan: dir.join("plan.json"),
            plan_sha256: [0; 32],
            reference_dir: dir.join("reference"),
            gate_log: dir.join("gate.log"),
            wgpu_program: dir.join("wgpu.sh"),
            wgpu_program_sha256: [0; 32],
            metal_program: dir.join("metal.sh"),
            metal_program_sha256: [0; 32],
            wgsl_source: dir.join("one.src"),
            wgsl_sha256,
            msl_source: dir.join("two.src"),
            msl_sha256,
            msl_entry: "entry_name".to_owned(),
            probe_script: dir.join("probe.sh"),
            probe_limit_secs: 60,
            run_prefix: "t".to_owned(),
        };
        let mut fixture = Self { dir, config };
        fixture.set_plan(kind, 60, 0);
        fixture.set_programs("");
        fixture.set_probe(&probe_output("ac", false, false));
        fixture
    }

    fn line_path(dir: &Path, arm: &str) -> PathBuf {
        dir.join("lines").join(format!("{}.json", cell_id(arm)))
    }

    /// 計画を書き直す。
    pub fn set_plan(&mut self, kind: PlanKind, limit_secs: u64, wait_secs: u64) {
        let plan = build_plan(PlanSpec {
            kind,
            counts: PerfCounts::new(1, 2, 3).unwrap(),
            min_taken_runs: 5,
            thermal_wait_secs: wait_secs,
            limits: vec![(row(), limit_secs)],
            rows: vec![row()],
        })
        .unwrap();
        fs::write(&self.config.plan, plan.to_json()).unwrap();
        self.config.plan_sha256 = sha256_bytes(plan.to_json().as_bytes());
    }

    /// 2 つの偽の子を書き直す。`extra` は結果を写す直前に流す。
    pub fn set_programs(&mut self, extra: &str) {
        let body = format!(
            r#"d='{}'
cell="$FANDHE_SILICON_GEMM_PERF_CELL"
printf '%s %s %s\n' "$cell" "${{0##*/}}" "$*" >> "$d/calls.log"
/usr/bin/env > "$d/env-$cell"
{extra}
/bin/cp "$d/lines/$cell.json" "$FANDHE_SILICON_GEMM_PERF_OUTPUT""#,
            self.dir.display()
        );
        write_script(&self.config.wgpu_program, &body);
        write_script(&self.config.metal_program, &body);
        let digest = sha256_bytes(&fs::read(&self.config.wgpu_program).unwrap());
        self.config.wgpu_program_sha256 = digest;
        self.config.metal_program_sha256 = digest;
    }

    /// 偽の probe を書き直す。`body` の前に起動の回数を数える。
    pub fn set_probe(&mut self, body: &str) {
        let body = format!(
            "d='{}'\nprintf 'p\\n' >> \"$d/probe.count\"\n{body}",
            self.dir.display()
        );
        write_script(&self.config.probe_script, &body);
    }

    /// 腕の結果の行の一部を置き換える。
    pub fn edit_line(&self, arm: &str, from: &str, to: &str) {
        let path = Self::line_path(&self.dir, arm);
        let line = fs::read_to_string(&path).unwrap();
        assert!(line.contains(from), "the edit did not apply: {from}");
        fs::write(path, line.replace(from, to)).unwrap();
    }

    /// 流して、結果と標準出力を返す。
    pub fn run(&self) -> (Result<SessionSummary, ToolError>, String) {
        let mut out = Vec::new();
        let result = run_session(&self.config, |_| None, &mut out);
        (result, String::from_utf8(out).unwrap())
    }

    pub fn perf(&self, name: &str) -> PathBuf {
        self.config.session_dir.join("perf").join(name)
    }

    /// 起動した子の「セル ファイル名 引数」の行。
    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("calls.log"))
            .map(|log| log.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// 起動した probe の数。
    pub fn probes(&self) -> usize {
        fs::read_to_string(self.dir.join("probe.count")).map_or(0, |log| log.lines().count())
    }
}
