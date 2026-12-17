//! 列の割り当て方針と本数の上限の公開のパスからの試験（TASK-1880）。

#![deny(unreachable_patterns)]

use core::num::NonZeroU64;
use fandhe_silicon_core::queue_assignment::{
    QueueAssignment, QueueAssignmentInputs, QueueAssignmentPolicy, lane_index,
};

const EDGE: [u64; 5] = [0, 1, 127, 128, u64::MAX];

fn nz(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).expect("test value is non-zero")
}

fn inputs(creation_index: u64, thread_index: u64) -> QueueAssignmentInputs {
    QueueAssignmentInputs {
        creation_index,
        thread_index,
    }
}

// CMD-150: 既定は PerTask・128
#[test]
fn default_is_per_task_128() {
    let d = QueueAssignment::default();
    assert_eq!(d.policy, QueueAssignmentPolicy::PerTask);
    assert_eq!(d.max_lanes.get(), 128);
    assert_eq!(
        QueueAssignmentPolicy::default(),
        QueueAssignmentPolicy::PerTask
    );
}

// CMD-150: 0 は型で表せない
#[test]
fn zero_is_not_representable() {
    assert!(NonZeroU64::new(0).is_none());
    let c = QueueAssignment::default();
    let max: NonZeroU64 = c.max_lanes;
    let avail: Option<NonZeroU64> = None;
    let count: NonZeroU64 = c.lane_count(avail);
    assert_eq!(max, count);
}

// CMD-150: 方針の 3 値は互いに異なる
#[test]
fn policy_variants_are_distinct() {
    let all = [
        QueueAssignmentPolicy::PerThread,
        QueueAssignmentPolicy::PerTask,
        QueueAssignmentPolicy::Single,
    ];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
        match a {
            QueueAssignmentPolicy::PerThread
            | QueueAssignmentPolicy::PerTask
            | QueueAssignmentPolicy::Single => {}
            _ => unreachable!(),
        }
    }
}

// CMD-150: 鍵は方針ごとに 1 つの欄を選ぶ
#[test]
fn key_selects_per_policy() {
    for &c in &EDGE {
        for &t in &EDGE {
            let i = inputs(c, t);
            assert_eq!(QueueAssignmentPolicy::PerTask.key(i), c);
            assert_eq!(QueueAssignmentPolicy::PerThread.key(i), t);
            assert_eq!(QueueAssignmentPolicy::Single.key(i), 0);
        }
    }
    for &t in &EDGE {
        let a = QueueAssignmentPolicy::PerTask.key(inputs(5, t));
        assert_eq!(a, 5);
    }
    for &c in &EDGE {
        let a = QueueAssignmentPolicy::PerThread.key(inputs(c, 9));
        assert_eq!(a, 9);
    }
}

// CMD-150: 下位の数は上限と available の小さい方
#[test]
fn lane_count_is_the_smaller() {
    for max in 1..=64u64 {
        let cfg = QueueAssignment {
            policy: QueueAssignmentPolicy::PerTask,
            max_lanes: nz(max),
        };
        assert_eq!(cfg.lane_count(None).get(), max);
        for avail in 1..=64u64 {
            let want = if avail < max { avail } else { max };
            assert_eq!(cfg.lane_count(Some(nz(avail))).get(), want);
        }
        assert_eq!(cfg.lane_count(Some(nz(u64::MAX))).get(), max);
    }
    for avail in 1..=64u64 {
        let cfg = QueueAssignment {
            policy: QueueAssignmentPolicy::PerTask,
            max_lanes: nz(u64::MAX),
        };
        assert_eq!(cfg.lane_count(Some(nz(avail))).get(), avail);
    }
}

// CMD-150: 余りの総当たり（歩みの数え方と一致）
#[test]
fn lane_index_exhaustive_small() {
    for count in 1..=256u64 {
        let mut step = 0u64;
        for key in 0..=1024u64 {
            let got = lane_index(key, nz(count));
            assert_eq!(got, step, "count={count} key={key}");
            assert!(got < count);
            step += 1;
            if step == count {
                step = 0;
            }
        }
    }
}

// CMD-150: 余りの端の値
#[test]
fn lane_index_edges() {
    let m = u64::MAX;
    for (key, want) in [(0, 0), (127, 127), (128, 0), (129, 1), (m, 127)] {
        assert_eq!(lane_index(key, nz(128)), want);
    }
    for key in [0, 1, m] {
        assert_eq!(lane_index(key, nz(1)), 0);
    }
    assert_eq!(lane_index(m, nz(2)), 1);
    assert_eq!(lane_index(m, nz(3)), 0);
    assert_eq!(lane_index(m, nz(10)), 5);
    assert_eq!(lane_index(m, nz(m)), 0);
    assert_eq!(lane_index(m - 1, nz(m)), m - 1);
}

// CMD-150: 上限を超える列は戻る
#[test]
fn creation_order_wraps_past_the_limit() {
    let cfg = QueueAssignment::default();
    let count = cfg.lane_count(None);
    let ids: Vec<u64> = (0..=300u64)
        .map(|c| lane_index(cfg.policy.key(inputs(c, 0)), count))
        .collect();
    for a in 0..128 {
        for b in (a + 1)..128 {
            assert_ne!(ids[a], ids[b]);
        }
    }
    assert_eq!(ids[128], ids[0]);
    assert_eq!(ids[129], ids[1]);
    assert_eq!(ids[128], 0);
    assert_eq!(ids[129], 1);
}

// CMD-150: スレッドごとは作った順に依らない
#[test]
fn per_thread_ignores_creation_order() {
    let cfg = QueueAssignment {
        policy: QueueAssignmentPolicy::PerThread,
        max_lanes: nz(128),
    };
    let count = cfg.lane_count(None);
    for c in [0, 1, 50, 128, u64::MAX] {
        assert_eq!(lane_index(cfg.policy.key(inputs(c, 5)), count), 5);
        assert_eq!(lane_index(cfg.policy.key(inputs(c, 130)), count), 2);
        assert_eq!(lane_index(cfg.policy.key(inputs(c, u64::MAX)), count), 127);
    }
}

// CMD-150: 1 本は常に 0
#[test]
fn single_is_always_zero() {
    for max in [1u64, 2, 128, u64::MAX] {
        let cfg = QueueAssignment {
            policy: QueueAssignmentPolicy::Single,
            max_lanes: nz(max),
        };
        let count = cfg.lane_count(None);
        for &c in &EDGE {
            for &t in &EDGE {
                assert_eq!(lane_index(cfg.policy.key(inputs(c, t)), count), 0);
            }
        }
    }
}

// CMD-150: 組ごとの数えは互いに影響しない
#[test]
fn per_group_counting_is_independent() {
    let cfg = QueueAssignment::default();
    let count = cfg.lane_count(None);
    let mut group_a = 0u64;
    let mut group_b = 0u64;
    let mut a_ids = Vec::new();
    for _ in 0..3 {
        a_ids.push(lane_index(cfg.policy.key(inputs(group_a, 0)), count));
        group_a += 1;
    }
    let b_first = lane_index(cfg.policy.key(inputs(group_b, 0)), count);
    group_b += 1;
    assert_eq!(a_ids, [0, 1, 2]);
    assert_eq!(b_first, 0);
    assert_eq!(group_b, 1);
    assert_eq!(group_a, 3);
}

// CMD-150: 同じ入力は同じ番号
#[test]
fn same_input_gives_same_index() {
    let cfg = QueueAssignment::default();
    let count = cfg.lane_count(Some(nz(7)));
    let k = cfg.policy.key(inputs(100, 3));
    assert_eq!(lane_index(k, count), lane_index(k, count));
    assert_eq!(lane_index(k, count), 2);
}
