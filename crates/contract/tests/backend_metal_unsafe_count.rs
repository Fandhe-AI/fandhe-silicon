//! Metal の背後実装（`src/backend_metal.rs` と `src/backend_metal/` 配下）の `unsafe` の個数を固定する。
//!
//! 期待値の表は本ファイルだけに置く。変えてよいのは `unsafe` の増減を入れる同じ PR の中に限る
//! （入口: `docs/unsafe-policy.md`、spec TASK-9 のポインタ）。数える道具は `common` にある。
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

mod common;

use common::{ExpectedFile, UnsafeCounts, check_backend};

const EXPECTED: &[ExpectedFile] = &[
    ExpectedFile {
        path: "src/backend_metal.rs",
        source: include_str!("../src/backend_metal.rs"),
        expected: UnsafeCounts {
            block: 32,
            func: 3,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/buffer_map_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/buffer_map_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/cpu_gpu_order_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/cpu_gpu_order_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/device_descriptor_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/device_descriptor_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/heap.rs",
        source: include_str!("../src/backend_metal/imp/heap.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/heap_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/heap_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/indirect_dispatch_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/indirect_dispatch_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/label_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/label_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/memory_threshold_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/memory_threshold_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/metallib_input.rs",
        source: include_str!("../src/backend_metal/imp/metallib_input.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_replace.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_replace.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_replace_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_replace_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation/disabled_tests.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation/disabled_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation_cost.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation_cost.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation_kinds.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation_kinds.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation_kinds/resources.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation_kinds/resources.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation_kinds/shaders.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation_kinds/shaders.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/pipeline_validation_report.rs",
        source: include_str!("../src/backend_metal/imp/pipeline_validation_report.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/placement_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/placement_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/resource_report_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/resource_report_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/shader_log.rs",
        source: include_str!("../src/backend_metal/imp/shader_log.rs"),
        expected: UnsafeCounts {
            block: 3,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/shader_log_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/shader_log_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/imp/shader_misc_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/shader_misc_device_tests.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/transient_heap.rs",
        source: include_str!("../src/backend_metal/imp/transient_heap.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_metal/imp/transient_heap_device_tests.rs",
        source: include_str!("../src/backend_metal/imp/transient_heap_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/heap_places.rs",
        source: include_str!("../src/backend_metal/heap_places.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/indirect_dispatch.rs",
        source: include_str!("../src/backend_metal/indirect_dispatch.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/multi_queue.rs",
        source: include_str!("../src/backend_metal/multi_queue.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/render_descriptor.rs",
        source: include_str!("../src/backend_metal/render_descriptor.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/residency.rs",
        source: include_str!("../src/backend_metal/residency.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/validation_child.rs",
        source: include_str!("../src/backend_metal/validation_child.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/validation_cost.rs",
        source: include_str!("../src/backend_metal/validation_cost.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/validation_report.rs",
        source: include_str!("../src/backend_metal/validation_report.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/shader_log.rs",
        source: include_str!("../src/backend_metal/shader_log.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_metal/device_request.rs",
        source: include_str!("../src/backend_metal/device_request.rs"),
        expected: UnsafeCounts::ZERO,
    },
];

#[test]
fn backend_metal_unsafe_count_matches_expected() {
    if let Err(msg) = check_backend("metal", EXPECTED) {
        panic!("unsafe count check failed:\n{msg}");
    }
}
