//! CUDA で同じカーネルを同じ記録先に N 回記録して 1 回で投入する試験（TASK-639 のポインタ）。
//!
//! 足し算 1 本の CUDA C のカーネル（ヘッダを読まない）を持ち、入力・CPU の参照・判定・結果の行は
//! `multi_dispatch_test_shared` を使う。device の部分は `device` module にあり、`#[ignore]` 付き。

/// 足し算 1 本の CUDA C のカーネル。引数は slot 0 のバッファと slot 1 の要素数で、
/// 添字が要素数未満のときだけ 1 を足す。ヘッダは読まない。
const ADD_SOURCE: &str = r#"
extern "C" __global__ void add_one_f32(float* x, unsigned int n)
{
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) {
        x[i] += 1.0f;
    }
}
"#;

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(feature = "native-blocking-wait")]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::execution::PipelineInput;
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::ADD_SOURCE;
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::dispatch_call_probe::CallProbe;
    use crate::dispatch_flow::{
        self, RunError, StageKernel, StageLaunch, error_kind, run_repeated,
    };
    use crate::dispatch_flow_cases::Launch;
    use crate::multi_dispatch_test_shared::{
        ADD_ENTRY, COUNTS, check_count, expected_dispatches, failure_observed, initial,
        observe_output, repeat_launch, repeat_verdict, run_failure_kind, scan, shared_buffers,
    };

    const LIMIT: Duration = Duration::from_secs(60);

    /// N を増やす試験だけの上限。
    const SCALE_LIMIT: Duration = Duration::from_secs(600);

    /// `body` を別のスレッドで流し、`limit` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(limit: Duration, body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(limit) {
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
                panic!("the test body did not end within {limit:?}")
            }
        }
    }

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<CudaDeviceProvider>(BackendKind::Cuda)
    }

    /// 足し算のカーネルと起動の形を、共通の本体に渡す形にする。
    fn kernel(launch: &Launch) -> StageKernel<'_> {
        StageKernel {
            input: PipelineInput::CudaC {
                source: ADD_SOURCE,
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
            Declaration::from_parts(&[MachineCombination::CudaNodeB], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 同じカーネルを `count` 回記録して 1 回で投入し、出力が参照と一致し、
    /// 控えの照らしが通ったときだけ `Match`。
    fn repeat_case(test_id: &'static str, behavior: &'static str, count: u32) {
        check_count(count).expect("count");
        let shared = shared_buffers(count).expect("shared");
        let want = expected_dispatches(count).expect("dispatches");
        let launch = repeat_launch();
        let init = initial();
        within(LIMIT, move || {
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
                let verdict = match run_repeated(&probe, kernel(&launch), &init, count) {
                    Ok(out) => repeat_verdict(count, &out),
                    Err(e) => {
                        println!("{e}");
                        Verdict::Mismatch
                    }
                };
                let submits = probe.submit_count();
                let verdict = if verdict == Verdict::Match && submits != 1 {
                    println!("submit count check failed: submits={submits} expected=1");
                    Verdict::Mismatch
                } else {
                    verdict
                };
                probe.finish(verdict, shared, &want)
            });
        });
    }

    // 項目 ID のポインタ: CMD-2
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_one_dispatch_in_one_submit_matches_reference() {
        repeat_case("cuda_multi_dispatch_n1", "CMD-2", 1);
    }

    // 項目 ID のポインタ: CMD-2
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_eight_dispatches_in_one_submit_match_reference() {
        repeat_case("cuda_multi_dispatch_n8", "CMD-2", 8);
    }

    // 項目 ID のポインタ: CMD-2
    #[test]
    #[ignore = "requires a CUDA device"]
    fn cuda_dispatch_count_grows_in_one_submit_until_first_failure() {
        for n in COUNTS {
            check_count(n).expect("count");
        }
        let launch = repeat_launch();
        let init = initial();
        within(SCALE_LIMIT, move || {
            judge(&subject("cuda_multi_dispatch_scale", "CMD-2"), || {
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
        });
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use crate::multi_dispatch_test_shared::ADD_ENTRY;

    #[test]
    fn cuda_source_defines_one_entry_without_headers() {
        assert_eq!(ADD_SOURCE.matches("__global__").count(), 1);
        assert!(ADD_SOURCE.contains(&format!("extern \"C\" __global__ void {ADD_ENTRY}(")));
        assert!(!ADD_SOURCE.contains("#include"));
    }
}
