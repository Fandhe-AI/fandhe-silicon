//! 作り方のファイルの読みの試験（TASK-2972 のポインタ）。

mod common;

use common::replaced;
use measure_cuda_code::error::ToolError;
use measure_cuda_code::recipe::{CompilerTool, MAX_RECIPE_BYTES, Target, parse};

const EXAMPLE: &str = include_str!("../../../../docs/cuda-machine-code-recipe.example.json");

fn refused(text: &str) {
    assert_eq!(
        parse(text.as_bytes()),
        Err(ToolError::Recipe("the recipe is invalid")),
        "{text}"
    );
}

#[test]
fn the_example_is_read() {
    let recipe = parse(EXAMPLE.as_bytes()).unwrap();
    assert_eq!(recipe.target.as_str(), "sm_121");
    assert_eq!(recipe.nvdisasm_version.as_str(), "0.0.1");
    assert!(recipe.annotations);
    assert!(recipe.entries.iter().eq(["example_entry"]));
    assert!(recipe.sources.iter().map(|s| s.as_str()).eq(["example.cu"]));
    assert_eq!(recipe.compile_steps.len(), 1);
    assert_eq!(recipe.compile_steps[0].tool, CompilerTool::Nvcc);
}

#[test]
fn unknown_and_missing_fields_are_refused() {
    refused(&replaced(EXAMPLE, "\"target\"", "\"extra\": 1, \"target\""));
    refused(&replaced(EXAMPLE, "\"tool\"", "\"extra\": 1, \"tool\""));
    for key in [
        "target",
        "nvdisasm_version",
        "annotations",
        "entries",
        "sources",
        "compile_steps",
        "tool",
        "version",
        "options",
    ] {
        refused(&replaced(EXAMPLE, &format!("\"{key}\""), "\"other\""));
    }
    refused(&replaced(
        EXAMPLE,
        "\"annotations\": true",
        "\"annotations\": 1",
    ));
    refused(&replaced(
        EXAMPLE,
        "\"annotations\": true",
        "\"annotations\": true, \"annotations\": true",
    ));
}

#[test]
fn duplicate_and_out_of_range_lists_are_refused() {
    let entries = "[\"example_entry\"]";
    refused(&replaced(EXAMPLE, entries, "[\"a\", \"a\"]"));
    refused(&replaced(EXAMPLE, entries, "[]"));
    let many: Vec<String> = (0..65).map(|i| format!("\"a{i}\"")).collect();
    refused(&replaced(
        EXAMPLE,
        entries,
        &format!("[{}]", many.join(",")),
    ));
    let sources = "[\"example.cu\"]";
    refused(&replaced(EXAMPLE, sources, "[\"a\", \"a\"]"));
    refused(&replaced(EXAMPLE, sources, "[]"));
    let step = "{ \"tool\": \"nvcc\", \"version\": \"0.0.1\", \"options\": [\"-example\"] }";
    refused(&replaced(EXAMPLE, step, ""));
    refused(&replaced(EXAMPLE, step, &[step; 5].join(",")));
    assert!(parse(replaced(EXAMPLE, step, &[step; 4].join(",")).as_bytes()).is_ok());
    let options = |n: usize| format!("[{}]", vec!["\"-a\""; n].join(","));
    assert!(parse(replaced(EXAMPLE, "[\"-example\"]", &options(64)).as_bytes()).is_ok());
    refused(&replaced(EXAMPLE, "[\"-example\"]", &options(65)));
    refused(&replaced(EXAMPLE, "\"nvcc\"", "\"clang\""));
}

#[test]
fn a_recipe_over_the_size_limit_is_refused() {
    let padded = |n: usize| format!("{EXAMPLE}{}", " ".repeat(n - EXAMPLE.len()));
    assert!(parse(padded(MAX_RECIPE_BYTES).as_bytes()).is_ok());
    refused(&padded(MAX_RECIPE_BYTES + 1));
}

#[test]
fn a_slash_is_refused_in_options_and_sources() {
    refused(&replaced(EXAMPLE, "\"-example\"", "\"-Idir/sub\""));
    refused(&replaced(EXAMPLE, "\"example.cu\"", "\"dir/example.cu\""));
    refused(&replaced(EXAMPLE, "\"example.cu\"", "\"..\""));
}

#[test]
fn the_target_has_a_fixed_shape() {
    for ok in ["sm_90", "sm_121", "sm_121a", "sm_121f"] {
        assert!(Target::parse(ok).is_some(), "{ok}");
    }
    for bad in [
        "sm_1", "sm_012", "sm_121b", "SM_121", "sm_1210", "sm_", "121", "sm_12af",
    ] {
        assert!(Target::parse(bad).is_none(), "{bad}");
    }
    assert_eq!(Target::parse("sm_90").unwrap().version(), (9, 0));
    assert_eq!(Target::parse("sm_121").unwrap().version(), (12, 1));
}
