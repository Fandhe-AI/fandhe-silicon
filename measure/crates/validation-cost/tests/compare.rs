//! run の記録の腕の間の比べ（TASK-1571 のポインタ）。

mod common;

use std::fs;
use std::process::Command;

use common::{Times, WorkDir, config, kernel_lines, measured, records, replaced, times};
use measure_validation_cost::compare::compare;
use measure_validation_cost::error::ToolError;

const INCOMPLETE: ToolError = ToolError::Record(
    "the runs are not r1 to r6 of one prefix for every kernel, arm and measured time",
);
const INVALID: ToolError = ToolError::Record("a run record is invalid");

type Records = Vec<(String, String)>;

fn compared(records: &Records) -> Result<String, ToolError> {
    let files: Vec<Vec<u8>> = records
        .iter()
        .map(|(_, t)| t.clone().into_bytes())
        .collect();
    compare(&files)
}

/// 名前が `name` で終わる記録 1 つを変える。
fn change(records: &mut Records, name: &str, from: &str, to: &str) {
    let mut found = records.iter_mut().filter(|(n, _)| n.ends_with(name));
    let (_, text) = found.next().unwrap();
    assert!(found.next().is_none(), "{name}");
    assert!(text.contains(from), "{from}");
    *text = text.replace(from, to);
}

fn two_kernels() -> Vec<String> {
    [kernel_lines("memory", 0), kernel_lines("arithmetic", 18)].concat()
}

/// `keep` の名前の記録だけ。
fn kept(records: &Records, keep: impl Fn(&str) -> bool) -> Records {
    let kept: Records = records.iter().filter(|(n, _)| keep(n)).cloned().collect();
    assert!(kept.len() < records.len());
    kept
}

/// 期待は手で計算した値。run の値は `common::times`。
#[test]
fn complete_records_give_the_medians_and_the_ratios() {
    let found = records("cost-compare", &kernel_lines("memory", 0)).unwrap();
    let times = |bands: [[&str; 3]; 3], ratios: [u64; 3]| {
        let [plain, loaded, enabled] = bands.map(|[median, min, max]| {
            format!("{{\"median\":{median},\"min\":{min},\"max\":{max}}}")
        });
        let [lp, el, ep] = ratios;
        format!(
            "{{\"plain\":{plain},\"loaded\":{loaded},\"enabled\":{enabled},\
            \"loaded_to_plain_e4\":{lp},\"enabled_to_loaded_e4\":{el},\"enabled_to_plain_e4\":{ep}}}"
        )
    };
    let create = times(
        [
            ["130.5", "110", "190"],
            ["148.5", "120", "220"],
            ["199", "140", "400"],
        ],
        [11_379, 13_401, 15_249],
    );
    let submit = times(
        [
            ["30.5", "10", "90"],
            ["48.5", "20", "120"],
            ["99", "40", "300"],
        ],
        [15_902, 20_412, 32_459],
    );
    let gpu = times(
        [
            ["62", "21", "181"],
            ["98", "41", "241"],
            ["199", "81", "601"],
        ],
        [15_806, 20_306, 32_097],
    );
    let expected = format!(
        "{{\"schema\":\"validation-cost-compare/1\",\"kernels\":[{{\"kernel\":\"memory\",\
        \"runs_per_arm\":6,\"create_ns\":{create},\"submit_ns\":{submit},\"gpu_ns\":{gpu}}}]}}"
    );
    assert_eq!(compared(&found), Ok(expected));
}

#[test]
fn a_ratio_to_zero_is_null() {
    let mut lines = kernel_lines("memory", 0);
    for line in &mut lines {
        for run in 1..=6 {
            let plain = times("plain", run);
            let zero = Times { gpu: 0, ..plain };
            if line.contains(&format!("\"arm\":\"plain\",\"run\":{run},")) {
                *line = replaced(line, &measured(plain), &measured(zero));
            }
        }
    }
    let text = compared(&records("cost-zero", &lines).unwrap()).unwrap();
    let gpu = &text[text.find("\"gpu_ns\"").unwrap()..];
    assert!(
        gpu.starts_with("\"gpu_ns\":{\"plain\":{\"median\":0,\"min\":0,\"max\":0},"),
        "{gpu}"
    );
    assert!(
        gpu.contains(
            "\"loaded_to_plain_e4\":null,\"enabled_to_loaded_e4\":20306,\"enabled_to_plain_e4\":null"
        ),
        "{gpu}"
    );
}

/// 比べる条件ごとに、1 つの記録だけを変えた集まりを断る。
#[test]
fn every_condition_must_be_the_same_in_all_records() {
    let found = records("cost-differs", &kernel_lines("memory", 0)).unwrap();
    for (from, to, condition) in [
        ("\"mac-mini\"", "\"node-a\"", "machine"),
        ("example-session", "other-session", "session_ref"),
        (
            "\"gpu\":\"Example GPU\"",
            "\"gpu\":\"Other GPU\"",
            "environment.gpu",
        ),
        (
            "\"adapter_name\":\"Example GPU\"",
            "\"adapter_name\":\"Other GPU\"",
            "evidence.adapter_name",
        ),
        ("Example CPU", "Other CPU", "environment.cpu"),
        (
            "\"os_version\":\"0.0.0\"",
            "\"os_version\":\"0.0.1\"",
            "environment.os_version",
        ),
        ("0.0-example", "0.1-example", "environment.xcode_version"),
        (
            "\"metal_toolchain\":\"0.1\"",
            "\"metal_toolchain\":\"0.2\"",
            "environment.metal_toolchain",
        ),
        (
            "\"rustc_version\":\"0.0.0\"",
            "\"rustc_version\":\"0.0.1\"",
            "environment.rustc_version",
        ),
        ("01234567\"", "01234568\"", "environment.repo_commit"),
        (
            "\"program\":\"4",
            "\"program\":\"5",
            "evidence.artifact_sha256",
        ),
        ("\"backend-metal\",", "", "environment.feature_set"),
        ("\"memory\":\"1", "\"memory\":\"5", "evidence.kernel_sha256"),
        ("\"src\":\"2", "\"src\":\"5", "evidence.input_sha256"),
        (
            "\"output_sha256\":\"3",
            "\"output_sha256\":\"5",
            "evidence.output_sha256",
        ),
        (
            "\"behavior_ids\":[]",
            "\"behavior_ids\":[\"X-1\"]",
            "behavior_ids",
        ),
        ("\"label\":\"pending\"", "\"label\":\"ok\"", "label"),
        (
            "\"instructions_found\":{}",
            "\"instructions_found\":{\"x\":1}",
            "body.instructions_found",
        ),
        (
            "T00:02:00Z\",\"power_source\"",
            "T00:01:59Z\",\"power_source\"",
            "environment.before.utc",
        ),
        (
            "T01:00:00Z\",\"power_source\"",
            "T01:00:01Z\",\"power_source\"",
            "environment.after.utc",
        ),
        (
            "\"submission_count\":5",
            "\"submission_count\":6",
            "body.submission_count",
        ),
        (
            "\"dispatch_count\":5",
            "\"dispatch_count\":6",
            "body.dispatch_count",
        ),
        (
            "\"cold\":1,\"warmup\":1",
            "\"cold\":2,\"warmup\":0",
            "body.sample_counts",
        ),
        ("metal-mac-mini", "vulkan-node-b", "machine_combination"),
        ("TASK-1571", "TASK-1570", "task_ids"),
        (
            "\"adapter_backend\":\"metal\"",
            "\"adapter_backend\":\"vulkan\"",
            "evidence.adapter_backend",
        ),
        ("\"macos\"", "\"linux\"", "environment.os_name"),
        (
            "\"cargo_lock_sha256\":\"",
            "\"cargo_lock_sha256\":\"0",
            "environment.cargo_lock_sha256",
        ),
        (
            "\"target_features\":[]",
            "\"target_features\":[\"x\"]",
            "environment.target_features",
        ),
        (
            "\"library_versions\":{}",
            "\"library_versions\":{\"x\":\"1\"}",
            "environment.library_versions",
        ),
    ] {
        let mut changed = found.clone();
        change(&mut changed, "enabled-r4-submit.json", from, to);
        assert_eq!(
            compared(&changed),
            Err(ToolError::Differs(condition)),
            "{to}"
        );
    }
    // 投入の記録の語数は決めた値と照らすので、ここで照らすのは作る時間の記録の `null`。
    let mut changed = found;
    change(
        &mut changed,
        "enabled-r4-create.json",
        "\"processed_count\":null",
        "\"processed_count\":1",
    );
    assert_eq!(
        compared(&changed),
        Err(ToolError::Differs("body.processed_count"))
    );
}

/// 1 つの腕の記録が全部そろって違うときも断る。腕の中だけを照らしても見つからない。
#[test]
fn a_condition_that_differs_between_whole_arms_is_rejected() {
    let found = records("cost-arm", &kernel_lines("memory", 0)).unwrap();
    for (from, to, condition) in [
        ("metal-mac-mini", "vulkan-node-b", "machine_combination"),
        ("\"mac-mini\"", "\"node-a\"", "machine"),
        ("example-session", "other-session", "session_ref"),
        ("TASK-1571", "TASK-1570", "task_ids"),
        (
            "\"os_version\":\"0.0.0\"",
            "\"os_version\":\"0.0.1\"",
            "environment.os_version",
        ),
        ("01234567\"", "01234568\"", "environment.repo_commit"),
        ("\"memory\":\"1", "\"memory\":\"5", "evidence.kernel_sha256"),
    ] {
        let mut changed = found.clone();
        for (name, text) in &mut changed {
            if name.contains("-enabled-") {
                *text = replaced(text, from, to);
            }
        }
        assert_eq!(
            compared(&changed),
            Err(ToolError::Differs(condition)),
            "{to}"
        );
    }
}

/// 投入と作る時間の間でも、カーネルのソースは同じでなければならない。
#[test]
fn the_two_times_must_come_from_the_same_kernel() {
    let mut found = records("cost-kernel", &kernel_lines("memory", 0)).unwrap();
    for (name, text) in &mut found {
        if name.ends_with("-create.json") {
            *text = replaced(text, "\"memory\":\"1", "\"memory\":\"5");
        }
    }
    assert_eq!(
        compared(&found),
        Err(ToolError::Differs("evidence.kernel_sha256"))
    );
}

#[test]
fn the_kernels_must_have_the_same_submission_counts() {
    let mut found = records("cost-counts", &two_kernels()).unwrap();
    assert!(compared(&found).is_ok());
    for (name, text) in &mut found {
        if name.contains("-arithmetic-") && name.ends_with("-submit.json") {
            *text = replaced(text, "\"cold\":1,\"warmup\":1", "\"cold\":2,\"warmup\":0");
        }
    }
    assert_eq!(
        compared(&found),
        Err(ToolError::Differs("body.sample_counts"))
    );
}

/// 1 つのカーネルの記録が全部そろって違うときも断る。
#[test]
fn a_condition_that_differs_between_kernels_is_rejected() {
    let mut found = records("cost-kernels", &two_kernels()).unwrap();
    for (name, text) in &mut found {
        if name.contains("-arithmetic-") {
            *text = replaced(text, "Example CPU", "Other CPU");
        }
    }
    assert_eq!(compared(&found), Err(ToolError::Differs("environment.cpu")));
}

/// 全部の記録でそろって違っていても、決めた語数と作る回数でなければ断る。
#[test]
fn unplanned_elements_or_creations_are_rejected() {
    let found = records("cost-planned", &kernel_lines("memory", 0)).unwrap();
    for (metric, from, to) in [
        (
            "-submit.json",
            "\"processed_count\":1048576",
            "\"processed_count\":65536",
        ),
        (
            "-submit.json",
            "\"processed_count\":1048576",
            "\"processed_count\":null",
        ),
        (
            "-create.json",
            "\"cold\":1,\"warmup\":0",
            "\"cold\":2,\"warmup\":0",
        ),
        (
            "-create.json",
            "\"cold\":1,\"warmup\":0",
            "\"cold\":1,\"warmup\":1",
        ),
    ] {
        let mut changed = found.clone();
        for (_, text) in changed.iter_mut().filter(|(n, _)| n.ends_with(metric)) {
            *text = replaced(text, from, to);
        }
        assert_eq!(compared(&changed), Err(INVALID), "{to}");
    }
}

/// 電池・低電力・熱の警告の記録は、全部がそろってそうでも、1 つだけでも断る。
#[test]
fn a_run_outside_the_power_state_is_rejected() {
    let found = records("cost-power", &kernel_lines("memory", 0)).unwrap();
    for snapshot in [
        "\"before\":{\"utc\":\"2000-01-01T00:02:00Z\",",
        "\"after\":{\"utc\":\"2000-01-01T01:00:00Z\",",
    ] {
        for (from, to, reason) in [
            ("\"ac\"", "\"battery\"", "a run is excluded: power-not-ac"),
            (
                "\"low_power_mode\":false",
                "\"low_power_mode\":true",
                "a run is excluded: low-power-mode",
            ),
            (
                "\"thermal_warning\":false",
                "\"thermal_warning\":true",
                "a run is excluded: thermal-warning",
            ),
        ] {
            let state = format!(
                "{snapshot}\"power_source\":\"ac\",\"low_power_mode\":false,\"thermal_warning\":false"
            );
            let other = state.replace(from, to);
            let mut one = found.clone();
            change(&mut one, "enabled-r4-submit.json", &state, &other);
            let mut all = found.clone();
            for (_, text) in &mut all {
                *text = replaced(text, &state, &other);
            }
            for changed in [one, all] {
                assert_eq!(compared(&changed), Err(ToolError::Record(reason)), "{to}");
            }
        }
    }
}

/// 知らない欄のある記録と、欄の足りない記録は読まない。
#[test]
fn a_record_with_other_fields_is_rejected() {
    let found = records("cost-fields", &kernel_lines("memory", 0)).unwrap();
    for (from, to) in [
        ("{\"schema_version\"", "{\"extra\":1,\"schema_version\""),
        ("\"body\":{", "\"wgpu_baseline\":{},\"body\":{"),
        ("\"gpu\":\"Example GPU\",", ""),
    ] {
        let mut changed = found.clone();
        for (_, text) in &mut changed {
            *text = replaced(text, from, to);
        }
        assert_eq!(compared(&changed), Err(INVALID), "{to}");
    }
    // ほかの欄の位置を変えない、最後に足した欄。
    let mut changed = found;
    for (_, text) in &mut changed {
        let open = text.trim_end().strip_suffix('}').unwrap();
        *text = format!("{open},\"extra\":1}}\n");
    }
    assert_eq!(compared(&changed), Err(INVALID));
}

/// 腕の印の片方だけを変えた記録は、どの腕としても読まない。
#[test]
fn a_record_with_a_mixed_up_arm_is_rejected() {
    let found = records("cost-mixed", &kernel_lines("memory", 0)).unwrap();
    for (name, from, to) in [
        (
            "plain-r1-submit.json",
            "\"validation_layers\":\"disabled\"",
            "\"validation_layers\":\"enabled\"",
        ),
        (
            "enabled-r1-submit.json",
            "\"validation_layers\":\"enabled\"",
            "\"validation_layers\":\"disabled\"",
        ),
        (
            "plain-r1-submit.json",
            "shaderValidation=default",
            "shaderValidation=enabled",
        ),
        ("loaded-r1-submit.json", "\"MTL_SHADER_VALIDATION=1\",", ""),
        (
            "plain-r1-create.json",
            "\"build_profile\":\"release\"",
            "\"build_profile\":\"dev\"",
        ),
    ] {
        let mut changed = found.clone();
        change(&mut changed, name, from, to);
        assert_eq!(compared(&changed), Err(INVALID), "{name}: {to}");
    }
    // 2 つの印を両方変えると別の腕として読めるが、腕ごとの run の数が合わない。
    let mut changed = found;
    let name = "loaded-r1-submit.json";
    change(
        &mut changed,
        name,
        "shaderValidation=default",
        "shaderValidation=enabled",
    );
    assert_eq!(compared(&changed), Err(INCOMPLETE));
}

#[test]
fn an_unavailable_condition_is_rejected() {
    let mut found = records("cost-unavailable", &kernel_lines("memory", 0)).unwrap();
    for (_, text) in &mut found {
        *text = replaced(text, "\"0.0-example\"", "\"_unavailable\"");
    }
    assert_eq!(compared(&found), Err(INVALID));
}

#[test]
fn a_missing_run_arm_or_time_is_rejected() {
    let found = records("cost-missing", &kernel_lines("memory", 0)).unwrap();
    for dropped in [
        "plain-r3-submit.json",
        "loaded-r3-",
        "enabled-",
        "-create.json",
        // どの腕も同じ数だけ欠ける。
        "-r6-",
    ] {
        let rest = kept(&found, |name| !name.contains(dropped));
        assert_eq!(compared(&rest), Err(INCOMPLETE), "{dropped}");
    }
    // 数は同じで、投入は r1 から r5、作る時間は r2 から r6。
    let shifted = kept(&found, |name| {
        !name.contains("-r6-submit") && !name.contains("-r1-create")
    });
    assert_eq!(compared(&shifted), Err(INCOMPLETE));
    // 片方のカーネルだけ、どの腕も同じ数だけ欠ける。
    let both = records("cost-uneven", &two_kernels()).unwrap();
    let uneven = kept(&both, |name| {
        !(name.contains("-arithmetic-") && name.contains("-r6-"))
    });
    assert_eq!(compared(&uneven), Err(INCOMPLETE));
    assert_eq!(
        compared(&Vec::new()),
        Err(ToolError::Record("no run records"))
    );
}

#[test]
fn a_repeated_run_is_rejected() {
    let found = records("cost-repeated", &kernel_lines("memory", 0)).unwrap();
    let duplicated = Err(ToolError::Record("a run id is duplicated"));
    let mut twice = found.clone();
    twice.push(found[0].clone());
    assert_eq!(compared(&twice), duplicated);
    // 数は変わらず、r6 の代わりに r5 がもう 1 つある。
    let mut replacing = found.clone();
    change(
        &mut replacing,
        "loaded-r6-submit.json",
        "-loaded-r6-submit\"",
        "-loaded-r5-submit\"",
    );
    assert_eq!(compared(&replacing), duplicated);
}

#[test]
fn a_run_id_outside_the_plan_is_rejected() {
    let found = records("cost-ids", &kernel_lines("memory", 0)).unwrap();
    let rename = |part: &str, from: &str, to: &str| {
        let mut changed = found.clone();
        for (_, text) in changed.iter_mut().filter(|(n, _)| n.contains(part)) {
            *text = replaced(text, from, to);
        }
        changed
    };
    let prefix = "\"run_id\":\"example-";
    for changed in [
        // 先頭の混ざり。1 つの腕の全部と、1 つだけ。
        rename("-enabled-", prefix, "\"run_id\":\"other-"),
        rename("-plain-r2-create", prefix, "\"run_id\":\"other-"),
        rename("-r6-", "-r6-", "-r7-"),
        // ID の腕が中身と違う。
        rename("-plain-r1-submit", "-plain-r1-", "-loaded-r1-"),
    ] {
        assert_eq!(compared(&changed), Err(INCOMPLETE));
    }
    // 全部の ID が、そろって中身と違うカーネルを名乗る。
    let other_kernel = rename("", "-memory-", "-arithmetic-");
    assert_eq!(compared(&other_kernel), Err(INCOMPLETE));
    // 先頭の違う 2 組が、どちらもそろっている。
    let mut twice = found.clone();
    twice.extend(rename("", prefix, "\"run_id\":\"other-"));
    assert_eq!(compared(&twice), Err(INCOMPLETE));
}

/// 時刻を読めない投入があれば、GPU の時間は比べず、ほかの時間は出す。
#[test]
fn a_missing_gpu_time_leaves_the_gpu_comparison_out() {
    let mut lines = kernel_lines("memory", 0);
    lines[0] = replaced(&lines[0], "[29,60],[30,61]", "[29,null],[30,61]");
    let text = compared(&records("cost-gpu", &lines).unwrap()).unwrap();
    assert!(text.contains("\"gpu_ns\":null"), "{text}");
    assert!(text.contains("\"submit_ns\":{\"plain\""), "{text}");
}

#[test]
fn the_command_records_and_compares() {
    let work = WorkDir::new("cost-command");
    let config = config(work.path(), &two_kernels());
    let command = || Command::new(env!("CARGO_BIN_EXE_validation-cost"));
    let mut record = command();
    record.arg("record");
    for (name, path) in [
        ("--log", &config.log),
        ("--runs-dir", &config.runs_dir),
        ("--probe-before", &config.probe_before),
        ("--probe-after", &config.probe_after),
        ("--lockfile", &config.lockfile),
    ] {
        record.arg(name).arg(path);
    }
    record.args(["--session-ref", "s", "--run-prefix", "p", "--cpu", "c"]);
    record.args(["--rustc-version", "1", "--metal-toolchain", "1"]);
    let output = record.output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stderr, b"error: usage: missing required argument\n",
        "{output:?}"
    );
    let output = record.args(["--features", "a,b"]).output().unwrap();
    assert_eq!(output.stdout, b"records=72\n", "{output:?}");

    let compare = || {
        let mut compare = command();
        compare
            .arg("compare")
            .arg("--runs-dir")
            .arg(&config.runs_dir);
        compare.output().unwrap()
    };
    let output = compare();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert_eq!(text.matches("\"runs_per_arm\":6").count(), 2, "{text}");

    fs::write(config.runs_dir.join("other"), "x").unwrap();
    let output = compare();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"error: record: a run record is invalid\n");
    assert_eq!(command().output().unwrap().status.code(), Some(2));
}
