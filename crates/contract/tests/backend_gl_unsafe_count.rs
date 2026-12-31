//! GL の背後実装（`src/backend_gl.rs` と `src/backend_gl/` 配下）の `unsafe` の個数を固定する。
//!
//! 期待値の表は本ファイルだけに置く。変えてよいのは `unsafe` の増減を入れる同じ PR の中に限る
//! （入口: `docs/unsafe-policy.md`）。数える道具は `common` にある。
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

mod common;

use common::{ExpectedFile, UnsafeCounts, check_backend};

const EXPECTED: &[ExpectedFile] = &[
    ExpectedFile {
        path: "src/backend_gl.rs",
        source: include_str!("../src/backend_gl.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/adapter.rs",
        source: include_str!("../src/backend_gl/adapter.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/bind_group.rs",
        source: include_str!("../src/backend_gl/bind_group.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/binding.rs",
        source: include_str!("../src/backend_gl/binding.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/buffer.rs",
        source: include_str!("../src/backend_gl/buffer.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/checks.rs",
        source: include_str!("../src/backend_gl/checks.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/clear.rs",
        source: include_str!("../src/backend_gl/clear.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/context.rs",
        source: include_str!("../src/backend_gl/context.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/debug.rs",
        source: include_str!("../src/backend_gl/debug.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device.rs",
        source: include_str!("../src/backend_gl/device.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/bind_groups.rs",
        source: include_str!("../src/backend_gl/device/bind_groups.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/compute_dispatch.rs",
        source: include_str!("../src/backend_gl/device/compute_dispatch.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/device/compute_dispatch/tests/indirect.rs",
        source: include_str!("../src/backend_gl/device/compute_dispatch/tests/indirect.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/compute_pipelines.rs",
        source: include_str!("../src/backend_gl/device/compute_pipelines.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/compute_ranges.rs",
        source: include_str!("../src/backend_gl/device/compute_ranges.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/compute_shaders.rs",
        source: include_str!("../src/backend_gl/device/compute_shaders.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/indirect_dispatch.rs",
        source: include_str!("../src/backend_gl/device/indirect_dispatch.rs"),
        expected: UnsafeCounts {
            block: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/device/map_copy.rs",
        source: include_str!("../src/backend_gl/device/map_copy.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/map_ops.rs",
        source: include_str!("../src/backend_gl/device/map_ops.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/programs.rs",
        source: include_str!("../src/backend_gl/device/programs.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/query_sets.rs",
        source: include_str!("../src/backend_gl/device/query_sets.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/readback.rs",
        source: include_str!("../src/backend_gl/device/readback.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/samplers.rs",
        source: include_str!("../src/backend_gl/device/samplers.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/submission.rs",
        source: include_str!("../src/backend_gl/device/submission.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/textures.rs",
        source: include_str!("../src/backend_gl/device/textures.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/transfers.rs",
        source: include_str!("../src/backend_gl/device/transfers.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/texture_copies.rs",
        source: include_str!("../src/backend_gl/device/texture_copies.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/transitions.rs",
        source: include_str!("../src/backend_gl/device/transitions.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/device/views.rs",
        source: include_str!("../src/backend_gl/device/views.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/map_views.rs",
        source: include_str!("../src/backend_gl/map_views.rs"),
        expected: UnsafeCounts {
            block: 2,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/egl.rs",
        source: include_str!("../src/backend_gl/egl.rs"),
        expected: UnsafeCounts {
            block: 60,
            func: 30,
            impl_: 1,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/egl/creation.rs",
        source: include_str!("../src/backend_gl/egl/creation.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/egl/display.rs",
        source: include_str!("../src/backend_gl/egl/display.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/egl/messages.rs",
        source: include_str!("../src/backend_gl/egl/messages.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/egl/setup.rs",
        source: include_str!("../src/backend_gl/egl/setup.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/encoder.rs",
        source: include_str!("../src/backend_gl/encoder.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/fence.rs",
        source: include_str!("../src/backend_gl/fence.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/format.rs",
        source: include_str!("../src/backend_gl/format.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/gl.rs",
        source: include_str!("../src/backend_gl/gl.rs"),
        expected: UnsafeCounts {
            block: 98,
            func: 83,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/gl/load.rs",
        source: include_str!("../src/backend_gl/gl/load.rs"),
        expected: UnsafeCounts {
            block: 14,
            func: 7,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/info.rs",
        source: include_str!("../src/backend_gl/info.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/mapping.rs",
        source: include_str!("../src/backend_gl/mapping.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/message_store.rs",
        source: include_str!("../src/backend_gl/message_store.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/pipeline_input.rs",
        source: include_str!("../src/backend_gl/pipeline_input.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/query.rs",
        source: include_str!("../src/backend_gl/query.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/sampler.rs",
        source: include_str!("../src/backend_gl/sampler.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/simulation.rs",
        source: include_str!("../src/backend_gl/simulation.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/texture.rs",
        source: include_str!("../src/backend_gl/texture.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/transition.rs",
        source: include_str!("../src/backend_gl/transition.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/values.rs",
        source: include_str!("../src/backend_gl/values.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/version.rs",
        source: include_str!("../src/backend_gl/version.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/wgl.rs",
        source: include_str!("../src/backend_gl/wgl.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/wgl/system.rs",
        source: include_str!("../src/backend_gl/wgl/system.rs"),
        expected: UnsafeCounts {
            block: 45,
            func: 21,
            ..UnsafeCounts::ZERO
        },
    },
    ExpectedFile {
        path: "src/backend_gl/wgl/context.rs",
        source: include_str!("../src/backend_gl/wgl/context.rs"),
        expected: UnsafeCounts::ZERO,
    },
    ExpectedFile {
        path: "src/backend_gl/wgl/window.rs",
        source: include_str!("../src/backend_gl/wgl/window.rs"),
        expected: UnsafeCounts::ZERO,
    },
];

#[test]
fn backend_gl_unsafe_count_matches_expected() {
    if let Err(msg) = check_backend("gl", EXPECTED) {
        panic!("unsafe count check failed:\n{msg}");
    }
}
