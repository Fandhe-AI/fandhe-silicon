//! 計数器を外の crate から公開のパスだけで確かめる試験（TASK-1455。feature なしで動く）。

use fandhe_silicon_core::allocator_report::{InternalCounters, ResourceKind};

const KIND: ResourceKind = ResourceKind::Buffer;
const MAX: u128 = u64::MAX as u128;

/// 読む口から取り出した 7 つの値。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Values {
    created: u64,
    released: u64,
    live: u64,
    lower_allocations: u64,
    lower_releases: u64,
    held_bytes: u64,
    naming_failures: u64,
}

fn read(c: &InternalCounters) -> Values {
    Values {
        created: c.core(KIND).created(),
        released: c.core(KIND).released(),
        live: c.core(KIND).live(),
        lower_allocations: c.backend(KIND).lower_allocations(),
        lower_releases: c.backend(KIND).lower_releases(),
        held_bytes: c.backend(KIND).held_bytes(),
        naming_failures: c.naming_failures(),
    }
}

/// u128 で素朴に数える独立の模型。1 手ごとに `0..=u64::MAX` へ止める。
#[derive(Debug, Clone, Copy, Default)]
struct Model {
    created: u128,
    released: u128,
    lower_allocations: u128,
    lower_releases: u128,
    held: u128,
    naming: u128,
}

fn clamp(v: u128) -> u128 {
    v.min(MAX)
}

impl Model {
    fn values(&self) -> Values {
        let u = |v: u128| u64::try_from(v).expect("止めた後なので収まる");
        Values {
            created: u(self.created),
            released: u(self.released),
            live: u(self.created.saturating_sub(self.released)),
            lower_allocations: u(self.lower_allocations),
            lower_releases: u(self.lower_releases),
            held_bytes: u(self.held),
            naming_failures: u(self.naming),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Event {
    AllocNew(u64),
    AllocReuse,
    Free,
    LowerRelease1,
    NamingFailure,
}

const EVENTS: [Event; 7] = [
    Event::AllocNew(0),
    Event::AllocNew(1),
    Event::AllocNew(u64::MAX),
    Event::AllocReuse,
    Event::Free,
    Event::LowerRelease1,
    Event::NamingFailure,
];

fn apply(c: &mut InternalCounters, m: &mut Model, e: Event) {
    match e {
        Event::AllocNew(b) => {
            c.record_allocate(KIND, Some(b));
            m.created = clamp(m.created + 1);
            m.lower_allocations = clamp(m.lower_allocations + 1);
            m.held = clamp(m.held + u128::from(b));
        }
        Event::AllocReuse => {
            c.record_allocate(KIND, None);
            m.created = clamp(m.created + 1);
        }
        Event::Free => {
            c.record_free(KIND);
            m.released = clamp(m.released + 1);
        }
        Event::LowerRelease1 => {
            c.record_lower_release(KIND, 1);
            m.lower_releases = clamp(m.lower_releases + 1);
            m.held = m.held.saturating_sub(1);
        }
        Event::NamingFailure => {
            c.record_naming_failure();
            m.naming = clamp(m.naming + 1);
        }
    }
}

fn run(seq: &[usize]) -> (InternalCounters, Model) {
    let mut c = InternalCounters::new();
    let mut m = Model::default();
    for &i in seq {
        apply(&mut c, &mut m, EVENTS[i]);
    }
    (c, m)
}

fn walk(seq: &mut Vec<usize>, depth: usize, count: &mut usize) {
    let (c, m) = run(seq);
    assert_eq!(read(&c), m.values(), "列 {seq:?}");
    assert_eq!(c.core(KIND).pending_release(), None, "列 {seq:?}");
    *count += 1;
    if depth == 0 {
        return;
    }
    for i in 0..EVENTS.len() {
        seq.push(i);
        walk(seq, depth - 1, count);
        seq.pop();
    }
}

/// 既定でない状態（全部の値が 0 でなく、遅延解放の件数もある）を作る。
fn dirty() -> InternalCounters {
    let mut c = InternalCounters::new();
    c.record_allocate(KIND, Some(100));
    c.record_allocate(KIND, None);
    c.record_free(KIND);
    c.record_lower_release(KIND, 10);
    c.record_naming_failure();
    c.record_naming_failure();
    c.set_pending_release(KIND, Some(7));
    c
}

// DEV-308
#[test]
fn every_short_event_sequence_matches_a_model() {
    let mut count = 0;
    walk(&mut Vec::new(), 6, &mut count);
    assert_eq!(count, (0..=6).map(|n| 7usize.pow(n)).sum::<usize>());

    // 境界の例: 確保 u64::MAX を 2 回 → 返す 1、返す 1 → 確保 1。
    let (c, _) = run(&[2, 2, 5]);
    assert_eq!(c.backend(KIND).held_bytes(), u64::MAX - 1);
    let (c, _) = run(&[5, 1]);
    assert_eq!(c.backend(KIND).held_bytes(), 1);
}

// DEV-308
#[test]
fn totals_are_set_as_given() {
    let cands = [0, 1, u64::MAX];
    for &created in &cands {
        for &released in &cands {
            let mut c = dirty();
            let before = read(&c);
            c.set_core_totals(KIND, created, released);
            let v = read(&c);
            assert_eq!((v.created, v.released), (created, released));
            assert_eq!(v.live, created.saturating_sub(released));
            if released > created {
                assert_eq!(v.live, 0);
            }
            assert_eq!(v.lower_allocations, before.lower_allocations);
            assert_eq!(v.lower_releases, before.lower_releases);
            assert_eq!(v.held_bytes, before.held_bytes);
            assert_eq!(v.naming_failures, before.naming_failures);
            assert_eq!(c.core(KIND).pending_release(), Some(7));
        }
    }
    for &a in &cands {
        for &r in &cands {
            for &h in &cands {
                let mut c = dirty();
                let before = read(&c);
                c.set_backend_totals(KIND, a, r, h);
                let v = read(&c);
                assert_eq!(
                    (v.lower_allocations, v.lower_releases, v.held_bytes),
                    (a, r, h)
                );
                assert_eq!(v.created, before.created);
                assert_eq!(v.released, before.released);
                assert_eq!(v.naming_failures, before.naming_failures);
                assert_eq!(c.core(KIND).pending_release(), Some(7));
            }
        }
    }
    for &n in &cands {
        let mut c = dirty();
        let before = read(&c);
        c.set_naming_failures(n);
        let v = read(&c);
        assert_eq!(v.naming_failures, n);
        assert_eq!(
            Values {
                naming_failures: 0,
                ..v
            },
            Values {
                naming_failures: 0,
                ..before
            }
        );
        assert_eq!(c.core(KIND).pending_release(), Some(7));
    }
}

// DEV-308
#[test]
fn counters_saturate_without_panic() {
    let near = u64::MAX - 1;
    let mut c = InternalCounters::new();
    c.set_core_totals(KIND, near, near);
    c.set_backend_totals(KIND, near, near, near);
    c.set_naming_failures(near);
    for _ in 0..3 {
        c.record_allocate(KIND, Some(0));
        c.record_free(KIND);
        c.record_lower_release(KIND, 0);
        c.record_naming_failure();
    }
    let v = read(&c);
    assert_eq!(v.created, u64::MAX);
    assert_eq!(v.released, u64::MAX);
    assert_eq!(v.live, 0);
    assert_eq!(v.lower_allocations, u64::MAX);
    assert_eq!(v.lower_releases, u64::MAX);
    assert_eq!(v.naming_failures, u64::MAX);

    // held_bytes の上の端と下の端。
    let mut c = InternalCounters::new();
    c.set_backend_totals(KIND, 0, 0, near);
    c.record_allocate(KIND, Some(u64::MAX));
    assert_eq!(c.backend(KIND).held_bytes(), u64::MAX);
    let mut c = InternalCounters::new();
    c.set_backend_totals(KIND, 0, 0, 5);
    c.record_lower_release(KIND, u64::MAX);
    assert_eq!(c.backend(KIND).held_bytes(), 0);
}

// DEV-308
#[test]
fn pending_release_is_absent_until_set() {
    assert_eq!(InternalCounters::new().core(KIND).pending_release(), None);
    for n in [0, 1, u64::MAX] {
        let mut c = dirty();
        let before = read(&c);
        c.set_pending_release(KIND, Some(n));
        assert_eq!(c.core(KIND).pending_release(), Some(n));
        assert_eq!(read(&c), before);
    }
    let mut c = dirty();
    let before = read(&c);
    c.set_pending_release(KIND, Some(3));
    c.set_pending_release(KIND, None);
    assert_eq!(c.core(KIND).pending_release(), None);
    assert_eq!(read(&c), before);
}

// DEV-308
#[test]
fn new_and_default_are_equal() {
    let (n, d) = (InternalCounters::new(), InternalCounters::default());
    assert_eq!(n, d);
    for c in [&n, &d] {
        assert_eq!(read(c), Values::default());
        assert_eq!(c.core(KIND).pending_release(), None);
    }
}
