//! CUDA の背後実装（`src/backend_cuda.rs` と `src/backend_cuda/` 配下）の `unsafe` の個数を固定する。
//!
//! 期待値の表は本ファイルだけに置く。変えてよいのは `unsafe` の増減を入れる同じ PR の中に限る
//! （入口: `docs/unsafe-policy.md`、spec TASK-9 のポインタ）。数える道具は `common` にある。
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

mod common;

use common::{ExpectedFile, UnsafeCounts, check_backend};

const EXPECTED: &[ExpectedFile] = &[
    ExpectedFile {
        path: "src/backend_cuda.rs",
        source: include_str!("../src/backend_cuda.rs"),
        expected: UnsafeCounts {
            block: 11,
            func: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/buffer_map.rs",
        source: include_str!("../src/backend_cuda/buffer_map.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/buffer_map_device_tests.rs",
        source: include_str!("../src/backend_cuda/buffer_map_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/buffer_map_ops.rs",
        source: include_str!("../src/backend_cuda/buffer_map_ops.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/buffer_memory.rs",
        source: include_str!("../src/backend_cuda/buffer_memory.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/compute_extension.rs",
        source: include_str!("../src/backend_cuda/compute_extension.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/compute_extension_device_tests.rs",
        source: include_str!("../src/backend_cuda/compute_extension_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/cudac_defines_device_tests.rs",
        source: include_str!("../src/backend_cuda/cudac_defines_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/context.rs",
        source: include_str!("../src/backend_cuda/context.rs"),
        expected: UnsafeCounts {
            block: 6,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/encoder_handoff_device_tests.rs",
        source: include_str!("../src/backend_cuda/encoder_handoff_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/event.rs",
        source: include_str!("../src/backend_cuda/event.rs"),
        expected: UnsafeCounts {
            block: 5,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/host_memory.rs",
        source: include_str!("../src/backend_cuda/host_memory.rs"),
        expected: UnsafeCounts {
            block: 3,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/host_memory_device_tests.rs",
        source: include_str!("../src/backend_cuda/host_memory_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/unnumbered_work.rs",
        source: include_str!("../src/backend_cuda/unnumbered_work.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/unnumbered_work_device_tests.rs",
        source: include_str!("../src/backend_cuda/unnumbered_work_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/complex_ops.rs",
        source: include_str!("../src/backend_cuda/complex_ops.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/complex_ops_device_tests.rs",
        source: include_str!("../src/backend_cuda/complex_ops_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/indirect_dispatch.rs",
        source: include_str!("../src/backend_cuda/indirect_dispatch.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/indirect_dispatch_device_tests.rs",
        source: include_str!("../src/backend_cuda/indirect_dispatch_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/managed_memory.rs",
        source: include_str!("../src/backend_cuda/managed_memory.rs"),
        expected: UnsafeCounts {
            block: 3,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/nvrtc_diagnostics.rs",
        source: include_str!("../src/backend_cuda/nvrtc_diagnostics.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/nvrtc_options.rs",
        source: include_str!("../src/backend_cuda/nvrtc_options.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/pipeline_replace.rs",
        source: include_str!("../src/backend_cuda/pipeline_replace.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/pipeline_replace_device_tests.rs",
        source: include_str!("../src/backend_cuda/pipeline_replace_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/pipeline_replace_failure_device_tests.rs",
        source: include_str!("../src/backend_cuda/pipeline_replace_failure_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/pipeline_table.rs",
        source: include_str!("../src/backend_cuda/pipeline_table.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/ptx_entries.rs",
        source: include_str!("../src/backend_cuda/ptx_entries.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/query.rs",
        source: include_str!("../src/backend_cuda/query.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/resource_report_device_tests.rs",
        source: include_str!("../src/backend_cuda/resource_report_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/texture.rs",
        source: include_str!("../src/backend_cuda/texture.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/transient_memory.rs",
        source: include_str!("../src/backend_cuda/transient_memory.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/transient_memory_device_tests.rs",
        source: include_str!("../src/backend_cuda/transient_memory_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/library_call.rs",
        source: include_str!("../src/backend_cuda/library_call.rs"),
        expected: UnsafeCounts {
            block: 8,
            func: 5,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/library_call_device_tests.rs",
        source: include_str!("../src/backend_cuda/library_call_device_tests.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_cuda/library_status.rs",
        source: include_str!("../src/backend_cuda/library_status.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_cuda/status.rs",
        source: include_str!("../src/backend_cuda/status.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
];

#[test]
fn backend_cuda_unsafe_count_matches_expected() {
    if let Err(msg) = check_backend("cuda", EXPECTED) {
        panic!("unsafe count check failed:\n{msg}");
    }
}
