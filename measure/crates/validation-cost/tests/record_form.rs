//! 比べる前に、1 つずつの記録が `record` の書く形のままであることの照らし（TASK-1571 のポインタ）。
//!
//! 同じ不正な値は記録の間の照らしでは見つからないので、全部の記録を同じように変えて断ることを見る。

mod common;

use common::{kernel_lines, records};
use measure_perf::json;
use measure_perf::jsonread::{self, Value};
use measure_validation_cost::compare::compare;
use measure_validation_cost::error::ToolError;

const INVALID: ToolError = ToolError::Record("a run record is invalid");
/// 1 つだけの記録は、形が正しければ、run の組がそろわないことで断られる。
const INCOMPLETE: ToolError = ToolError::Record(
    "the runs are not r1 to r6 of one prefix for every kernel, arm and measured time",
);

/// 中の欄を 1 つずつ数える欄。
const SECTIONS: [&str; 5] = [
    "evidence",
    "environment",
    "environment.before",
    "environment.after",
    "body",
];

/// どの欄でも、記録の値としてありえない JSON の値。正しい値と同じになる欄では使わない。
const NEVER: [&str; 7] = [
    "null",
    "1.5",
    "\"\"",
    "\"a/b\"",
    "\"_unavailable\"",
    "{\"x\":null}",
    "[null]",
];

/// 欄ごとの、型は合うが受けない値。投入の記録と作る時間の記録のどちらでも正しくない。
const BAD: [(&str, &[&str]); 51] = [
    ("schema_version", &["\"2\"", "1"]),
    ("run_id", &["\"example memory\""]),
    (
        "task_ids",
        &["[\"TASK-1570\"]", "[]", "[\"TASK-1571\",\"TASK-1571\"]"],
    ),
    ("behavior_ids", &["[\"X-1\"]"]),
    ("machine_combination", &["\"vulkan-node-b\"", "\"other\""]),
    ("machine", &["\"node-a\"", "\"other\""]),
    ("label", &["\"ok\"", "\"other\""]),
    ("label_reason", &["\"other\""]),
    ("body_kind", &["\"other\""]),
    (
        "started_utc",
        &[
            "\"2000-01-01 00:02:00\"",
            "\"2000-13-01T00:02:00Z\"",
            "\"2000-01-01T00:59:00Z\"",
        ],
    ),
    (
        "ended_utc",
        &[
            "\"2000-01-01T00:20:00\"",
            "\"2000-01-01T00:20:00+00:00\"",
            "\"2000-01-01T00:01:59Z\"",
        ],
    ),
    ("session_ref", &["\"_none\"", "\"a b\""]),
    ("evidence.adapter_backend", &["\"vulkan\"", "\"other\""]),
    ("evidence.adapter_name", &["\"Other GPU\"", "\"_none\""]),
    (
        "evidence.kernel_sha256",
        &[
            "{}",
            "{\"memory\":\"11\"}",
            "{\"other\":\"{sha}\"}",
            "{\"arithmetic\":\"{sha}\",\"memory\":\"{sha}\"}",
        ],
    ),
    (
        "evidence.artifact_sha256",
        &[
            "{}",
            "{\"program\":\"44\"}",
            "{\"program\":\"{SHA}\"}",
            "{\"other\":\"{sha}\"}",
            "{\"other\":\"{sha}\",\"program\":\"{sha}\"}",
        ],
    ),
    (
        "evidence.input_sha256",
        &[
            "{\"src\":\"22\"}",
            "{\"other\":\"{sha}\"}",
            "{\"other\":\"{sha}\",\"src\":\"{sha}\"}",
        ],
    ),
    (
        "evidence.output_sha256",
        &["\"33\"", "\"{SHA}\"", "\"_none\""],
    ),
    ("environment.gpu", &["\"Other GPU\"", "\"_none\""]),
    ("environment.cpu", &["\" Example CPU\"", "\"a:b\""]),
    ("environment.os_name", &["\"linux\"", "\"other\""]),
    ("environment.os_version", &["\"0 0\""]),
    ("environment.rustc_version", &["\"0 0\""]),
    (
        "environment.repo_commit",
        &["\"0123\"", "\"0123456789ABCDEF0123456789abcdef01234567\""],
    ),
    ("environment.cargo_lock_sha256", &["\"55\"", "\"{SHA}\""]),
    ("environment.build_profile", &["\"dev\"", "\"other\""]),
    ("environment.feature_set", &["[\"a b\"]", "[1]"]),
    ("environment.target_features", &["[\"x\"]"]),
    (
        "environment.shader_compile_options",
        &[
            "[]",
            "[\"shaderValidation=other\"]",
            "[\"shaderValidation=enabled\"]",
        ],
    ),
    ("environment.library_versions", &["{\"x\":\"1\"}"]),
    ("environment.validation_layers", &["\"other\""]),
    ("environment.xcode_version", &["\"0 0\""]),
    ("environment.metal_toolchain", &["\"0 0\""]),
    ("environment.before.utc", &["\"2000-01-01 00:02:00\""]),
    ("environment.before.power_source", &["\"other\""]),
    ("environment.before.low_power_mode", &["\"false\"", "0"]),
    ("environment.before.thermal_warning", &["\"false\"", "0"]),
    (
        "environment.before.loadavg",
        &["[0.5,1,2]", "[0.500,1.000]", "[-0.500,1.000,2.000]"],
    ),
    ("environment.after.utc", &["\"2000-01-01 01:00:00\""]),
    ("environment.after.power_source", &["\"other\""]),
    ("environment.after.low_power_mode", &["\"false\"", "0"]),
    ("environment.after.thermal_warning", &["\"false\"", "0"]),
    (
        "environment.after.loadavg",
        &["[0.5,1,2]", "[0.500,1.000]", "[-0.500,1.000,2.000]"],
    ),
    (
        "body.sample_counts",
        &[
            "{\"cold\":2,\"warmup\":0,\"measured\":3}",
            "{\"cold\":0,\"warmup\":0,\"measured\":0}",
        ],
    ),
    ("body.submission_count", &["6", "1"]),
    ("body.dispatch_count", &["6", "1"]),
    ("body.processed_count", &["65536", "0"]),
    ("body.instructions_found", &["{\"x\":1}"]),
    (
        "body.cpu_ns",
        &[
            "{\"cold\":[1],\"warmup\":[1],\"measured\":[1,1,1]}",
            "{\"cold\":[],\"warmup\":[],\"measured\":[]}",
        ],
    ),
    (
        "body.gpu_ns",
        &[
            "{\"cold\":[1],\"warmup\":[1],\"measured\":[1,1,1]}",
            "{\"cold\":[],\"warmup\":[],\"measured\":[]}",
        ],
    ),
    ("body.stats", &["{\"cpu_ns\":null,\"gpu_ns\":null}"]),
];

fn written(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(&b.to_string()),
        Value::Num(digits) => out.push_str(digits),
        Value::Str(text) => json::push_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                written(item, out);
            }
            out.push(']');
        }
        Value::Object(entries) => {
            out.push('{');
            for (i, (key, item)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json::push_string(out, key);
                out.push(':');
                written(item, out);
            }
            out.push('}');
        }
    }
}

fn bytes(root: &Value) -> Vec<u8> {
    let mut out = String::new();
    written(root, &mut out);
    out.push('\n');
    out.into_bytes()
}

fn at<'a>(root: &'a mut Value, path: &str) -> &'a mut Value {
    path.split('.').fold(root, |value, key| {
        let Value::Object(entries) = value else {
            panic!("{path}");
        };
        &mut entries.iter_mut().find(|(k, _)| k == key).unwrap().1
    })
}

fn fields(root: &Value, prefix: &str, out: &mut Vec<String>) {
    let Value::Object(entries) = root else {
        panic!("{prefix}");
    };
    for (key, value) in entries {
        let path = format!("{prefix}{key}");
        if SECTIONS.contains(&path.as_str()) {
            fields(value, &format!("{path}."), out);
        } else {
            out.push(path);
        }
    }
}

fn found(tag: &str) -> Vec<Value> {
    let found = records(tag, &kernel_lines("memory", 0)).unwrap();
    let roots: Vec<Value> = found
        .iter()
        .map(|(_, text)| {
            let root = jsonread::parse(text.as_bytes()).unwrap();
            assert_eq!(bytes(&root), text.as_bytes());
            root
        })
        .collect();
    let files: Vec<Vec<u8>> = roots.iter().map(bytes).collect();
    assert!(compare(&files).is_ok());
    for file in files {
        assert_eq!(compare(&[file]), Err(INCOMPLETE));
    }
    roots
}

/// 全部の記録を同じように変えて、集まりでも、1 つずつでも `expected` で断ることを見る。
fn rejected(roots: &[Value], what: &str, expected: &ToolError, change: impl Fn(&mut Value)) {
    let mut changed = Vec::new();
    for root in roots {
        let mut root = root.clone();
        change(&mut root);
        changed.push(bytes(&root));
    }
    assert_eq!(compare(&changed).as_ref(), Err(expected), "{what}");
    for file in changed {
        assert_eq!(compare(&[file]).as_ref(), Err(expected), "{what}");
    }
}

fn of_submissions(root: &mut Value) -> bool {
    *at(root, "body.submission_count") != Value::Num("0".into())
}

/// 表には記録の全部の欄が、記録の順で並ぶ。
#[test]
fn the_same_bad_value_in_every_record_is_rejected_for_every_field() {
    let roots = found("form-fields");
    let listed: Vec<&str> = BAD.iter().map(|(field, _)| *field).collect();
    for root in &roots {
        let mut all = Vec::new();
        fields(root, "", &mut all);
        assert_eq!(all, listed);
    }
    for (field, values) in BAD {
        assert!(!values.is_empty(), "{field}");
        for text in values.iter().copied().chain(NEVER) {
            let text = text
                .replace("{sha}", &"5a".repeat(32))
                .replace("{SHA}", &"5A".repeat(32));
            let bad = jsonread::parse(text.as_bytes()).unwrap();
            // 作る時間の記録では、`null` と空の表が正しい値の欄がある。
            let wrong: Vec<Value> = roots
                .iter()
                .filter(|root| *at(&mut (*root).clone(), field) != bad)
                .cloned()
                .collect();
            assert!(!wrong.is_empty(), "{field}: {text}");
            rejected(&wrong, &format!("{field}: {text}"), &INVALID, |root| {
                *at(root, field) = bad.clone();
            });
        }
    }
}

/// 欄の値はどれも読めるが、欄の間の関係が崩れている記録。
#[test]
fn fields_that_contradict_each_other_are_rejected() {
    let roots = found("form-relations");
    let set = |root: &mut Value, path: &str, text: &str| {
        *at(root, path) = jsonread::parse(text.as_bytes()).unwrap();
    };
    rejected(&roots, "times", &INVALID, |root| {
        let started = at(root, "started_utc").clone();
        let ended = std::mem::replace(at(root, "ended_utc"), started);
        *at(root, "started_utc") = ended;
    });
    // 標本を 1 つ減らす。個数の欄と集計の欄はそのまま。
    for keys in [&["cpu_ns"][..], &["gpu_ns"], &["cpu_ns", "gpu_ns"]] {
        rejected(&roots, "samples", &INVALID, |root| {
            for key in keys {
                let Value::Array(samples) = at(root, &format!("body.{key}.measured")) else {
                    panic!("{key}");
                };
                samples.pop().unwrap();
            }
        });
    }
    // 標本の 1 つだけ、または集計の 1 つだけを変える。
    rejected(&roots, "sample", &INVALID, |root| {
        let Value::Array(samples) = at(root, "body.cpu_ns.measured") else {
            panic!();
        };
        samples[0] = Value::Num("5".into());
    });
    for key in ["median", "q1", "q3", "p95", "min", "max"] {
        rejected(&roots, key, &INVALID, |root| {
            set(root, &format!("body.stats.cpu_ns.{key}"), "5");
        });
    }
    let (submissions, creations): (Vec<Value>, Vec<Value>) = roots
        .into_iter()
        .partition(|root| of_submissions(&mut root.clone()));
    rejected(&submissions, "gpu stats", &INVALID, |root| {
        set(root, "body.stats.gpu_ns", "null");
    });
    rejected(&submissions, "no submission", &INVALID, |root| {
        set(root, "body.submission_count", "0");
        set(root, "body.dispatch_count", "0");
    });
    rejected(&creations, "gpu time of a creation", &INVALID, |root| {
        set(root, "body.gpu_ns.cold", "[1]");
    });
    rejected(&creations, "hashes of a creation", &INVALID, |root| {
        let sha = format!("\"{}\"", "5a".repeat(32));
        set(root, "evidence.input_sha256", &format!("{{\"src\":{sha}}}"));
        set(root, "evidence.output_sha256", &sha);
    });
}

/// 個数の欄も集計の欄も標本と合っていて、作る回数だけが決めた値と違う記録。
#[test]
fn another_number_of_creations_is_rejected() {
    // どの回も同じ時間なので、回数を変えても集計は変わらない。
    let same = format!("\"creation_ns\":[{}]", ["7"; 21].join(","));
    let mut lines = kernel_lines("memory", 0);
    for text in &mut lines {
        let start = text.find("\"creation_ns\":[").unwrap();
        let end = start + text[start..].find(']').unwrap() + 1;
        text.replace_range(start..end, &same);
    }
    let roots: Vec<Value> = records("form-creations", &lines)
        .unwrap()
        .iter()
        .filter(|(name, _)| name.ends_with("-create.json"))
        .map(|(_, text)| jsonread::parse(text.as_bytes()).unwrap())
        .collect();
    rejected(&roots, "as planned", &INCOMPLETE, |_| {});
    rejected(&roots, "one fewer", &INVALID, |root| {
        *at(root, "body.sample_counts.measured") = Value::Num("19".into());
        for key in ["body.cpu_ns.measured", "body.gpu_ns.measured"] {
            let Value::Array(samples) = at(root, key) else {
                panic!("{key}");
            };
            samples.pop().unwrap();
        }
    });
}

/// 測る前と後の断面は、どの run も挟む。
#[test]
fn probes_that_do_not_surround_the_run_are_rejected() {
    let roots = found("form-probes");
    let around = ToolError::Record("the probes do not surround the runs");
    for (path, utc) in [
        ("environment.before.utc", "2000-01-01T00:30:00Z"),
        ("environment.after.utc", "2000-01-01T00:02:01Z"),
    ] {
        rejected(&roots, path, &around, |root| {
            *at(root, path) = Value::Str(utc.into());
        });
    }
}

/// 値が同じでも、書き出した字句と違う記録は読まない。
#[test]
fn a_record_written_in_another_way_is_rejected() {
    let roots = found("form-bytes");
    let rewritten = |change: &dyn Fn(String) -> String| {
        let text = |root| change(String::from_utf8(bytes(root)).unwrap()).into_bytes();
        compare(&roots.iter().map(text).collect::<Vec<_>>())
    };
    assert!(rewritten(&|text| text).is_ok());
    assert_eq!(rewritten(&|text| text.trim_end().into()), Err(INVALID));
    assert_eq!(rewritten(&|text| text + "\n"), Err(INVALID));
    assert_eq!(rewritten(&|text| text.replacen(':', ": ", 1)), Err(INVALID));
    let escaped = |text: String| text.replacen("example", "\\u0065xample", 1);
    assert_eq!(rewritten(&escaped), Err(INVALID));
}
