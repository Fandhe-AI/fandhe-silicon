//! 3 つの背後実装の `create_pipeline_with_subgroup_size` の本体を守る（TASK-2070 のポインタ）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// 背後実装のソース。
const METAL: &str = include_str!("../src/backend_metal.rs");
const VULKAN: &str = include_str!("../src/backend_vulkan/compute.rs");
const CUDA: &str = include_str!("../src/backend_cuda.rs");

/// 空白を除いた、口の本体の中身。口の宣言が 1 つだけであることも確かめる。
fn body_of(source: &str) -> String {
    let code: String = source.split_whitespace().collect();
    let mut parts = code.split("fncreate_pipeline_with_subgroup_size(");
    let rest = parts.nth(1).expect("the declaration is missing");
    assert_eq!(parts.count(), 0, "expected one declaration");
    let (_, body) = rest
        .split_once("Result<PipelineHandle,ContractError>{")
        .expect("the body is missing");
    let (body, _) = body
        .split_once("fn")
        .expect("another function must follow the body");
    body.to_string()
}

/// ロストの照らしと能力の照らしが初めの 2 つの文で、下位の API・表・キャッシュに触れる文が無い。
#[test]
fn the_loss_and_the_capability_are_checked_before_anything_else() {
    const CHECK: &str =
        "fandhe_silicon_core::launch_attributes::check_subgroup_size_control(self)?;";
    const REFUSAL: &str = "Err(ContractError::Unsupported{op:\"create_pipeline_with_subgroup_size\",backend:BACKEND,})}";
    for (name, source, loss, refusal) in [
        ("metal", METAL, "self.check_not_lost()?;", REFUSAL),
        (
            "vulkan",
            VULKAN,
            "self.check_not_lost()?;",
            "Err(super::unsupported(\"create_pipeline_with_subgroup_size\"))}",
        ),
        (
            "cuda",
            CUDA,
            "{let_deliver=self.lost_delivery();self.check_not_lost()?;}",
            REFUSAL,
        ),
    ] {
        let body = body_of(source);
        let expected = format!("{loss}{CHECK}{refusal}");
        assert!(body.starts_with(&expected), "{name}: {body}");
    }
}
