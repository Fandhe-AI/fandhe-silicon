//! パイプラインの中身の差し替えの、Metal の device に触る試験（TASK-1772 のポインタ）。どの試験も ignore 属性付き。
//!
//! カーネルは、8 語のバッファの各語を 10 倍して決まった数を足す。0 から始めて続けて流すと、走った中身の順が
//! 10 進の桁に並ぶ（1・2・3 なら 123）。
//!
//! 終わっていない投入は、確定を遅らせて（`Held`）作る。GPU の側で止める試験は、門（`arm_gate`）を使う。
//! 回収は `poll` が状態を読むより前に走るので、数は `Complete` を見た後にもう 1 回 `poll` してから照らす（`finish`）。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use fandhe_silicon_core::execution::{
    Binding, FunctionConstant, FunctionConstantValue, QueueDescriptor,
};
use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};

use super::*;

const WORDS: usize = 8;

/// 1 つの投入の完了を待つ上限。
const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 1 本の試験の上限。
const TEST_LIMIT: Duration = Duration::from_secs(120);

/// `body` を別のスレッドで流し、`TEST_LIMIT` を過ぎたら失敗とする（固まりを失敗にする）。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    if let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(TEST_LIMIT) {
        panic!("the test body did not end within {TEST_LIMIT:?}");
    }
    if let Err(payload) = handle.join() {
        std::panic::resume_unwind(payload);
    }
}

fn device() -> MetalDevice {
    let device = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = device.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: 1 << 20,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        device,
        queue,
    )
}

/// 確定を遅らせる間の guard。落とすと必ず確定し、巻き戻りでも device の破棄が待ちで止まらない。
struct Held<'a>(&'a MetalDevice);

impl<'a> Held<'a> {
    fn new(d: &'a MetalDevice) -> Self {
        d.hold_commits();
        Self(d)
    }

    fn release(self) -> Vec<CommandBuffer> {
        self.0.release_held_commits()
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.release_held_commits();
    }
}

/// 各語を 10 倍して `value` を足すカーネル `k`。
fn source(value: u32) -> String {
    format!(
        "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void k(device uint* a [[buffer(0)]], uint i [[thread_position_in_grid]]) {{\n\
            a[i] = a[i] * 10u + {value}u;\n\
        }}\n"
    )
}

fn msl(source: &str) -> PipelineInput<'_> {
    PipelineInput::Msl {
        source,
        entry_point: "k",
    }
}

fn create(d: &MetalDevice, value: u32) -> PipelineHandle {
    d.create_pipeline(msl(&source(value)), &BindingLayout::new(vec![0]))
        .expect("create_pipeline")
}

fn replace(d: &MetalDevice, pipeline: &mut PipelineHandle, value: u32) {
    assert_eq!(d.replace_pipeline(pipeline, msl(&source(value))), Ok(()));
}

fn pending(d: &MetalDevice) -> u64 {
    d.pending_pipeline_release_count().expect("count")
}

fn buffer(d: &MetalDevice, words: &[u32]) -> BufferHandle {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let handle = d.allocate(bytes.len() as u64, usage).expect("allocate");
    d.upload(&handle, 0, &bytes).expect("upload");
    handle
}

fn zeros(d: &MetalDevice) -> BufferHandle {
    buffer(d, &[0; WORDS])
}

fn read(d: &MetalDevice, handle: &BufferHandle) -> Vec<u32> {
    let bytes = d
        .read_range("download_blocking", handle, 0, handle.size())
        .expect("read_range");
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    words.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

/// slot 0 に `a` を束縛し、2 スレッドの組を 4 つ流す dispatch を記録する。`encoder` は `queue` で作った物に限る。
fn record(
    queue: &dyn CommandQueue,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    a: &BufferHandle,
) {
    queue
        .dispatch_ex(
            encoder,
            pipeline,
            &[Binding::new(0, a, 0)],
            &[],
            [4, 1, 1],
            [2, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
}

/// dispatch を 1 件だけ記録した記録先。
fn recorded(
    queue: &dyn CommandQueue,
    pipeline: &PipelineHandle,
    a: &BufferHandle,
) -> CommandEncoder {
    let mut encoder = queue.create_encoder();
    record(queue, &mut encoder, pipeline, a);
    encoder
}

fn submit(d: &MetalDevice, pipeline: &PipelineHandle, a: &BufferHandle) -> SubmitToken {
    d.submit(recorded(d, pipeline, a), &[]).expect("submit")
}

/// 終わりの状態になるまで `poll_ex` を繰り返し、その値を返す。
fn settled(d: &MetalDevice, token: SubmitToken) -> CompletionStateEx {
    let started = Instant::now();
    loop {
        match d.poll_ex(token) {
            CompletionStateEx::Pending => {}
            state => return state,
        }
        assert!(started.elapsed() < WAIT_LIMIT, "the submission did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `token` の完了を待ち、その投入の分まで回収させる。
fn finish(d: &MetalDevice, token: SubmitToken) {
    assert_eq!(settled(d, token), CompletionStateEx::Complete);
    assert_eq!(d.poll(token), CompletionState::Complete);
}

/// 0 で埋めたバッファに `pipeline` を 1 回流した後の中身。
fn run(d: &MetalDevice, pipeline: &PipelineHandle) -> Vec<u32> {
    let a = zeros(d);
    finish(d, submit(d, pipeline, &a));
    read(d, &a)
}

/// 差し替えの後の出力は、新しいソースから作ったパイプラインの出力と同じ。handle と、前に終わった出力は変わらない。
///
/// 合否は、`u32` は全部の語の一致、`f32` は `parity` の T-1 で決める。`f32` のビットの一致は標準出力に出すだけにする。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_replacement_gives_the_output_of_a_pipeline_made_from_the_new_source() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let identity = |p: &PipelineHandle| {
            (
                p.__backend_id(),
                p.__backend_device_id(),
                p.__backend_requirements().to_vec(),
            )
        };
        let handle = identity(&pipeline);
        let before = zeros(&d);
        finish(&d, submit(&d, &pipeline, &before));
        assert_eq!(read(&d, &before), [1; WORDS]);

        replace(&d, &mut pipeline, 2);
        // 使った投入は回収まで済んでいるので、差し替えの中で外れる。
        assert_eq!(pending(&d), 0);
        assert_eq!(identity(&pipeline), handle);
        assert_eq!(run(&d, &pipeline), [2; WORDS]);
        assert_eq!(run(&d, &create(&d, 2)), [2; WORDS]);
        assert_eq!(read(&d, &before), [1; WORDS]);

        let float_source = |body: &str| {
            format!(
                "#include <metal_stdlib>\n\
                using namespace metal;\n\
                kernel void k(device float* a [[buffer(0)]], uint i [[thread_position_in_grid]]) {{\n\
                    a[i] = {body};\n\
                }}\n"
            )
        };
        let old = float_source("a[i] * 1.5f + 0.25f");
        let new = float_source("sqrt(a[i]) * 3.0f - exp(a[i] * 0.125f)");
        let layout = BindingLayout::new(vec![0]);
        let input: Vec<u32> = (0..WORDS)
            .map(|i| (i as f32 * 0.7 + 0.3).to_bits())
            .collect();
        let run = |pipeline: &PipelineHandle| -> Vec<f32> {
            let a = buffer(&d, &input);
            finish(&d, submit(&d, pipeline, &a));
            read(&d, &a).into_iter().map(f32::from_bits).collect()
        };
        let mut pipeline = d.create_pipeline(msl(&old), &layout).expect("create");
        let replaced_from = run(&pipeline);
        assert_eq!(d.replace_pipeline(&mut pipeline, msl(&new)), Ok(()));
        let replaced = run(&pipeline);
        let reference = run(&d.create_pipeline(msl(&new), &layout).expect("create"));
        let compared = compare_f32(&reference, &replaced, T1).expect("compare");
        let same_bits = reference
            .iter()
            .zip(&replaced)
            .all(|(a, b)| a.to_bits() == b.to_bits());
        println!("replaced_f32 bitwise_equal={same_bits}");
        assert!(compared.is_match(), "{compared:?}");
        // 比べる 2 つのソースの出力は、許容差の外にある。
        let different = compare_f32(&reference, &replaced_from, T1).expect("compare");
        assert!(!different.is_match(), "{different:?}");
        assert_eq!(pending(&d), 0);
    });
}

/// 記録した dispatch は、投入の前に差し替えても、記録したときの中身で走る。古い中身は、その投入が終わるまで残る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dispatch_recorded_before_the_replacement_runs_the_old_contents() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        let encoder = recorded(&d, &pipeline, &a);
        replace(&d, &mut pipeline, 2);
        assert_eq!(pending(&d), 1);
        // ほかの投入が終わっても、記録先の分は外れない。
        assert_eq!(run(&d, &pipeline), [2; WORDS]);
        assert_eq!(pending(&d), 1);
        finish(&d, d.submit(encoder, &[]).expect("submit"));
        assert_eq!(read(&d, &a), [1; WORDS]);
        assert_eq!(pending(&d), 0);
    });
}

/// 1 つの記録先の dispatch は、それぞれ記録したときの中身で走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn one_encoder_runs_each_dispatch_with_the_contents_of_its_time() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        let mut encoder = d.create_encoder();
        record(&d, &mut encoder, &pipeline, &a);
        replace(&d, &mut pipeline, 2);
        record(&d, &mut encoder, &pipeline, &a);
        replace(&d, &mut pipeline, 3);
        record(&d, &mut encoder, &pipeline, &a);
        assert_eq!(pending(&d), 2);
        finish(&d, d.submit(encoder, &[]).expect("submit"));
        assert_eq!(read(&d, &a), [123; WORDS]);
        assert_eq!(pending(&d), 0);
    });
}

/// 続けて 3 回差し替え、それぞれの中身を別の投入が使う。終わるまでは 1 つも外れない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unfinished_submissions_keep_every_replaced_generation() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let held = Held::new(&d);
        let mut submissions = Vec::new();
        for value in 1..=3 {
            let a = zeros(&d);
            let token = submit(&d, &pipeline, &a);
            replace(&d, &mut pipeline, value + 1);
            // `allocate` も回収を呼ぶ。
            let _ = zeros(&d);
            assert_eq!(pending(&d), u64::from(value));
            submissions.push((value, token, a));
        }
        for (_, token, _) in &submissions {
            assert_eq!(d.poll(*token), CompletionState::Pending);
        }
        assert_eq!(pending(&d), 3);
        assert_eq!(held.release().len(), 3);
        for (value, token, a) in &submissions {
            finish(&d, *token);
            assert_eq!(read(&d, a), [*value; WORDS]);
        }
        assert_eq!(pending(&d), 0);
        assert_eq!(run(&d, &pipeline), [4; WORDS]);
    });
}

/// GPU の側で止まっている投入は、差し替えと、別の queue の投入の完了の後も、古い中身で走る。
///
/// 門は上限の時間が過ぎると開くので、数は、読んだ後の `poll` がまだ `Pending` の回だけで照らす。その回があったかは標準出力に
/// 出すだけにする。時間に依らない照らしは `unfinished_submissions_keep_every_replaced_generation` が持つ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_submission_stopped_on_the_gpu_finishes_with_the_old_contents() {
    within(|| {
        const ROUNDS: u32 = 5;
        let d = device();
        let queue = d
            .create_queue(&QueueDescriptor::default())
            .expect("create_queue");
        let mut pipeline = create(&d, 1);
        let mut observed = false;
        for round in 1..=ROUNDS {
            let (stopped, other) = (zeros(&d), zeros(&d));
            let encoder = recorded(&d, &pipeline, &stopped);
            d.arm_gate().expect("arm_gate");
            let token = d.submit(encoder, &[]).expect("submit");
            replace(&d, &mut pipeline, round + 1);
            let after = recorded(&*queue, &pipeline, &other);
            let after = queue.submit(after, &[]).expect("submit");
            finish(&d, after);
            let count = pending(&d);
            if d.poll(token) == CompletionState::Pending {
                assert_eq!(count, 1, "round {round}");
                observed = true;
            }
            d.open_gate().expect("open_gate");
            finish(&d, token);
            assert_eq!(read(&d, &stopped), [round; WORDS]);
            assert_eq!(read(&d, &other), [round + 1; WORDS]);
            assert_eq!(pending(&d), 0);
            if observed {
                break;
            }
        }
        println!("stopped_on_the_gpu count_observed_while_pending={observed}");
    });
}

/// 記録・差し替え・投入・完了を 1 つのスレッドで繰り返す。終わっていない投入は `WINDOW` 件まで重ねる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn repeated_replacements_never_change_a_submitted_dispatch() {
    within(|| {
        const ROUNDS: u32 = 32;
        const WINDOW: usize = 3;
        let d = device();
        let mut pipeline = create(&d, 1);
        let mut submitted = VecDeque::new();
        let check = |(value, token, a): (u32, SubmitToken, BufferHandle)| {
            finish(&d, token);
            assert_eq!(read(&d, &a), [value; WORDS]);
        };
        for value in 1..=ROUNDS {
            let a = zeros(&d);
            let encoder = recorded(&d, &pipeline, &a);
            replace(&d, &mut pipeline, value + 1);
            let token = d.submit(encoder, &[]).expect("submit");
            submitted.push_back((value, token, a));
            if submitted.len() > WINDOW {
                check(submitted.pop_front().expect("a submission"));
                assert!(pending(&d) <= WINDOW as u64, "round {value}");
            }
        }
        submitted.into_iter().for_each(check);
        assert_eq!(pending(&d), 0);
        assert_eq!(run(&d, &pipeline), [ROUNDS + 1; WORDS]);
    });
}

/// 投入せずに落とした記録先の分は、次の回収で外れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dropped_encoder_lets_go_at_the_next_collection() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        let done = submit(&d, &pipeline, &a);
        finish(&d, done);
        let encoder = recorded(&d, &pipeline, &a);
        replace(&d, &mut pipeline, 2);
        assert_eq!(d.poll(done), CompletionState::Complete);
        assert_eq!(pending(&d), 1);
        drop(encoder);
        assert_eq!(pending(&d), 1);
        assert_eq!(d.poll(done), CompletionState::Complete);
        assert_eq!(pending(&d), 0);
        assert_eq!(read(&d, &a), [1; WORDS]);
    });
}

/// 確定の前に拒まれた投入の記録先の分は、次の回収で外れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refused_submission_lets_go_at_the_next_collection() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let (a, freed) = (zeros(&d), zeros(&d));
        let done = submit(&d, &pipeline, &a);
        finish(&d, done);
        let encoder = recorded(&d, &pipeline, &freed);
        replace(&d, &mut pipeline, 2);
        d.free(freed);
        assert_eq!(pending(&d), 1);
        let refused = d.submit(encoder, &[]);
        assert!(
            matches!(refused, Err(ContractError::InvalidArgument(_))),
            "{refused:?}"
        );
        assert_eq!(d.poll(done), CompletionState::Complete);
        assert_eq!(pending(&d), 0);
        assert_eq!(run(&d, &pipeline), [2; WORDS]);
    });
}

/// 失敗した投入が使った中身は、後の投入が完了しても残る。その後に差し替えた中身は、いつもどおり外れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_failed_submission_keeps_the_contents_it_used() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        d.simulate_runtime_error("injected".into())
            .expect("simulate_runtime_error");
        let failed = submit(&d, &pipeline, &a);
        assert_eq!(settled(&d, failed), CompletionStateEx::RuntimeError);
        replace(&d, &mut pipeline, 2);
        assert_eq!(pending(&d), 1);
        assert_eq!(run(&d, &pipeline), [2; WORDS]);
        assert_eq!(pending(&d), 1);
        replace(&d, &mut pipeline, 3);
        assert_eq!(pending(&d), 1);
        assert_eq!(run(&d, &pipeline), [3; WORDS]);
        assert_eq!(settled(&d, failed), CompletionStateEx::RuntimeError);
        assert_eq!(pending(&d), 1);
    });
}

/// ロストの後の差し替えは `DeviceLost` で、中身を替えない。ロストの前の投入が使った中身は、終わった後の回収で外れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_lost_device_refuses_the_replacement_and_still_collects() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        let held = Held::new(&d);
        let token = submit(&d, &pipeline, &a);
        replace(&d, &mut pipeline, 2);
        assert_eq!(pending(&d), 1);
        d.simulate_device_lost(DeviceLostReason::Unknown)
            .expect("simulate_device_lost");
        let refused = d.replace_pipeline(&mut pipeline, msl(&source(3)));
        assert!(
            matches!(refused, Err(ContractError::DeviceLost { .. })),
            "{refused:?}"
        );
        assert_eq!(d.poll(token), CompletionState::Lost);
        assert_eq!(pending(&d), 1);
        let released = held.release();
        let started = Instant::now();
        while released[0].status() != MTLCommandBufferStatus::Completed {
            assert!(started.elapsed() < WAIT_LIMIT, "the submission did not end");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(d.poll(token), CompletionState::Lost);
        assert_eq!(pending(&d), 0);
    });
}

/// コンパイルの失敗は作成と同じ値で、中身を替えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_rejected_source_keeps_the_old_contents() {
    within(|| {
        let d = device();
        let mut pipeline = create(&d, 1);
        let broken = "kernel void k(";
        let created = d.create_pipeline(msl(broken), &BindingLayout::new(vec![0]));
        let refused = d.replace_pipeline(&mut pipeline, msl(broken));
        assert!(
            matches!(
                refused,
                Err(ContractError::ArtifactRejected { kind: "msl", .. })
            ),
            "{refused:?}"
        );
        assert_eq!(refused.err(), created.err());
        assert_eq!(pending(&d), 0);
        assert_eq!(run(&d, &pipeline), [1; WORDS]);
    });
}

/// 必須の function constant を渡さない差し替えは断り、中身を替えない。全部を渡した差し替えは通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_replacement_without_the_required_constants_keeps_the_old_contents() {
    within(|| {
        const SOURCE: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            constant uint N [[function_constant(0)]];\n\
            constant uint M [[function_constant(1)]];\n\
            kernel void k(device uint* a [[buffer(0)]], uint i [[thread_position_in_grid]]) {\n\
                a[i] = a[i] * 10u + N * M;\n\
            }\n";
        fn specialized(function_constants: &[FunctionConstant]) -> PipelineInput<'_> {
            PipelineInput::MslSpecialized {
                source: SOURCE,
                entry_point: "k",
                function_constants,
            }
        }
        let constant = |index, value| FunctionConstant {
            index,
            value: FunctionConstantValue::U32(value),
        };
        let d = device();
        let layout = BindingLayout::new(vec![0]);
        let (old, new) = (
            [constant(0, 2), constant(1, 3)],
            [constant(0, 2), constant(1, 4)],
        );
        let mut pipeline = d
            .create_pipeline(specialized(&old), &layout)
            .expect("create");
        assert_eq!(run(&d, &pipeline), [6; WORDS]);
        for (input, missing) in [
            (msl(SOURCE), "0, 1"),
            (specialized(&new[..1]), "1"),
            (specialized(&new[1..]), "0"),
        ] {
            assert_eq!(
                d.replace_pipeline(&mut pipeline, input),
                Err(ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: format!(
                        "required function constant at index {missing} was not provided"
                    ),
                })
            );
            assert_eq!(pending(&d), 0);
            assert_eq!(run(&d, &pipeline), [6; WORDS]);
        }
        assert_eq!(d.replace_pipeline(&mut pipeline, specialized(&new)), Ok(()));
        assert_eq!(pending(&d), 0);
        assert_eq!(run(&d, &pipeline), [8; WORDS]);
    });
}

/// 追加の queue の投入と、`after` で連なる投入も、それぞれ記録したときの中身で、連ねた順に走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn chained_submissions_on_two_queues_run_the_contents_of_their_time() {
    within(|| {
        let d = device();
        let queue = d
            .create_queue(&QueueDescriptor::default())
            .expect("create_queue");
        let mut pipeline = create(&d, 1);
        let a = zeros(&d);
        let first = recorded(&*queue, &pipeline, &a);
        replace(&d, &mut pipeline, 2);
        let second = recorded(&*queue, &pipeline, &a);
        replace(&d, &mut pipeline, 3);
        let third = recorded(&d, &pipeline, &a);
        replace(&d, &mut pipeline, 4);
        let held = Held::new(&d);
        let first = queue.submit(first, &[]).expect("first");
        let second = queue
            .submit_many(vec![second], &[first], &[])
            .expect("second");
        let _ = zeros(&d);
        assert_eq!(pending(&d), 3);
        drop(held);
        // 別の queue の先の投入は、この呼び出しの中で終わりを待つ。
        let third = d.submit_many(vec![third], &[second], &[]).expect("third");
        finish(&d, third);
        assert_eq!(d.poll(first), CompletionState::Complete);
        assert_eq!(d.poll(second), CompletionState::Complete);
        assert_eq!(read(&d, &a), [123; WORDS]);
        assert_eq!(pending(&d), 0);
    });
}

thread_local! {
    /// 完了の callback の中で差し替える device と handle。callback は `poll` を呼んだスレッドで走る。
    static IN_CALLBACK: RefCell<Option<(Rc<MetalDevice>, PipelineHandle)>> = const { RefCell::new(None) };
    static REPLACED: RefCell<Option<Result<(), ContractError>>> = const { RefCell::new(None) };
}

/// 完了の callback の中から差し替えても戻り、戻った後の記録は新しい中身で走る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_completion_callback_can_replace_the_contents() {
    within(|| {
        let d = Rc::new(device());
        let pipeline = create(&d, 1);
        let a = zeros(&d);
        let held = Held::new(&d);
        let token = submit(&d, &pipeline, &a);
        IN_CALLBACK.set(Some((Rc::clone(&d), pipeline)));
        d.on_complete(
            token,
            Box::new(|state| {
                assert_eq!(state, CompletionState::Complete);
                let result = IN_CALLBACK.with_borrow_mut(|slot| {
                    let (d, pipeline) = slot.as_mut().expect("a device");
                    d.replace_pipeline(pipeline, msl(&source(2)))
                });
                REPLACED.set(Some(result));
            }),
        );
        assert_eq!(REPLACED.take(), None);
        held.release();
        finish(&d, token);
        assert_eq!(REPLACED.take(), Some(Ok(())));
        let (_, pipeline) = IN_CALLBACK.take().expect("a pipeline");
        assert_eq!(pending(&d), 0);
        assert_eq!(read(&d, &a), [1; WORDS]);
        assert_eq!(run(&d, &pipeline), [2; WORDS]);
    });
}

/// WGSL と MSL の間の差し替えで、引数の照らしとバッファの長さの列も、記録したときの中身に合わせて替わる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_wgsl_input_replaces_the_contents_and_its_argument_checks() {
    within(|| {
        const WGSL: &str = "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\n\
            @compute @workgroup_size(2) fn k(@builtin(global_invocation_id) id: vec3<u32>) {\n\
                a[id.x] = a[id.x] * 10u + 2u;\n\
            }";
        let mut d = device();
        let max = d.device.maxThreadsPerThreadgroup();
        let size = super::super::workgroup_size_of([max.width, max.height, max.depth]);
        d.workgroup_size = Some(size.expect("thread limits"));
        d.wgsl_translator = Some(super::super::translate_to_msl);
        // 1 スレッドの組を 8 つ流す記録を試す。受けた記録は投入しない。
        let one_thread = |pipeline: &PipelineHandle, a: &BufferHandle| {
            let bindings = [Binding::new(0, a, 0)];
            let (groups, threads) = ([WORDS as u32, 1, 1], [1, 1, 1]);
            d.dispatch_ex(
                &mut d.create_encoder(),
                pipeline,
                &bindings,
                &[],
                groups,
                threads,
                &[],
            )
        };
        let a = zeros(&d);
        let mut pipeline = create(&d, 1);
        assert_eq!(one_thread(&pipeline, &a), Ok(()));
        let first = recorded(&d, &pipeline, &a);
        let wgsl = PipelineInput::Wgsl {
            source: WGSL,
            entry_point: "k",
        };
        assert_eq!(d.replace_pipeline(&mut pipeline, wgsl), Ok(()));
        let refused = one_thread(&pipeline, &a);
        assert!(
            matches!(refused, Err(ContractError::InvalidArgument(_))),
            "{refused:?}"
        );
        let second = recorded(&d, &pipeline, &a);
        replace(&d, &mut pipeline, 3);
        assert_eq!(one_thread(&pipeline, &a), Ok(()));
        let third = recorded(&d, &pipeline, &a);
        let mut last = None;
        for encoder in [first, second, third] {
            last = Some(d.submit(encoder, &[]).expect("submit"));
        }
        finish(&d, last.expect("a submission"));
        assert_eq!(read(&d, &a), [123; WORDS]);
        assert_eq!(pending(&d), 0);
    });
}

/// `Device::queue()` の queue と追加の queue の command buffer は、使う物を自分で持つ設定で作られている。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_command_buffers_of_both_queues_retain_their_references() {
    within(|| {
        let d = device();
        let queue = d
            .create_queue(&QueueDescriptor::default())
            .expect("create_queue");
        let pipeline = create(&d, 1);
        let (a, b) = (zeros(&d), zeros(&d));
        let held = Held::new(&d);
        let first = submit(&d, &pipeline, &a);
        let second = recorded(&*queue, &pipeline, &b);
        let second = queue.submit(second, &[]).expect("submit");
        let buffers = held.release();
        let retained: Vec<bool> = buffers.iter().map(|b| b.retainedReferences()).collect();
        println!("retained_references device_queue_then_added_queue={retained:?}");
        finish(&d, first);
        finish(&d, second);
        assert_eq!(retained, [true, true]);
    });
}

/// 検証の指定の引き継ぎ。検証の変数は、起こした子のプロセスにだけ付ける。
#[cfg(feature = "shader-validation")]
mod validation {
    use std::process::Stdio;

    use fandhe_silicon_core::execution::PipelineShaderValidation;

    use super::super::super::validation_child::{
        CHILD_LIMIT, Ended, SELF_LIMIT, child_command, has_only_the_validation_environment, run,
        watch_parent,
    };
    use super::*;

    /// 子の役を渡す変数。無いとき `child` は何もしない。
    const CHILD: &str = "FS_TEST_REPLACED_PIPELINE_VALIDATION_CHILD";

    const DONE: &str = "replaced validation: done";

    /// `read_past_end` は 16 語の `src` の終わりより後ろの 1 語を読む。`copy_first` は範囲の中だけを触る。
    const KERNELS: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void read_past_end(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
            dst[0] = src[20];\n\
        }\n\
        kernel void copy_first(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
            dst[0] = src[0];\n\
        }\n";

    fn kernel(entry_point: &str) -> PipelineInput<'_> {
        PipelineInput::Msl {
            source: KERNELS,
            entry_point,
        }
    }

    fn encoder_of(d: &MetalDevice, pipeline: &PipelineHandle) -> CommandEncoder {
        let (src, dst) = (buffer(d, &[7; 16]), buffer(d, &[0]));
        let mut encoder = d.create_encoder();
        let bindings = [Binding::new(0, &src, 0), Binding::new(1, &dst, 0)];
        d.dispatch(&mut encoder, pipeline, &bindings, [1, 1, 1])
            .expect("dispatch");
        encoder
    }

    fn submit_and_wait(d: &MetalDevice, encoder: CommandEncoder) -> Result<(), ContractError> {
        let token = d.submit(encoder, &[]).expect("submit");
        let result = d.wait_blocking(token, Some(WAIT_LIMIT));
        let _ = d.poll(token);
        result
    }

    /// いまの中身が、検証を有効にして作られた印を持つか。
    fn marked(d: &MetalDevice, pipeline: &PipelineHandle) -> Option<bool> {
        d.lock_pipelines()
            .artifacts
            .current(pipeline.__backend_id())
            .map(|(_, artifact)| artifact.is_validated())
    }

    #[test]
    #[ignore = "touches the Metal device; started by the other test of this module"]
    fn child() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        watch_parent(SELF_LIMIT);
        assert!(has_only_the_validation_environment(std::env::vars_os()));
        let d = device();
        let layout = BindingLayout::new(vec![0, 1]);
        let mut pipeline = d
            .create_pipeline_with_validation(
                kernel("copy_first"),
                &layout,
                PipelineShaderValidation::Enabled,
            )
            .expect("create");
        assert_eq!(submit_and_wait(&d, encoder_of(&d, &pipeline)), Ok(()));

        let input = kernel("read_past_end");
        assert_eq!(d.replace_pipeline(&mut pipeline, input), Ok(()));
        assert_eq!(marked(&d, &pipeline), Some(true));
        assert_eq!(pending(&d), 0);
        let encoder = encoder_of(&d, &pipeline);
        let input = kernel("copy_first");
        assert_eq!(d.replace_pipeline(&mut pipeline, input), Ok(()));
        // 記録したときの中身で走るので、報告になる。報告のあった投入の分は残る。
        let reported = submit_and_wait(&d, encoder);
        assert!(
            matches!(reported, Err(ContractError::ValidationFailed(_))),
            "{reported:?}"
        );
        assert_eq!(submit_and_wait(&d, encoder_of(&d, &pipeline)), Ok(()));
        assert_eq!(pending(&d), 1);

        // 検証を指定せずに作ったパイプラインは、差し替えても指定が付かない。
        let mut plain = d
            .create_pipeline(kernel("copy_first"), &layout)
            .expect("create");
        let input = kernel("copy_first");
        assert_eq!(d.replace_pipeline(&mut plain, input), Ok(()));
        assert_eq!(marked(&d, &plain), Some(false));
        println!("{DONE}");
    }

    /// 検証を有効にして作ったパイプラインは、差し替えた後の投入でも報告を返す。
    #[test]
    #[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
    fn a_replacement_keeps_the_shader_validation_of_the_creation() {
        let (_, module) = module_path!().split_once("::").expect("module path");
        let mut command =
            child_command(&format!("{module}::child"), CHILD, "1").expect("current_exe");
        command.stderr(Stdio::piped());
        let finished = run(command, CHILD_LIMIT).expect("run the child");
        let (stdout, stderr) = (finished.stdout, finished.stderr);
        assert_eq!(finished.ended, Ended::Succeeded, "{stdout}\n{stderr}");
        assert!(stdout.contains(DONE), "{stdout}");
    }
}
