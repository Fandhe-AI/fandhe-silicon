//! 集合通信の投入の突き合わせと拒否を、隠した口で流す公開テスト（TASK-1802）。

use std::cell::RefCell;
use std::sync::Barrier;
use std::thread;
#[cfg(feature = "native-blocking-wait")]
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::collective::{
    __BackendCollectiveBuffer, __BackendCollectiveMatch, __BackendCollectiveMatcher,
    __BackendCollectiveUses, CollectiveCompletion, CollectiveGroup, CollectiveRange,
    CollectiveRequest, CollectiveStatus, ReduceOp,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDevice;

type Submitted = Result<
    (
        CollectiveCompletion,
        Option<__BackendCollectiveMatch<&'static str>>,
    ),
    ContractError,
>;

/// 1 つのバッファの大きさ。
const LEN: u64 = 64;

fn devices(size: usize) -> Vec<StubDevice> {
    (0..size)
        .map(|_| {
            StubDevice::new(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::Shared,
            })
        })
        .collect()
}

/// `device_id` を rank とみなす、実体の無いバッファ。
fn buffer(rank: u32, id: u64) -> BufferHandle {
    BufferHandle::__backend_new(1, id, u64::from(rank), LEN, BufferUsage::STORAGE)
}

struct Bench<'g, 'd> {
    group: &'g CollectiveGroup<'d>,
    matcher: RefCell<__BackendCollectiveMatcher<&'static str>>,
    uses: Vec<__BackendCollectiveUses>,
}

impl<'g, 'd> Bench<'g, 'd> {
    fn new(group: &'g CollectiveGroup<'d>) -> Self {
        Self {
            group,
            matcher: RefCell::new(__BackendCollectiveMatcher::__backend_new(group)),
            uses: (0..group.size())
                .map(|_| __BackendCollectiveUses::default())
                .collect(),
        }
    }

    /// id が 100 以上のバッファは、全部の rank で同じ実体を指す。
    /// 背後実装の `resolve` が拒む形で、重なりの検査に届かせるために使う。
    fn submit(
        &self,
        rank: u32,
        request: CollectiveRequest<'_>,
        after: &[&CollectiveCompletion],
        payload: &'static str,
    ) -> Submitted {
        let participant = self.group.participant(rank).expect("rank");
        let resolve = |handle: &BufferHandle| {
            if handle.__backend_device_id() != u64::from(rank) {
                return Err(ContractError::DeviceMismatch);
            }
            let id = handle.__backend_id();
            let owner = if id >= 100 { u64::MAX } else { u64::from(rank) };
            Ok(__BackendCollectiveBuffer {
                byte_len: LEN,
                allocation: (owner, id),
            })
        };
        self.matcher.borrow_mut().submit(
            &participant,
            &request,
            &resolve,
            &self.uses[rank as usize],
            after,
            payload,
        )
    }
}

fn range(buffer: &BufferHandle, offset: u64, size: u64) -> CollectiveRange<'_> {
    CollectiveRange {
        buffer,
        offset,
        size,
    }
}

fn sum(buffer: &BufferHandle, size: u64) -> CollectiveRequest<'_> {
    CollectiveRequest::AllReduce {
        range: range(buffer, 0, size),
        dtype: DType::U32,
        op: ReduceOp::Sum,
    }
}

#[track_caller]
fn assert_invalid(result: Submitted) {
    assert!(matches!(
        result.map(|_| ()),
        Err(ContractError::InvalidArgument(_))
    ));
}

#[track_caller]
fn assert_waits(result: Submitted) -> CollectiveCompletion {
    let (completion, matched) = result.expect("accepted");
    assert!(matched.is_none());
    completion
}

#[track_caller]
fn assert_matches(
    result: Submitted,
    payloads: &[&str],
) -> (CollectiveCompletion, __BackendCollectiveMatch<&'static str>) {
    let (completion, matched) = result.expect("accepted");
    let matched = matched.expect("matched");
    assert_eq!(matched.payloads, payloads);
    (completion, matched)
}

macro_rules! bench {
    ($bench:ident, $size:expr) => {
        let devices = devices($size);
        let borrowed: Vec<&dyn Device> = devices.iter().map(|d| d as &dyn Device).collect();
        let group = CollectiveGroup::new("workers", &borrowed).expect("group");
        let $bench = Bench::new(&group);
    };
}

// MEM-158
#[test]
fn the_kth_submissions_of_each_rank_are_matched() {
    bench!(bench, 2);
    let (a0, b0, a1, b1) = (buffer(0, 1), buffer(0, 2), buffer(1, 1), buffer(1, 2));
    let first = assert_waits(bench.submit(0, sum(&a0, 8), &[], "a0"));
    assert_waits(bench.submit(0, sum(&b0, 16), &[], "b0"));
    assert_eq!(first.poll(), Ok(CollectiveStatus::Pending));
    let (last, matched) = assert_matches(bench.submit(1, sum(&a1, 8), &[], "a1"), &["a0", "a1"]);
    matched.operation.report_done(1).expect("rank 1");
    assert_eq!(last.poll(), Ok(CollectiveStatus::Pending));
    matched.operation.report_done(0).expect("rank 0");
    assert_eq!(first.poll(), Ok(CollectiveStatus::Complete));
    assert_matches(bench.submit(1, sum(&b1, 16), &[], "b1"), &["b0", "b1"]);
}

// MEM-158・MEM-159
#[test]
fn a_submission_that_differs_from_the_first_is_rejected_and_can_be_corrected() {
    bench!(bench, 2);
    let (a, b, c) = (buffer(0, 1), buffer(1, 1), buffer(1, 2));
    assert_waits(bench.submit(0, sum(&a, 8), &[], "a"));
    let reduce = |size, dtype, op| CollectiveRequest::AllReduce {
        range: range(&b, 0, size),
        dtype,
        op,
    };
    for request in [
        reduce(16, DType::U32, ReduceOp::Sum),
        reduce(8, DType::I32, ReduceOp::Sum),
        reduce(8, DType::U32, ReduceOp::Max),
        CollectiveRequest::CopyFromRank {
            range: range(&b, 0, 8),
            source: 0,
        },
        CollectiveRequest::AllGather {
            input: range(&b, 0, 8),
            output: range(&c, 0, 16),
        },
    ] {
        assert_invalid(bench.submit(1, request, &[], "wrong"));
        assert!(!bench.uses[1].in_use(&b));
    }
    assert_matches(bench.submit(1, sum(&b, 8), &[], "b"), &["a", "b"]);
}

// MEM-161
#[test]
fn a_different_source_rank_is_rejected() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(1, 1));
    let copy = |buffer, source| CollectiveRequest::CopyFromRank {
        range: range(buffer, 0, 8),
        source,
    };
    assert_invalid(bench.submit(0, copy(&a, 2), &[], "a"));
    assert_invalid(bench.submit(0, copy(&a, u32::MAX), &[], "a"));
    assert_waits(bench.submit(0, copy(&a, 1), &[], "a"));
    assert_invalid(bench.submit(1, copy(&b, 0), &[], "b"));
    assert_matches(bench.submit(1, copy(&b, 1), &[], "b"), &["a", "b"]);
}

// MEM-158・MEM-159・MEM-160
#[test]
fn malformed_ranges_and_types_are_rejected() {
    bench!(bench, 3);
    let (a, b) = (buffer(0, 1), buffer(0, 2));
    let reduce = |offset, size, dtype, op| CollectiveRequest::AllReduce {
        range: range(&a, offset, size),
        dtype,
        op,
    };
    for (offset, size) in [(0, 0), (2, 8), (0, 6), (60, 8), (68, 4), (u64::MAX - 3, 4)] {
        assert_invalid(bench.submit(0, reduce(offset, size, DType::F32, ReduceOp::Sum), &[], ""));
    }
    for op in [ReduceOp::Sum, ReduceOp::Mean, ReduceOp::Max, ReduceOp::Min] {
        for dtype in [DType::Bool, DType::ComplexF32, DType::ComplexF16] {
            assert_invalid(bench.submit(0, reduce(0, 8, dtype, op), &[], ""));
        }
    }
    for dtype in [DType::U32, DType::I32] {
        assert_invalid(bench.submit(0, reduce(0, 8, dtype, ReduceOp::Mean), &[], ""));
    }
    let gather = |input, output| CollectiveRequest::AllGather { input, output };
    let scatter = |input, output, dtype| CollectiveRequest::ReduceScatter {
        input,
        output,
        dtype,
    };
    for request in [
        gather(range(&a, 0, 8), range(&b, 0, 16)),
        gather(range(&a, 0, u64::MAX - 3), range(&b, 0, 16)),
        gather(range(&a, 0, 8), range(&a, 4, 24)),
        scatter(range(&a, 0, 16), range(&b, 0, 4), DType::U32),
        scatter(range(&a, 0, 24), range(&b, 0, 4), DType::U32),
        scatter(range(&a, 0, 24), range(&a, 16, 8), DType::U32),
        scatter(range(&a, 0, 12), range(&b, 0, 4), DType::Bool),
        scatter(range(&a, 0, 24), range(&b, 0, 8), DType::ComplexF32),
        scatter(range(&a, 0, 24), range(&b, 0, 8), DType::ComplexF16),
    ] {
        assert_invalid(bench.submit(0, request, &[], ""));
    }
    let foreign = buffer(1, 1);
    assert_eq!(
        bench.submit(0, sum(&foreign, 8), &[], "").map(|_| ()),
        Err(ContractError::DeviceMismatch)
    );
    assert!(!bench.uses[0].in_use(&a) && !bench.uses[0].in_use(&b));
    assert_waits(bench.submit(0, gather(range(&a, 0, 8), range(&a, 8, 24)), &[], ""));
}

// MEM-158
#[test]
fn a_range_shared_with_another_rank_is_rejected() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 100), buffer(1, 100));
    let reduce = |buffer, offset| CollectiveRequest::AllReduce {
        range: range(buffer, offset, 8),
        dtype: DType::U32,
        op: ReduceOp::Sum,
    };
    assert_waits(bench.submit(0, reduce(&a, 0), &[], "a"));
    assert_invalid(bench.submit(1, reduce(&b, 4), &[], "b"));
    assert_matches(bench.submit(1, reduce(&b, 8), &[], "b"), &["a", "b"]);
}

// MEM-158・MEM-162
#[test]
fn a_send_and_a_receive_that_share_a_range_are_rejected() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 100), buffer(1, 100));
    let send = CollectiveRequest::Send {
        range: range(&a, 0, 8),
        to: 1,
    };
    let receive = |offset| CollectiveRequest::Receive {
        range: range(&b, offset, 8),
        from: 0,
    };
    assert_waits(bench.submit(0, send, &[], "send"));
    assert_invalid(bench.submit(1, receive(4), &[], "overlap"));
    assert!(!bench.uses[1].in_use(&b));
    assert_matches(
        bench.submit(1, receive(8), &[], "receive"),
        &["send", "receive"],
    );
}

// MEM-162
#[test]
fn send_and_receive_are_matched_per_pair_in_either_order() {
    bench!(bench, 3);
    let send = |buffer, to, size| CollectiveRequest::Send {
        range: range(buffer, 0, size),
        to,
    };
    let receive = |buffer, from, size| CollectiveRequest::Receive {
        range: range(buffer, 0, size),
        from,
    };
    let (a, a2, b, b2, c) = (
        buffer(0, 1),
        buffer(0, 2),
        buffer(1, 1),
        buffer(1, 2),
        buffer(2, 1),
    );
    for peer in [0, 3, u32::MAX] {
        assert_invalid(bench.submit(0, send(&a, peer, 8), &[], ""));
        assert_invalid(bench.submit(0, receive(&a, peer, 8), &[], ""));
    }
    let sent = assert_waits(bench.submit(0, send(&a, 1, 8), &[], "first"));
    assert_waits(bench.submit(0, send(&a2, 1, 16), &[], "second"));
    assert_waits(bench.submit(2, receive(&c, 1, 8), &[], "other pair"));
    assert_invalid(bench.submit(1, receive(&b, 0, 16), &[], ""));
    let (_, matched) = assert_matches(
        bench.submit(1, receive(&b, 0, 8), &[], "to"),
        &["first", "to"],
    );
    assert!(matched.operation.report_done(2).is_err());
    matched.operation.report_done(0).expect("sender");
    assert_eq!(sent.poll(), Ok(CollectiveStatus::Pending));
    matched.operation.report_done(1).expect("receiver");
    assert_eq!(sent.poll(), Ok(CollectiveStatus::Complete));
    assert_matches(
        bench.submit(1, receive(&b2, 0, 16), &[], "to"),
        &["second", "to"],
    );
}

// MEM-162
#[test]
fn send_and_receive_do_not_count_as_group_submissions() {
    bench!(bench, 2);
    let (a, a2, b) = (buffer(0, 1), buffer(0, 2), buffer(1, 1));
    let request = CollectiveRequest::Send {
        range: range(&a2, 0, 8),
        to: 1,
    };
    assert_waits(bench.submit(0, request, &[], "send"));
    assert_waits(bench.submit(0, sum(&a, 8), &[], "a"));
    assert_matches(bench.submit(1, sum(&b, 8), &[], "b"), &["a", "b"]);
}

// MEM-158
#[test]
fn a_buffer_of_a_waiting_submission_needs_its_completion() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(1, 1));
    let first = assert_waits(bench.submit(0, sum(&a, 8), &[], "1"));
    assert!(bench.uses[0].in_use(&a));
    assert_invalid(bench.submit(0, sum(&a, 8), &[], "2"));
    assert_waits(bench.submit(0, sum(&a, 8), &[&first], "2"));
    let (done, _matched) = assert_matches(bench.submit(1, sum(&b, 8), &[], "3"), &["1", "3"]);
    assert_matches(bench.submit(1, sum(&b, 8), &[&done], "4"), &["2", "4"]);
}

// MEM-158・MEM-162
#[test]
fn a_match_returns_what_each_rank_waits_for() {
    bench!(bench, 2);
    let (a, b, c) = (buffer(0, 1), buffer(1, 1), buffer(1, 2));
    let send = |buffer, to| CollectiveRequest::Send {
        range: range(buffer, 0, 8),
        to,
    };
    let receive = |buffer, from| CollectiveRequest::Receive {
        range: range(buffer, 0, 8),
        from,
    };
    // 先に投入した `Receive` は、相手がいないまま残る。
    let received = assert_waits(bench.submit(0, receive(&a, 1), &[], "receive"));
    assert_waits(bench.submit(0, sum(&a, 8), &[&received], "sum 0"));
    let (summed, sum_match) = assert_matches(
        bench.submit(1, sum(&b, 8), &[], "sum 1"),
        &["sum 0", "sum 1"],
    );
    let [first, second] = sum_match.after.as_slice() else {
        panic!("one list per payload");
    };
    assert_eq!((first.len(), second.len()), (1, 0));
    assert_eq!(first[0].poll(), Ok(CollectiveStatus::Pending));

    let (_, moved) = assert_matches(
        bench.submit(1, send(&c, 0), &[], "send"),
        &["send", "receive"],
    );
    assert!(moved.after.iter().all(Vec::is_empty));
    for rank in 0..2 {
        moved.operation.report_done(rank).expect("report");
    }
    assert_eq!(first[0].poll(), Ok(CollectiveStatus::Complete));
    // 背後実装が見ただけでは、利用者が完了を見たことにならない。
    assert_invalid(bench.submit(0, sum(&a, 8), &[&summed], "unlisted"));
}

// MEM-158・MEM-162
#[test]
fn a_send_can_match_before_the_waiting_submission_it_follows() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(1, 1));
    let summed = assert_waits(bench.submit(0, sum(&a, 8), &[], "sum"));
    let receive = CollectiveRequest::Receive {
        range: range(&b, 0, 8),
        from: 0,
    };
    assert_waits(bench.submit(1, receive, &[], "receive"));
    let send = CollectiveRequest::Send {
        range: range(&a, 0, 8),
        to: 1,
    };
    let (_, moved) = assert_matches(
        bench.submit(0, send, &[&summed], "send"),
        &["send", "receive"],
    );
    assert_eq!(moved.after.iter().map(Vec::len).collect::<Vec<_>>(), [1, 0]);
    assert_eq!(moved.after[0][0].poll(), Ok(CollectiveStatus::Pending));
    // そろわないまま表が手放されると、前提も失敗になる。
    let Bench { matcher, .. } = bench;
    drop(matcher);
    assert!(moved.after[0][0].poll().is_err());
}

// MEM-158・MEM-159
#[test]
fn a_rejected_submission_records_none_of_its_buffers() {
    bench!(bench, 2);
    let (used, free) = (buffer(0, 1), buffer(0, 2));
    let first = assert_waits(bench.submit(0, sum(&used, 8), &[], "sum"));
    let request = CollectiveRequest::AllGather {
        input: range(&free, 0, 8),
        output: range(&used, 0, 16),
    };
    assert_invalid(bench.submit(0, request, &[], "gather"));
    assert!(!bench.uses[0].in_use(&free));
    assert_eq!(bench.uses[0].check(&free, &[]), Ok(()));
    assert_waits(bench.submit(0, request, &[&first], "gather"));
    assert!(bench.uses[0].in_use(&free));
}

// MEM-158
#[test]
fn two_groups_that_share_a_device_do_not_both_take_a_buffer() {
    const ROUNDS: u64 = 5_000;
    let uses = __BackendCollectiveUses::default();
    let barrier = Barrier::new(2);
    let submit_all = || {
        let devices = devices(2);
        let borrowed: Vec<&dyn Device> = devices.iter().map(|d| d as &dyn Device).collect();
        let group = CollectiveGroup::new("workers", &borrowed).expect("group");
        let participant = group.participant(0).expect("rank");
        let resolve = |_: &BufferHandle| {
            Ok(__BackendCollectiveBuffer {
                byte_len: LEN,
                allocation: (0, 0),
            })
        };
        (0..ROUNDS)
            .map(|id| {
                let mut matcher = __BackendCollectiveMatcher::__backend_new(&group);
                let shared = buffer(0, id);
                barrier.wait();
                let request = sum(&shared, 8);
                let accepted = matcher
                    .submit(&participant, &request, &resolve, &uses, &[], ())
                    .is_ok();
                // 相手の投入が終わるまで、受けた投入を表に残す。
                barrier.wait();
                accepted
            })
            .collect::<Vec<_>>()
    };
    let (first, second) = thread::scope(|scope| {
        let other = scope.spawn(submit_all);
        (submit_all(), other.join().expect("thread"))
    });
    for (round, (first, second)) in first.iter().zip(&second).enumerate() {
        assert!(first != second, "round {round}: {first} {second}");
    }
}

// MEM-158
#[test]
fn a_participant_of_a_group_of_other_devices_is_rejected() {
    let devices = devices(3);
    let group = |ranks: &[usize]| {
        let borrowed: Vec<&dyn Device> = ranks.iter().map(|r| &devices[*r] as _).collect();
        CollectiveGroup::new("workers", &borrowed).expect("group")
    };
    let own = group(&[0, 1]);
    let others = [&[0, 2][..], &[1, 0], &[0], &[0, 1, 2]].map(group);
    let same = group(&[0, 1]);
    let a = buffer(0, 1);
    let mut bench = Bench::new(&own);
    for other in &others {
        bench.group = other;
        assert_invalid(bench.submit(0, sum(&a, 8), &[], "a"));
    }
    bench.group = &same;
    assert_waits(bench.submit(0, sum(&a, 8), &[], "a"));
}

// MEM-158
#[test]
fn a_group_of_one_is_matched_at_once() {
    bench!(bench, 1);
    let a = buffer(0, 1);
    let (completion, matched) = assert_matches(bench.submit(0, sum(&a, 8), &[], "a"), &["a"]);
    matched.operation.report_done(0).expect("rank 0");
    assert_eq!(completion.poll(), Ok(CollectiveStatus::Complete));
}

// MEM-158・MEM-162
#[test]
fn dropping_the_matcher_fails_waiting_submissions_and_frees_their_buffers() {
    bench!(bench, 2);
    let (a, b, c) = (buffer(0, 1), buffer(0, 2), buffer(1, 2));
    let reduce = assert_waits(bench.submit(0, sum(&a, 8), &[], "a"));
    let send = CollectiveRequest::Send {
        range: range(&b, 0, 8),
        to: 1,
    };
    let sent = assert_waits(bench.submit(0, send, &[], "b"));
    let running = CollectiveRequest::Send {
        range: range(&c, 0, 8),
        to: 0,
    };
    let d = buffer(0, 3);
    let receive = CollectiveRequest::Receive {
        range: range(&d, 0, 8),
        from: 1,
    };
    assert_waits(bench.submit(1, running, &[], "c"));
    let (moving, matched) = assert_matches(bench.submit(0, receive, &[], "d"), &["c", "d"]);
    let Bench { matcher, uses, .. } = bench;
    drop(matcher);
    for completion in [&reduce, &sent] {
        assert!(matches!(
            completion.poll(),
            Err(ContractError::BackendFailure {
                backend: BackendKind::Metal,
                ..
            })
        ));
    }
    for buffer in [&a, &b] {
        assert!(!uses[0].in_use(buffer));
        assert_eq!(uses[0].check(buffer, &[]), Ok(()));
    }
    assert!(uses[0].in_use(&d));
    assert_eq!(moving.poll(), Ok(CollectiveStatus::Pending));
    drop(matched);
    assert!(uses[0].in_use(&d));
}

// MEM-160
#[test]
fn an_element_count_not_divisible_by_the_group_size_is_rejected() {
    bench!(bench, 5);
    let (a, b) = (buffer(0, 1), buffer(0, 2));
    let scatter = |input| CollectiveRequest::ReduceScatter {
        input: range(&a, 0, input),
        output: range(&b, 0, 4),
        dtype: DType::U32,
    };
    // 24 ÷ 5 を切り捨てた値は 4 で、出力の大きさと合う。
    assert_invalid(bench.submit(0, scatter(24), &[], ""));
    assert_waits(bench.submit(0, scatter(20), &[], ""));
}

// MEM-159・MEM-160・MEM-161・MEM-162
#[test]
fn every_operation_rejects_a_zero_or_misaligned_range() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(0, 2));
    for (offset, size) in [(0, 0), (2, 8), (0, 6), (60, 8)] {
        let bad = range(&a, offset, size);
        for request in [
            CollectiveRequest::AllGather {
                input: bad,
                output: range(&b, 0, size * 2),
            },
            CollectiveRequest::ReduceScatter {
                input: bad,
                output: range(&b, 0, size / 2),
                dtype: DType::F16,
            },
            CollectiveRequest::CopyFromRank {
                range: bad,
                source: 0,
            },
            CollectiveRequest::Send { range: bad, to: 1 },
            CollectiveRequest::Receive {
                range: bad,
                from: 1,
            },
        ] {
            assert_invalid(bench.submit(0, request, &[], ""));
        }
    }
    assert!(!bench.uses[0].in_use(&a) && !bench.uses[0].in_use(&b));
}

// MEM-159・MEM-160・MEM-161
#[test]
fn every_group_operation_rejects_a_size_or_type_that_differs_from_the_first() {
    bench!(bench, 2);
    let (a, a2, b, b2) = (buffer(0, 1), buffer(0, 2), buffer(1, 1), buffer(1, 2));
    let gather = |input, output, size| CollectiveRequest::AllGather {
        input: range(input, 0, size),
        output: range(output, 0, size * 2),
    };
    assert_waits(bench.submit(0, gather(&a, &a2, 8), &[], "a"));
    assert_invalid(bench.submit(1, gather(&b, &b2, 16), &[], "b"));
    assert_matches(bench.submit(1, gather(&b, &b2, 8), &[], "b"), &["a", "b"]);

    bench!(bench, 2);
    let scatter = |input, output, size, dtype| CollectiveRequest::ReduceScatter {
        input: range(input, 0, size),
        output: range(output, 0, size / 2),
        dtype,
    };
    assert_waits(bench.submit(0, scatter(&a, &a2, 8, DType::U32), &[], "a"));
    assert_invalid(bench.submit(1, scatter(&b, &b2, 16, DType::U32), &[], "b"));
    assert_invalid(bench.submit(1, scatter(&b, &b2, 8, DType::I32), &[], "b"));
    assert_matches(
        bench.submit(1, scatter(&b, &b2, 8, DType::U32), &[], "b"),
        &["a", "b"],
    );

    bench!(bench, 2);
    let copy = |buffer, size| CollectiveRequest::CopyFromRank {
        range: range(buffer, 0, size),
        source: 0,
    };
    assert_waits(bench.submit(0, copy(&a, 8), &[], "a"));
    assert_invalid(bench.submit(1, copy(&b, 16), &[], "b"));
    assert_matches(bench.submit(1, copy(&b, 8), &[], "b"), &["a", "b"]);
}

// MEM-160
#[test]
fn a_reduce_scatter_output_that_is_not_a_multiple_of_four_bytes_is_rejected() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(0, 2));
    // 要素数は参加者の数で割り切れるが、出力は `F16` の 1 要素と 3 要素。
    for input in [4, 12] {
        let request = CollectiveRequest::ReduceScatter {
            input: range(&a, 0, input),
            output: range(&b, 0, input / 2),
            dtype: DType::F16,
        };
        assert_invalid(bench.submit(0, request, &[], ""));
    }
    let request = CollectiveRequest::ReduceScatter {
        input: range(&a, 0, 8),
        output: range(&b, 0, 4),
        dtype: DType::F16,
    };
    assert_waits(bench.submit(0, request, &[], ""));
}

// MEM-162
#[cfg(feature = "native-blocking-wait")]
#[test]
fn a_send_without_its_receive_times_out() {
    bench!(bench, 2);
    let (a, b) = (buffer(0, 1), buffer(1, 1));
    let send = CollectiveRequest::Send {
        range: range(&a, 0, 8),
        to: 1,
    };
    let sent = assert_waits(bench.submit(0, send, &[], "send"));
    let limit = Some(Duration::from_millis(1));
    assert_eq!(sent.wait_blocking(limit), Err(ContractError::Timeout));
    assert!(bench.uses[0].in_use(&a));
    let receive = CollectiveRequest::Receive {
        range: range(&b, 0, 8),
        from: 0,
    };
    let (_, matched) = assert_matches(
        bench.submit(1, receive, &[], "receive"),
        &["send", "receive"],
    );
    for rank in 0..2 {
        matched.operation.report_done(rank).expect("report");
    }
    assert_eq!(sent.wait_blocking(limit), Ok(()));
}
