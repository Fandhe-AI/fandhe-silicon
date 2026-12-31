//! 前段の出力とフラグメントの入力の突き合わせを、外の crate から公開の入口だけで確かめる統合試験（TASK-1737）。
//!
//! 拒否は、種別・診断の件数・位置・文を、期待する値のリテラルで照らす。
//! feature `wgsl` が要る。device・背後実装・GPU は使わない。

use fandhe_silicon_core::compile_diagnostic::DiagnosticSeverity;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::{
    CheckedModule, RenderEntry, RenderStage, ValidationFailure, check_source,
    check_stage_interface, resolve_render_entry,
};

/// 検査を通るソースから、モジュールとその段の入口点を作る。
fn select(source: &str, stage: RenderStage) -> (CheckedModule, RenderEntry) {
    let module = check_source(source).unwrap_or_else(|e| panic!("{source}: {e}"));
    let entry = resolve_render_entry(&module, stage, None).unwrap();
    (module, entry)
}

/// 別々のソースの前段とフラグメントを突き合わせる。
fn check(stage: RenderStage, previous: &str, fragment: &str) -> Result<(), ValidationFailure> {
    let (previous, previous_entry) = select(previous, stage);
    let (fragment, fragment_entry) = select(fragment, RenderStage::Fragment);
    check_stage_interface((&previous, &previous_entry), (&fragment, &fragment_entry))
}

/// 拒否の共通の形（診断 1 件・重大度・文の長さ・拒否の値との一致）を照らし、`reason` を返す。
fn rejected(stage: RenderStage, previous: &str, fragment: &str) -> String {
    let failure = check(stage, previous, fragment).expect_err(fragment);
    let [diagnostic] = failure.diagnostics() else {
        panic!("{fragment}: {:?}", failure.diagnostics());
    };
    assert_eq!(diagnostic.severity, DiagnosticSeverity::Error);
    assert!(diagnostic.message.is_ascii() && diagnostic.message.len() <= 128);
    let location = diagnostic.location.expect("location");
    let ContractError::ArtifactRejected { kind, reason } = failure.to_contract_error() else {
        panic!("{fragment}: {:?}", failure.to_contract_error());
    };
    assert_eq!(kind, "wgsl");
    assert_eq!(
        reason,
        format!(
            "{}:{}: {}",
            location.line, location.column, diagnostic.message
        )
    );
    reason
}

fn invalid_argument(result: Result<(), ValidationFailure>) -> String {
    match result.unwrap_err().to_contract_error() {
        ContractError::InvalidArgument(message) => message,
        other => panic!("expected InvalidArgument: {other:?}"),
    }
}

/// `outputs` を出力に持つ頂点のソース。入力の側と行が重ならないように、宣言の前に空行を置く。
fn vertex(outputs: &str) -> String {
    format!(
        "\n\n\n\n\nstruct Zqout {{ @builtin(position) zqpos: vec4f, {outputs} }}\n\
        @vertex fn zqvert() -> Zqout {{ return Zqout(); }}\n"
    )
}

/// `input` を 3 行目の 1 桁目に置いたフラグメントのソース。
fn fragment(input: &str) -> String {
    format!("enable wgpu_mesh_shader, wgpu_per_vertex;\n@fragment fn zqfrag(\n{input}\n) {{}}\n")
}

const VERTEX: RenderStage = RenderStage::Vertex;

// TASK-1737
#[test]
fn an_input_without_an_output_is_rejected() {
    assert_eq!(
        rejected(
            VERTEX,
            &vertex("@location(0) zqa: vec4f"),
            &fragment("@location(1) uv: vec4f")
        ),
        "3:14: fragment input has no matching output: @location(1) uv"
    );
}

// TASK-1737
#[test]
fn an_interpolation_mismatch_is_rejected() {
    assert_eq!(
        rejected(
            VERTEX,
            &vertex("@location(0) @interpolate(linear) zqa: vec4f"),
            &fragment("@location(0) uv: vec4f")
        ),
        "3:14: fragment input interpolation mismatch: @location(0) uv"
    );
}

// TASK-1737
#[test]
fn a_sampling_mismatch_is_rejected() {
    assert_eq!(
        rejected(
            VERTEX,
            &vertex("@location(0) @interpolate(linear, sample) zqa: vec4f"),
            &fragment("@location(0) @interpolate(linear, centroid) uv: vec4f")
        ),
        "3:45: fragment input sampling mismatch: @location(0) uv"
    );
}

// TASK-1737
#[test]
fn a_type_mismatch_is_rejected() {
    for (output, input) in [
        ("vec4f", "vec3f"),
        ("vec2f", "vec4f"),
        ("f32", "vec2f"),
        ("vec2i", "vec2u"),
        ("u32", "f32"),
    ] {
        assert_eq!(
            rejected(
                VERTEX,
                &vertex(&format!("@location(0) @interpolate(flat) zqa: {output}")),
                &fragment(&format!("@location(0) @interpolate(flat) uv: {input}"))
            ),
            "3:33: fragment input type mismatch: @location(0) uv",
            "{output} -> {input}"
        );
    }
}

// TASK-1737
#[test]
fn a_per_primitive_mismatch_is_rejected() {
    assert_eq!(
        rejected(
            VERTEX,
            &vertex("@location(0) zqa: vec4f"),
            &fragment("@location(0) @per_primitive uv: vec4f")
        ),
        "3:29: fragment input per_primitive mismatch: @location(0) uv"
    );
}

// TASK-1737
#[test]
fn matching_interfaces_are_accepted() {
    for (outputs, inputs) in [
        ("", ""),
        ("@location(0) zqa: f32", ""),
        ("", "@builtin(position) zqp: vec4f"),
        ("@location(0) zqa: vec4f", "@location(0) other: vec4f"),
        (
            "@location(5) zqa: vec2f, @location(2) @interpolate(flat, either) zqb: vec3u, \
            @location(9) @interpolate(linear, centroid) zqc: f32",
            "@location(9) @interpolate(linear, centroid) zqx: f32, @builtin(front_facing) zqy: bool, \
            @location(2) @interpolate(flat, either) zqz: vec3u",
        ),
        // 番号は定数式の値で比べる。
        ("@location(2 * 3) zqa: f32", "@location(6) zqx: f32"),
    ] {
        if let Err(e) = check(VERTEX, &vertex(outputs), &fragment(inputs)) {
            panic!("{outputs} / {inputs}: {e}");
        }
    }
    // 1 つのモジュールの中で、同じ構造体を出力と入力に使う。
    let source = "struct V { @builtin(position) p: vec4f, @location(0) uv: vec2f }\n\
        @vertex fn v() -> V { return V(); }\n@fragment fn f(i: V) {}\n";
    let (module, v) = select(source, VERTEX);
    let f = resolve_render_entry(&module, RenderStage::Fragment, None).unwrap();
    assert!(check_stage_interface((&module, &v), (&module, &f)).is_ok());
}

// TASK-1737
#[test]
fn overlapping_differences_are_returned_one_at_a_time_in_order() {
    // 前の違いを 1 つずつ直すと、次の違いが返る。
    let input = fragment("@location(0) @interpolate(linear, sample) @per_primitive uv: vec2f");
    let mut found = Vec::new();
    for output in [
        "@location(1) zqa: f32",
        "@location(0) zqa: f32",
        "@location(0) @interpolate(linear) zqa: f32",
        "@location(0) @interpolate(linear, sample) zqa: f32",
        "@location(0) @interpolate(linear, sample) zqa: vec2f",
    ] {
        found.push(rejected(VERTEX, &vertex(output), &input));
    }
    assert_eq!(
        found,
        [
            "3:58: fragment input has no matching output: @location(0) uv",
            "3:58: fragment input interpolation mismatch: @location(0) uv",
            "3:58: fragment input sampling mismatch: @location(0) uv",
            "3:58: fragment input type mismatch: @location(0) uv",
            "3:58: fragment input per_primitive mismatch: @location(0) uv",
        ]
    );
}

// TASK-1737
#[test]
fn inputs_are_visited_in_declaration_order() {
    let previous = vertex("@location(0) zqa: vec4f");
    // 番号の小さい後ろの入力ではなく、先に書いた入力を返す。
    assert_eq!(
        rejected(
            VERTEX,
            &previous,
            &fragment(
                "@location(0) ok: vec4f,\n@location(8) first: f32,\n@location(3) second: f32"
            )
        ),
        "4:14: fragment input has no matching output: @location(8) first"
    );
    // 構造体の入力は、そのメンバーの名前を指す。
    assert_eq!(
        rejected(
            VERTEX,
            &previous,
            "struct I {\n  @location(0) ok: vec4f,\n  @location(7) member: f32,\n}\n\
            @fragment fn f(i: I, @location(3) second: f32) {}\n"
        ),
        "3:16: fragment input has no matching output: @location(7) member"
    );
}

// TASK-1737
#[test]
fn rejections_carry_no_name_other_than_the_input() {
    let input = fragment("@location(0) @interpolate(linear, sample) @per_primitive uv: vec2f");
    for output in [
        "@location(1) zqa: f32",
        "@location(0) zqa: f32",
        "@location(0) @interpolate(linear, sample) zqa: f32",
        "@location(0) @interpolate(linear, sample) zqa: vec2f",
    ] {
        let reason = rejected(VERTEX, &vertex(output), &input);
        assert!(!reason.to_ascii_lowercase().contains("zq"), "{reason}");
    }
}

// TASK-1737
#[test]
fn an_entry_point_of_another_module_is_an_invalid_argument() {
    let source = format!(
        "{}@fragment fn zqfrag(@location(0) uv: vec4f) {{}}\n",
        vertex("@location(0) zqa: vec4f")
    );
    // 同じソースから作っても、別のモジュールのものは受けない。
    let ((one, v), (two, f)) = (
        select(&source, VERTEX),
        select(&source, RenderStage::Fragment),
    );
    let same = resolve_render_entry(&one, RenderStage::Fragment, None).unwrap();
    assert!(check_stage_interface((&one, &v), (&two, &f)).is_ok());
    for result in [
        check_stage_interface((&two, &v), (&two, &f)),
        check_stage_interface((&one, &v), (&two, &same)),
    ] {
        assert_eq!(
            invalid_argument(result),
            "entry point does not belong to this module"
        );
    }
}

// TASK-1737
#[test]
fn an_entry_point_of_a_wrong_stage_is_an_invalid_argument() {
    let (v, ve) = select(&vertex(""), VERTEX);
    let (f, fe) = select("@fragment fn zqfrag() {}", RenderStage::Fragment);
    assert_eq!(
        invalid_argument(check_stage_interface((&f, &fe), (&f, &fe))),
        "fragment entry point cannot be the previous stage"
    );
    assert_eq!(
        invalid_argument(check_stage_interface((&v, &ve), (&v, &ve))),
        "fragment stage must be a fragment entry point"
    );
}

const MESH: RenderStage = RenderStage::Mesh;

/// `vertices` を頂点の出力、`primitives` をプリミティブの出力に持つ mesh のソース。
fn mesh(vertices: &str, primitives: &str) -> String {
    format!(
        "enable wgpu_mesh_shader;\n\
        struct Zqv {{ @builtin(position) zqpos: vec4f, {vertices} }}\n\
        struct Zqp {{ @builtin(triangle_indices) zqtri: vec3u, {primitives} }}\n\
        struct Zqout {{\n\
        @builtin(vertices) zqvs: array<Zqv, 3>, @builtin(vertex_count) zqvc: u32,\n\
        @builtin(primitives) zqps: array<Zqp, 1>, @builtin(primitive_count) zqpc: u32,\n\
        }}\n\
        var<workgroup> zqo: Zqout;\n\
        @mesh(zqo) @workgroup_size(1) fn zqmesh() {{}}\n"
    )
}

// TASK-1737
#[test]
fn matching_mesh_outputs_are_accepted() {
    let previous = mesh(
        "@location(0) zqa: vec4f, @location(3) @interpolate(flat) zqb: u32",
        "@location(1) @per_primitive zqc: vec2f, @location(2) @per_primitive @interpolate(flat) zqd: i32",
    );
    for inputs in [
        "",
        "@builtin(position) p: vec4f",
        "@location(0) a: vec4f",
        "@location(1) @per_primitive c: vec2f",
        "@location(2) @per_primitive @interpolate(flat) d: i32, @location(0) a: vec4f,\n\
        @location(1) @per_primitive c: vec2f, @location(3) @interpolate(flat) b: u32",
    ] {
        if let Err(e) = check(MESH, &previous, &fragment(inputs)) {
            panic!("{inputs}: {e}");
        }
    }
}

// TASK-1737
#[test]
fn mesh_vertex_output_mismatches_are_rejected() {
    let previous = mesh("@location(0) zqa: vec4f", "");
    for (input, expected) in [
        (
            "@location(1) uv: vec4f",
            "3:14: fragment input has no matching output: @location(1) uv",
        ),
        (
            "@location(0) @interpolate(flat) uv: vec4f",
            "3:33: fragment input interpolation mismatch: @location(0) uv",
        ),
        (
            "@location(0) @interpolate(perspective, sample) uv: vec4f",
            "3:48: fragment input sampling mismatch: @location(0) uv",
        ),
        (
            "@location(0) uv: vec4h",
            "3:14: fragment input type mismatch: @location(0) uv",
        ),
        (
            "@location(0) @per_primitive uv: vec4f",
            "3:29: fragment input per_primitive mismatch: @location(0) uv",
        ),
    ] {
        let source = fragment(input).replacen("enable ", "enable f16, ", 1);
        assert_eq!(rejected(MESH, &previous, &source), expected);
    }
}

// TASK-1737
#[test]
fn mesh_primitive_output_mismatches_are_rejected() {
    let previous = mesh(
        "@location(0) zqa: vec4f",
        "@location(5) @per_primitive @interpolate(linear) zqb: vec2f",
    );
    for (input, expected) in [
        (
            "@location(6) @per_primitive @interpolate(linear) uv: vec2f",
            "3:50: fragment input has no matching output: @location(6) uv",
        ),
        (
            "@location(5) @per_primitive uv: vec2f",
            "3:29: fragment input interpolation mismatch: @location(5) uv",
        ),
        (
            "@location(5) @per_primitive @interpolate(linear, centroid) uv: vec2f",
            "3:60: fragment input sampling mismatch: @location(5) uv",
        ),
        (
            "@location(5) @per_primitive @interpolate(linear) uv: f32",
            "3:50: fragment input type mismatch: @location(5) uv",
        ),
        (
            "@location(5) @interpolate(linear) uv: vec2f",
            "3:35: fragment input per_primitive mismatch: @location(5) uv",
        ),
    ] {
        assert_eq!(rejected(MESH, &previous, &fragment(input)), expected);
    }
}

// TASK-1737
#[test]
fn interpolations_written_differently_but_equal_are_accepted() {
    for (forms, integer) in [
        (
            &[
                "",
                "@interpolate(perspective)",
                "@interpolate(perspective, center)",
            ][..],
            false,
        ),
        (
            &["@interpolate(linear)", "@interpolate(linear, center)"],
            false,
        ),
        (&["@interpolate(flat)", "@interpolate(flat, first)"], true),
    ] {
        let ty = if integer { "vec2u" } else { "vec2f" };
        for output in forms {
            for input in forms {
                let input = format!("@location(0) {input} uv: {ty}");
                let output = format!("@location(0) {output} zqa: {ty}");
                if let Err(e) = check(VERTEX, &vertex(&output), &fragment(&input)) {
                    panic!("{output} / {input}: {e}");
                }
            }
        }
    }
}

// TASK-1737
#[test]
fn an_omitted_interpolation_differs_from_other_written_ones() {
    for (written, phrase) in [
        ("@interpolate(linear)", "interpolation"),
        ("@interpolate(flat)", "interpolation"),
        ("@interpolate(perspective, centroid)", "sampling"),
        ("@interpolate(perspective, sample)", "sampling"),
    ] {
        // 省いた側が出力でも入力でも同じ。
        for (output, input) in [(written, ""), ("", written)] {
            let reason = rejected(
                VERTEX,
                &vertex(&format!("@location(0) {output} zqa: f32")),
                &fragment(&format!("@location(0) {input} uv: f32")),
            );
            let expected = format!(": fragment input {phrase} mismatch: @location(0) uv");
            assert!(reason.ends_with(&expected), "{written}: {reason}");
        }
    }
    // `flat` の 2 つ目の引数の違いも見分ける。
    assert_eq!(
        rejected(
            VERTEX,
            &vertex("@location(0) @interpolate(flat) zqa: u32"),
            &fragment("@location(0) @interpolate(flat, either) uv: u32")
        ),
        "3:41: fragment input sampling mismatch: @location(0) uv"
    );
}

// TASK-1737
#[test]
fn per_vertex_inputs_ignore_the_interpolation_and_compare_the_element() {
    let per_vertex = "@location(0) @interpolate(per_vertex)";
    for interpolation in ["", "@interpolate(linear, sample)", "@interpolate(flat)"] {
        let outputs = format!("@location(0) {interpolation} zqa: vec2f");
        for (stage, previous) in [(VERTEX, vertex(&outputs)), (MESH, mesh(&outputs, ""))] {
            let check = |input: &str| check(stage, &previous, &fragment(input));
            assert!(check(&format!("{per_vertex} uv: array<vec2f, 3>")).is_ok());
            assert_eq!(
                rejected(
                    stage,
                    &previous,
                    &fragment(&format!("{per_vertex} uv: array<vec3f, 3>"))
                ),
                "3:39: fragment input type mismatch: @location(0) uv"
            );
            assert_eq!(
                rejected(
                    stage,
                    &previous,
                    &fragment("@location(4) @interpolate(per_vertex) uv: array<vec2f, 3>")
                ),
                "3:39: fragment input has no matching output: @location(4) uv"
            );
        }
    }
}

// TASK-1737
#[test]
fn only_short_ascii_names_are_shown() {
    let longest = format!("_Z9{}", "a".repeat(61));
    let too_long = format!("{longest}b");
    for (name, shown) in [
        (longest.as_str(), longest.as_str()),
        (too_long.as_str(), "65 bytes"),
        ("座標", "6 bytes"),
        ("uvé", "4 bytes"),
    ] {
        assert_eq!(
            rejected(
                VERTEX,
                &vertex(""),
                &fragment(&format!("@location(4294967295) {name}: f32"))
            ),
            format!("3:23: fragment input has no matching output: @location(4294967295) {shown}")
        );
    }
}

// TASK-1737
#[test]
fn modules_that_fail_validation_are_returned_before_the_comparison() {
    const REPEATED: &str = "@location is repeated in entry point inputs or outputs";
    let bad_vertex = vertex("@location(0) zqa: f32, @location(0) zqb: f32");
    let bad_mesh = mesh(
        "@location(0) zqa: f32",
        "@location(0) @per_primitive zqb: f32",
    );
    let bad_fragment = fragment("@location(7) a: f32,\n@location(7) b: f32");
    let missing = fragment("@location(9) uv: f32");
    // 両方が落ちるときは前段の側が先。位置は落ちた側のソースを指す。
    for next in [&bad_fragment, &missing] {
        assert_eq!(
            rejected(VERTEX, &bad_vertex, next),
            format!("6:72: {REPEATED}")
        );
        assert_eq!(rejected(MESH, &bad_mesh, next), format!("3:55: {REPEATED}"));
    }
    assert_eq!(
        rejected(VERTEX, &vertex(""), &bad_fragment),
        format!("4:1: {REPEATED}")
    );
    // 選んでいない入口点の誤りも返す。
    let unselected = format!(
        "{}@compute @workgroup_size(1) fn zqcomp(@location(0) zqx: f32) {{}}\n",
        vertex("@location(0) zqa: f32")
    );
    assert_eq!(
        rejected(VERTEX, &unselected, &missing),
        "8:39: @location is not allowed for this shader stage"
    );
}

// TASK-1737
#[test]
fn many_values_with_large_numbers_are_compared() {
    const COUNT: u32 = 3000;
    let members = |name: &str, numbers: &mut dyn Iterator<Item = u32>| {
        numbers
            .map(|i| format!("@location({}) {name}{i}: f32, ", u32::MAX - i))
            .collect::<String>()
    };
    let previous = vertex(&members("zqa", &mut (0..COUNT)));
    let source = |numbers: &mut dyn Iterator<Item = u32>| {
        format!(
            "struct I {{ {} }}\n@fragment fn zqfrag(i: I) {{}}\n",
            members("n", numbers)
        )
    };
    assert!(check(VERTEX, &previous, &source(&mut (0..COUNT).rev())).is_ok());
    let reason = rejected(VERTEX, &previous, &source(&mut (0..=COUNT)));
    assert!(
        reason.ends_with(": fragment input has no matching output: @location(4294964295) n3000"),
        "{reason}"
    );
}

// TASK-1737: 署名を固定する。device・背後実装の種類・能力を受けないので、結果はそれらに依らない。
#[test]
fn the_signature_takes_only_modules_and_entry_points() {
    type Selected<'a> = (&'a CheckedModule, &'a RenderEntry);
    type Check = for<'a, 'b> fn(Selected<'a>, Selected<'b>) -> Result<(), ValidationFailure>;
    let check: Check = check_stage_interface;
    let (v, ve) = select(&vertex("@location(0) zqa: f32"), VERTEX);
    let (f, fe) = select(&fragment("@location(0) uv: f32"), RenderStage::Fragment);
    assert!(check((&v, &ve), (&f, &fe)).is_ok());
}
