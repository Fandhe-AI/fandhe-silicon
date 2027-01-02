//! Vulkan の device で問合せの組・タイムスタンプの書き込み・解決を公開の口から照らす試験（TASK-616 のポインタ）。
//!
//! どの試験も device に触るので `#[ignore]` を付ける。どの試験も本体を別のスレッドで流し、上限の時間で打ち切る。
//! タイムスタンプを使えない device では、組の作成が `Unsupported` であることを照らして終える。
#![cfg(any(not(target_vendor = "apple"), feature = "backend-vulkan-portability"))]
#![cfg(not(target_arch = "wasm32"))]

use fandhe_silicon_contract::backend_vulkan::VulkanDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{
    CompletionState, CompletionStateEx, ContractError, DeviceLostReason,
};
use fandhe_silicon_core::execution::{
    CommandEncoder, PipelineStatisticsFlags, QUERY_SET_MAX_QUERIES, QUERY_SIZE, SubmitToken,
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

fn new_device(profile: Profile) -> Box<dyn Device> {
    match VulkanDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn hooks(device: &dyn Device) -> &dyn FaultHooks {
    match device.fault_hooks() {
        Some(h) => h,
        None => panic!("the Vulkan device has no fault hooks"),
    }
}

fn sets(device: &dyn Device) -> &dyn QuerySetOps {
    match device.query_sets() {
        Some(s) => s,
        None => panic!("the Vulkan device has no query set operations"),
    }
}

fn is_unsupported<T>(result: &Result<T, ContractError>, expected_op: &str) -> bool {
    matches!(
        result,
        Err(ContractError::Unsupported { op, backend: BackendKind::Vulkan }) if *op == expected_op
    )
}

fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

fn is_lost<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::DeviceLost { .. }))
}

/// `Timestamp` の組を作る。使えない device では `Unsupported` を照らして `None` を返す。
fn create_or_none(device: &dyn Device, count: u32) -> Option<QuerySetHandle> {
    let desc = QuerySetDescriptor::new(QueryType::Timestamp, count);
    match sets(device).create_query_set(&desc) {
        Ok(set) => Some(set),
        Err(e) => {
            assert!(
                is_unsupported::<QuerySetHandle>(&Err(e.clone()), "create_query_set"),
                "{e:?}"
            );
            None
        }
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

fn wait(device: &dyn Device, token: SubmitToken) {
    assert_eq!(device.queue().wait_blocking(token, None), Ok(()));
}

/// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
fn poll_until_complete(device: &dyn Device, token: SubmitToken) {
    let start = Instant::now();
    loop {
        match device.queue().poll(token) {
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

/// どのプロファイルの device でも、組の作成口がある。
#[test]
#[ignore = "requires a Vulkan device"]
fn query_sets_is_some_for_each_profile() {
    within(|| {
        let mut profiles = vec![Profile::ComputeOnly];
        if cfg!(feature = "graphics") {
            profiles.push(Profile::Graphics);
        }
        for profile in profiles {
            let device = new_device(profile);
            assert!(device.query_sets().is_some(), "{profile:?}");
        }
    });
}

/// 周期は呼ぶたびに同じで、正の有限値か、組の作成と合わせた `Unsupported`。
#[test]
#[ignore = "requires a Vulkan device"]
fn timestamp_period_is_positive_finite_and_stable() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let first = sets(d).timestamp_period();
        let second = sets(d).timestamp_period();
        assert_eq!(first, second);
        match first {
            Ok(period) => assert!(period.is_finite() && period > 0.0, "{period}"),
            Err(_) => {
                assert!(is_unsupported(&first, "timestamp_period"), "{first:?}");
                let desc = QuerySetDescriptor::new(QueryType::Timestamp, 2);
                assert!(is_unsupported(
                    &sets(d).create_query_set(&desc),
                    "create_query_set"
                ));
            }
        }
    });
}

/// 組は作ったときの種類と個数を返す。ほかの種類と範囲の外の個数は拒まれる。
#[test]
#[ignore = "requires a Vulkan device"]
fn create_reports_type_and_count_and_rejects_other_kinds_and_counts() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let ops = sets(d);
        for count in [0, QUERY_SET_MAX_QUERIES + 1] {
            let desc = QuerySetDescriptor::new(QueryType::Timestamp, count);
            assert!(is_invalid(ops.create_query_set(&desc)), "{count}");
        }
        for ty in [
            QueryType::Occlusion,
            QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
        ] {
            let result = ops.create_query_set(&QuerySetDescriptor::new(ty, 4));
            assert!(is_unsupported(&result, "create_query_set"), "{ty:?}");
        }
        if let Some(set) = create_or_none(d, 4) {
            assert_eq!(set.ty(), QueryType::Timestamp);
            assert_eq!(set.count(), 4);
            ops.destroy(set);
        }
    });
}

/// 2 つの添字を解決すると、待ちが `Ok` の後に値が 0 でなく後が前以上で読める。解決の範囲の外は変わらない。
#[test]
#[ignore = "requires a Vulkan device"]
fn two_timestamps_resolve_to_nonzero_ascending_ticks() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let Some(set) = create_or_none(d, 4) else {
            return;
        };
        let buffer = resolve_buffer(d, 6 * QUERY_SIZE);
        assert_eq!(d.memory().upload(&buffer, 0, &[0xAB; 48]), Ok(()));
        let token = submit_write_two_and_resolve(d, &set, 4, &buffer);
        wait(d, token);
        let values = read_values(d, &buffer, 6);
        let sentinel = u64::from_le_bytes([0xAB; 8]);
        assert_ne!(values[0], 0, "{values:?}");
        assert_ne!(values[1], 0, "{values:?}");
        assert!(values[1] >= values[0], "{values:?}");
        assert_eq!(values[4], sentinel);
        assert_eq!(values[5], sentinel);
        d.memory().free(buffer);
        sets(d).destroy(set);
    });
}

/// 解決の投入の完了を確かめるまで、解決先を使う投入と `upload`・`download_blocking` は拒まれる。`poll` が `Complete` の後は通る。
#[test]
#[ignore = "requires a Vulkan device"]
fn an_unconfirmed_destination_is_rejected_until_confirmed() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let Some(set) = create_or_none(d, 2) else {
            return;
        };
        let buffer = resolve_buffer(d, 2 * QUERY_SIZE);
        let token = submit_write_two_and_resolve(d, &set, 2, &buffer);

        let clear_submit = |d: &dyn Device| {
            let mut encoder = d.queue().create_encoder();
            assert_eq!(
                d.memory()
                    .clear_buffer(&mut encoder, &buffer, 0, 2 * QUERY_SIZE),
                Ok(())
            );
            d.queue().submit(encoder, &[])
        };
        assert!(is_invalid(clear_submit(d)));
        assert!(is_invalid(d.memory().upload(&buffer, 0, &[0; 16])));
        assert!(is_invalid(d.memory().download_blocking(&buffer, 0, 16)));

        // 後の投入が終わっても、解決の投入そのものを確かめたことにならない。
        let empty = submit(d, d.queue().create_encoder());
        wait(d, empty);
        assert!(is_invalid(clear_submit(d)));
        assert!(is_invalid(d.memory().upload(&buffer, 0, &[0; 16])));

        poll_until_complete(d, token);
        let cleared = match clear_submit(d) {
            Ok(t) => t,
            Err(e) => panic!("clear submit failed: {e:?}"),
        };
        wait(d, cleared);
        assert_eq!(d.memory().upload(&buffer, 0, &[0; 16]), Ok(()));
        assert!(d.memory().download_blocking(&buffer, 0, 16).is_ok());
        d.memory().free(buffer);
        sets(d).destroy(set);
    });
}

/// `poll_device`・`wait_device` が完了を返しても、解決先は確かめた状態にならない。その投入の印の `poll`・`poll_ex`・
/// `wait_blocking` の後は、回収の済んだ投入でも通る。
#[test]
#[ignore = "requires a Vulkan device"]
fn device_wide_calls_leave_the_destination_unconfirmed() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let memory = d.memory();
        let Some(set) = create_or_none(d, 2) else {
            return;
        };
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

/// 模擬のロストの後、作成・周期・開いていた記録先への書き込みが `DeviceLost`。
#[test]
#[ignore = "requires a Vulkan device"]
fn simulated_loss_rejects_create_write_and_period() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let set = create_or_none(d, 2);
        let mut encoder = d.queue().create_encoder();
        assert_eq!(
            hooks(d).simulate_device_lost(DeviceLostReason::Unknown),
            Ok(())
        );
        let desc = QuerySetDescriptor::new(QueryType::Timestamp, 2);
        assert!(is_lost(sets(d).create_query_set(&desc)));
        assert!(is_lost(sets(d).timestamp_period()));
        if let Some(set) = set {
            assert!(is_lost(sets(d).write_timestamp(&mut encoder, &set, 0)));
        }
    });
}

/// 終わっていない投入が使う組を `destroy` しても、投入は終わり、解決の値が読める。
#[test]
#[ignore = "requires a Vulkan device"]
fn destroying_a_set_used_by_a_pending_submission_still_completes() {
    within(|| {
        let device = new_device(Profile::ComputeOnly);
        let d = device.as_ref();
        let Some(set) = create_or_none(d, 2) else {
            return;
        };
        let buffer = resolve_buffer(d, 2 * QUERY_SIZE);
        assert_eq!(hooks(d).arm_gate(), Ok(()));
        let token = submit_write_two_and_resolve(d, &set, 2, &buffer);
        sets(d).destroy(set);
        assert_eq!(hooks(d).open_gate(), Ok(()));
        wait(d, token);
        let values = read_values(d, &buffer, 2);
        assert_ne!(values[0], 0, "{values:?}");
        assert!(values[1] >= values[0], "{values:?}");
        d.memory().free(buffer);
    });
}
