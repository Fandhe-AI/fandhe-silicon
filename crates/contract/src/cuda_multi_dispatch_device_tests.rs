//! 同じカーネルを同じ記録先に N 回記録して 1 回で投入する試験の純粋な部品（TASK-639 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。足し算 1 本の CUDA C のカーネル（ヘッダを読まない）・入力・
//! CPU の参照・判定・期待する記録の列を持つ。比べは `dispatch_flow_cases` の `stage_verdict` を使う。
//! device の部分は `device` module にあり、`#[ignore]` 付き。エラーは固定の英語の文言で、値を含めない。

use crate::dispatch_call_probe::ExpectedDispatch;
use crate::dispatch_flow_cases::{CaseError, Launch, stage_verdict, u32_ne_bytes};
use fandhe_silicon_core::test_frame::Verdict;

/// カーネルの入口名。
const ADD_ENTRY: &str = "add_one_f32";

/// 要素数。
const LEN: usize = 64;

/// 回数の上限。最大の要素 `LEN - 1 + N` が f32 の整数として厳密に表せる範囲。
const MAX_COUNT: u32 = (1 << 24) - LEN as u32;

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

/// 起動の形。block 1 つ・スレッド `LEN`、束縛 slot 0 と定数 slot 1。
fn repeat_launch() -> Launch {
    Launch {
        threads: [LEN as u32, 1, 1],
        groups: [1, 1, 1],
        layout: vec![0, 1],
        constants: vec![(1, u32_ne_bytes(&[LEN as u32]))],
    }
}

/// 初期の列。`x[i] = i`。
fn initial() -> Vec<f32> {
    (0..LEN).map(|i| i as f32).collect()
}

/// 回数の検査。0 と上限を超える回数は断る。
fn check_count(count: u32) -> Result<(), CaseError> {
    match count {
        0 => Err(CaseError::EmptyScale),
        c if c > MAX_COUNT => Err(CaseError::SizeOverflow),
        _ => Ok(()),
    }
}

/// `count` 回の後の CPU の参照。`x[i] = i + count`。
fn reference(count: u32) -> Result<Vec<f32>, CaseError> {
    check_count(count)?;
    Ok((0..LEN).map(|i| i as f32 + count as f32).collect())
}

/// 出力を参照と比べる。参照が作れなければ `Mismatch`。
fn repeat_verdict(count: u32, got: &[f32]) -> Verdict {
    match reference(count) {
        Ok(want) => stage_verdict("repeat", &want, got),
        Err(_) => Verdict::Mismatch,
    }
}

/// 同じバッファを束縛して使い回す数。確保は 1 件なので `count - 1`。
fn shared_buffers(count: u32) -> Result<u32, CaseError> {
    check_count(count)?;
    Ok(count - 1)
}

/// `count` 回の `dispatch_ex` が渡す束縛の数と定数。
fn expected_dispatches(count: u32) -> Result<Vec<ExpectedDispatch>, CaseError> {
    check_count(count)?;
    let one = ExpectedDispatch {
        bindings: 1,
        constants: repeat_launch().constants,
    };
    Ok((0..count).map(|_| one.clone()).collect())
}

/// 回数を増やして流す順。
const COUNTS: [u32; 7] = [1, 8, 64, 512, 4_096, 32_768, 262_144];

/// 一致が必須の回数。流しが失敗しても不一致として扱う。
const REQUIRED: [u32; 2] = [1, 8];

/// 契約のエラーを写した種類の語（`dispatch_flow::error_kind` の出力）。
/// 流しの本体が作る固定の語は含めない。ここに無い語は不一致にする。
const CONTRACT_KINDS: [&str; 21] = [
    "invalid-combination",
    "device-unavailable",
    "device-lost",
    "device-mismatch",
    "invalid-argument",
    "allocation-failed",
    "artifact-rejected-msl",
    "artifact-rejected-pipeline",
    "artifact-rejected-cuda-c",
    "artifact-rejected-module",
    "artifact-rejected-function",
    "artifact-rejected",
    "validation-failed",
    "timeout",
    "unsupported",
    "capability-insufficient",
    "device-identity-mismatch",
    "unsupported-extension-default",
    "backend-failure",
    "capacity-exceeded",
    "other",
];

/// 1 つの回数の観測。`Failed` は契約のエラーの種類の語を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Observed {
    Match,
    Mismatch,
    Failed(String),
}

/// 結果の行の `outcome` の欄。
fn outcome(o: &Observed) -> String {
    match o {
        Observed::Match => "match".to_string(),
        Observed::Mismatch => "mismatch".to_string(),
        Observed::Failed(kind) => format!("failed:{kind}"),
    }
}

/// 回数ごとの結果の行。
fn count_line(n: u32, o: &Observed) -> String {
    format!("dispatch-count n={n} outcome={}", outcome(o))
}

/// 出力を参照と比べた観測。
fn observe_output(n: u32, out: &[f32]) -> Observed {
    match repeat_verdict(n, out) {
        Verdict::Match => Observed::Match,
        _ => Observed::Mismatch,
    }
}

/// 流しの失敗の表示（`... kind=<種類>`）から種類の語を取り出す。
fn run_failure_kind(text: &str) -> Option<&str> {
    text.rsplit_once("kind=").map(|(_, kind)| kind)
}

/// 種類の語を観測にする。契約のエラーの語の一覧にある語だけを `Failed` にし、
/// 種類が取れない・空・一覧に無い語は不一致にする。
fn failure_observed(kind: Option<&str>) -> Observed {
    match kind {
        Some(k) if CONTRACT_KINDS.contains(&k) => Observed::Failed(k.to_string()),
        _ => Observed::Mismatch,
    }
}

/// 回数を順に流して行を出す。不一致、または一致が必須の回数の失敗は `Mismatch`。
/// それ以外の失敗の行を出したら以降は流さず `Match` で終える。
fn scan(
    counts: &[u32],
    mut run: impl FnMut(u32) -> Observed,
    mut emit: impl FnMut(&str),
) -> Verdict {
    for &n in counts {
        let o = run(n);
        emit(&count_line(n, &o));
        match o {
            Observed::Match => {}
            Observed::Mismatch => return Verdict::Mismatch,
            Observed::Failed(_) if REQUIRED.contains(&n) => return Verdict::Mismatch,
            Observed::Failed(_) => return Verdict::Match,
        }
    }
    Verdict::Match
}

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

    use super::{
        ADD_ENTRY, ADD_SOURCE, COUNTS, check_count, expected_dispatches, failure_observed, initial,
        observe_output, repeat_launch, repeat_verdict, run_failure_kind, scan, shared_buffers,
    };
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::dispatch_call_probe::CallProbe;
    use crate::dispatch_flow::{
        self, RunError, StageKernel, StageLaunch, error_kind, run_repeated,
    };
    use crate::dispatch_flow_cases::Launch;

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

    /// `CONTRACT_KINDS` が `dispatch_flow::error_kind` の出力と過不足なく一致する。
    #[test]
    fn contract_kinds_match_error_kind_outputs() {
        use crate::dispatch_flow::error_kind;
        use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
        use fandhe_silicon_core::error::{ContractError as E, IdentityMismatchReason};
        let art = |kind| E::ArtifactRejected {
            kind,
            reason: String::new(),
        };
        let errors = [
            E::InvalidCombination(String::new()),
            E::DeviceUnavailable(String::new()),
            E::DeviceLost { generation: 0 },
            E::DeviceMismatch,
            E::InvalidArgument(String::new()),
            E::AllocationFailed { requested_bytes: 0 },
            art("msl"),
            art("compute-pipeline"),
            art("cuda-c"),
            art("module"),
            art("function"),
            art("other-kind"),
            E::ValidationFailed(String::new()),
            E::Timeout,
            E::Unsupported {
                op: "op",
                backend: BackendKind::Cuda,
            },
            E::CapabilityInsufficient {
                feature: FeatureId("f"),
                required: CapabilityLevel::S3,
                actual: CapabilityLevel::S0,
            },
            E::DeviceIdentityMismatch {
                reason: IdentityMismatchReason::Mismatch,
            },
            E::UnsupportedExtensionDefault { op: "op" },
            E::BackendFailure {
                op: "op",
                backend: BackendKind::Cuda,
                detail: String::new(),
            },
            E::CapacityExceeded {
                op: "op",
                backend: BackendKind::Cuda,
                capacity: 0,
            },
        ];
        let mut got: Vec<&str> = errors.iter().map(error_kind).collect();
        got.push("other");
        let mut want = CONTRACT_KINDS.to_vec();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    #[test]
    fn reference_adds_the_count_to_every_element() {
        for n in [1u32, 8] {
            let want = reference(n).expect("reference");
            assert_eq!(want.len(), LEN);
            for (i, v) in want.iter().enumerate() {
                assert_eq!(*v, (i as u32 + n) as f32);
            }
        }
        assert_eq!(initial()[LEN - 1], 63.0);
    }

    #[test]
    fn count_check_rejects_zero_and_oversized() {
        assert_eq!(check_count(0), Err(CaseError::EmptyScale));
        assert_eq!(check_count(MAX_COUNT), Ok(()));
        assert_eq!(check_count(MAX_COUNT + 1), Err(CaseError::SizeOverflow));
        assert_eq!(check_count(u32::MAX), Err(CaseError::SizeOverflow));
        let top = reference(MAX_COUNT).expect("reference");
        assert_eq!(top[LEN - 1], (LEN as u32 - 1 + MAX_COUNT) as f32);
        assert_eq!(top[LEN - 1] as u32, LEN as u32 - 1 + MAX_COUNT);
    }

    #[test]
    fn verdict_matches_only_the_reference() {
        let want = reference(8).expect("reference");
        assert_eq!(repeat_verdict(8, &want), Verdict::Match);
        let mut off = want.clone();
        off[3] += 1.0;
        assert_eq!(repeat_verdict(8, &off), Verdict::Mismatch);
        assert_eq!(repeat_verdict(8, &want[1..]), Verdict::Mismatch);
        assert_eq!(repeat_verdict(0, &want), Verdict::Mismatch);
    }

    #[test]
    fn expected_dispatches_pass_one_binding_and_one_constant_each() {
        let d = expected_dispatches(8).expect("dispatches");
        assert_eq!(d.len(), 8);
        for one in &d {
            assert_eq!(
                *one,
                ExpectedDispatch {
                    bindings: 1,
                    constants: vec![(1, u32_ne_bytes(&[64]))],
                }
            );
        }
        assert_eq!(expected_dispatches(0), Err(CaseError::EmptyScale));
    }

    #[test]
    fn one_buffer_is_shared_by_every_dispatch() {
        assert_eq!(shared_buffers(1), Ok(0));
        assert_eq!(shared_buffers(8), Ok(7));
        assert_eq!(shared_buffers(0), Err(CaseError::EmptyScale));
    }

    #[test]
    fn launch_is_one_block_over_the_elements() {
        let l = repeat_launch();
        assert_eq!(l.layout, [0, 1]);
        assert_eq!(l.threads, [64, 1, 1]);
        assert_eq!(l.groups, [1, 1, 1]);
    }

    #[test]
    fn cuda_source_defines_one_entry_without_headers() {
        assert_eq!(ADD_SOURCE.matches("__global__").count(), 1);
        assert!(ADD_SOURCE.contains(&format!("extern \"C\" __global__ void {ADD_ENTRY}(")));
        assert!(!ADD_SOURCE.contains("#include"));
    }

    #[test]
    fn counts_are_in_order_and_accepted() {
        assert!(COUNTS.windows(2).all(|w| w[0] < w[1]));
        for n in COUNTS {
            assert_eq!(check_count(n), Ok(()));
        }
        assert_eq!(REQUIRED, COUNTS[..2]);
    }

    #[test]
    fn count_lines_have_the_fixed_shape() {
        assert_eq!(
            count_line(1, &Observed::Match),
            "dispatch-count n=1 outcome=match"
        );
        assert_eq!(
            count_line(64, &Observed::Mismatch),
            "dispatch-count n=64 outcome=mismatch"
        );
        assert_eq!(
            count_line(4096, &Observed::Failed("timeout".to_string())),
            "dispatch-count n=4096 outcome=failed:timeout"
        );
    }

    #[test]
    fn run_failure_kind_takes_the_trailing_kind() {
        assert_eq!(
            run_failure_kind("run failed: stage=repeat step=dispatch kind=timeout"),
            Some("timeout")
        );
        assert_eq!(run_failure_kind("something else"), None);
    }

    #[test]
    fn run_failure_kind_reads_the_real_display() {
        let e = crate::dispatch_flow::RunError::new("repeat", "submit", "timeout");
        assert_eq!(run_failure_kind(&e.to_string()), Some("timeout"));
    }

    #[test]
    fn flow_kinds_are_mismatch_and_contract_kinds_are_failed() {
        for k in [
            "zero-count",
            "no-compute",
            "not-complete",
            "length-mismatch",
            "size-overflow",
            "output-count",
            "",
            "unknown-new-kind",
        ] {
            assert_eq!(failure_observed(Some(k)), Observed::Mismatch);
        }
        assert_eq!(failure_observed(None), Observed::Mismatch);
        for k in ["timeout", "allocation-failed"] {
            assert_eq!(failure_observed(Some(k)), Observed::Failed(k.to_string()));
        }
    }

    fn scripted(fail_at: u32, o: Observed) -> impl Fn(u32) -> Observed {
        move |n| {
            if n == fail_at {
                o.clone()
            } else {
                Observed::Match
            }
        }
    }

    #[test]
    fn scan_stops_after_the_first_failure_and_matches() {
        let f = scripted(64, Observed::Failed("timeout".to_string()));
        let (mut lines, mut calls) = (Vec::new(), 0);
        let v = scan(
            &COUNTS,
            |n| {
                calls += 1;
                f(n)
            },
            |l| lines.push(l.to_string()),
        );
        assert_eq!(v, Verdict::Match);
        assert_eq!(calls, 3);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2], "dispatch-count n=64 outcome=failed:timeout");
    }

    #[test]
    fn scan_mismatch_fails_at_any_count() {
        let f = scripted(512, Observed::Mismatch);
        let mut lines = Vec::new();
        let v = scan(&COUNTS, f, |l| lines.push(l.to_string()));
        assert_eq!(v, Verdict::Mismatch);
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn scan_requires_one_and_eight() {
        for n in [1u32, 8] {
            let f = scripted(n, Observed::Failed("timeout".to_string()));
            assert_eq!(scan(&COUNTS, f, |_| {}), Verdict::Mismatch);
        }
    }

    #[test]
    fn scan_all_match() {
        let mut lines = Vec::new();
        let v = scan(&COUNTS, |_| Observed::Match, |l| lines.push(l.to_string()));
        assert_eq!(v, Verdict::Match);
        assert_eq!(lines.len(), COUNTS.len());
    }

    #[test]
    fn observe_output_uses_the_reference() {
        let want = reference(8).expect("reference");
        assert_eq!(observe_output(8, &want), Observed::Match);
        let mut off = want.clone();
        off[0] += 1.0;
        assert_eq!(observe_output(8, &off), Observed::Mismatch);
    }
}
