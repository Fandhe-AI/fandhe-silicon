//! 作成済みのパイプラインの中身の差し替えの出力と、古いモジュールを外す時を、CUDA の device で照らす試験（TASK-1774 のポインタ）。
//!
//! dispatch を含む投入は、この crate の単体試験のビルドだけが走らせる。

use std::sync::Weak;
use std::time::Instant;

use super::wgsl_dispatch_device_tests::{device, read_words, within, words};
use super::wgsl_input_tests::DISPATCH_WGSL;
use super::*;

/// 語の数。2 グループ × 4 スレッドで 1 語ずつ書く。
const LEN: u32 = 8;

/// 書く前の出力の語。
const MARK: u32 = 0xa5a5_a5a5;

/// 番号 0 は定数、2 は出力、3 は入力。CUDA C と PTX は番号の昇順に 3 つを受け、WGSL から作るカーネルは 2 と 3 のポインタ・
/// 長さ・総数を受けて番号 0 を受けない。同じ束縛で、起動に渡す引数の並びが違う。
pub(super) fn layout() -> BindingLayout {
    BindingLayout::new(vec![3, 0, 2])
}

/// `a[i] = <式>` を語ごとに書く CUDA C の入口 `k`。
macro_rules! kernel {
    ($value:literal) => {
        concat!(
            "extern \"C\" __global__ void k(unsigned int c, unsigned int* a, const unsigned int* b) { ",
            "unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; a[i] = ",
            $value,
            "; }"
        )
    };
}

/// 差し替え合う中身。出力の式がどれも違う。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Contents {
    CudaC,
    OtherCudaC,
    Ptx,
    OtherPtx,
    Wgsl,
}

impl Contents {
    const ALL: [Self; 5] = [
        Self::CudaC,
        Self::OtherCudaC,
        Self::Ptx,
        Self::OtherPtx,
        Self::Wgsl,
    ];

    /// 入力の語 `b` と定数 `c` から、CPU で求めた語。
    fn word(self, b: u32, c: u32) -> u32 {
        match self {
            Self::CudaC => b * 5 + c,
            Self::OtherCudaC => (b ^ c) + 1000,
            Self::Ptx => b * 9 + c + 2000,
            Self::OtherPtx => b * 2 + c * 3 + 3000,
            Self::Wgsl => b * 3 + 7,
        }
    }

    pub(super) fn output(self, input: &[u32], c: u32) -> Vec<u32> {
        input.iter().map(|b| self.word(*b, c)).collect()
    }
}

pub(super) fn ramp(first: u32) -> Vec<u32> {
    (first..first + LEN).collect()
}

/// device で作った PTX。差し替えの入力が借りる。
pub(super) struct PtxTexts([String; 2]);

impl PtxTexts {
    fn new(d: &CudaDevice) -> Self {
        let compile = |source: &str| {
            let options = compile_options(d.compute_capability).expect("options");
            cudarc::nvrtc::compile_ptx_with_opts(source, options)
                .expect("NVRTC")
                .to_src()
        };
        Self([
            compile(kernel!("b[i] * 9u + c + 2000u")),
            compile(kernel!("b[i] * 2u + c * 3u + 3000u")),
        ])
    }

    pub(super) fn input(&self, contents: Contents) -> PipelineInput<'_> {
        let entry_point = "k";
        let source = match contents {
            Contents::CudaC => kernel!("b[i] * 5u + c"),
            Contents::OtherCudaC => kernel!("(b[i] ^ c) + 1000u"),
            Contents::Ptx | Contents::OtherPtx => {
                let source = &self.0[usize::from(contents == Contents::OtherPtx)];
                return PipelineInput::Ptx {
                    source,
                    entry_point,
                };
            }
            Contents::Wgsl => {
                return PipelineInput::Wgsl {
                    source: DISPATCH_WGSL,
                    entry_point,
                };
            }
        };
        PipelineInput::CudaC {
            source,
            entry_point,
        }
    }
}

/// 差し替える 1 つのパイプラインと、device・入力のバッファ。
pub(super) struct Bench {
    pub(super) d: CudaDevice,
    pub(super) ptx: PtxTexts,
    pub(super) pipeline: PipelineHandle,
    /// 中身は `ramp(10)`。
    pub(super) src: BufferHandle,
}

impl Bench {
    pub(super) fn new(contents: Contents) -> Self {
        let d = device();
        let ptx = PtxTexts::new(&d);
        let pipeline = d
            .create_pipeline(ptx.input(contents), &layout())
            .expect("pipeline");
        let src = words(&d, &ramp(10));
        Self {
            d,
            ptx,
            pipeline,
            src,
        }
    }

    pub(super) fn replace(&mut self, contents: Contents) {
        let input = self.ptx.input(contents);
        let replaced = self.d.replace_pipeline(&mut self.pipeline, input);
        assert_eq!(replaced, Ok(()), "{contents:?}");
    }

    /// 出力の前の語は `MARK`。
    pub(super) fn out(&self) -> BufferHandle {
        words(&self.d, &[MARK; LEN as usize])
    }

    /// いまの中身の dispatch を、`src` から `out` へ積む。
    pub(super) fn record(&self, encoder: &mut CommandEncoder, out: &BufferHandle, c: u32) {
        record(&self.d, encoder, &self.pipeline, [&self.src, out], c);
    }

    /// 1 件の記録先。
    pub(super) fn recorded(&self, out: &BufferHandle, c: u32) -> CommandEncoder {
        let mut encoder = self.d.create_encoder();
        self.record(&mut encoder, out, c);
        encoder
    }

    pub(super) fn submit(&self, encoder: CommandEncoder) -> SubmitToken {
        self.d.submit(encoder, &[]).expect("submit")
    }

    pub(super) fn wait(&self, token: SubmitToken) {
        assert_eq!(self.d.wait_blocking(token, None), Ok(()));
    }

    /// いまの中身を 1 回走らせて完了まで待ち、出力のバッファを返す。
    pub(super) fn run(&self, c: u32) -> BufferHandle {
        let out = self.out();
        self.wait(self.submit(self.recorded(&out, c)));
        out
    }

    /// `out` が、`src` を読んだ `contents` の出力と全部の語で一致する。
    pub(super) fn assert_written(&self, contents: Contents, out: &BufferHandle, c: u32) {
        let expected = contents.output(&ramp(10), c);
        assert_eq!(read_words(&self.d, out), expected, "{contents:?}");
    }

    /// いまの中身が `contents` の出力を書く。
    pub(super) fn assert_runs(&self, contents: Contents) {
        self.assert_written(contents, &self.run(6), 6);
    }

    /// 回収の入口を 1 回通した後の、置き換えられて残る中身の数。
    pub(super) fn pending(&self) -> Option<u64> {
        self.d.release_finished();
        self.d.pending_pipeline_release_count()
    }

    /// いまの中身の鍵と、モジュールの弱い参照。参照は、モジュールを外すのを妨げない。
    pub(super) fn current(&self) -> (RunKey, Weak<CudaModule>) {
        let table = self.d.lock_pipelines();
        let (key, entry) = table
            .current(self.pipeline.__backend_id())
            .expect("registered");
        (key, Arc::downgrade(&entry._module))
    }

    /// 投入が、投入済みの表に残っている。回収の後に残っていれば、回収の時に終わっていなかった。
    fn in_flight(&self, token: &SubmitToken) -> bool {
        let submissions = self.d.lock_submissions();
        submissions.pending.contains_key(&token.sequence)
    }
}

/// `pipeline` の dispatch を 1 件積む。
pub(super) fn record(
    d: &CudaDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    [src, out]: [&BufferHandle; 2],
    c: u32,
) {
    d.dispatch_ex(
        encoder,
        pipeline,
        &[Binding::new(2, out, 0), Binding::new(3, src, 0)],
        &[ConstantBinding::new(0, &c.to_ne_bytes())],
        [LEN / 4, 1, 1],
        [4, 1, 1],
        &[],
    )
    .expect("dispatch_ex");
}

/// モジュールがまだ外れていないか。
pub(super) fn loaded(module: &Weak<CudaModule>) -> bool {
    module.strong_count() != 0
}

/// 門が先に開いた回をやり直す上限。
const GATE_ATTEMPTS: usize = 5;

/// 門は期限が来ると自分で開く。`attempt` は、門で止めている間の数を確かめたら真、先に開いていたら偽を返す。
/// 上限まで 1 度も確かめられなければ失敗とする。
fn check_while_gated(attempt: impl FnMut() -> bool) {
    assert!(
        std::iter::repeat_with(attempt)
            .take(GATE_ATTEMPTS)
            .any(|checked| checked),
        "the gate opened too early in every attempt"
    );
}

/// 中身の出力は、どの 2 つの組でも、書く前の語とも、どの語も違う。device に触らない。
#[test]
fn the_outputs_tell_the_contents_apart() {
    for (first, c) in [(10, 6), (300, 41)] {
        let outputs = Contents::ALL.map(|contents| contents.output(&ramp(first), c));
        for (at, output) in outputs.iter().enumerate() {
            assert!(output.iter().all(|word| *word != MARK));
            for other in &outputs[..at] {
                assert!(output.iter().zip(other).all(|(a, b)| a != b), "{at}");
            }
        }
    }
}

/// 差し替えた後の dispatch は、同じ入力から作った別のパイプラインと同じ語を書く。前に終わった投入の出力は変わらない。
/// 同じ種類の間と、どの 2 つの種類の間も、両方の向きを通る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_dispatch_after_the_replacement_writes_the_output_of_the_new_contents() {
    use Contents::{CudaC, OtherCudaC, OtherPtx, Ptx, Wgsl};

    within(|| {
        let mut b = Bench::new(CudaC);
        b.assert_runs(CudaC);
        for next in [OtherCudaC, Ptx, OtherPtx, Wgsl, Ptx, CudaC, Wgsl, CudaC] {
            let (_, old) = b.current();
            let before = b.run(3);
            let kept = read_words(&b.d, &before);
            b.replace(next);
            assert_eq!(b.pending(), Some(0));
            assert!(!loaded(&old), "{next:?}");
            let separate =
                b.d.create_pipeline(b.ptx.input(next), &layout())
                    .expect("separate pipeline");
            for (first, c) in [(10, 6), (300, 41)] {
                let src = words(&b.d, &ramp(first));
                let [replaced, reference] = [&b.pipeline, &separate].map(|pipeline| {
                    let out = b.out();
                    let mut encoder = b.d.create_encoder();
                    record(&b.d, &mut encoder, pipeline, [&src, &out], c);
                    b.wait(b.submit(encoder));
                    read_words(&b.d, &out)
                });
                assert_eq!(replaced, next.output(&ramp(first), c), "{next:?}");
                assert_eq!(replaced, reference, "{next:?}");
                assert_eq!(read_words(&b.d, &src), ramp(first));
            }
            assert_eq!(read_words(&b.d, &before), kept, "{next:?}");
        }
    });
}

/// 差し替えをまたいで同じ記録先に積んだ dispatch は、記録した時の中身の語を書く。引数の並びが違う中身の間でも同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn one_encoder_runs_the_contents_of_each_record() {
    use Contents::{CudaC, OtherCudaC, OtherPtx, Ptx, Wgsl};

    within(|| {
        for [old, new] in [
            [CudaC, OtherCudaC],
            [Ptx, OtherPtx],
            [CudaC, Wgsl],
            [Wgsl, Ptx],
        ] {
            let mut b = Bench::new(old);
            let (_, old_module) = b.current();
            let outs = [b.out(), b.out()];
            let mut encoder = b.recorded(&outs[0], 6);
            b.replace(new);
            b.record(&mut encoder, &outs[1], 9);
            assert_eq!(b.pending(), Some(1));
            b.wait(b.submit(encoder));
            b.assert_written(old, &outs[0], 6);
            b.assert_written(new, &outs[1], 9);
            assert_eq!(b.pending(), Some(0));
            assert!(!loaded(&old_module), "{old:?}");
        }
    });
}

/// 門で止めた投入の間は古いモジュールを外さず、完了の後に外す。
#[test]
#[ignore = "requires a CUDA device"]
fn the_old_module_stays_until_the_gated_submission_completes() {
    within(|| {
        check_while_gated(|| {
            let mut b = Bench::new(Contents::CudaC);
            let (_, old) = b.current();
            let out = b.out();
            let encoder = b.recorded(&out, 6);
            b.replace(Contents::Ptx);
            b.d.arm_gate().expect("arm");
            let token = b.submit(encoder);
            let seen = (b.pending(), loaded(&old));
            let gated = b.in_flight(&token);
            if gated {
                assert_eq!(seen, (Some(1), true));
            }
            b.d.open_gate().expect("open");
            b.wait(token);
            assert_eq!(b.pending(), Some(0));
            assert!(!loaded(&old));
            b.assert_written(Contents::CudaC, &out, 6);
            b.assert_runs(Contents::Ptx);
            gated
        });
    });
}

/// 投入が終わる前に差し替えても、その投入は古い中身の語を書き、古いモジュールは完了の後に外れる。
///
/// 新しいモジュールの読み込みが、止めた stream を待つかは driver が決める。待てば門の期限まで戻らないので、差し替えに掛かった時間と、
/// 止めている間の数を確かめられたかを 1 行に出す。
#[test]
#[ignore = "requires a CUDA device"]
fn replacing_during_a_submission_leaves_its_output_alone() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        let (_, old) = b.current();
        let out = b.out();
        let encoder = b.recorded(&out, 6);
        b.d.arm_gate().expect("arm");
        let token = b.submit(encoder);
        let started = Instant::now();
        b.replace(Contents::Ptx);
        let took = started.elapsed();
        let seen = (b.pending(), loaded(&old));
        let gated = b.in_flight(&token);
        if gated {
            assert_eq!(seen, (Some(1), true));
        }
        println!(
            "replace during a gated submission: us={} gated={gated}",
            took.as_micros()
        );
        b.d.open_gate().expect("open");
        b.wait(token);
        assert_eq!(b.pending(), Some(0));
        assert!(!loaded(&old));
        b.assert_written(Contents::CudaC, &out, 6);
        b.assert_runs(Contents::Ptx);
    });
}

/// 2 回差し替え、置き換えた 2 世代をそれぞれ 1 つの記録先が使っている台。
struct Generations {
    b: Bench,
    encoders: [CommandEncoder; 2],
    outs: [BufferHandle; 2],
    modules: [Weak<CudaModule>; 3],
}

impl Generations {
    fn new() -> Self {
        let mut b = Bench::new(Contents::CudaC);
        let outs = [b.out(), b.out()];
        let (_, oldest) = b.current();
        let first = b.recorded(&outs[0], 6);
        b.replace(Contents::Ptx);
        let (_, middle) = b.current();
        let second = b.recorded(&outs[1], 9);
        b.replace(Contents::OtherCudaC);
        let (_, newest) = b.current();
        let made = Self {
            b,
            encoders: [first, second],
            outs,
            modules: [oldest, middle, newest],
        };
        assert_eq!(made.b.pending(), Some(2));
        assert_eq!(loaded_each(&made.modules), [true; 3]);
        made
    }
}

fn loaded_each(modules: &[Weak<CudaModule>; 3]) -> [bool; 3] {
    [0, 1, 2].map(|at| loaded(&modules[at]))
}

fn assert_generations(b: &Bench, outs: &[BufferHandle; 2], modules: &[Weak<CudaModule>; 3]) {
    assert_eq!(b.pending(), Some(0));
    assert_eq!(loaded_each(modules), [false, false, true]);
    b.assert_written(Contents::CudaC, &outs[0], 6);
    b.assert_written(Contents::Ptx, &outs[1], 9);
    b.assert_runs(Contents::OtherCudaC);
}

/// 先の投入だけが完了した間は、その世代のモジュールだけが外れている。
#[test]
#[ignore = "requires a CUDA device"]
fn a_completed_submission_releases_only_its_own_generation() {
    within(|| {
        check_while_gated(|| {
            let Generations {
                b,
                encoders: [first, second],
                outs,
                modules,
            } = Generations::new();
            let first = b.submit(first);
            b.d.arm_gate().expect("arm");
            let second = b.submit(second);
            b.wait(first);
            let seen = (b.pending(), loaded_each(&modules));
            let gated = b.in_flight(&second);
            if gated {
                assert_eq!(seen, (Some(1), [false, true, true]));
            }
            b.d.open_gate().expect("open");
            b.wait(second);
            assert_generations(&b, &outs, &modules);
            gated
        });
    });
}

/// 後の世代の投入が先に完了しても、投入していない前の世代のモジュールは残り、後から前の世代の語を書く。
#[test]
#[ignore = "requires a CUDA device"]
fn a_later_generation_completing_first_keeps_the_older_one() {
    within(|| {
        let Generations {
            b,
            encoders: [first, second],
            outs,
            modules,
        } = Generations::new();
        b.wait(b.submit(second));
        assert_eq!(b.pending(), Some(1));
        assert_eq!(loaded_each(&modules), [true, false, true]);
        b.wait(b.submit(first));
        assert_generations(&b, &outs, &modules);
    });
}

/// 使う側の無い中身は差し替えの中で外し、捨てた記録先の分は次の回収で外す。
#[test]
#[ignore = "requires a CUDA device"]
fn a_discarded_encoder_lets_the_module_go() {
    within(|| {
        let mut b = Bench::new(Contents::CudaC);
        for next in [Contents::Ptx, Contents::CudaC] {
            let (_, old) = b.current();
            b.replace(next);
            assert_eq!(b.d.pending_pipeline_release_count(), Some(0));
            assert!(!loaded(&old));
        }
        let out = b.out();
        let (_, old) = b.current();
        let encoder = b.recorded(&out, 6);
        for next in [Contents::Ptx, Contents::OtherCudaC] {
            b.replace(next);
            assert_eq!(b.pending(), Some(1));
            assert!(loaded(&old));
        }
        drop(encoder);
        assert_eq!(b.pending(), Some(0));
        assert!(!loaded(&old));
        assert_eq!(read_words(&b.d, &out), [MARK; LEN as usize]);
    });
}

/// 渡された動的な共有メモリの末尾の語を通して、`first` にグループの番号を足した語を書く CUDA C。
macro_rules! last_word {
    ($first:literal) => {
        concat!(
            "extern \"C\" __global__ void k(unsigned int* out, unsigned int words) { ",
            "extern __shared__ unsigned int scratch[]; if (threadIdx.x == 0) { scratch[words - 1] = ",
            $first,
            " + blockIdx.x; out[blockIdx.x] = scratch[words - 1]; } }"
        )
    };
}

/// 共有メモリの上限を宣言して作ったパイプラインは、差し替えた後も宣言の分まで使え、超えれば記録を断る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_replacement_keeps_the_declared_group_memory() {
    within(|| {
        let d = device();
        let bytes = d
            .extensions
            .shared_memory
            .opt_in_bytes
            .expect("opt-in limit");
        let input = |source| PipelineInput::CudaC {
            source,
            entry_point: "k",
        };
        let layout = BindingLayout::new(vec![0, 1]);
        let mut pipeline = d
            .create_pipeline_with_group_memory(input(last_word!("41u")), &layout, &[], bytes)
            .expect("pipeline");
        let replaced = d.replace_pipeline(&mut pipeline, input(last_word!("70u")));
        assert_eq!(replaced, Ok(()));
        let bytes = u32::try_from(bytes).expect("limit");
        let out = words(&d, &[MARK; 2]);
        let mut encoder = d.create_encoder();
        let mut record = |bytes: u32| {
            d.dispatch_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &out, 0)],
                &[ConstantBinding::new(1, &(bytes / 4).to_ne_bytes())],
                [2, 1, 1],
                [4, 1, 1],
                &[ThreadgroupMemory::new(0, bytes)],
            )
        };
        let over = record(bytes + 4);
        assert!(
            matches!(over, Err(ContractError::InvalidArgument(_))),
            "{over:?}"
        );
        assert_eq!(record(bytes), Ok(()));
        let token = d.submit(encoder, &[]).expect("submit");
        assert_eq!(d.wait_blocking(token, None), Ok(()));
        assert_eq!(read_words(&d, &out), [70, 71]);
    });
}
