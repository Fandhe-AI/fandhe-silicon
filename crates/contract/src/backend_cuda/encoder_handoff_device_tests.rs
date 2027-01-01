//! 記録を終えた記録先を持ち続け、後で別のスレッドから投入する試験と、投入の直後にバッファの対応付けを求める試験（TASK-628 のポインタ）。
//!
//! カーネルを含む投入は、この crate の単体の試験のビルドだけが走らせる。

use super::*;
use std::sync::mpsc;
use std::time::Duration;

/// 各試験の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// カーネルが書く語の数。
const WORDS: u32 = 50;

/// バッファの語の数。`WORDS` から後ろはカーネルが書かない。
const LEN: u32 = 64;

/// `x[i] = x[i] * k + (i + 1)` を先頭の `n` 語に当てる。引数の順は slot 0〜2。
const STEP: &str = "extern \"C\" __global__ void step(unsigned int* x, unsigned int k, unsigned int n) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; if (i < n) { x[i] = x[i] * k + (i + 1u); } }";

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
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

/// カーネルを当てる前の語。
fn initial() -> Vec<u32> {
    (0..LEN).map(|i| i * 7 + 2).collect()
}

/// `factors` を先頭から順に 1 回ずつ当てた、CPU の参照。
fn reference(factors: &[u32]) -> Vec<u32> {
    let mut words = initial();
    for k in factors {
        for (i, word) in (0..WORDS).zip(words.iter_mut()) {
            *word = word.wrapping_mul(*k).wrapping_add(i + 1);
        }
    }
    words
}

fn open() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

fn step_pipeline(d: &CudaDevice) -> PipelineHandle {
    d.create_pipeline(
        PipelineInput::CudaC {
            source: STEP,
            entry_point: "step",
        },
        &BindingLayout::new(vec![0, 1, 2]),
    )
    .expect("pipeline")
}

/// 初期の語を置いたバッファを作る。読み出しの向きで対応付けられる。
fn words_buffer(d: &CudaDevice) -> BufferHandle {
    let bytes: Vec<u8> = initial().iter().flat_map(|w| w.to_ne_bytes()).collect();
    let usage =
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::MAP_READ;
    let x = d.allocate(bytes.len() as u64, usage).expect("allocate");
    d.upload(&x, 0, &bytes).expect("upload");
    x
}

fn read_words(d: &CudaDevice, x: &BufferHandle) -> Vec<u32> {
    words_of(&d.download_blocking(x, 0, x.size()).expect("download"))
}

fn words_of(bytes: &[u8]) -> Vec<u32> {
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    words.iter().map(|w| u32::from_ne_bytes(*w)).collect()
}

/// 倍率 `k` の `step` を 1 件記録した記録先を返す。投入しない。
fn record_step(d: &CudaDevice, p: &PipelineHandle, x: &BufferHandle, k: u32) -> CommandEncoder {
    let mut encoder = d.create_encoder();
    d.dispatch_ex(
        &mut encoder,
        p,
        &[Binding::new(0, x, 0)],
        &[
            ConstantBinding::new(1, &k.to_ne_bytes()),
            ConstantBinding::new(2, &WORDS.to_ne_bytes()),
        ],
        [2, 1, 1],
        [32, 1, 1],
        &[],
    )
    .expect("dispatch_ex");
    encoder
}

/// `encoder` を新しいスレッドへ移して投入し、完了まで待つ。印と、完了の callback に渡った値の全部を返す。
fn submit_on_another_thread(
    d: &CudaDevice,
    encoder: CommandEncoder,
) -> (SubmitToken, Vec<CompletionState>) {
    let recorder = std::thread::current().id();
    std::thread::scope(|scope| {
        let submitter = scope.spawn(move || {
            assert_ne!(std::thread::current().id(), recorder);
            let token = d.submit(encoder, &[]).expect("submit");
            let (sender, receiver) = mpsc::channel();
            d.on_complete(
                token,
                Box::new(move |state| sender.send(state).expect("receiver")),
            );
            d.wait_blocking(token, None).expect("wait");
            // 送り手は callback と一緒に落ちるので、列は呼ばれた回数ぶんで終わる。
            (token, receiver.try_iter().collect())
        });
        match submitter.join() {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })
}

/// 門で止めた投入 `last` の直後に、`x` の対応付けと完了の callback を求める。`earlier` が全部完了しても、門が閉じている間は
/// どちらの callback も呼ばれず、`x` は読めない。門を開けて待つと、それぞれ成功の値で 1 回呼ばれ、ビューは `expected` を見せる。
/// 2 つの callback の順は見ない。
#[cfg(feature = "fault-injection")]
fn check_the_mapping_follows(
    d: &CudaDevice,
    mut x: BufferHandle,
    earlier: &[SubmitToken],
    last: SubmitToken,
    expected: &[u32],
) {
    let (sender, mapped) = mpsc::channel();
    d.map_async(
        &x,
        MapMode::Read,
        0,
        x.size(),
        Box::new(move |result| sender.send(result).expect("receiver")),
    );
    let (sender, states) = mpsc::channel();
    d.on_complete(
        last,
        Box::new(move |state| sender.send(state).expect("receiver")),
    );
    for token in earlier {
        while d.poll(*token) != CompletionState::Complete {
            std::thread::yield_now();
        }
    }
    assert_eq!(d.poll(last), CompletionState::Pending);
    assert_eq!(mapped.try_recv(), Err(mpsc::TryRecvError::Empty));
    assert_eq!(states.try_recv(), Err(mpsc::TryRecvError::Empty));
    let early = d.mapped_range(&x, 0, x.size()).map(drop);
    assert!(
        matches!(early, Err(ContractError::InvalidArgument(_))),
        "{early:?}"
    );

    d.open_gate().expect("open");
    d.wait_blocking(last, None).expect("wait");
    // 送り手は callback と一緒に落ちるので、列は呼ばれた回数ぶんで終わる。
    assert_eq!(mapped.try_iter().collect::<Vec<_>>(), [Ok(())]);
    assert_eq!(
        states.try_iter().collect::<Vec<_>>(),
        [CompletionState::Complete]
    );
    let words = words_of(&d.mapped_range(&x, 0, x.size()).expect("view"));
    assert_eq!(words, expected);
    assert_eq!(d.unmap(&mut x), Ok(()));
}

/// device・パイプライン・バッファ・記録先・投入の印は、別のスレッドへ渡せて、複数のスレッドから参照できる。
#[test]
fn the_types_of_a_deferred_submission_are_send_and_sync() {
    fn require<T: Send + Sync>() {}
    require::<CudaDevice>();
    require::<PipelineHandle>();
    require::<BufferHandle>();
    require::<CommandEncoder>();
    require::<SubmitToken>();
}

/// 下の device の要る試験が使う 2 つの順は、CPU の参照で違う語になる。
#[test]
fn the_two_orders_have_different_references() {
    assert_eq!(reference(&[3])[..2], [2 * 3 + 1, 9 * 3 + 2]);
    let (forward, reverse) = (reference(&[3, 5]), reference(&[5, 3]));
    for i in 0..WORDS as usize {
        assert_ne!(forward[i], reverse[i], "word {i}");
    }
    assert_eq!(forward[WORDS as usize..], initial()[WORDS as usize..]);
}

/// 記録を終えた記録先を持っている間は、別の投入が完了しても語は変わらない。別のスレッドが投入すると、
/// 記録したカーネルが 1 回だけ走り、完了の callback は `Complete` で 1 回呼ばれる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_kept_encoder_runs_once_when_another_thread_submits_it() {
    within(|| {
        let d = open();
        let p = step_pipeline(&d);
        let x = words_buffer(&d);
        let kept = record_step(&d, &p, &x, 3);
        let between = d.submit(d.create_encoder(), &[]).expect("submit");
        d.wait_blocking(between, None).expect("wait");
        assert_eq!(
            (d.test_submitted_count(), d.test_open_encoder_count()),
            (1, 1)
        );
        assert_eq!(read_words(&d, &x), initial());

        let (token, states) = submit_on_another_thread(&d, kept);
        assert_eq!(states, [CompletionState::Complete]);
        assert_eq!(d.poll(token), CompletionState::Complete);
        assert_eq!(
            (d.test_submitted_count(), d.test_open_encoder_count()),
            (2, 0)
        );
        assert_eq!(read_words(&d, &x), reference(&[3]));
    });
}

/// 同じバッファに書く 2 つの記録先は、記録した順ではなく投入した順に効く。
#[test]
#[ignore = "requires a CUDA device"]
fn kept_encoders_take_effect_in_submission_order() {
    within(|| {
        let d = open();
        let p = step_pipeline(&d);
        let x = words_buffer(&d);
        let recorded_first = record_step(&d, &p, &x, 3);
        let recorded_second = record_step(&d, &p, &x, 5);
        assert_eq!(
            (d.test_submitted_count(), d.test_open_encoder_count()),
            (0, 2)
        );

        for encoder in [recorded_second, recorded_first] {
            let (_, states) = submit_on_another_thread(&d, encoder);
            assert_eq!(states, [CompletionState::Complete]);
        }
        assert_eq!(
            (d.test_submitted_count(), d.test_open_encoder_count()),
            (2, 0)
        );
        assert_eq!(read_words(&d, &x), reference(&[5, 3]));
    });
}

/// 対応付けの試験の期待の語は、2 つのカーネルの両方が走った後だけの値で、書く語の全部が途中の値と違う。
#[test]
fn the_mapped_words_need_both_kernels() {
    let both = reference(&[3, 5]);
    for partial in [initial(), reference(&[3]), reference(&[5])] {
        for i in 0..WORDS as usize {
            assert_ne!(both[i], partial[i], "word {i}");
        }
    }
}

/// カーネルの投入の直後に求めた対応付けは、先の投入が完了しても、そのバッファに書く最後の投入の完了までは済まない。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_mapping_requested_after_submit_shows_the_last_submission() {
    within(|| {
        let d = open();
        let p = step_pipeline(&d);
        let x = words_buffer(&d);
        let (earlier, later) = (record_step(&d, &p, &x, 3), record_step(&d, &p, &x, 5));
        let first = d.submit(earlier, &[]).expect("submit");
        // 門は次の投入だけを止める。
        d.arm_gate().expect("arm");
        let last = d.submit(later, &[]).expect("submit");
        check_the_mapping_follows(&d, x, &[first], last, &reference(&[3, 5]));
    });
}

/// 2 つの記録先を 1 回で投入した直後に求めた対応付けは、両方のカーネルが書いた語を見せる。
#[cfg(feature = "fault-injection")]
#[test]
#[ignore = "requires a CUDA device"]
fn a_mapping_requested_after_submit_many_shows_every_encoder() {
    within(|| {
        let d = open();
        let p = step_pipeline(&d);
        let x = words_buffer(&d);
        let encoders = vec![record_step(&d, &p, &x, 3), record_step(&d, &p, &x, 5)];
        d.arm_gate().expect("arm");
        let token = d.submit_many(encoders, &[], &[]).expect("submit_many");
        check_the_mapping_follows(&d, x, &[], token, &reference(&[3, 5]));
    });
}
