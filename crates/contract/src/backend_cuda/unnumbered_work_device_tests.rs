//! カーネルを積んだ後に失敗した投入の書き込みを、後の読み戻しが追い越さないことを CUDA の device で照らす試験（TASK-2070 のポインタ）。
//!
//! カーネルを含む投入は、この crate の単体の試験のビルドだけが走らせる。

use super::*;
use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;
use std::sync::mpsc;

/// 語の数。
const LEN: u32 = 64;

/// 語ごとに `x[i] = x[i] * k + (i + 1)`。引数の順は slot 0・1。
const STEP: &str = "extern \"C\" __global__ void step(unsigned int* x, unsigned int k) { unsigned int i = blockIdx.x * blockDim.x + threadIdx.x; x[i] = x[i] * k + (i + 1u); }";

/// 先の投入と、失敗する投入の倍率。
const FACTORS: [u32; 2] = [3, 5];

fn initial() -> Vec<u32> {
    (0..LEN).map(|i| i * 7 + 2).collect()
}

/// `factors` を先頭から順に 1 回ずつ当てた、CPU の参照。
fn reference(factors: &[u32]) -> Vec<u32> {
    let mut words = initial();
    for k in factors {
        for (i, word) in (0..LEN).zip(words.iter_mut()) {
            *word = word.wrapping_mul(*k).wrapping_add(i + 1);
        }
    }
    words
}

fn words_of(bytes: &[u8]) -> Vec<u32> {
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    words.iter().map(|w| u32::from_ne_bytes(*w)).collect()
}

/// 読み戻しを求める口。
#[derive(Clone, Copy, Debug)]
enum Reader {
    DownloadAsync,
    MapAsync,
}

fn step(d: &CudaDevice, p: &PipelineHandle, x: &BufferHandle, k: u32) -> CommandEncoder {
    let mut encoder = d.create_encoder();
    d.dispatch_ex(
        &mut encoder,
        p,
        &[Binding::new(0, x, 0)],
        &[ConstantBinding::new(1, &k.to_ne_bytes())],
        [2, 1, 1],
        [LEN / 2, 1, 1],
        &[],
    )
    .expect("dispatch_ex");
    encoder
}

/// 先の投入だけが終わり、`failing` で失敗した投入のカーネルが門の後ろに残る間に、読み戻しの転送を積ませる。
/// callback が受けた語か失敗を返す。`cannot_follow` なら、転送の前に続ける呼び出しの結果を失敗にする。
///
/// 門の待ちには上限があるので、転送を積んだ stream の同期は、門が閉じたままでも戻る。転送がカーネルの後ろに並んでいれば、
/// 同期はカーネルの終わりを含み、並んでいなければ、カーネルの前の語を写して終わる。
fn read_past_a_failed_submission(
    failing: &'static str,
    reader: Reader,
    cannot_follow: bool,
) -> Result<Vec<u32>, ContractError> {
    let d = open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device");
    let p = d
        .create_pipeline(
            PipelineInput::CudaC {
                source: STEP,
                entry_point: "step",
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .expect("pipeline");
    let usage =
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD | BufferUsage::MAP_READ;
    let bytes: Vec<u8> = initial().iter().flat_map(|w| w.to_ne_bytes()).collect();
    let mut x = d.allocate(bytes.len() as u64, usage).expect("allocate");
    d.upload(&x, 0, &bytes).expect("upload");

    let (first, second) = (step(&d, &p, &x, FACTORS[0]), step(&d, &p, &x, FACTORS[1]));
    d.arm_gate().expect("arm");
    let token = d.submit(first, &[]).expect("submit");
    assert!(!d.unnumbered_work.load(Ordering::Acquire));
    // 2 つ目の門は、失敗する投入のカーネルの前に積まれる。差し替えは、呼び出しが済んだ後の結果だけを失敗にする。
    d.arm_gate().expect("arm");
    d.injection.arm(failing, CUDA_ERROR_INVALID_VALUE);
    let failed = d.submit(second, &[]).map(drop);
    assert!(
        matches!(failed, Err(ContractError::BackendFailure { op, .. }) if op == failing),
        "{failed:?}"
    );
    assert!(d.unnumbered_work.load(Ordering::Acquire));

    let (sender, done) = mpsc::channel();
    match reader {
        Reader::DownloadAsync => d.download_async(
            &x,
            0,
            x.size(),
            Box::new(move |read| sender.send(read.map(Some)).expect("receiver")),
        ),
        Reader::MapAsync => d.map_async(
            &x,
            MapMode::Read,
            0,
            x.size(),
            Box::new(move |mapped| sender.send(mapped.map(|()| None)).expect("receiver")),
        ),
    }
    assert!(done.try_recv().is_err(), "the earlier submission is gated");
    if cannot_follow {
        d.injection.arm("join_stream", CUDA_ERROR_INVALID_VALUE);
    }
    // 先の投入の門だけを開ける。その完了を観測した `poll` が、読み戻しの転送を積む。
    let earlier = d.gate.lock().issued.remove(0);
    earlier.open();
    while d.poll(token) != CompletionState::Complete {
        std::thread::yield_now();
    }
    let transfers = d.readback_stream().expect("stream");
    assert_eq!(transfers.synchronize(), Ok(()));
    d.open_gate().expect("open");
    let read = loop {
        assert_eq!(d.poll(token), CompletionState::Complete);
        match done.try_recv() {
            Ok(read) => break read,
            Err(mpsc::TryRecvError::Empty) => std::thread::yield_now(),
            Err(mpsc::TryRecvError::Disconnected) => panic!("the callback was dropped"),
        }
    };
    // 送り手は callback と一緒に落ちるので、呼ばれたのは 1 回だけ。
    assert!(matches!(
        done.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    let words = match read {
        Ok(Some(bytes)) => Ok(words_of(&bytes)),
        Ok(None) => {
            let words = words_of(&d.mapped_range(&x, 0, x.size()).expect("view"));
            assert_eq!(d.unmap(&mut x), Ok(()));
            Ok(words)
        }
        Err(error) => Err(error),
    };
    // 読み戻しの結果によらず、バッファは後で読めて、両方のカーネルの語を持つ。
    // 待つ投入が無いので、読み終えてから戻る。
    let (sender, after) = mpsc::channel();
    d.download_async(
        &x,
        0,
        x.size(),
        Box::new(move |read| sender.send(read).expect("receiver")),
    );
    let after = after.try_recv().expect("read inside the call");
    assert_eq!(after.map(|bytes| words_of(&bytes)), Ok(reference(&FACTORS)));
    words
}

/// 2 つのカーネルの語は、1 つだけの語とどこも違う。
#[test]
fn the_words_tell_both_kernels_from_one() {
    let both = reference(&FACTORS);
    for partial in [
        initial(),
        reference(&FACTORS[..1]),
        reference(&FACTORS[1..]),
    ] {
        assert!(both.iter().zip(&partial).all(|(a, b)| a != b));
    }
}

/// 終了の event の記録が失敗した投入のカーネルの語が、後の読み戻しに見える。
#[test]
#[ignore = "requires a CUDA device"]
fn a_read_back_sees_a_kernel_whose_submission_failed_at_the_end_event() {
    for reader in [Reader::DownloadAsync, Reader::MapAsync] {
        let words = read_past_a_failed_submission("record_event", reader, false);
        assert_eq!(words, Ok(reference(&FACTORS)), "{reader:?}");
    }
}

/// 起動が失敗を返した投入の、積まれていたカーネルの語が、後の読み戻しに見える。
#[test]
#[ignore = "requires a CUDA device"]
fn a_read_back_sees_a_kernel_whose_launch_reported_a_failure() {
    for reader in [Reader::DownloadAsync, Reader::MapAsync] {
        let words = read_past_a_failed_submission("cuLaunchKernel", reader, false);
        assert_eq!(words, Ok(reference(&FACTORS)), "{reader:?}");
    }
}

/// 転送の stream を続けられなければ、読み戻しは語を渡さず、失敗を 1 回渡す。device はロストへ移らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_read_back_that_cannot_follow_a_failed_submission_fails() {
    for reader in [Reader::DownloadAsync, Reader::MapAsync] {
        let read = read_past_a_failed_submission("record_event", reader, true);
        assert!(
            matches!(
                read,
                Err(ContractError::BackendFailure {
                    op: "join_stream",
                    ..
                })
            ),
            "{reader:?} {read:?}"
        );
    }
}
