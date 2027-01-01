//! 機械語の記録の形の試験（TASK-2972 のポインタ）。公開している見本 2 つを読み手に通す。

mod common;

use common::replaced;
use measure_cuda_code::error::ToolError;
use measure_cuda_code::recipe;
use measure_cuda_code::record::Record;

const RECIPE: &str = include_str!("../../../../docs/cuda-machine-code-recipe.example.json");
const RECORD: &str = include_str!("../../../../docs/cuda-machine-code-record.example.json");

fn refused(text: &str) {
    assert_eq!(
        Record::parse(text.as_bytes()),
        Err(ToolError::Record("a machine code record is invalid")),
        "{text}"
    );
}

#[test]
fn the_examples_are_read_and_written_back() {
    let record = Record::parse(RECORD.as_bytes()).unwrap();
    assert_eq!(record.to_json().unwrap() + "\n", RECORD);
    let recipe = recipe::parse(RECIPE.as_bytes()).unwrap();
    assert_eq!(record.target, recipe.target);
    assert_eq!(record.compile_steps, recipe.compile_steps);
    assert_eq!(record.nvdisasm_version, recipe.nvdisasm_version);
    assert!(record.entries.iter().map(|f| &f.name).eq(&recipe.entries));
}

/// `cubin_bytes` と `register_count` はほかの欄と関係を持たないので、対象にしない。
#[test]
fn changing_one_count_is_refused() {
    let mut changed = 0;
    for (colon, _) in RECORD.match_indices(':') {
        let key = RECORD[..colon].rsplit('"').nth(1).unwrap();
        let digits: String = RECORD[colon + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if digits.is_empty() || matches!(key, "cubin_bytes" | "register_count") {
            continue;
        }
        let mut text = RECORD.to_owned();
        let next = digits.parse::<u64>().unwrap() + 1;
        text.replace_range(colon + 1..colon + 1 + digits.len(), &next.to_string());
        refused(&text);
        changed += 1;
    }
    assert_eq!(changed, 19);
}

#[test]
fn a_record_that_the_writer_does_not_produce_is_refused() {
    refused(RECORD.trim_end());
    refused(&format!("{RECORD}\n"));
    refused(&replaced(RECORD, "{\"record_kind\"", "{ \"record_kind\""));
    refused(&replaced(RECORD, "cuda-machine-code", "other"));
    refused(&replaced(
        RECORD,
        "\"schema_version\":\"1\"",
        "\"schema_version\":\"2\"",
    ));
    refused(&replaced(RECORD, ",\"--annotate\"", ""));
    refused(&replaced(
        RECORD,
        "\"register_count\":8",
        "\"register_count\":null",
    ));
    refused(&replaced(
        RECORD,
        "\"name\":\"example_helper\"",
        "\"name\":\"example_entry\"",
    ));
    refused(&replaced(
        RECORD,
        "\"cubin_bytes\":64",
        "\"cubin_bytes\":64,\"extra\":1",
    ));
}

/// 置き換える字句は書く側が出す形なので、断る理由は名前の規則だけになる。
#[test]
fn a_function_name_outside_the_rule_is_refused_when_read() {
    let named = |name: &str| {
        let field = format!("\"name\":\"{name}\"");
        replaced(RECORD, "\"name\":\"example_helper\"", &field)
    };
    let long = "a".repeat(1025);
    for bad in [
        "", "a/b", "a\\\\b", "a~b", "a\\\"b", "a'b", "a b", "a\\nb", "a\\u00e9", "a\\u007f", &long,
    ] {
        refused(&named(bad));
    }
    for ok in ["a.b$c%d@e<f>", &long[1..]] {
        assert!(Record::parse(named(ok).as_bytes()).is_ok(), "{ok}");
    }
}

/// 見本の並びは要素が 1 つなので、同じ要素を足すと重複になる。名前だけを後ろへずらした要素なら読める。
#[test]
fn a_repeated_function_is_refused_when_read() {
    for (field, name) in [
        ("entries", "example_entry"),
        ("other_functions", "example_helper"),
    ] {
        let start = RECORD.find(&format!("\"{field}\":[")).unwrap() + field.len() + 4;
        let end = start + RECORD[start..].find(']').unwrap();
        let with = |second: &str| format!("{},{second}{}", &RECORD[..end], &RECORD[end..]);
        let item = &RECORD[start..end];
        refused(&with(item));
        let renamed = replaced(item, name, &format!("{name}_2"));
        assert!(Record::parse(with(&renamed).as_bytes()).is_ok(), "{field}");
    }
}

#[test]
fn a_record_without_annotations_has_null_registers() {
    let text = replaced(RECORD, ",\"--annotate\"", "");
    let text = replaced(&text, "\"register_count\":8", "\"register_count\":null");
    let record = Record::parse(text.as_bytes()).unwrap();
    assert!(!record.annotations);
    assert_eq!(record.entries[0].register_count, None);
}
