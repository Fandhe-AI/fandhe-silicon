//! Metal の背後実装が、壊れた MSL・無い入口名・compute の関数でない入口に返す `ArtifactRejected` を、公開の `Device` の compute の入口から確かめる（TASK-489 のポインタ）。
//!
//! `compute()` の 4 つの作成の入口に同じ入力を渡し、返る `kind` と `reason` を照らす。
//! device に触る試験は ignore を付け、専用の device の回でだけ流す。本体は別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! パイプライン状態の作成だけが失敗する入力 2 つは、`kind` が `compute-pipeline` の拒否だけを通す。
//! 結果の名前と判定の部品と、その device の要らない試験を持つ。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, MslFloatFunctions, MslMathMode, PipelineHandle, PipelineInput,
};
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける compute の MSL。入口は `k`。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 文法の誤った MSL。
const BROKEN: &str = "kernel void k( {";

/// `KERNEL` に無い入口名。
const MISSING_ENTRY: &str = "no_such_entry";

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn run_within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

/// `ComputeOnly` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn compute_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

/// 拒否を起こしていない別の device で正しい kernel を 1 回作り、その番号を返す。
fn first_pipeline_id() -> u64 {
    let device = compute_device();
    let compute = device.compute().expect("compute ops");
    let handle = compute
        .create_pipeline(
            PipelineInput::Msl {
                source: KERNEL,
                entry_point: "k",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("a valid kernel must be accepted");
    handle.__backend_id()
}

/// `result` が `kind` が `msl` の `ArtifactRejected` であることを照らし、`reason` を返す。
fn expect_msl_rejection(result: Result<PipelineHandle, ContractError>, label: &str) -> String {
    match result {
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "msl", "{label}: kind");
            reason
        }
        Err(other) => panic!("{label}: unexpected error {other:?}"),
        Ok(_) => panic!("{label}: must be rejected"),
    }
}

/// 作成の結果を名前に変える。`ok`・`msl`・`compute-pipeline`・`other` のどれか。
fn outcome_name(result: &Result<PipelineHandle, ContractError>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(ContractError::ArtifactRejected { kind: "msl", .. }) => "msl",
        Err(ContractError::ArtifactRejected {
            kind: "compute-pipeline",
            ..
        }) => "compute-pipeline",
        Err(_) => "other",
    }
}

#[test]
fn outcome_name_maps_each_result_shape() {
    let rejected = |kind: &'static str| {
        Err(ContractError::ArtifactRejected {
            kind,
            reason: "x".into(),
        })
    };
    assert_eq!(outcome_name(&Ok(PipelineHandle::__backend_new(1, 1))), "ok");
    assert_eq!(outcome_name(&rejected("msl")), "msl");
    assert_eq!(
        outcome_name(&rejected("compute-pipeline")),
        "compute-pipeline"
    );
    assert_eq!(outcome_name(&rejected("render-pipeline")), "other");
    assert_eq!(
        outcome_name(&Err(ContractError::InvalidArgument("x".into()))),
        "other"
    );
}

/// `result` が、パイプライン状態の作成の失敗（`compute-pipeline` の拒否）か。
fn is_pipeline_state_rejection(result: &Result<PipelineHandle, ContractError>) -> bool {
    outcome_name(result) == "compute-pipeline"
}

#[test]
fn only_the_compute_pipeline_kind_is_a_pipeline_state_rejection() {
    let rejected = |kind: &'static str| {
        Err(ContractError::ArtifactRejected {
            kind,
            reason: "x".into(),
        })
    };
    assert!(is_pipeline_state_rejection(&rejected("compute-pipeline")));
    assert!(!is_pipeline_state_rejection(&Ok(
        PipelineHandle::__backend_new(1, 1)
    )));
    assert!(!is_pipeline_state_rejection(&rejected("msl")));
    assert!(!is_pipeline_state_rejection(&rejected("render-pipeline")));
    assert!(!is_pipeline_state_rejection(&Err(
        ContractError::InvalidArgument("x".into())
    )));
}

// ART-73
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_broken_msl_and_a_missing_entry_are_rejected_with_the_msl_kind_by_every_compute_entry() {
    run_within(|| {
        let baseline = first_pipeline_id();
        let device = compute_device();
        let compute = device.compute().expect("compute ops");
        let broken = || PipelineInput::Msl {
            source: BROKEN,
            entry_point: "k",
        };
        let missing = || PipelineInput::Msl {
            source: KERNEL,
            entry_point: MISSING_ENTRY,
        };
        let one = BindingLayout::new(vec![0]);
        let none = BindingLayout::new(vec![]);

        let results = [
            (
                "create_pipeline",
                compute.create_pipeline(broken(), &one),
                compute.create_pipeline(missing(), &one),
            ),
            (
                "create_pipeline_checked",
                compute.create_pipeline_checked(broken(), &none, &[]),
                compute.create_pipeline_checked(missing(), &none, &[]),
            ),
            (
                "create_pipeline_with_requirements",
                compute.create_pipeline_with_requirements(broken(), &one, &[]),
                compute.create_pipeline_with_requirements(missing(), &one, &[]),
            ),
            (
                "create_pipeline_checked_with_requirements",
                compute.create_pipeline_checked_with_requirements(broken(), &none, &[], &[]),
                compute.create_pipeline_checked_with_requirements(missing(), &none, &[], &[]),
            ),
        ];
        for (entry, broken_result, missing_result) in results {
            let reason = expect_msl_rejection(broken_result, entry);
            let rest = reason
                .strip_prefix("MSL compilation failed: ")
                .unwrap_or_else(|| panic!("{entry}: unexpected reason {reason:?}"));
            assert!(!rest.trim().is_empty(), "{entry}: empty description");

            let reason = expect_msl_rejection(missing_result, entry);
            assert_eq!(
                reason,
                format!("entry point `{MISSING_ENTRY}` was not found in the MSL source"),
                "{entry}: reason"
            );
        }

        let handle = compute
            .create_pipeline(
                PipelineInput::Msl {
                    source: KERNEL,
                    entry_point: "k",
                },
                &one,
            )
            .expect("a valid kernel must still be accepted");
        assert_eq!(handle.__backend_id(), baseline);
    });
}

/// 64 KiB の静的な threadgroup メモリを持つ kernel。入口は `k`。
const THREADGROUP_HEAVY: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) {\n\
        threadgroup float big[16384];\n\
        big[tid % 16384] = 1.0;\n\
        threadgroup_barrier(mem_flags::mem_threadgroup);\n\
        out[tid] = big[0];\n\
    }\n";

/// `max_total_threads_per_threadgroup` に 4096 を付けた kernel。入口は `k`。
const MAX_THREADS_HEAVY: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    [[max_total_threads_per_threadgroup(4096)]]\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 候補 1 つを `create_pipeline` に渡し、結果の名前を 1 行で出す。パイプライン状態の作成の失敗でなければ panic する。
fn report_candidate(
    candidate: &'static str,
    source: &'static str,
    entry_point: &'static str,
    slots: Vec<u32>,
) {
    let device = compute_device();
    let compute = device.compute().expect("compute ops");
    let result = compute.create_pipeline(
        PipelineInput::Msl {
            source,
            entry_point,
        },
        &BindingLayout::new(slots),
    );
    let name = outcome_name(&result);
    println!("candidate={candidate} outcome={name}");
    assert!(
        is_pipeline_state_rejection(&result),
        "{candidate}: unexpected outcome {name}"
    );
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn candidate_threadgroup_memory_over_the_limit() {
    run_within(|| {
        report_candidate(
            "threadgroup_memory_over_the_limit",
            THREADGROUP_HEAVY,
            "k",
            vec![0],
        )
    });
}

#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn candidate_max_total_threads_over_the_limit() {
    run_within(|| {
        report_candidate(
            "max_total_threads_over_the_limit",
            MAX_THREADS_HEAVY,
            "k",
            vec![0],
        )
    });
}

/// compute の関数 `k` のほかに、頂点の関数 `v`・フラグメントの関数 `f` を持つ MSL。
const MIXED_KINDS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]]) { out[0] = 1.0; }\n\
    vertex float4 v(uint id [[vertex_id]]) { return float4(0); }\n\
    fragment float4 f() { return float4(0); }\n";

/// 必須の定数を使う頂点の関数 `c` だけを持つ MSL。
const VERTEX_WITH_CONSTANT: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    constant uint N [[function_constant(0)]];\n\
    vertex float4 c(uint id [[vertex_id]]) { return float4(float(N)); }\n";

/// compute の関数でない入口は、4 つの作成の入口と 4 つの MSL の入力のどれでも `msl` で断られ、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_function_of_another_kind_is_rejected_with_the_msl_kind_by_every_compute_entry() {
    run_within(|| {
        let baseline = first_pipeline_id();
        let device = compute_device();
        let compute = device.compute().expect("compute ops");
        let one = BindingLayout::new(vec![0]);
        let none = BindingLayout::new(vec![]);
        for (entry_point, source) in [
            ("v", MIXED_KINDS),
            ("c", VERTEX_WITH_CONSTANT),
            ("f", MIXED_KINDS),
        ] {
            let inputs = || {
                [
                    PipelineInput::Msl {
                        source,
                        entry_point,
                    },
                    PipelineInput::MslSpecialized {
                        source,
                        entry_point,
                        function_constants: &[],
                    },
                    PipelineInput::MslWithOptions {
                        source,
                        entry_point,
                        math_mode: MslMathMode::Safe,
                    },
                    PipelineInput::MslSpecializedWithOptions {
                        source,
                        entry_point,
                        function_constants: &[],
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                ]
            };
            let mut results = Vec::new();
            for input in inputs() {
                results.push(compute.create_pipeline(input, &one));
            }
            for input in inputs() {
                results.push(compute.create_pipeline_checked(input, &none, &[]));
            }
            for input in inputs() {
                results.push(compute.create_pipeline_with_requirements(input, &one, &[]));
            }
            for input in inputs() {
                results.push(compute.create_pipeline_checked_with_requirements(
                    input,
                    &none,
                    &[],
                    &[],
                ));
            }
            assert_eq!(results.len(), 16);
            for (i, result) in results.into_iter().enumerate() {
                let label = format!("{entry_point} {i}");
                assert_eq!(
                    expect_msl_rejection(result, &label),
                    format!("entry point `{entry_point}` is not a kernel function"),
                    "{label}: reason"
                );
            }
        }
        let handle = compute
            .create_pipeline(
                PipelineInput::Msl {
                    source: MIXED_KINDS,
                    entry_point: "k",
                },
                &one,
            )
            .expect("the kernel of the same source must be accepted");
        assert_eq!(handle.__backend_id(), baseline);
    });
}
