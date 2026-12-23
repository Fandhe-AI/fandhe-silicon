//! 模擬の参加者で、集合通信の完了待ちと使用の表を流す公開テスト（TASK-1801）。
//!
//! 仕事の終わりは `finish`・`fail` の呼び出しで進める。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::collective::{CollectiveCompletion, CollectiveGroup, CollectiveStatus};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::stub_collective::{StubCollective, StubRead};
use fandhe_silicon_core::stub_device::StubDevice;

/// rank ごとの入力。
const INPUTS: [[u32; 3]; 3] = [[1, 2, 3], [11, 102, 1003], [21, 202, 2003]];
/// `INPUTS` の 3 つの要素ごとの和。
const SUMS: [u32; 3] = [33, 306, 3009];
/// 起こされずに残った待ちが試験を止め続けないための打ち切り。
const GIVE_UP: Duration = Duration::from_secs(60);
const SHORT_LIMIT: Duration = Duration::from_millis(20);

type Work = Box<dyn FnOnce(&mut [Vec<u8>]) + Send>;

fn stub_device() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn to_bytes(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// 全部のバッファを、u32 の要素ごとの和で書き換える。流れた回数を `runs` に数える。
fn sum_work(runs: &Arc<AtomicUsize>) -> Work {
    let runs = Arc::clone(runs);
    Box::new(move |buffers| {
        runs.fetch_add(1, Ordering::SeqCst);
        let mut sums = [0u32; 3];
        for buffer in buffers.iter() {
            for (sum, word) in sums.iter_mut().zip(buffer.as_chunks::<4>().0) {
                *sum += u32::from_le_bytes(*word);
            }
        }
        for buffer in buffers.iter_mut() {
            *buffer = to_bytes(&sums);
        }
    })
}

fn inputs(size: usize) -> Vec<Vec<u8>> {
    INPUTS.iter().take(size).map(|row| to_bytes(row)).collect()
}

/// `size` 個の device の group の上の模擬の集合通信。group と device はここで落とす。
fn collective(size: usize, runs: &Arc<AtomicUsize>) -> StubCollective {
    let devices: Vec<StubDevice> = (0..size).map(|_| stub_device()).collect();
    let borrowed: Vec<&dyn Device> = devices.iter().map(|d| d as &dyn Device).collect();
    let group = CollectiveGroup::new("workers", &borrowed).expect("group");
    StubCollective::new(&group, inputs(size), sum_work(runs)).expect("stub")
}

fn arrive_all(stub: &StubCollective, size: u32) -> Vec<CollectiveCompletion> {
    (0..size)
        .map(|rank| stub.arrive(rank).expect("arrive"))
        .collect()
}

fn finish(stub: &StubCollective, ranks: impl IntoIterator<Item = u32>) {
    for rank in ranks {
        stub.finish(rank).expect("finish");
    }
}

fn result_of(read: &StubRead) -> Option<Vec<u8>> {
    read.bytes().expect("bytes")
}

fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

/// 完了の値を別のスレッドで期限なしに待ち、戻り値を送る。
fn wait_in_thread(completion: CollectiveCompletion) -> mpsc::Receiver<Result<(), ContractError>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || sender.send(completion.wait_blocking(None)));
    receiver
}

// MEM-163
#[test]
fn every_rank_gets_the_result_after_completion() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completions = arrive_all(&stub, 3);
    finish(&stub, 0..3);
    assert_eq!(completions[0].wait_blocking(None), Ok(()));
    for rank in 0..3 {
        let read = stub.read(rank, &[]).expect("read");
        assert_eq!(result_of(&read), Some(to_bytes(&SUMS)));
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

// MEM-163
#[test]
fn a_wait_past_the_limit_times_out_and_can_be_repeated() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completions = arrive_all(&stub, 3);
    finish(&stub, [0, 2]);
    let completion = &completions[0];
    assert_eq!(
        completion.wait_blocking(Some(SHORT_LIMIT)),
        Err(ContractError::Timeout)
    );
    assert_eq!(completion.poll(), Ok(CollectiveStatus::Pending));
    for rank in 0..3 {
        assert!(is_invalid(stub.read(rank, &[])), "rank {rank}");
    }

    finish(&stub, [1]);
    assert_eq!(completion.wait_blocking(Some(GIVE_UP)), Ok(()));
    for rank in 0..3 {
        let read = stub.read(rank, &[]).expect("read");
        assert_eq!(result_of(&read), Some(to_bytes(&SUMS)));
    }
}

// MEM-163
#[test]
fn a_waiting_thread_returns_after_the_last_finish() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let mut completions = arrive_all(&stub, 3);
    finish(&stub, [0, 1]);
    let receiver = wait_in_thread(completions.remove(0));
    assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));
    finish(&stub, [2]);
    assert_eq!(receiver.recv_timeout(GIVE_UP), Ok(Ok(())));
}

// MEM-163
#[test]
fn a_finished_operation_is_rejected_until_its_completion_is_observed() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completions = arrive_all(&stub, 3);
    finish(&stub, 0..3);
    for rank in 0..3 {
        assert!(is_invalid(stub.read(rank, &[])), "rank {rank}");
    }
    assert_eq!(completions[1].poll(), Ok(CollectiveStatus::Complete));
    for rank in 0..3 {
        assert!(stub.read(rank, &[]).is_ok(), "rank {rank}");
    }
}

// MEM-163
#[test]
fn a_read_after_the_completion_is_accepted_before_the_end() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completions = arrive_all(&stub, 3);
    let other = collective(3, &runs);
    let other_completions = arrive_all(&other, 3);
    assert!(is_invalid(stub.read(0, &[&other_completions[0]])));

    let read = stub.read(0, &[&completions[0]]).expect("read");
    assert_eq!(result_of(&read), None);
    finish(&stub, 0..3);
    assert_eq!(result_of(&read), Some(to_bytes(&SUMS)));
    assert!(is_invalid(stub.read(0, &[])));
    assert!(is_invalid(stub.read(0, &[&other_completions[0]])));
}

// MEM-163
#[test]
fn a_rank_cannot_read_or_finish_before_every_rank_arrives() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completion = stub.arrive(1).expect("arrive");
    assert!(is_invalid(stub.read(1, &[])));
    assert!(is_invalid(stub.finish(1)));
    assert_eq!(completion.poll(), Ok(CollectiveStatus::Pending));

    for rank in [0, 2] {
        stub.arrive(rank).expect("arrive");
    }
    finish(&stub, 0..3);
    assert_eq!(completion.wait_blocking(None), Ok(()));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

// MEM-163
#[test]
fn a_failure_reaches_every_rank() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(3, &runs);
    let completions = arrive_all(&stub, 3);
    let read = stub.read(0, &[&completions[0]]).expect("read");
    let error = ContractError::DeviceLost { generation: 7 };
    stub.fail(1, error.clone()).expect("fail");

    let check = || {
        for (rank, completion) in (0..3).zip(&completions) {
            assert_eq!(completion.wait_blocking(None), Err(error.clone()));
            assert_eq!(completion.poll(), Err(error.clone()));
            assert!(is_invalid(stub.read(rank, &[completion])), "rank {rank}");
        }
        assert_eq!(read.bytes(), Err(error.clone()));
    };
    check();
    finish(&stub, [0, 2]);
    check();
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

// MEM-163
#[test]
fn dropping_the_completions_and_the_group_keeps_the_operation() {
    let runs = Arc::new(AtomicUsize::new(0));
    let devices = [stub_device(), stub_device()];
    let group = CollectiveGroup::new("workers", &[&devices[0], &devices[1]]).expect("group");
    let stub = StubCollective::new(&group, inputs(2), sum_work(&runs)).expect("stub");
    let completions = arrive_all(&stub, 2);
    let read = stub.read(1, &[&completions[1]]).expect("read");
    drop(completions);
    drop(group);
    drop(devices);

    finish(&stub, 0..2);
    assert_eq!(result_of(&read), Some(to_bytes(&[12, 104, 1006])));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

// MEM-163
#[test]
fn dropping_the_stub_wakes_a_waiting_thread() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(2, &runs);
    let mut completions = arrive_all(&stub, 2);
    let read = stub.read(0, &[&completions[0]]).expect("read");
    finish(&stub, [0]);
    let receiver = wait_in_thread(completions.remove(0));
    assert_eq!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty));
    drop(stub);
    assert!(matches!(
        receiver.recv_timeout(GIVE_UP),
        Ok(Err(ContractError::BackendFailure { .. }))
    ));
    assert!(matches!(
        read.bytes(),
        Err(ContractError::BackendFailure { .. })
    ));
    assert_eq!(runs.load(Ordering::SeqCst), 0);
}

// MEM-163
#[test]
fn a_group_of_one_completes_with_rank_zero() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(1, &runs);
    let completion = stub.arrive(0).expect("arrive");
    finish(&stub, [0]);
    assert_eq!(completion.wait_blocking(None), Ok(()));
    let read = stub.read(0, &[]).expect("read");
    assert_eq!(result_of(&read), Some(to_bytes(&INPUTS[0])));
}

#[test]
fn bad_arguments_and_repeated_calls_are_rejected() {
    let runs = Arc::new(AtomicUsize::new(0));
    let devices = [stub_device(), stub_device()];
    let group = CollectiveGroup::new("workers", &[&devices[0], &devices[1]]).expect("group");
    for count in [0, 1, 3] {
        let result = StubCollective::new(&group, inputs(count), sum_work(&runs));
        assert!(is_invalid(result), "{count} buffers");
    }

    let error = ContractError::DeviceLost { generation: 7 };
    let stub = collective(2, &runs);
    for rank in [2, u32::MAX] {
        assert!(is_invalid(stub.arrive(rank)));
        assert!(is_invalid(stub.finish(rank)));
        assert!(is_invalid(stub.fail(rank, error.clone())));
        assert!(is_invalid(stub.read(rank, &[])));
    }
    let completions = arrive_all(&stub, 2);
    assert!(is_invalid(stub.arrive(0)));
    finish(&stub, [0]);
    assert!(is_invalid(stub.finish(0)));
    assert!(is_invalid(stub.fail(0, error.clone())));
    assert_eq!(completions[0].poll(), Ok(CollectiveStatus::Pending));

    stub.fail(1, error.clone()).expect("fail");
    assert!(is_invalid(stub.fail(1, error.clone())));
    assert!(is_invalid(stub.finish(1)));
    assert_eq!(completions[0].poll(), Err(error));
}

#[test]
fn completion_debug_shows_only_the_group_name_and_size() {
    let runs = Arc::new(AtomicUsize::new(0));
    let stub = collective(2, &runs);
    let completion = stub.arrive(0).expect("arrive");
    assert_eq!(
        format!("{completion:?}"),
        r#"CollectiveCompletion { group: "workers", size: 2, .. }"#
    );
}
