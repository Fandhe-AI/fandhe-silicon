//! 測定の行から書く run の記録（TASK-1571 のポインタ）。

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{WorkDir, config, kernel_lines, probe, records};
use measure_perf::jsonread::{self, Value};
use measure_validation_cost::error::ToolError;
use measure_validation_cost::runrecord::write_run_records;

fn get<'a>(value: &'a Value, path: &str) -> &'a Value {
    path.split('.')
        .fold(value, |v, key| v.get(key).expect("the field exists"))
}

fn texts(value: &Value) -> Vec<&str> {
    let items = value.as_array().unwrap();
    items.iter().map(|v| v.as_str().unwrap()).collect()
}

#[test]
fn every_run_becomes_two_records() {
    let both = [kernel_lines("memory", 0), kernel_lines("arithmetic", 18)].concat();
    let found = records("cost-count", &both).unwrap();
    assert_eq!(found.len(), 72);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"example-memory-plain-r1-submit.json"));
    assert!(names.contains(&"example-arithmetic-enabled-r6-create.json"));
}

#[test]
fn the_arm_is_written_in_the_options_and_the_layers() {
    let found = records("cost-arms", &kernel_lines("memory", 0)).unwrap();
    for (arm, options, layers) in [
        ("plain", &["shaderValidation=default"][..], "disabled"),
        (
            "loaded",
            &[
                "MTL_SHADER_VALIDATION=1",
                "MTL_SHADER_VALIDATION_DEFAULT_STATE=none",
                "shaderValidation=default",
            ],
            "enabled",
        ),
        (
            "enabled",
            &[
                "MTL_SHADER_VALIDATION=1",
                "MTL_SHADER_VALIDATION_DEFAULT_STATE=none",
                "shaderValidation=enabled",
            ],
            "enabled",
        ),
    ] {
        for metric in ["submit", "create"] {
            let name = format!("example-memory-{arm}-r2-{metric}.json");
            let (_, text) = found.iter().find(|(n, _)| *n == name).unwrap();
            let value = jsonread::parse(text.as_bytes()).unwrap();
            let environment = get(&value, "environment");
            assert_eq!(
                texts(get(environment, "shader_compile_options")),
                options,
                "{name}"
            );
            assert_eq!(
                get(environment, "validation_layers").as_str(),
                Some(layers),
                "{name}"
            );
        }
    }
}

#[test]
fn the_two_records_hold_the_two_times() {
    let found = records("cost-times", &kernel_lines("memory", 0)).unwrap();
    let read = |metric: &str| {
        let name = format!("example-memory-loaded-r1-{metric}.json");
        let (_, text) = found.iter().find(|(n, _)| *n == name).unwrap();
        jsonread::parse(text.as_bytes()).unwrap()
    };
    let numbers = |value: &Value, path: &str| -> Vec<Option<u64>> {
        let items = get(value, path).as_array().unwrap();
        items.iter().map(Value::as_u64).collect()
    };
    let submit = read("submit");
    assert_eq!(numbers(&submit, "body.cpu_ns.cold"), [Some(10)]);
    assert_eq!(numbers(&submit, "body.cpu_ns.warmup"), [Some(11)]);
    assert_eq!(
        numbers(&submit, "body.cpu_ns.measured"),
        [Some(87), Some(46), Some(47)]
    );
    assert_eq!(
        numbers(&submit, "body.gpu_ns.measured"),
        [Some(104), Some(94), Some(95)]
    );
    assert_eq!(get(&submit, "body.submission_count").as_u64(), Some(5));
    assert_eq!(
        get(&submit, "body.processed_count").as_u64(),
        Some(1_048_576)
    );
    let create = read("create");
    assert_eq!(numbers(&create, "body.cpu_ns.cold"), [Some(9999)]);
    let created = numbers(&create, "body.cpu_ns.measured");
    assert_eq!(created.len(), 20);
    assert_eq!(created[..3], [Some(148), Some(146), Some(168)]);
    assert_eq!(numbers(&create, "body.gpu_ns.measured"), [None; 20]);
    assert_eq!(get(&create, "body.submission_count").as_u64(), Some(0));
    assert_eq!(
        get(&create, "evidence.output_sha256").as_str(),
        Some("_no-output")
    );
}

#[test]
fn the_records_pass_the_shape_check() {
    let work = WorkDir::new("cost-shape");
    let config = config(work.path(), &kernel_lines("memory", 0));
    assert_eq!(write_run_records(&config), Ok(36));
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/perf-record-check.sh");
    for arm in ["plain", "loaded", "enabled"] {
        for metric in ["submit", "create"] {
            let name = format!("example-memory-{arm}-r1-{metric}.json");
            let output = Command::new("bash")
                .arg(&script)
                .arg(config.runs_dir.join(&name))
                .output()
                .expect("bash and python3 are required");
            assert!(output.status.success(), "{name}: {output:?}");
        }
    }
}

#[test]
fn nothing_is_written_when_a_record_exists() {
    let work = WorkDir::new("cost-exists");
    let config = config(work.path(), &kernel_lines("memory", 0));
    fs::write(
        config.runs_dir.join("example-memory-plain-r6-create.json"),
        "x",
    )
    .unwrap();
    assert_eq!(
        write_run_records(&config),
        Err(ToolError::Record("a record already exists"))
    );
    assert_eq!(fs::read_dir(&config.runs_dir).unwrap().count(), 1);
}

#[test]
fn the_probes_must_surround_the_runs() {
    for (file, utc) in [
        ("before", "2000-01-01T00:02:01Z"),
        ("after", "2000-01-01T00:10:59Z"),
    ] {
        let work = WorkDir::new("cost-probe");
        let config = config(work.path(), &kernel_lines("memory", 0));
        fs::write(work.path().join(file), probe(utc)).unwrap();
        assert_eq!(
            write_run_records(&config),
            Err(ToolError::Record("the probes do not surround the runs")),
            "{file}"
        );
        assert_eq!(fs::read_dir(&config.runs_dir).unwrap().count(), 0);
    }
}

#[test]
fn a_malformed_argument_value_is_a_usage_error() {
    let work = WorkDir::new("cost-values");
    let good = config(work.path(), &kernel_lines("memory", 0));
    let bad = "a/b".to_owned();
    for broken in 0..6 {
        let mut config = good.clone();
        let field = match broken {
            0 => &mut config.session_ref,
            1 => &mut config.run_prefix,
            2 => &mut config.cpu,
            3 => &mut config.rustc_version,
            4 => &mut config.metal_toolchain,
            _ => &mut config.features[0],
        };
        field.clone_from(&bad);
        assert_eq!(
            write_run_records(&config),
            Err(ToolError::Usage("invalid record value")),
            "{broken}"
        );
    }
    assert_eq!(write_run_records(&good), Ok(36));
}
