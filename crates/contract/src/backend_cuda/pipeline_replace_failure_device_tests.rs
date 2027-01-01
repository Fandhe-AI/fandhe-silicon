//! パイプラインの差し替えの断り・失敗した投入・ロスト・並行する読み手を、CUDA の device で照らす試験（TASK-1774 のポインタ）。
//!
//! 結果の差し込みは、driver の呼び出しが済んだ後の結果だけを失敗に替える。積んだカーネルは走る。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use cudarc::driver::sys::CUresult as R;
use fandhe_silicon_core::error_scope::UncapturedErrorNotify;
use fandhe_silicon_core::execution::{CudaCOptions, DType};

use super::pipeline_replace_device_tests::{Bench, Contents, PtxTexts, layout, loaded, record};
use super::wgsl_dispatch_device_tests::{read_words, within, words};
use super::*;

/// 出力の照らしに使う定数。
const C: u32 = 6;

/// 断りの値の種類。NVRTC と driver の文は比べない。
fn kind_of(result: Result<(), ContractError>) -> String {
    match result {
        Err(ContractError::ArtifactRejected { kind, .. }) => format!("rejected {kind}"),
        other => format!("{other:?}"),
    }
}

/// 作成が断る入力。壊れた CUDA C、入口の名前が無い CUDA C、壊れた PTX、入口の名前が無い PTX の順。
fn refused_input(ptx: &PtxTexts, at: usize) -> PipelineInput<'_> {
    let missing = "missing";
    match (at, ptx.input([Contents::CudaC, Contents::Ptx][at / 2])) {
        (0, _) => PipelineInput::CudaC {
            source: "extern \"C\" __global__ void k( {",
            entry_point: "k",
        },
        (2, _) => PipelineInput::Ptx {
            source: "this is not PTX",
            entry_point: "k",
        },
        (_, PipelineInput::CudaC { source, .. }) => PipelineInput::CudaC {
            source,
            entry_point: missing,
        },
        (_, PipelineInput::Ptx { source, .. }) => PipelineInput::Ptx {
            source,
            entry_point: missing,
        },
        _ => unreachable!("the sources are CUDA C and PTX"),
    }
}

/// 断った差し替えは、作成と同じ種類の値を返し、いまの中身もモジュールも数も変えない。次の dispatch も古い中身の語を書く。
#[test]
#[ignore = "requires a CUDA device"]
fn a_refused_replacement_returns_the_value_of_the_creation() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let (key, module) = b.current();
        let kinds = ["cuda-c", "function", "module", "function"];
        for (at, kind) in kinds.into_iter().enumerate() {
            let created = kind_of(
                b.d.create_pipeline(refused_input(&b.ptx, at), &layout())
                    .map(drop),
            );
            assert_eq!(created, format!("rejected {kind}"), "{at}");
            let again = refused_input(&b.ptx, at);
            let replaced = b.d.replace_pipeline(&mut b.pipeline, again);
            assert_eq!(kind_of(replaced), created, "{at}");
            assert!(b.current().0 == key, "{at}");
            assert_eq!(b.pending(), Some(0), "{at}");
            b.assert_runs(Contents::CudaC);
        }
        assert!(loaded(&module));
    });
}

/// `_checked` の差し替えは、宣言とカーネルの引数の食い違いを作成と同じ文で断り、合えば差し替える。
#[test]
#[ignore = "requires a CUDA device"]
fn a_checked_replacement_refuses_a_declaration_the_kernel_does_not_match() {
    let spec = |slot, shape: &'static [u64]| OperandSpec {
        slot,
        dtype: DType::U32,
        shape,
        stride: &[1],
        alignment: 4,
    };
    within(move || {
        let mut b = Bench::new(Contents::CudaC);
        let (key, _) = b.current();
        let wide = [spec(0, &[2]), spec(2, &[8]), spec(3, &[8])];
        let created =
            b.d.create_pipeline_checked(b.ptx.input(Contents::Ptx), &layout(), &wide)
                .map(drop);
        assert!(
            matches!(&created, Err(ContractError::InvalidArgument(m)) if m.starts_with("C2: ")),
            "{created:?}"
        );
        let input = b.ptx.input(Contents::Ptx);
        let replaced = b.d.replace_pipeline_checked(&mut b.pipeline, input, &wide);
        assert_eq!(replaced, created);
        assert!(b.current().0 == key);
        b.assert_runs(Contents::CudaC);

        let input = b.ptx.input(Contents::Ptx);
        let fits = [spec(0, &[1]), spec(2, &[8]), spec(3, &[8])];
        let replaced = b.d.replace_pipeline_checked(&mut b.pipeline, input, &fits);
        assert_eq!(replaced, Ok(()));
        assert!(b.current().0 != key);
        assert_eq!(b.pending(), Some(0));
        b.assert_runs(Contents::Ptx);
    });
}

/// ヘッダ 1 つを置いた一時ディレクトリ。落とすと消す。
struct HeaderDir(PathBuf);

const HEADER: &str = "fandhe_silicon_replace.h";

impl HeaderDir {
    fn new() -> Self {
        let name = format!("fandhe-silicon-replace-{}", std::process::id());
        let made = Self(std::env::temp_dir().join(name));
        std::fs::create_dir(&made.0).expect("directory");
        std::fs::write(
            made.0.join(HEADER),
            "#define VALUE(b, c) ((b) * 9u + (c) + 2000u)\n",
        )
        .expect("header");
        made
    }
}

impl Drop for HeaderDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join(HEADER));
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// ヘッダを読む CUDA C は、探索先を渡した入力で差し替えられる。渡さない入力は `cuda-c` の種類で断り、古い中身が残る。
/// 断った理由は `compile_diagnostics` でも読め、PTX の入力には `Unsupported` を返す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_source_with_a_header_needs_its_include_path() {
    const SOURCE: &str = "#include \"fandhe_silicon_replace.h\"\nextern \"C\" __global__ void k(unsigned int c, unsigned int* a, const unsigned int* b) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; a[i] = VALUE(b[i], c); }";

    within(|| {
        assert!(SOURCE.contains(HEADER));
        let header = HeaderDir::new();
        let paths = [header.0.to_str().expect("unicode")];
        let mut b = Bench::new(Contents::CudaC);
        let plain = || PipelineInput::CudaC {
            source: SOURCE,
            entry_point: "k",
        };
        let refused = b.d.replace_pipeline(&mut b.pipeline, plain());
        assert_eq!(kind_of(refused), "rejected cuda-c");
        b.assert_runs(Contents::CudaC);
        let diagnostics = b.d.compile_diagnostics(plain(), &layout()).expect("read");
        assert!(!diagnostics.is_empty());
        let of_ptx =
            b.d.compile_diagnostics(b.ptx.input(Contents::Ptx), &layout());
        assert!(matches!(of_ptx, Err(ContractError::Unsupported { .. })));

        let with_path = PipelineInput::CudaCWithOptions {
            source: SOURCE,
            entry_point: "k",
            options: CudaCOptions::new().with_include_paths(&paths),
        };
        let replaced = b.d.replace_pipeline(&mut b.pipeline, with_path);
        assert_eq!(replaced, Ok(()));
        // ヘッダの式は `Contents::Ptx` と同じ。
        b.assert_runs(Contents::Ptx);
        assert_eq!(b.pending(), Some(0));
    });
}

/// 命令を積み始めた後に失敗した投入が使う中身は、後の投入が同じ通し番号で完了しても外れず、device の破棄で外れる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_submission_that_fails_after_the_hand_over_keeps_the_module() {
    within(|| {
        for failing in ["cuLaunchKernel", "record_event"] {
            let mut b = Bench::new(Contents::CudaC);
            let (_, old) = b.current();
            let encoder = b.recorded(&b.out(), C);
            b.replace(Contents::Ptx);
            b.d.injection.arm(failing, R::CUDA_ERROR_INVALID_VALUE);
            let failed = b.d.submit(encoder, &[]).map(drop);
            assert!(
                matches!(failed, Err(ContractError::BackendFailure { op, .. }) if op == failing),
                "{failed:?}"
            );
            assert_eq!(b.d.test_submitted_count(), 0, "{failing}");
            assert_eq!(b.pending(), Some(1), "{failing}");
            b.assert_runs(Contents::Ptx);
            assert_eq!(b.d.test_submitted_count(), 1, "{failing}");
            assert_eq!(b.pending(), Some(1), "{failing}");
            assert!(loaded(&old), "{failing}");
            drop(b);
            assert!(!loaded(&old), "{failing}");
        }
    });
}

/// 命令を積む前に断った投入は、次の回収でモジュールを手放す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_submission_refused_before_the_hand_over_lets_the_module_go() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let (_, old) = b.current();
        let out = b.out();
        let encoder = b.recorded(&out, C);
        b.replace(Contents::Ptx);
        assert_eq!(b.pending(), Some(1));
        b.d.free(out);
        assert!(matches!(
            b.d.submit(encoder, &[]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!(b.pending(), Some(0));
        assert!(!loaded(&old));
    });
}

/// 待ちが失敗した投入は `Lost` のままでも、その終了の event の完了を確かめれば、モジュールを外す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_wait_does_not_keep_the_module_of_a_finished_submission() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let (_, old) = b.current();
        let out = b.out();
        let encoder = b.recorded(&out, C);
        b.replace(Contents::Ptx);
        // 門が無いと、待つ前に回収されて同期を通らない。門は期限で開く。
        b.d.arm_gate().expect("arm");
        let token = b.submit(encoder);
        let op = "event_synchronize";
        b.d.injection.arm(op, R::CUDA_ERROR_INVALID_VALUE);
        let waited = b.d.wait_blocking(token, None);
        assert!(
            matches!(&waited, Err(ContractError::BackendFailure { op: failed, .. }) if *failed == op),
            "{waited:?}"
        );
        assert_eq!(b.d.poll(token), CompletionState::Lost);
        assert_eq!(b.pending(), Some(0));
        assert!(!loaded(&old));
        assert!(!b.d.is_lost());
        b.assert_runs(Contents::Ptx);
    });
}

/// ロストの後は差し替えを断り、古いモジュールを外さない。device の破棄は戻り、そこで外れる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_lost_device_refuses_the_replacement_and_keeps_the_old_module() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let (_, old) = b.current();
        let encoder = b.recorded(&b.out(), C);
        b.replace(Contents::OtherCudaC);
        let (key, _) = b.current();
        b.d.simulate_device_lost(DeviceLostReason::Unknown)
            .expect("loss");
        // 使う側が無くなっても、ロストの後の回収は外さない。
        drop(encoder);
        let generation = b.d.current_generation();
        let refused =
            b.d.replace_pipeline(&mut b.pipeline, b.ptx.input(Contents::Ptx));
        assert_eq!(refused, Err(ContractError::DeviceLost { generation }));
        assert!(b.current().0 == key);
        assert_eq!(b.pending(), Some(1));
        assert!(loaded(&old));
        drop(b);
        assert!(!loaded(&old));
    });
}

/// 記録先を捨てて、使う側の無い古いモジュールを 1 つ残した台。次の回収で外れる。
fn with_an_idle_module() -> Bench {
    let mut b = Bench::new(Contents::CudaC);
    let encoder = b.recorded(&b.out(), C);
    b.replace(Contents::Ptx);
    drop(encoder);
    assert_eq!(b.d.pending_pipeline_release_count(), Some(1));
    b
}

/// 前の操作が context に残した失敗の記録は、モジュールを外した後も残る。sticky error なら、外さずにロストへ移る。
#[test]
#[ignore = "requires a CUDA device"]
fn an_earlier_record_survives_the_unload() {
    within(|| {
        for (code, lost) in [
            (R::CUDA_ERROR_INVALID_VALUE, false),
            (R::CUDA_ERROR_ILLEGAL_ADDRESS, true),
        ] {
            let b = with_an_idle_module();
            let context = b.d.stream.context();
            context.record_err::<()>(Err(DriverError(code)));
            assert_eq!(b.pending(), Some(u64::from(lost)), "{code:?}");
            let left = context.check_err().err().map(|e| e.0);
            assert_eq!(left, (!lost).then_some(code));
            assert_eq!(b.d.is_lost(), lost, "{code:?}");
            b.d.errors.deliver_reports();
            assert_eq!(b.d.errors.take_uncaptured_errors(), (Vec::new(), 0));
        }
    });
}

/// 外した時の失敗は、差し替えの結果を変えずに、捕捉されなかったエラーの口へ 1 回届く。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_unload_is_reported_once() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        b.d.injection
            .arm("cuModuleUnload", R::CUDA_ERROR_INVALID_VALUE);
        b.replace(Contents::Ptx);
        assert_eq!(b.pending(), Some(0));
        b.d.errors.deliver_reports();
        let (reported, more) = b.d.errors.take_uncaptured_errors();
        assert!(
            matches!(
                reported[..],
                [ContractError::BackendFailure {
                    op: "cuModuleUnload",
                    ..
                }]
            ),
            "{reported:?}"
        );
        assert_eq!(more, 0);
        b.assert_runs(Contents::Ptx);
    });
}

/// 差し替えの並行の試験の、片方のスレッドの回数。
const ROUNDS: u32 = 20;

/// 差し替えている間に、別のスレッドが別のパイプラインを記録・投入・問合せしても、どちらの出力も正しい。
#[test]
#[ignore = "requires a CUDA device"]
fn another_thread_uses_its_own_pipeline_during_the_replacements() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let own =
            b.d.create_pipeline(b.ptx.input(Contents::OtherCudaC), &layout())
                .expect("pipeline");
        let Bench {
            d,
            ptx,
            pipeline,
            src,
        } = &mut b;
        let (d, ptx, src) = (&*d, &*ptx, &*src);
        let run = |pipeline: &PipelineHandle, contents: Contents, c: u32| {
            let out = words(d, &[0; 8]);
            let mut encoder = d.create_encoder();
            record(d, &mut encoder, pipeline, [src, &out], c);
            let token = d.submit(encoder, &[]).expect("submit");
            while d.poll(token) == CompletionState::Pending {
                std::thread::yield_now();
            }
            assert_eq!(d.poll(token), CompletionState::Complete);
            let expected = contents.output(&(10..18).collect::<Vec<_>>(), c);
            assert_eq!(read_words(d, &out), expected, "{contents:?} {c}");
            d.free(out);
        };
        std::thread::scope(|s| {
            s.spawn(|| (0..ROUNDS).for_each(|c| run(&own, Contents::OtherCudaC, c)));
            for c in 0..ROUNDS {
                let next = [Contents::Ptx, Contents::CudaC][c as usize % 2];
                let replaced = d.replace_pipeline(pipeline, ptx.input(next));
                assert_eq!(replaced, Ok(()), "{c}");
                run(pipeline, next, c);
            }
        });
        assert_eq!(b.pending(), Some(0));
    });
}

/// 読み手が古いモジュールを持つ間は外れず、放せば外れる。別のスレッドが読んでいる間に差し替えても、読みは通り、最後に全部外れる。
#[test]
#[ignore = "requires a CUDA device"]
fn readers_during_the_replacements_only_delay_the_unload() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        // 読み手と同じ取り方で古いモジュールを持ったまま差し替える。重なりを、スレッドの進み方に頼らずに作る。
        let (_, old) = b.current();
        let held = b.d.pipeline_parts("reader", &b.pipeline).expect("parts");
        b.replace(Contents::Ptx);
        assert_eq!(b.pending(), Some(1));
        assert!(loaded(&old));
        b.assert_runs(Contents::Ptx);
        drop(held);
        assert_eq!(b.pending(), Some(0));
        assert!(!loaded(&old));

        let handle = PipelineHandle::__backend_new(
            b.pipeline.__backend_id(),
            b.pipeline.__backend_device_id(),
        );
        let done = AtomicBool::new(false);
        let Bench {
            d, ptx, pipeline, ..
        } = &mut b;
        let (d, ptx) = (&*d, &*ptx);
        std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut reads = 0_u32;
                while !done.load(Ordering::Acquire) || reads == 0 {
                    d.pipeline_compile_info(&handle).expect("compile info");
                    d.pipeline_occupancy(&handle, 4, 0).expect("occupancy");
                    reads += 1;
                }
            });
            for round in 0..ROUNDS {
                let next = [Contents::Ptx, Contents::CudaC][round as usize % 2];
                let replaced = d.replace_pipeline(pipeline, ptx.input(next));
                done.store(round + 1 == ROUNDS || replaced.is_err(), Ordering::Release);
                assert_eq!(replaced, Ok(()), "{round}");
            }
            reader.join().expect("reader");
        });
        // 読み手はもういないので、1 回の回収で全部外れる。
        assert_eq!(b.pending(), Some(0));
        b.assert_runs(Contents::CudaC);
    });
}
