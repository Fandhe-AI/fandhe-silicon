//! `common` の数える道具を、見本の文字列で確かめるテスト（実物の `unsafe` はコミットしない）。
//!
//! 呼び出し先は `common` の `strip_comments_and_literals`・`count_unsafe`・`compare_counts`・
//! `check_backend`。背後実装ごとの個数テスト（`backend_<名前>_unsafe_count.rs`）が「期待値の表どおりか」を
//! 見るのに対し、ここは「道具が増減を正しく数え、食い違いで失敗するか」を見る。
//! 入口は `docs/unsafe-policy.md`、spec TASK-9 のポインタ。
//!
//! 見本の識別子（`g`・`sample_ffi` など）は実在しないダミー。
//! 限界: 「実際が期待より多い」向きは、実物の `unsafe` を置かない限り `check_backend` では作れない。
//! その向きは `compare_counts` への見本で示す。

mod common;

use common::{
    BACKENDS, ExpectedFile, UnsafeCounts, check_backend, compare_counts, count_unsafe,
    strip_comments_and_literals,
};

const fn c(
    block: usize,
    impl_: usize,
    func: usize,
    extern_block: usize,
    other: usize,
) -> UnsafeCounts {
    UnsafeCounts {
        block,
        impl_,
        func,
        extern_block,
        other,
    }
}

/// 見本の表を全行回し、食い違いを名前つきで集めて 1 回で失敗させる。
fn check_samples(samples: &[(&str, &str, UnsafeCounts)]) {
    let mut errors = Vec::new();
    for (name, src, expected) in samples {
        let actual = count_unsafe(src);
        if actual != *expected {
            errors.push(format!("{name}: expected {expected:?}, actual {actual:?}"));
        }
    }
    assert!(
        errors.is_empty(),
        "sample mismatches:\n{}",
        errors.join("\n")
    );
}

#[test]
fn unsafe_inside_comments_is_not_counted() {
    check_samples(&[
        (
            "line comment",
            "// unsafe { g() }\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        (
            "doc comment",
            "/// unsafe { g() }\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        (
            "inner doc comment",
            "//! unsafe { g() }\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        (
            "block comment",
            "/* unsafe { g() } */ fn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        (
            "nested block comment",
            "/* a /* unsafe { g() } */ unsafe { g() } */ fn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        (
            "multi-line block comment",
            "/*\n unsafe { g() }\n unsafe impl X {}\n*/\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
    ]);
}

#[test]
fn real_block_after_comment_is_still_counted() {
    check_samples(&[
        (
            "same line",
            "/* unsafe { g() } */ fn f() { unsafe { g() } }",
            c(1, 0, 0, 0, 0),
        ),
        (
            "next line",
            "// unsafe { g() }\nfn f() { unsafe { g() } }",
            c(1, 0, 0, 0, 0),
        ),
        (
            "trailing comment",
            "fn f() { unsafe { g() } } // unsafe { g() }",
            c(1, 0, 0, 0, 0),
        ),
    ]);
}

#[test]
fn unsafe_inside_string_literals_is_not_counted() {
    check_samples(&[
        (
            "plain",
            r###"fn f() { let _ = "unsafe { g() }"; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "escaped quote",
            r###"fn f() { let _ = "a\" unsafe { g() }"; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "raw 0 hash",
            r###"fn f() { let _ = r"unsafe { g() }"; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "raw 1 hash",
            r###"fn f() { let _ = r#"unsafe { " g() }"#; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "raw 2 hashes",
            r###"fn f() { let _ = r##"unsafe { "# g() }"##; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "byte string",
            r###"fn f() { let _ = b"unsafe { g() }"; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "raw byte string",
            r###"fn f() { let _ = br#"unsafe { g() }"#; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "c string",
            r###"fn f() { let _ = c"unsafe { g() }"; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "raw c string",
            r###"fn f() { let _ = cr#"unsafe { g() }"#; }"###,
            c(0, 0, 0, 0, 0),
        ),
        (
            "multi-line string",
            "fn f() { let _ = \"a\n unsafe { g() }\n b\"; }",
            c(0, 0, 0, 0, 0),
        ),
        (
            "line continuation",
            "fn f() { let _ = \"a \\\n unsafe { g() }\"; }",
            c(0, 0, 0, 0, 0),
        ),
    ]);
}

#[test]
fn real_block_after_literal_is_still_counted() {
    check_samples(&[
        (
            "after string",
            r###"fn f() { let _ = "unsafe { g() }"; unsafe { g() } }"###,
            c(1, 0, 0, 0, 0),
        ),
        (
            "after comment-like strings",
            r###"fn f() { let _ = "//"; let _ = "/*"; unsafe { g() } }"###,
            c(1, 0, 0, 0, 0),
        ),
        (
            "quote inside comment",
            "fn f() { /* \" */ unsafe { g() } }",
            c(1, 0, 0, 0, 0),
        ),
        (
            "lifetime",
            "fn f<'a>(x: &'a u8) -> &'a u8 { unsafe { g(x) } }",
            c(1, 0, 0, 0, 0),
        ),
    ]);
}

#[test]
fn identifiers_containing_unsafe_are_not_counted() {
    check_samples(&[
        (
            "forbid",
            "#![forbid(unsafe_code)]\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        ("deny", "#![deny(unsafe_code)]\nfn f() {}", c(0, 0, 0, 0, 0)),
        ("allow", "#[allow(unsafe_code)]\nmod m {}", c(0, 0, 0, 0, 0)),
        (
            "lint name",
            "#![warn(unsafe_op_in_unsafe_fn)]\nfn f() {}",
            c(0, 0, 0, 0, 0),
        ),
        ("prefix", "fn not_unsafe() {}", c(0, 0, 0, 0, 0)),
        ("suffix", "fn unsafe_helper() {}", c(0, 0, 0, 0, 0)),
        ("digit suffix", "fn unsafe2() {}", c(0, 0, 0, 0, 0)),
        ("upper case", "const UNSAFE: u8 = 0;", c(0, 0, 0, 0, 0)),
        ("capitalized", "struct Unsafe;", c(0, 0, 0, 0, 0)),
        (
            "raw identifier",
            "fn f() { let r#unsafe = 0; }",
            c(0, 0, 0, 0, 0),
        ),
    ]);
}

#[test]
fn unsafe_extern_block_and_fn_are_distinguished() {
    check_samples(&[
        (
            "extern block with abi",
            "unsafe extern \"C\" { fn sample_ffi(); }",
            c(0, 0, 0, 1, 0),
        ),
        (
            "extern block without abi",
            "unsafe extern { fn sample_ffi(); }",
            c(0, 0, 0, 1, 0),
        ),
        (
            "extern fn with abi",
            "unsafe extern \"C\" fn f() {}",
            c(0, 0, 1, 0, 0),
        ),
        (
            "pub extern fn",
            "pub unsafe extern \"C\" fn f() {}",
            c(0, 0, 1, 0, 0),
        ),
        (
            "extern fn without abi",
            "unsafe extern fn f() {}",
            c(0, 0, 1, 0, 0),
        ),
        (
            "extern block with inner fns",
            "unsafe extern \"C\" { pub unsafe fn f(); pub safe fn g(); }",
            c(0, 0, 1, 1, 0),
        ),
    ]);
}

#[test]
fn unsafe_fn_and_impl_forms_are_counted() {
    check_samples(&[
        ("pub unsafe fn", "pub unsafe fn f() {}", c(0, 0, 1, 0, 0)),
        (
            "pub(crate) unsafe fn",
            "pub(crate) unsafe fn f() {}",
            c(0, 0, 1, 0, 0),
        ),
        (
            "indented in impl",
            "impl X {\n    pub unsafe fn f(&self) {}\n}",
            c(0, 0, 1, 0, 0),
        ),
        (
            "pub const unsafe fn",
            "pub const unsafe fn f() {}",
            c(0, 0, 1, 0, 0),
        ),
        ("unsafe impl", "unsafe impl Send for X {}", c(0, 1, 0, 0, 0)),
        (
            "generic unsafe impl",
            "unsafe impl<T> Send for X<T> {}",
            c(0, 1, 0, 0, 0),
        ),
        (
            "fn pointer type",
            "type F = unsafe fn(u8) -> u8;",
            c(0, 0, 1, 0, 0),
        ),
        (
            "extern fn pointer type",
            "type F = unsafe extern \"C\" fn(u8) -> u8;",
            c(0, 0, 1, 0, 0),
        ),
    ]);
}

#[test]
fn block_forms_and_other_kinds_are_counted() {
    check_samples(&[
        ("block", "fn f() { unsafe { g() } }", c(1, 0, 0, 0, 0)),
        ("no space", "fn f() { unsafe{ g() } }", c(1, 0, 0, 0, 0)),
        (
            "brace on next line",
            "fn f() { unsafe\n{ g() } }",
            c(1, 0, 0, 0, 0),
        ),
        (
            "comment before brace",
            "fn f() { unsafe /* x */ { g() } }",
            c(1, 0, 0, 0, 0),
        ),
        (
            "two blocks",
            "fn f() { unsafe { g() } unsafe { g() } }",
            c(2, 0, 0, 0, 0),
        ),
        (
            "fn with inner block",
            "unsafe fn f() { unsafe { g() } }",
            c(1, 0, 1, 0, 0),
        ),
        ("unsafe trait", "unsafe trait T {}", c(0, 0, 0, 0, 1)),
        (
            "unsafe attribute",
            "#[unsafe(no_mangle)]\nfn f() {}",
            c(0, 0, 0, 0, 1),
        ),
    ]);
}

#[test]
fn mixed_kinds_are_counted_per_kind() {
    let src = r###"
//! deny(unsafe_code) の説明 unsafe { g() }
/// unsafe impl の説明
unsafe extern "C" {
    pub unsafe fn sample_ffi();
}
unsafe trait T {}
unsafe impl T for X {}
pub unsafe fn h() {}
fn f() {
    let _ = "unsafe { g() }";
    unsafe { sample_ffi() }
}
"###;
    let actual = count_unsafe(src);
    assert_eq!(actual, c(1, 1, 2, 1, 1));
    assert_eq!(actual.total(), 6);
}

#[test]
fn strip_keeps_line_count_and_removes_comment_and_literal_bodies() {
    let src = "/* a\n unsafe { x }\n*/\nlet a = \"b\n unsafe\n\";\nlet c = r#\"d\nunsafe\n\"#;\n// unsafe\nlet e = 1;\n";
    let out = strip_comments_and_literals(src);
    assert_eq!(out.matches('\n').count(), src.matches('\n').count());
    assert!(!out.contains("unsafe"), "stripped: {out:?}");
    assert!(out.contains("let a") && out.contains("let c") && out.contains("let e"));
}

fn one_block() -> UnsafeCounts {
    count_unsafe("fn f() { unsafe { g() } }")
}

#[test]
fn compare_counts_passes_when_equal() {
    assert_eq!(
        compare_counts("p.rs", &c(1, 0, 0, 0, 0), &one_block()),
        Ok(())
    );
}

#[test]
fn compare_counts_fails_when_actual_exceeds_expected() {
    let err = compare_counts("p.rs", &UnsafeCounts::ZERO, &one_block()).unwrap_err();
    assert_eq!(err, "p.rs: block: expected 0, actual 1");
}

#[test]
fn compare_counts_fails_when_actual_is_below_expected() {
    let err = compare_counts("p.rs", &c(2, 0, 0, 0, 0), &one_block()).unwrap_err();
    assert_eq!(err, "p.rs: block: expected 2, actual 1");
}

#[test]
fn compare_counts_fails_when_only_kinds_differ() {
    let err = compare_counts("p.rs", &c(0, 1, 0, 0, 0), &one_block()).unwrap_err();
    assert!(err.contains("p.rs: impl: expected 1, actual 0"), "{err}");
    assert!(err.contains("p.rs: block: expected 0, actual 1"), "{err}");
}

/// CUDA の背後実装の持ち場にある、ずらさない行（実ファイルの個数のまま）。
const CUDA_EXTRA: [ExpectedFile; 35] = [
    ExpectedFile {
        path: "src/backend_cuda/event.rs",
        source: include_str!("../src/backend_cuda/event.rs"),
        expected: UnsafeCounts {
            block: 5,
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
        path: "src/backend_cuda/encoder_handoff_device_tests.rs",
        source: include_str!("../src/backend_cuda/encoder_handoff_device_tests.rs"),
        expected: UnsafeCounts::ZERO,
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
        path: "src/backend_cuda/context.rs",
        source: include_str!("../src/backend_cuda/context.rs"),
        expected: UnsafeCounts {
            block: 6,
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

/// Metal の背後実装の持ち場にある、ずらさない行。
const METAL_EXTRA: [ExpectedFile; 35] = [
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

/// GL の背後実装の持ち場にある、ずらさない行。
const GL_EXTRA: [ExpectedFile; 54] = [
    ExpectedFile {
        path: "src/backend_gl/egl/creation.rs",
        source: include_str!("../src/backend_gl/egl/creation.rs"),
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
            block: 97,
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

/// 同じ背後実装の持ち場にある、ずらさない行（実ファイルの個数のまま）。
const VULKAN_EXTRA: [ExpectedFile; 19] = [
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

/// 実ファイルの実際の個数を期待値にした表。先頭の行の block だけ `delta` ずらせる。
/// 持ち場に子モジュールの行もあるので、表に足す（足さないと「表に無い」で失敗する）。
fn table_for(path: &'static str, source: &'static str, delta: usize) -> Vec<ExpectedFile> {
    let mut expected = count_unsafe(source);
    expected.block += delta;
    let mut table = vec![ExpectedFile {
        path,
        source,
        expected,
    }];
    if path == "src/backend_metal.rs" {
        table.extend(METAL_EXTRA);
    }
    if path == "src/backend_vulkan.rs" {
        table.extend(VULKAN_EXTRA);
    }
    if path == "src/backend_cuda.rs" {
        table.extend(CUDA_EXTRA);
    }
    if path == "src/backend_gl.rs" {
        table.extend(GL_EXTRA);
    }
    table
}

#[test]
fn check_backend_fails_when_expected_is_off_by_one() {
    let rows: [(&str, &'static str, &'static str); 4] = [
        (
            "metal",
            "src/backend_metal.rs",
            include_str!("../src/backend_metal.rs"),
        ),
        (
            "vulkan",
            "src/backend_vulkan.rs",
            include_str!("../src/backend_vulkan.rs"),
        ),
        (
            "cuda",
            "src/backend_cuda.rs",
            include_str!("../src/backend_cuda.rs"),
        ),
        (
            "gl",
            "src/backend_gl.rs",
            include_str!("../src/backend_gl.rs"),
        ),
    ];
    let names: Vec<&str> = rows.iter().map(|r| r.0).collect();
    assert_eq!(names, BACKENDS, "update this test when BACKENDS changes");

    for (name, path, source) in rows {
        assert_eq!(
            check_backend(name, &table_for(path, source, 0)),
            Ok(()),
            "{name}: exact table must pass"
        );
        let actual = count_unsafe(source).block;
        let err = check_backend(name, &table_for(path, source, 1)).unwrap_err();
        let want = format!("{path}: block: expected {}, actual {actual}", actual + 1);
        assert!(err.contains(&want), "{name}: {err}");
    }
}

/// `cpu_ops/neon.rs` の行の照合と、登録の無いファイルが持ち場にならないことを固定する。
#[test]
fn check_backend_covers_only_the_registered_module() {
    let path = "src/cpu_ops/neon.rs";
    let source = include_str!("../src/cpu_ops/neon.rs");
    assert_eq!(
        check_backend("cpu_ops_neon", &table_for(path, source, 0)),
        Ok(())
    );
    let err = check_backend("cpu_ops_neon", &table_for(path, source, 1)).unwrap_err();
    assert!(
        err.contains("src/cpu_ops/neon.rs: block: expected 3, actual 2"),
        "{err}"
    );
    let other = "src/cpu_ops/simd128.rs";
    let text = include_str!("../src/cpu_ops/simd128.rs");
    let err = check_backend("cpu_ops_neon", &table_for(other, text, 0)).unwrap_err();
    assert!(err.contains("not a file of backend"), "{err}");
}
