//! Vulkan と CUDA の背後実装が、入れ物を作れない口をそのまま返すことを守る（TASK-506）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。
//! 口の動きは `src/no_pipeline_cache.rs` の試験が照らす。

const VULKAN: &str = include_str!("../src/backend_vulkan.rs");
const VULKAN_COMPUTE: &str = include_str!("../src/backend_vulkan/compute.rs");
const CUDA: &str = include_str!("../src/backend_cuda.rs");

/// 空白を除いた列。コメントの行は落とす。
fn squeezed(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

#[track_caller]
fn assert_once(source: &str, what: &str) {
    assert_eq!(squeezed(source).matches(what).count(), 1, "{what}");
}

#[test]
fn both_backends_return_the_port_without_a_cache() {
    for source in [VULKAN, CUDA] {
        assert_once(
            source,
            concat!(
                "fnpipeline_caches(&self,)->Option<&dynfandhe_silicon_core::pipeline_cache::PipelineCacheOps>",
                "{Some(&crate::no_pipeline_cache::NoPipelineCache(BACKEND))}",
            ),
        );
    }
}

#[test]
fn both_backends_hand_the_reported_creation_to_the_shared_body() {
    for source in [VULKAN_COMPUTE, CUDA] {
        assert_once(source, "fncreate_pipeline_reported(");
        assert_once(
            source,
            concat!(
                "ContractError,>{crate::no_pipeline_cache::NoPipelineCache(BACKEND)",
                ".create_pipeline(self,input,layout,options)}",
            ),
        );
    }
}
