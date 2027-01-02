//! Vulkan の背後実装（`src/backend_vulkan.rs` と `src/backend_vulkan/` 配下）の `unsafe` の個数を固定する。
//!
//! 期待値の表は本ファイルだけに置く。変えてよいのは `unsafe` の増減を入れる同じ PR の中に限る
//! （入口: `docs/unsafe-policy.md`、spec TASK-9 のポインタ）。数える道具は `common` にある。
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

mod common;

use common::{ExpectedFile, UnsafeCounts, check_backend};

const EXPECTED: &[ExpectedFile] = &[
    ExpectedFile {
        path: "src/backend_vulkan.rs",
        source: include_str!("../src/backend_vulkan.rs"),
        expected: UnsafeCounts {
            block: 54,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/compute.rs",
        source: include_str!("../src/backend_vulkan/compute.rs"),
        expected: UnsafeCounts {
            block: 12,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/compute_extension.rs",
        source: include_str!("../src/backend_vulkan/compute_extension.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/dispatch.rs",
        source: include_str!("../src/backend_vulkan/dispatch.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/format_query.rs",
        source: include_str!("../src/backend_vulkan/format_query.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/graphics.rs",
        source: include_str!("../src/backend_vulkan/graphics.rs"),
        expected: UnsafeCounts {
            block: 9,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/texture.rs",
        source: include_str!("../src/backend_vulkan/texture.rs"),
        expected: UnsafeCounts {
            block: 7,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/readback.rs",
        source: include_str!("../src/backend_vulkan/readback.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/render_encoder.rs",
        source: include_str!("../src/backend_vulkan/render_encoder.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/render_pipeline.rs",
        source: include_str!("../src/backend_vulkan/render_pipeline.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/render_submit.rs",
        source: include_str!("../src/backend_vulkan/render_submit.rs"),
        expected: UnsafeCounts {
            block: 12,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/target_copy.rs",
        source: include_str!("../src/backend_vulkan/target_copy.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/sampler.rs",
        source: include_str!("../src/backend_vulkan/sampler.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/query.rs",
        source: include_str!("../src/backend_vulkan/query.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/resource_report_device_tests.rs",
        source: include_str!("../src/backend_vulkan/resource_report_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/shader_arith.rs",
        source: include_str!("../src/backend_vulkan/shader_arith.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/physical_features.rs",
        source: include_str!("../src/backend_vulkan/physical_features.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_vulkan/pipeline_replace.rs",
        source: include_str!("../src/backend_vulkan/pipeline_replace.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/spirv_operands.rs",
        source: include_str!("../src/backend_vulkan/spirv_operands.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_vulkan/test_kernels.rs",
        source: include_str!("../src/backend_vulkan/test_kernels.rs"),
        expected: UnsafeCounts::ZERO,
    },
];

#[test]
fn backend_vulkan_unsafe_count_matches_expected() {
    if let Err(msg) = check_backend("vulkan", EXPECTED) {
        panic!("unsafe count check failed:\n{msg}");
    }
}
