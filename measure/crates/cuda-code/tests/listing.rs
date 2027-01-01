//! 逆アセンブラの JSON を件数に畳む関数の試験（TASK-2972 のポインタ）。入力は作り物。

mod common;

use common::{function, listing, replaced};
use measure_cuda_code::error::ToolError;
use measure_cuda_code::listing::{Function, parse};

const INSTRUCTION: ToolError = ToolError::Listing("unreadable instruction");
const REGISTERS: ToolError = ToolError::Listing("register annotation");
const SHAPE: ToolError = ToolError::Listing("unexpected shape");

fn one(functions: &[String]) -> String {
    listing("0.0.1", (12, 1), functions)
}

fn kernel(opcodes: &[&str]) -> String {
    one(&[function("kernel", opcodes, None)])
}

fn read(text: &str, annotations: bool) -> Result<Vec<Function>, ToolError> {
    parse(text.as_bytes(), annotations).map(|l| l.functions)
}

fn first(text: &str, annotations: bool) -> Function {
    read(text, annotations).unwrap().remove(0)
}

fn counts<'a>(pairs: impl IntoIterator<Item = (&'a str, u64)>) -> Vec<(&'a str, u64)> {
    pairs.into_iter().collect()
}

#[test]
fn counts_full_and_base_names() {
    let found = first(&kernel(&["AAA.X", "AAA.Y", "AAA.X", "BBB"]), false);
    let full = found.opcode_counts.iter().map(|(k, &v)| (k.as_str(), v));
    assert_eq!(counts(full), [("AAA.X", 2), ("AAA.Y", 1), ("BBB", 1)]);
    assert_eq!(counts(found.base_opcode_counts()), [("AAA", 3), ("BBB", 1)]);
    assert_eq!(found.instruction_count(), Some(4));
    assert_eq!((found.code_bytes, found.gap_count), (64, 0));
}

#[test]
fn a_gap_is_counted_apart() {
    let found = first(&kernel(&["AAA.X", "", "BBB", ""]), false);
    assert_eq!(found.gap_count, 2);
    assert_eq!(found.instruction_count(), Some(2));
    assert!(!found.opcode_counts.contains_key(""));
    assert_eq!(found.code_bytes, 64);
}

#[test]
fn local_loads_and_stores_are_ldl_and_stl_only() {
    let found = first(&kernel(&["LDL.Z", "LDL", "STL", "LD", "ST", "ST.Z"]), false);
    assert_eq!(found.local_load_count(), 2);
    assert_eq!(found.local_store_count(), 1);
}

#[test]
fn a_function_that_is_not_an_entry_is_kept() {
    let text = one(&[
        function("kernel", &["AAA.X"], None),
        function("helper", &["BBB"], None),
    ]);
    let names: Vec<String> = read(&text, false)
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(names, ["kernel", "helper"]);
}

#[test]
fn an_instruction_without_an_opcode_is_refused() {
    let text = kernel(&["AAA.X"]);
    for bad in ["{\"operands\":\"x\"}", "{\"opcode\":1}", "1"] {
        let text = replaced(&text, "{\"opcode\":\"AAA.X\"}", bad);
        assert_eq!(read(&text, false), Err(INSTRUCTION), "{bad}");
    }
}

#[test]
fn an_opcode_with_an_unexpected_character_is_refused() {
    for bad in ["aaa", "AAA X", "AAA-X", ".AAA", "AAA.", "AAA..X", "@AAA"] {
        assert_eq!(read(&kernel(&[bad]), false), Err(INSTRUCTION), "{bad}");
    }
}

#[test]
fn a_length_that_disagrees_is_refused() {
    let text = kernel(&["AAA.X", "BBB"]);
    let dropped = replaced(&text, ",{\"opcode\":\"BBB\"}", "");
    assert_eq!(
        read(&dropped, false),
        Err(ToolError::Listing("length differs"))
    );
}

#[test]
fn a_duplicate_function_is_refused() {
    let same = function("kernel", &["AAA.X"], None);
    assert_eq!(
        read(&one(&[same.clone(), same]), false),
        Err(ToolError::Listing("duplicate function"))
    );
}

#[test]
fn an_empty_function_is_refused() {
    for opcodes in [&[][..], &["", ""]] {
        assert_eq!(
            read(&kernel(opcodes), false),
            Err(ToolError::Listing("empty function"))
        );
    }
}

#[test]
fn registers_come_from_the_annotation() {
    let text = one(&[function("kernel", &["AAA.X"], Some(7))]);
    assert_eq!(first(&text, true).register_count, Some(7));
    let two = "{\"type\":\"register\",\"R-regs\":7},{\"type\":\"register\",\"R-regs\":7}";
    for bad in [
        two,
        "{\"type\":\"register\",\"R-regs\":-1}",
        "{\"type\":\"register\",\"R-regs\":7.5}",
        "{\"type\":\"register\",\"R-regs\":\"7\"}",
        "{\"type\":\"register\"}",
    ] {
        let text = replaced(&text, "{\"type\":\"register\",\"R-regs\":7}", bad);
        assert_eq!(read(&text, true), Err(REGISTERS), "{bad}");
    }
    let array = "[{\"type\":\"register\",\"R-regs\":7}]";
    assert_eq!(read(&replaced(&text, array, "7"), true), Err(REGISTERS));
}

#[test]
fn a_missing_annotation_is_null() {
    // 入口かどうかはこの関数では分からない。入口に無いときの断りは `record_cmd.rs` が見る。
    let text = one(&[
        function("kernel", &["AAA.X"], None),
        function("helper", &["BBB"], Some(3)),
    ]);
    let found = read(&text, true).unwrap();
    assert_eq!(found[0].register_count, None);
    assert_eq!(found[1].register_count, Some(3));
}

#[test]
fn without_annotations_registers_are_null() {
    let text = one(&[function("kernel", &["AAA.X"], Some(7))]);
    assert_eq!(first(&text, false).register_count, None);
    let broken = replaced(&text, "\"R-regs\":7", "\"R-regs\":\"x\"");
    assert_eq!(first(&broken, false).register_count, None);
}

#[test]
fn unknown_fields_are_ignored() {
    let text = kernel(&["AAA.X"]);
    let extended = replaced(&text, "\"Producer\"", "\"x-meta\":[1],\"Producer\"");
    let extended = replaced(
        &extended,
        "\"function-name\"",
        "\"x-function\":{},\"function-name\"",
    );
    let extended = replaced(&extended, "\"opcode\"", "\"operands\":\"x\",\"opcode\"");
    assert_eq!(
        parse(extended.as_bytes(), true),
        parse(text.as_bytes(), true)
    );
    assert!(parse(text.as_bytes(), true).is_ok());
}

#[test]
fn the_third_element_must_be_an_object() {
    let text = kernel(&["AAA.X"]);
    let body = text.strip_suffix(']').unwrap();
    assert!(read(&format!("{body},{{}}]"), false).is_ok());
    for bad in [format!("{body},[]]"), format!("{body},{{}},{{}}]")] {
        assert_eq!(read(&bad, false), Err(SHAPE), "{bad}");
    }
}

#[test]
fn the_versions_are_read_from_the_metadata() {
    let found = parse(kernel(&["AAA.X"]).as_bytes(), false).unwrap();
    assert_eq!(found.version.as_str(), "0.0.1");
    assert_eq!(found.schema_version.as_str(), "0.0.1");
    assert_eq!(found.sm, (12, 1));
    let other = replaced(&kernel(&["AAA.X"]), "nvdisasm V", "other V");
    assert_eq!(
        read(&other, false),
        Err(ToolError::Mismatch("nvdisasm version"))
    );
}

#[test]
fn a_missing_field_is_refused() {
    let text = kernel(&["AAA.X"]);
    for key in [
        "Producer",
        "SchemaVersion",
        "revision",
        "SM",
        "function-name",
        "length",
        "sass-instructions",
    ] {
        let text = replaced(&text, &format!("\"{key}\""), "\"x\"");
        assert_eq!(read(&text, false), Err(SHAPE), "{key}");
    }
    assert_eq!(read(&one(&[]), false), Err(SHAPE));
}

#[test]
fn the_number_of_functions_is_bounded() {
    let many = |n: usize| {
        let functions: Vec<String> = (0..n)
            .map(|i| function(&format!("f{i}"), &["BBB"], None))
            .collect();
        one(&functions)
    };
    assert_eq!(read(&many(1024), false).unwrap().len(), 1024);
    assert_eq!(read(&many(1025), false), Err(SHAPE));
}

#[test]
fn non_ascii_bytes_and_duplicate_keys_are_refused() {
    let text = kernel(&["AAA.X"]);
    for (from, to) in [
        ("\"kernel\"", "\"kern\u{e9}l\""),
        ("\"length\"", "\"length\":16,\"length\""),
    ] {
        assert_eq!(
            read(&replaced(&text, from, to), false),
            Err(ToolError::Listing("invalid json")),
            "{to}"
        );
    }
}

#[test]
fn a_function_name_outside_the_rule_is_refused() {
    // 2 つ目は入口でない関数。名前は JSON の字句のまま渡す。
    let named = |name: &str| {
        one(&[
            function("kernel", &["AAA.X"], None),
            function(name, &["BBB"], None),
        ])
    };
    let long = "a".repeat(1025);
    for bad in [
        "", "a/b", "a\\\\b", "a~b", "a\\\"b", "a'b", "a b", "a\\nb", "a\\u00e9", "a\\u007f", &long,
    ] {
        assert_eq!(
            read(&named(bad), false),
            Err(ToolError::Listing("function name")),
            "{bad}"
        );
    }
    for ok in ["a.b$c%d@e<f>", &long[1..]] {
        assert!(read(&named(ok), false).is_ok(), "{ok}");
    }
}

#[test]
fn truncated_json_is_refused() {
    let text = kernel(&["AAA.X", "BBB"]);
    for end in 0..text.len() {
        assert_eq!(
            read(&text[..end], false),
            Err(ToolError::Listing("invalid json")),
            "{end}"
        );
    }
}
