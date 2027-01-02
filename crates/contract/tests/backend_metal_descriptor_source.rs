//! Metal の device の記述子の指定を照らす順を、ソースの字句で照らす（TASK-1423 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_metal.rs");
const REQUEST: &str = include_str!("../src/backend_metal/device_request.rs");
const TRANSIENT: &str = include_str!("../src/backend_metal/imp/transient_heap.rs");

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `src` の中で `head` から始まる、最初の波かっこの対の中身を、空白を除いて返す。
fn body(src: &str, head: &str) -> String {
    let start = src.find(head).unwrap_or_else(|| panic!("no {head}"));
    let open = start + src[start..].find('{').expect("open brace");
    let mut depth = 0;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return squeeze(&src[open + 1..open + i]);
        }
    }
    panic!("no closing brace for {head}");
}

/// `steps` が、この順に 1 回ずつ現れるか。
fn in_order(body: &str, steps: &[&str]) -> bool {
    let positions: Option<Vec<usize>> = steps
        .iter()
        .map(|step| (body.matches(step).count() == 1).then(|| body.find(step))?)
        .collect();
    positions.is_some_and(|p| p.is_sorted())
}

fn assert_order(body: &str, steps: &[&str]) {
    assert!(in_order(body, steps), "{steps:?}");
}

#[test]
fn values_and_hints_are_checked_before_the_shared_table_and_metal() {
    let build = body(SOURCE, "fn request_build(");
    assert_order(
        &build,
        &[
            "descriptor.check_values()?",
            "check_memory_hints(descriptor.memory_hints)?",
            "SHARED_DEVICES.with(|t|t.borrow()[i]",
            "MTLCreateSystemDefaultDevice()}",
        ],
    );
    assert_order(
        &build,
        &[
            "letuse_table=use_table&&!descriptor.experimental_features.is_enabled();",
            "ifshared&&use_table{",
        ],
    );
}

#[test]
fn claims_are_checked_after_the_device_and_before_the_recording() {
    let described = body(SOURCE, "fn request_described(");
    assert_order(
        &described,
        &["note_request_call()", "request_inner(", "finish_request("],
    );
    assert_order(
        &body(REQUEST, "fn finish_request("),
        &[
            "descriptor.check_requirements(",
            "__backend_begin_trace(",
            "__backend_scoped_with_trace(",
        ],
    );
}

#[test]
fn consent_is_checked_before_the_capabilities_and_the_compile() {
    assert_order(
        &body(SOURCE, "fn create_pipeline_with_requirements("),
        &[
            "self.check_not_lost()?",
            "check_experimental_use(self.experimental,requirements)?",
            "with_msl_input(",
        ],
    );
    assert_order(
        &body(SOURCE, "fn new_render_pipeline_requiring("),
        &[
            "self.check_not_lost()?",
            "check_experimental_use(self.experimental,requirements)?",
            "check_requirements(self,&merged)?",
            "self.new_render_pipeline(",
        ],
    );
}

#[test]
fn the_memory_hint_reaches_the_device_and_keeps_returning_devices_off_the_shared_table() {
    assert_order(
        &body(SOURCE, "fn request_build("),
        &[
            "check_memory_hints(descriptor.memory_hints)?",
            "letuse_table=use_table&&released_memory==ReleasedMemory::Keep;",
            "ifshared&&use_table{",
            "created.released_memory=released_memory;",
        ],
    );
}

#[test]
fn releases_are_rerouted_only_after_the_submissions_finish() {
    assert_order(
        &body(SOURCE, "fn release_finished("),
        &["take_finished_unless(", "self.finish_release("],
    );
    assert_order(
        &body(SOURCE, "fn let_go("),
        &[
            "letto=super::release_to_for(self.released_memory,to);",
            "retire_disposition(&entry.origin,entry.class,to)",
        ],
    );
    assert_order(
        &body(TRANSIENT, "fn finish_transient("),
        &[
            "finish_region(",
            "self.released_memory",
            "drop(heap)",
            "record_returned(",
        ],
    );
}

#[test]
fn a_swapped_or_missing_step_is_rejected() {
    let steps = ["check();", "create();"];
    assert!(in_order("check();create();", &steps));
    assert!(!in_order("create();check();", &steps));
    assert!(!in_order("create();", &steps));
}
