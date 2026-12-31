//! パイプラインごとのシェーダーの検証の、Metal を呼ぶ側のつなぎを、ソースの字句で照らす（TASK-1570 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_metal.rs");
const VALIDATION: &str = include_str!("../src/backend_metal/imp/pipeline_validation.rs");

const COST: &str = include_str!("../src/backend_metal/imp/pipeline_validation_cost.rs");

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `//` で始まる行を除いたコード。
fn code(s: &str) -> String {
    let lines: Vec<&str> = s
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    squeeze(&lines.join("\n"))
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
            return code(&src[open + 1..open + i]);
        }
    }
    panic!("no closing brace for {head}");
}

/// `steps` が、この順に 1 回ずつ現れる。
fn assert_order(body: &str, steps: &[&str]) {
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| {
            assert_eq!(body.matches(step).count(), 1, "{step}");
            body.find(step).expect("counted above")
        })
        .collect();
    assert!(positions.is_sorted(), "{steps:?}: {positions:?}");
}

#[test]
fn only_enabled_takes_the_validated_path() {
    for (head, path) in [
        (
            "fn create_pipeline_with_validation(",
            "returnself.create_validated_pipeline(input,layout);",
        ),
        (
            "fn create_pipeline_checked_with_validation(",
            "returnself.create_validated_pipeline_checked(input,layout,declared);",
        ),
    ] {
        assert_order(
            &body(SOURCE, head),
            &[
                "PipelineShaderValidation::Enabled{",
                path,
                "refuse_shader_validation(",
            ],
        );
    }
}

#[test]
fn the_capability_is_checked_before_the_creation_and_the_state_is_read_before_use() {
    assert_order(
        &body(VALIDATION, "fn create_validated_pipeline("),
        &[
            "self.check_not_lost()?;",
            "check_pipeline_validation_available(OP,self.capabilities.as_ref(),self.pipeline_validation_enabled,)?;",
            "self.create_pipeline_by(",
            "self.create_read_back_state(OP,&validated_descriptor(function))",
        ],
    );
    // 作った状態は、返す前に読み戻して照らす。
    assert_order(
        &body(VALIDATION, "fn create_read_back_state("),
        &[
            "newComputePipelineStateWithDescriptor_options_reflection_error(",
            "check_created_state(op,&state)?;",
            "Ok(state)",
        ],
    );
    assert_order(
        &body(VALIDATION, "fn create_validated_pipeline_checked("),
        &[
            "self.check_not_lost()?;",
            "check_pipeline_validation_available(OP,self.capabilities.as_ref(),self.pipeline_validation_enabled,)?;",
            "self.create_pipeline_checked_by(",
            "self.reflect_descriptor(&validated_descriptor(function),",
            "check_created_state(OP,state)",
        ],
    );
    // 記述子を受ける形は、作った状態を、reflection を読む前と返す前に渡す。
    assert_order(
        &body(SOURCE, "fn reflect_descriptor("),
        &[
            "newComputePipelineStateWithDescriptor_options_reflection_error(",
            "on_created(&state)?;",
            "Ok((state,",
        ],
    );
}

#[test]
fn the_state_is_read_back_in_one_place_and_judged() {
    assert_order(
        &body(VALIDATION, "fn check_created_state("),
        &[
            "state.shaderValidation()",
            "check_validation_read_back(op,read.0)",
        ],
    );
    let validation = code(VALIDATION);
    assert_eq!(validation.matches(".shaderValidation()").count(), 1);
    assert_eq!(validation.matches("setShaderValidation(").count(), 1);
    assert!(validation.contains("setShaderValidation(MTLShaderValidation::Enabled)"));
}

#[test]
fn the_validated_path_does_not_disable_nor_use_an_archive_nor_the_environment() {
    let validation = code(VALIDATION);
    for word in ["Disabled", "Archive", "cache", "env::", "set_var"] {
        assert!(!validation.contains(word), "{word}");
    }
}

#[test]
fn the_device_value_comes_from_one_probe_at_creation() {
    assert_order(
        &body(VALIDATION, "fn probe_pipeline_validation("),
        &[
            "metal_pipeline_validation_query(self.capabilities.as_ref())",
            "newLibraryWithSource_options_error(",
            "&validated_descriptor(&function),",
            "check_created_state(",
        ],
    );
    let source = code(SOURCE);
    assert_order(
        &source,
        &[
            "created.probe=Some(created.run_probes());",
            "created.pipeline_validation_enabled=created.probe_pipeline_validation();",
        ],
    );
    assert!(body(SOURCE, "fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {\n            if let Some(q) = super::metal_workgroup_limit_of(")
        .contains("returnsuper::metal_pipeline_validation_device_query("));
}

/// 時間を測る投入は期限なしで待つ。期限つきの待ちは 1 ms 間隔の確かめで、GPU の時刻も残さない（TASK-1571 のポインタ）。
#[test]
fn the_measured_submission_is_waited_for_without_a_timeout() {
    assert_order(
        &body(COST, "fn submit("),
        &[
            "Instant::now();",
            "device.submit(encoder,&[])",
            "device.wait_blocking(token,None);",
            "started.elapsed()",
            "device.gpu_timing(token)",
        ],
    );
    // ほかの待ちを足して、時間の区間に刻みを入れない。
    let cost = code(COST);
    assert_eq!(cost.matches("wait_blocking(").count(), 1);
    for word in ["poll(", "poll_ex(", "sleep(", "wait_device("] {
        assert!(!cost.contains(word), "{word}");
    }
    // GPU の時間が 1 つも無い子は、結果を作る前に落ちる。
    assert_order(
        &body(COST, "fn measure("),
        &["assert!(has_gpu_time(&submissions),", "CostLine{"],
    );
}
