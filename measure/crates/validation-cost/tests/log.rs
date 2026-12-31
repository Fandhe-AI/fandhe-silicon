//! 測定の行の読みと、流した組・条件の照らし（TASK-1571 のポインタ）。

mod common;

use common::{EXAMPLE, example_creations, kernel_lines, line, log, replaced};
use measure_validation_cost::error::ToolError;
use measure_validation_cost::line::{self as lines, Arm, Kernel};
use measure_validation_cost::log::parse;

const INVALID: ToolError = ToolError::Log("a result line is invalid");
const INCOMPLETE: ToolError =
    ToolError::Log("the runs of a kernel are not the complete planned order");

#[test]
fn the_documented_example_is_read() {
    let line = lines::parse(EXAMPLE.trim_end().as_bytes()).unwrap();
    assert_eq!((line.kernel, line.arm), (Kernel::Memory, Arm::Enabled));
    assert_eq!((line.run, line.elements), (1, 1 << 20));
    assert_eq!(line.launch_unix_ns, 946_684_919_000_000_001);
    assert_eq!(line.creation_ns.len(), 21);
    assert_eq!(line.creation_ns[..3], [300, 100, 110]);
    assert_eq!(line.submissions.len(), 5);
    assert_eq!(line.submissions[4].cpu_ns, 14);
    assert_eq!(line.submissions[4].gpu_ns, Some(5));
    assert_eq!(line.started.as_str(), "2000-01-01T00:02:00Z");
    assert_eq!(line.ended.as_str(), "2000-01-01T00:02:30Z");
}

#[test]
fn a_line_with_any_other_shape_is_rejected() {
    for (from, to) in [
        ("validation-cost/1", "validation-cost/2"),
        ("\"release\"", "\"debug\""),
        ("\"arm\":\"enabled\"", "\"arm\":\"other\""),
        ("\"kernel\":\"memory\"", "\"kernel\":\"other\""),
        (
            "\"arm\":\"enabled\",\"run\":1",
            "\"run\":1,\"arm\":\"enabled\"",
        ),
        ("\"run\":1,", ""),
        ("\"run\":1,", "\"run\":1,\"extra\":1,"),
        ("\"measured\":3", "\"measured\":4"),
        ("\"measured\":3", "\"measured\":0"),
        ("[14,5]", "[14]"),
        ("[14,5]", "[14,-5]"),
        ("1048576", "0"),
        ("946684919000000001", "\"x\""),
        ("0123456789abcdef0123456789abcdef01234567", "0123"),
        ("Example GPU", "/a/b"),
        ("946684950", "946684919"),
    ] {
        let changed = replaced(EXAMPLE.trim_end(), from, to);
        assert_eq!(lines::parse(changed.as_bytes()), Err(INVALID), "{to}");
    }
}

/// 契約の crate が決めた、作る回数とカーネルごとの語数だけを受ける。
#[test]
fn a_line_with_unplanned_creations_or_elements_is_rejected() {
    let creations = example_creations();
    let one_less = creations.replace("300,", "");
    let one_more = creations.replace("300,", "300,300,");
    for (from, to) in [
        (creations.as_str(), one_less.as_str()),
        (&creations, &one_more),
        ("1048576", "65536"),
        ("1048576", "1048575"),
        ("\"kernel\":\"memory\"", "\"kernel\":\"arithmetic\""),
    ] {
        let changed = replaced(EXAMPLE.trim_end(), from, to);
        assert_eq!(lines::parse(changed.as_bytes()), Err(INVALID), "{to}");
    }
    let arithmetic = line("arithmetic", "plain", 1, 0);
    let read = lines::parse(arithmetic.as_bytes()).unwrap();
    assert_eq!((read.kernel, read.elements), (Kernel::Arithmetic, 1 << 16));
}

/// 書く側（契約の crate の `is_plain_name`）の試験も、同じ例を照らす。
#[test]
fn a_device_name_follows_the_shared_examples() {
    let accepts = |name: &str| {
        let changed = replaced(EXAMPLE.trim_end(), "Example GPU", name);
        lines::parse(changed.as_bytes()).is_ok()
    };
    let examples = include_str!("../../../../docs/validation-cost-device-names.example.txt");
    let mut accepted = 0;
    for line in examples.lines() {
        let (expected, name) = line.split_once(" [").unwrap();
        let name = name.strip_suffix(']').unwrap();
        let json = name.replace('\\', "\\\\").replace('"', "\\\"");
        assert_eq!(accepts(&json), expected == "accept", "{line}");
        accepted += usize::from(expected == "accept");
    }
    assert_eq!((accepted, examples.lines().count()), (4, 15));
    assert!(accepts(&"x".repeat(128)));
    assert!(!accepts(&"x".repeat(129)));
    assert!(!accepts("a\\nb"));
}

#[test]
fn an_unreadable_gpu_time_stays_unreadable() {
    let changed = replaced(EXAMPLE.trim_end(), "[14,5]", "[14,null]");
    let line = lines::parse(changed.as_bytes()).unwrap();
    assert_eq!(line.submissions[4].gpu_ns, None);
}

#[test]
fn a_complete_output_is_read_in_order() {
    let both = [kernel_lines("memory", 0), kernel_lines("arithmetic", 18)].concat();
    assert_eq!(parse(log(&both).as_bytes()).unwrap().len(), 36);
    let one = kernel_lines("arithmetic", 0);
    let read = parse(log(&one).as_bytes()).unwrap();
    assert_eq!(read.len(), 18);
    assert!(read.iter().all(|l| l.kernel == Kernel::Arithmetic));
}

#[test]
fn an_incomplete_or_reordered_output_is_rejected() {
    let full = kernel_lines("memory", 0);
    let read = |lines: &[String]| parse(log(lines).as_bytes()).unwrap_err();
    assert_eq!(read(&[]), ToolError::Log("no result line"));
    assert_eq!(read(&full[..17]), INCOMPLETE);
    assert_eq!(read(&full[1..]), INCOMPLETE);
    let twice = [full.clone(), kernel_lines("memory", 18)].concat();
    assert_eq!(read(&twice), INCOMPLETE);
    // 腕を取り違えた 1 行。
    let mut swapped = full.clone();
    swapped[1] = line("memory", "enabled", 1, 1);
    assert_eq!(read(&swapped), INCOMPLETE);
    let mut other_kernel = full.clone();
    other_kernel[17] = line("arithmetic", "plain", 6, 17);
    assert_eq!(read(&other_kernel), INCOMPLETE);
    let mut overlapping = full.clone();
    overlapping[1] = line("memory", "loaded", 1, 0);
    assert_eq!(
        read(&overlapping),
        ToolError::Log("the runs are not in time order")
    );
    let mut cut = log(&full);
    cut.truncate(cut.rfind("ended_unix_s").unwrap());
    assert_eq!(parse(cut.as_bytes()), Err(INVALID));
}

/// 比べる条件ごとに、1 行だけを変えた出力を断る。
#[test]
fn every_condition_must_be_the_same_in_all_lines() {
    for (from, to, condition) in [
        ("Example GPU", "Other GPU", "device_name"),
        (
            "\"os_version\":\"0.0.0\"",
            "\"os_version\":\"0.0.1\"",
            "os_version",
        ),
        ("0.0-example", "0.1-example", "xcode_version"),
        (
            "0123456789abcdef0123456789abcdef01234567",
            "1123456789abcdef0123456789abcdef01234567",
            "repo_commit",
        ),
        (
            "\"program_sha256\":\"4",
            "\"program_sha256\":\"5",
            "program_sha256",
        ),
        (
            "\"cold\":1,\"warmup\":1",
            "\"cold\":2,\"warmup\":0",
            "counts",
        ),
        (
            "\"kernel_sha256\":\"1",
            "\"kernel_sha256\":\"5",
            "kernel_sha256",
        ),
        ("946684919000000001", "946684919000000003", "launch_unix_ns"),
        (
            "\"input_sha256\":\"2",
            "\"input_sha256\":\"5",
            "input_sha256",
        ),
        (
            "\"output_sha256\":\"3",
            "\"output_sha256\":\"5",
            "output_sha256",
        ),
    ] {
        let mut lines = kernel_lines("memory", 0);
        lines[7] = replaced(&lines[7], from, to);
        assert_eq!(
            parse(log(&lines).as_bytes()),
            Err(ToolError::Differs(condition))
        );
    }
}
