//! Metal で同じカーネルを同じ記録先に N 回記録して 1 回で投入する試験（TASK-637 のポインタ）。
//!
//! 足し算 1 本の MSL を持ち、入力・CPU の参照・判定・結果の行は `multi_dispatch_test_shared` を使う。
//! device の部分は `device` module にあり、`#[ignore]` 付き。

/// 足し算 1 本のカーネル（Metal Shading Language）。束縛 slot 0 の列の各要素に 1 を足す。
/// 定数 slot 1 は要素数で、添字が要素数以上なら何もしない。
const MSL_SOURCE: &str = r#"
#include <metal_stdlib>
using namespace metal;

kernel void add_one_f32(
    device float* x [[buffer(0)]],
    constant uint& n [[buffer(1)]],
    uint i [[thread_position_in_grid]])
{
    if (i >= n) {
        return;
    }
    x[i] += 1.0f;
}
"#;

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::execution::PipelineInput;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::MSL_SOURCE;
    use crate::backend_metal::MetalDeviceProvider;
    use crate::dispatch_call_probe::CallProbe;
    use crate::dispatch_flow::{
        self, RunError, StageKernel, StageLaunch, error_kind, run_repeated,
    };
    use crate::dispatch_flow_cases::Launch;
    use crate::multi_dispatch_test_shared::{
        ADD_ENTRY, COUNTS, check_count, expected_dispatches, failure_observed, initial,
        observe_output, repeat_launch, repeat_verdict, run_failure_kind, scan, shared_buffers,
    };

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<MetalDeviceProvider>(BackendKind::Metal)
    }

    /// 足し算のカーネルと起動の形を、共通の本体に渡す形にする。
    fn kernel(launch: &Launch) -> StageKernel<'_> {
        StageKernel {
            input: PipelineInput::Msl {
                source: MSL_SOURCE,
                entry_point: ADD_ENTRY,
            },
            launch: StageLaunch {
                layout: &launch.layout,
                constants: &launch.constants,
                groups: launch.groups,
                threads: launch.threads,
                threadgroup_memory: None,
            },
        }
    }

    fn subject(test_id: &str, behavior: &str) -> Subject {
        Subject::from_parts(test_id, &[behavior], &["t-1"]).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 同じカーネルを `count` 回記録して 1 回で投入し、出力が参照と一致し、
    /// 控えの照らしが通ったときだけ `Match`。
    fn repeat_case(test_id: &str, behavior: &str, count: u32) {
        check_count(count).expect("count");
        let shared = shared_buffers(count).expect("shared");
        let want = expected_dispatches(count).expect("dispatches");
        let launch = repeat_launch();
        judge(&subject(test_id, behavior), || {
            let device = match open_device() {
                Ok(d) => d,
                Err(e) => {
                    println!("{e}");
                    return Verdict::Mismatch;
                }
            };
            let probe = match CallProbe::open(device) {
                Ok(probe) => probe,
                Err(e) => {
                    println!("opening allocation failed: kind={}", error_kind(&e));
                    return Verdict::Mismatch;
                }
            };
            let verdict = match run_repeated(&probe, kernel(&launch), &initial(), count) {
                Ok(out) => repeat_verdict(count, &out),
                Err(e) => {
                    println!("{e}");
                    Verdict::Mismatch
                }
            };
            probe.finish(verdict, shared, &want)
        });
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn one_dispatch_in_one_submit_matches_reference() {
        // 項目 ID のポインタ: CMD-2
        repeat_case("multi_dispatch_n1", "CMD-2", 1);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn eight_dispatches_in_one_submit_match_reference() {
        // 項目 ID のポインタ: CMD-2
        repeat_case("multi_dispatch_n8", "CMD-2", 8);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn dispatch_count_grows_in_one_submit_until_first_failure() {
        // 項目 ID のポインタ: CMD-2
        for n in COUNTS {
            check_count(n).expect("count");
        }
        let launch = repeat_launch();
        let init = initial();
        judge(&subject("multi_dispatch_scale", "CMD-2"), || {
            let device = match open_device() {
                Ok(d) => d,
                Err(e) => {
                    println!("{e}");
                    return Verdict::Mismatch;
                }
            };
            scan(
                &COUNTS,
                |n| match run_repeated(device.as_ref(), kernel(&launch), &init, n) {
                    Ok(out) => observe_output(n, &out),
                    Err(e) => failure_observed(run_failure_kind(&e.to_string())),
                },
                |line| println!("{line}"),
            )
        });
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use crate::multi_dispatch_test_shared::ADD_ENTRY;

    #[test]
    fn msl_source_defines_one_entry() {
        assert_eq!(MSL_SOURCE.matches("kernel void ").count(), 1);
        assert!(MSL_SOURCE.contains(&format!("kernel void {ADD_ENTRY}(")));
    }
}
