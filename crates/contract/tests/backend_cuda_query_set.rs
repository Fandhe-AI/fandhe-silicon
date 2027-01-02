//! CUDA の device で問合せの組・タイムスタンプの書き込み・解決・`gpu_timing` を公開の口から照らす試験
//! （TASK-623 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_cuda::CudaDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason,
};
use fandhe_silicon_core::execution::{
    CommandEncoder, GpuTiming, PipelineStatisticsFlags, QUERY_SET_MAX_QUERIES, QUERY_SIZE,
    SubmitToken,
};
use fandhe_silicon_core::fault::FaultHooks;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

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

fn new_device() -> Box<dyn Device> {
    match CudaDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Cuda,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn hooks(device: &dyn Device) -> &dyn FaultHooks {
    match device.fault_hooks() {
        Some(h) => h,
        None => panic!("the CUDA device has no fault hooks"),
    }
}

fn sets(device: &dyn Device) -> &dyn QuerySetOps {
    match device.query_sets() {
        Some(s) => s,
        None => panic!("the CUDA device has no query set operations"),
    }
}

/// 印の写しを返す。
fn copy_of(token: &SubmitToken) -> SubmitToken {
    SubmitToken::__backend_new(
        token.generation,
        token.sequence,
        token.__backend_device_id(),
    )
}

fn make_set(device: &dyn Device, count: u32) -> QuerySetHandle {
    let desc = QuerySetDescriptor::new(QueryType::Timestamp, count);
    match sets(device).create_query_set(&desc) {
        Ok(s) => s,
        Err(e) => panic!("create_query_set failed: {e:?}"),
    }
}

/// 解決先として使うバッファを作る。
fn resolve_buffer(device: &dyn Device, bytes: u64) -> BufferHandle {
    let usage = BufferUsage::QUERY_RESOLVE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    match device.memory().allocate(bytes, usage) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

/// 解決先の先頭から `count` 個の値を読む。
fn read_values(device: &dyn Device, buffer: &BufferHandle, count: u64) -> Vec<u64> {
    let bytes = match device
        .memory()
        .download_blocking(buffer, 0, count * QUERY_SIZE)
    {
        Ok(b) => b,
        Err(e) => panic!("download_blocking failed: {e:?}"),
    };
    let (chunks, _) = bytes.as_chunks::<8>();
    chunks.iter().map(|c| u64::from_le_bytes(*c)).collect()
}

fn submit(device: &dyn Device, encoder: CommandEncoder) -> SubmitToken {
    match device.queue().submit(encoder, &[]) {
        Ok(t) => t,
        Err(e) => panic!("submit failed: {e:?}"),
    }
}

fn submit_empty(device: &dyn Device) -> SubmitToken {
    submit(device, device.queue().create_encoder())
}

/// 添字 0 と 1 に書き込み、範囲 `0..count` を `buffer` の先頭へ解決する記録を作って投入する。
fn submit_write_two_and_resolve(
    device: &dyn Device,
    set: &QuerySetHandle,
    count: u32,
    buffer: &BufferHandle,
) -> SubmitToken {
    let ops = sets(device);
    let mut encoder = device.queue().create_encoder();
    assert_eq!(ops.write_timestamp(&mut encoder, set, 0), Ok(()));
    assert_eq!(ops.write_timestamp(&mut encoder, set, 1), Ok(()));
    assert_eq!(
        ops.resolve_query_set(&mut encoder, set, 0, count, buffer, 0),
        Ok(())
    );
    submit(device, encoder)
}

/// 書き込み 0・大きいバッファのクリア・書き込み 1・解決を 1 つの投入に積む。
fn submit_timed_clear(
    d: &dyn Device,
    set: &QuerySetHandle,
    big: &BufferHandle,
    big_len: u64,
    dst: &BufferHandle,
) -> SubmitToken {
    let ops = sets(d);
    let mut encoder = d.queue().create_encoder();
    assert_eq!(ops.write_timestamp(&mut encoder, set, 0), Ok(()));
    assert_eq!(
        d.memory().clear_buffer(&mut encoder, big, 0, big_len),
        Ok(())
    );
    assert_eq!(ops.write_timestamp(&mut encoder, set, 1), Ok(()));
    assert_eq!(
        ops.resolve_query_set(&mut encoder, set, 0, 2, dst, 0),
        Ok(())
    );
    submit(d, encoder)
}

fn wait(device: &dyn Device, token: &SubmitToken) {
    assert_eq!(device.queue().wait_blocking(copy_of(token), None), Ok(()));
}

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
fn poll_until_complete(device: &dyn Device, token: &SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(copy_of(token)) {
            CompletionState::Complete => return,
            CompletionState::Pending => {}
            other => panic!("unexpected state: {other:?}"),
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "submission did not complete in time"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

fn is_lost<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::DeviceLost { .. }))
}

/// 組の作成口があり、周期は 1.0。
#[test]
#[ignore = "requires a CUDA device"]
fn query_sets_is_some_and_the_period_is_one() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        assert!(d.query_sets().is_some());
        assert_eq!(sets(d).timestamp_period(), Ok(1.0));
    });
}

/// 組は作ったときの種類と個数を返す。ほかの種類と範囲の外の個数は拒まれる。
#[test]
#[ignore = "requires a CUDA device"]
fn create_reports_type_and_count_and_rejects_other_kinds_and_counts() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let ops = sets(d);
        let set = make_set(d, 4);
        assert_eq!(set.ty(), QueryType::Timestamp);
        assert_eq!(set.count(), 4);
        for ty in [
            QueryType::Occlusion,
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
        ] {
            assert!(matches!(
                ops.create_query_set(&QuerySetDescriptor::new(ty, 4)),
                Err(ContractError::Unsupported {
                    op: "create_query_set",
                    backend: BackendKind::Cuda
                })
            ));
        }
        for count in [0, QUERY_SET_MAX_QUERIES + 1] {
            let desc = QuerySetDescriptor::new(QueryType::Timestamp, count);
            assert!(is_invalid(ops.create_query_set(&desc)), "{count}");
        }
        ops.destroy(set);
    });
}

/// 2 つの添字を解決すると、待ちが `Ok` の後に値が 0 より大きく昇順で読める。書かれていない添字の領域は変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn two_timestamps_resolve_to_positive_ascending_values() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let set = make_set(d, 4);
        let buffer = resolve_buffer(d, 4 * QUERY_SIZE);
        assert_eq!(d.memory().upload(&buffer, 0, &[0xAB; 32]), Ok(()));
        let token = submit_write_two_and_resolve(d, &set, 4, &buffer);
        wait(d, &token);
        let values = read_values(d, &buffer, 4);
        let sentinel = u64::from_le_bytes([0xAB; 8]);
        assert!(values[0] > 0, "{values:?}");
        assert!(values[1] >= values[0], "{values:?}");
        assert_eq!(values[2], sentinel);
        assert_eq!(values[3], sentinel);
        d.memory().free(buffer);
        sets(d).destroy(set);
    });
}

/// 解決の投入の完了を確かめるまで、解決先を使う投入と `upload`・`download_blocking` は拒まれる。`Complete` の後は通る。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unconfirmed_destination_is_rejected_until_poll_completes() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let set = make_set(d, 2);
        let buffer = resolve_buffer(d, 2 * QUERY_SIZE);
        let token = submit_write_two_and_resolve(d, &set, 2, &buffer);

        let clear_and_submit = || {
            let mut encoder = d.queue().create_encoder();
            assert_eq!(
                memory.clear_buffer(&mut encoder, &buffer, 0, QUERY_SIZE),
                Ok(())
            );
            d.queue().submit(encoder, &[])
        };
        assert!(is_invalid(clear_and_submit()));
        assert!(is_invalid(memory.upload(&buffer, 0, &[1; 8])));
        assert!(is_invalid(memory.download_blocking(&buffer, 0, 8)));

        poll_until_complete(d, &token);
        assert!(clear_and_submit().is_ok());
        assert_eq!(memory.upload(&buffer, 0, &[1; 8]), Ok(()));
        assert!(memory.download_blocking(&buffer, 0, 8).is_ok());
        memory.free(buffer);
        sets(d).destroy(set);
    });
}

/// `poll_device`・`wait_device` が完了を返しても、解決先は確かめた状態にならない。その投入の印の `poll`・`poll_ex`・
/// `wait_blocking` の後は、回収の済んだ投入でも通る。
#[test]
#[ignore = "requires a CUDA device"]
fn device_wide_calls_leave_the_destination_unconfirmed() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let memory = d.memory();
        let set = make_set(d, 2);
        for call in 0..3 {
            let buffer = resolve_buffer(d, 2 * QUERY_SIZE);
            let token = submit_write_two_and_resolve(d, &set, 2, &buffer);

            let is_refused = |d: &dyn Device| {
                let mut encoder = d.queue().create_encoder();
                assert_eq!(
                    d.memory()
                        .clear_buffer(&mut encoder, &buffer, 0, QUERY_SIZE),
                    Ok(())
                );
                is_invalid(d.queue().submit(encoder, &[]))
                    && is_invalid(d.memory().upload(&buffer, 0, &[0; 8]))
                    && is_invalid(d.memory().download_blocking(&buffer, 0, 8))
            };
            match call {
                0 => {
                    let start = Instant::now();
                    while d.poll_device() == CompletionStateEx::Pending {
                        assert!(start.elapsed() < Duration::from_secs(10), "not complete");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                1 => assert_eq!(d.wait_device(None), Ok(())),
                _ => assert_eq!(d.wait_device(Some(Duration::from_secs(10))), Ok(())),
            }
            assert!(is_refused(d), "call {call}");
            // 回収の済んだ後に呼び直しても同じ。
            assert_eq!(d.poll_device(), CompletionStateEx::Complete);
            assert_eq!(d.wait_device(None), Ok(()));
            assert!(is_refused(d), "call {call}, after the reclaim");

            match call {
                0 => assert_eq!(d.queue().poll(token), CompletionState::Complete),
                1 => assert_eq!(d.queue().poll_ex(token), CompletionStateEx::Complete),
                _ => assert_eq!(d.queue().wait_blocking(token, None), Ok(())),
            }
            let read = memory.download_blocking(&buffer, 0, 8);
            assert!(read.is_ok(), "call {call}: {read:?}");
            memory.free(buffer);
        }
        sets(d).destroy(set);
    });
}

/// 模擬のロストの後は、作成・書き込み・周期の問合せが `DeviceLost`、ロストの前の印の `gpu_timing` が `Unavailable`。
#[test]
#[ignore = "requires a CUDA device"]
fn simulated_loss_rejects_create_write_and_timing() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let ops = sets(d);
        let set = make_set(d, 2);
        let mut encoder = d.queue().create_encoder();
        let token = submit_empty(d);
        wait(d, &token);
        assert_eq!(
            hooks(d).simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
        let desc = QuerySetDescriptor::new(QueryType::Timestamp, 2);
        assert!(is_lost(ops.create_query_set(&desc)));
        assert!(is_lost(ops.write_timestamp(&mut encoder, &set, 0)));
        assert!(is_lost(ops.timestamp_period()));
        assert!(matches!(
            d.queue().gpu_timing(copy_of(&token)),
            GpuTiming::Unavailable
        ));
    });
}

/// `gpu_timing` は待ち方に従う。門で止めている間は `Pending`、`None` の待ちの後は `Available`、期限つきの待ちだけなら `Reclaimed`。
#[test]
#[ignore = "requires a CUDA device"]
fn gpu_timing_follows_how_the_submission_was_waited() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();

        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let gated = submit_empty(d);
        assert!(matches!(
            queue.gpu_timing(copy_of(&gated)),
            GpuTiming::Pending
        ));
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, &gated);
        match queue.gpu_timing(copy_of(&gated)) {
            GpuTiming::Available {
                start_seconds,
                end_seconds,
            } => assert!(end_seconds >= start_seconds),
            other => panic!("expected Available, got {other:?}"),
        }

        let timed = submit_empty(d);
        assert_eq!(
            queue.wait_blocking(copy_of(&timed), Some(Duration::from_secs(10))),
            Ok(())
        );
        assert!(matches!(
            queue.gpu_timing(copy_of(&timed)),
            GpuTiming::Reclaimed
        ));
    });
}

/// 同じ投入の `gpu_timing` の差と、解決した 2 つの値の差は、どちらも正。値は出力へ出す。
#[test]
#[ignore = "requires a CUDA device"]
fn gpu_timing_and_resolved_values_both_span_real_work() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let big_len = 64 * 1024 * 1024;
        let big = match d.memory().allocate(big_len, BufferUsage::UPLOAD) {
            Ok(h) => h,
            Err(e) => panic!("allocate failed: {e:?}"),
        };
        let set = make_set(d, 2);
        let dst = resolve_buffer(d, 2 * QUERY_SIZE);
        let token = submit_timed_clear(d, &set, &big, big_len, &dst);
        wait(d, &token);
        let values = read_values(d, &dst, 2);
        let resolved_ns = values[1].saturating_sub(values[0]);
        let span_seconds = match d.queue().gpu_timing(copy_of(&token)) {
            GpuTiming::Available {
                start_seconds,
                end_seconds,
            } => end_seconds - start_seconds,
            other => panic!("expected Available, got {other:?}"),
        };
        println!("gpu_timing span: {span_seconds} s, resolved span: {resolved_ns} ns");
        assert!(span_seconds > 0.0);
        assert!(resolved_ns > 0, "{values:?}");
        d.memory().free(big);
        d.memory().free(dst);
        sets(d).destroy(set);
    });
}

/// 時刻を残す投入が 1,024 件を超えると、最も古い投入は `Reclaimed` になり、最後の投入は `Available`。
#[test]
#[ignore = "requires a CUDA device"]
fn the_oldest_of_1025_timed_submissions_is_reclaimed() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let queue = d.queue();
        let first = submit_empty(d);
        wait(d, &first);
        let mut last = copy_of(&first);
        for _ in 0..1024 {
            let token = submit_empty(d);
            wait(d, &token);
            last = token;
        }
        assert!(matches!(queue.gpu_timing(first), GpuTiming::Reclaimed));
        assert!(matches!(
            queue.gpu_timing(last),
            GpuTiming::Available { .. }
        ));
    });
}

/// 未完了の投入が参照する組を破棄しても、投入は完了し、解決の値が読める。
#[test]
#[ignore = "requires a CUDA device"]
fn destroying_a_set_used_by_a_pending_submission_keeps_the_values() {
    within(|| {
        let device = new_device();
        let d = device.as_ref();
        let set = make_set(d, 2);
        let buffer = resolve_buffer(d, 2 * QUERY_SIZE);
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_write_two_and_resolve(d, &set, 2, &buffer);
        sets(d).destroy(set);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, &token);
        let values = read_values(d, &buffer, 2);
        assert!(values[0] > 0, "{values:?}");
        assert!(values[1] >= values[0], "{values:?}");
        d.memory().free(buffer);
    });
}
