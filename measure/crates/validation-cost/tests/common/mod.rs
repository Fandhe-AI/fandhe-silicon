//! 測定の行の見本から作る、作り物の試験の出力と記録。値は計測の結果ではない。
#![allow(dead_code)]

#[path = "../../../perf/tests/common/mod.rs"]
mod work;

use std::fs;
use std::path::{Path, PathBuf};

use measure_validation_cost::error::ToolError;
use measure_validation_cost::runrecord::{RecordConfig, write_run_records};
pub use work::WorkDir;

/// 書く側の試験と共有する見本。`memory`・`enabled`・run 1。
pub const EXAMPLE: &str = include_str!("../../../../../docs/validation-cost-line.example.json");

/// 見本の測り始め（UTC の秒）。2000-01-01T00:02:00Z。
pub const START: u64 = 946_684_920;

/// 1 か所だけの置き換え。
pub fn replaced(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from}");
    text.replace(from, to)
}

/// 1 つの子の、計測の区間の中央値（ns）。
#[derive(Debug, Clone, Copy)]
pub struct Times {
    pub create: u64,
    pub submit: u64,
    pub gpu: u64,
}

/// 腕と run ごとの中央値。run の間の中央値は最小・最大・平均・run の順のどれとも違い、腕の比は割り切れない。
pub fn times(arm: &str, run: u64) -> Times {
    let submit = match arm {
        "plain" => [30, 70, 10, 90, 31, 11],
        "loaded" => [47, 120, 20, 95, 50, 41],
        _ => [300, 40, 98, 60, 180, 100],
    }[run as usize - 1];
    Times {
        create: 100 + submit,
        submit,
        gpu: 2 * submit + 1,
    }
}

/// 見本の作る時間の並び。
pub fn example_creations() -> String {
    let start = EXAMPLE.find("\"creation_ns\":[").unwrap();
    let rest = &EXAMPLE[start..];
    rest[..=rest.find(']').unwrap()].to_owned()
}

/// 中央値が `m` で、平均・最小・最大が違う 20 個。最初の 1 回は 9999。
fn creations(m: u64) -> String {
    let measured = (0..10).flat_map(|i| [m + 1 + 20 * i, m - 1 - i]);
    let all: Vec<String> = std::iter::once(9999)
        .chain(measured)
        .map(|ns| ns.to_string())
        .collect();
    format!("\"creation_ns\":[{}]", all.join(","))
}

/// 計測の 3 回の投入。中央値は 3 番目で、平均・最小・最大と違う。
pub fn measured(times: Times) -> String {
    let Times { submit, gpu, .. } = times;
    format!(
        "[{},{}],[{},{}],[{submit},{gpu}]",
        submit + 40,
        gpu + 9,
        submit.saturating_sub(1),
        gpu.saturating_sub(1),
    )
}

/// 見本の組・時刻・時間を差し替えた 1 行。`at` は測り始めからの順で、1 つの子は 30 秒。
pub fn line(kernel: &str, arm: &str, run: u64, at: u64) -> String {
    let started = START + 30 * at;
    let (elements, launch) = match kernel {
        "memory" => ("1048576", "946684919000000001"),
        _ => ("65536", "946684919000000002"),
    };
    let mut text = EXAMPLE.trim_end().to_owned();
    for (from, to) in [
        (
            "\"kernel\":\"memory\",\"arm\":\"enabled\",\"run\":1,".to_owned(),
            format!("\"kernel\":\"{kernel}\",\"arm\":\"{arm}\",\"run\":{run},"),
        ),
        ("946684919000000001".to_owned(), launch.to_owned()),
        ("1048576".to_owned(), elements.to_owned()),
        (
            "\"started_unix_s\":946684920,\"ended_unix_s\":946684950".to_owned(),
            format!(
                "\"started_unix_s\":{started},\"ended_unix_s\":{}",
                started + 30
            ),
        ),
        (example_creations(), creations(times(arm, run).create)),
        ("[12,3],[13,4],[14,5]".to_owned(), measured(times(arm, run))),
    ] {
        text = replaced(&text, &from, &to);
    }
    text
}

/// `kernel` の 18 の行。`first` は最初の子の順。
pub fn kernel_lines(kernel: &str, first: u64) -> Vec<String> {
    let mut lines = Vec::new();
    for lap in 0..3 {
        for (run, arms) in [
            (2 * lap + 1, ["plain", "loaded", "enabled"]),
            (2 * lap + 2, ["enabled", "loaded", "plain"]),
        ] {
            for arm in arms {
                lines.push(line(kernel, arm, run, first + lines.len() as u64));
            }
        }
    }
    lines
}

/// 測定の行を、試験の出力の形にする。
pub fn log(lines: &[String]) -> String {
    let marked: Vec<String> = lines
        .iter()
        .map(|line| format!("validation-cost: {line}"))
        .collect();
    format!(
        "\nrunning 1 test\ntest a::b ... {}\nok\n\ntest result: ok. 1 passed\n",
        marked.join("\n")
    )
}

/// `scripts/metal-session.sh probe` の形の出力。
pub fn probe(utc: &str) -> String {
    format!(
        "{{\"utc\":\"{utc}\",\"power_source\":\"ac\",\"low_power_mode\":false,\
        \"thermal_warning\":false,\"loadavg\":[0.5,1,2],\"unavailable\":[]}}"
    )
}

/// 記録を書く指定。`dir` の下に入力のファイルと `runs/` を作る。
pub fn config(dir: &Path, lines: &[String]) -> RecordConfig {
    let write = |name: &str, text: &str| -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        path
    };
    let runs_dir = dir.join("runs");
    let mut builder = fs::DirBuilder::new();
    // 形の検査は、ほかの人が書けるディレクトリの記録を断る。umask によらず自分だけにする。
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&runs_dir).unwrap();
    RecordConfig {
        log: write("log", &log(lines)),
        runs_dir,
        probe_before: write("before", &probe("2000-01-01T00:02:00Z")),
        probe_after: write("after", &probe("2000-01-01T01:00:00Z")),
        session_ref: "example-session".into(),
        run_prefix: "example".into(),
        cpu: "Example CPU".into(),
        rustc_version: "0.0.0".into(),
        metal_toolchain: "0.1".into(),
        lockfile: write("lock", "example"),
        features: vec!["backend-metal".into(), "shader-validation".into()],
    }
}

/// `lines` から書いた記録。ファイルの名前の順。
pub fn records(tag: &str, lines: &[String]) -> Result<Vec<(String, String)>, ToolError> {
    let work = WorkDir::new(tag);
    let config = config(work.path(), lines);
    write_run_records(&config)?;
    let mut found: Vec<(String, String)> = fs::read_dir(&config.runs_dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(path).unwrap())
        })
        .collect();
    found.sort();
    Ok(found)
}
