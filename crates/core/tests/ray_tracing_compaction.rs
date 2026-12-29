//! `ray_tracing::BlasCompaction` の状態の移り変わりの試験（TASK-684）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::ray_tracing::BlasCompaction;

const BUILD: u64 = 7;
const OTHER_BUILD: u64 = 8;

type State = BlasCompaction<u32>;

fn preparing(callback: u32) -> State {
    let mut state = State::new();
    assert!(state.begin(Some(BUILD), true, callback).is_ok());
    state
}

fn ready() -> State {
    let mut state = preparing(1);
    assert_eq!(state.finish(BUILD, Some(64)), Some((1, true)));
    state
}

fn assert_refused(state: &mut State, build: Option<u64>, allowed: bool, callback: u32) {
    let refused = state.begin(build, allowed, callback);
    assert!(
        matches!(refused, Err((ContractError::InvalidArgument(_), c)) if c == callback),
        "{refused:?}"
    );
}

#[test]
fn only_an_unprepared_blas_can_begin() {
    let mut unprepared = State::new();
    assert!(unprepared.begin(Some(BUILD), true, 1).is_ok());

    let mut pending = preparing(2);
    assert_refused(&mut pending, Some(OTHER_BUILD), true, 3);
    assert!(!pending.is_ready());
    assert_eq!(pending.compacted_size(BUILD), None);
    assert_eq!(pending.finish(BUILD, Some(64)), Some((2, true)));

    let mut done = ready();
    assert_refused(&mut done, Some(OTHER_BUILD), true, 4);
    assert!(done.is_ready());
    assert_eq!(done.compacted_size(BUILD), Some(64));

    let mut compacted = State::from_compaction();
    assert_refused(&mut compacted, Some(BUILD), true, 5);
    assert!(!compacted.is_ready());
    assert_eq!(compacted.compacted_size(BUILD), None);
    assert_eq!(compacted.finish(BUILD, Some(64)), None);
}

#[test]
fn beginning_needs_a_build_that_allows_compaction() {
    let mut state = State::default();
    assert_refused(&mut state, None, true, 1);
    assert_refused(&mut state, Some(BUILD), false, 2);
    assert_refused(&mut state, None, false, 3);
    assert!(state.begin(Some(BUILD), true, 4).is_ok());
}

#[test]
fn a_refused_begin_gives_the_callback_back() {
    let mut state: BlasCompaction<String> = BlasCompaction::new();
    let refused = state.begin(None, true, String::from("first"));
    assert!(matches!(refused, Err((_, callback)) if callback == "first"));
}

#[test]
fn a_zero_size_is_not_ready() {
    for size in [Some(0), None] {
        let mut state = preparing(1);
        assert_eq!(state.finish(BUILD, size), Some((1, false)));
        assert!(!state.is_ready());
        assert_eq!(state.compacted_size(BUILD), None);
        assert!(state.begin(Some(BUILD), true, 2).is_ok());
    }
    let mut state = preparing(3);
    assert_eq!(state.finish(BUILD, Some(1)), Some((3, true)));
    assert!(state.is_ready());
}

#[test]
fn another_build_does_not_finish_the_preparation() {
    let mut state = preparing(1);
    assert_eq!(state.finish(OTHER_BUILD, Some(64)), None);
    assert!(!state.is_ready());
    assert_eq!(state.finish(BUILD, Some(64)), Some((1, true)));
    assert_eq!(state.finish(BUILD, Some(128)), None);
    assert_eq!(state.compacted_size(BUILD), Some(64));
    assert_eq!(State::new().finish(BUILD, Some(64)), None);
}

#[test]
fn a_new_build_cancels_and_forgets_the_size() {
    let mut pending = preparing(1);
    assert_eq!(pending.cancel(), Some(1));
    assert_eq!(pending.finish(BUILD, Some(64)), None);
    assert!(pending.begin(Some(OTHER_BUILD), true, 2).is_ok());

    let mut done = ready();
    assert_eq!(done.cancel(), None);
    assert!(!done.is_ready());
    assert_eq!(done.compacted_size(BUILD), None);
    assert!(done.begin(Some(OTHER_BUILD), true, 3).is_ok());
}

#[test]
fn the_size_is_given_only_for_the_build_it_was_read_from() {
    assert_eq!(State::new().compacted_size(BUILD), None);
    assert_eq!(preparing(1).compacted_size(BUILD), None);
    let done = ready();
    assert_eq!(done.compacted_size(BUILD), Some(64));
    assert_eq!(done.compacted_size(OTHER_BUILD), None);
}

#[test]
fn a_blas_made_by_compaction_never_prepares() {
    let mut state = State::from_compaction();
    assert_refused(&mut state, Some(BUILD), true, 1);
    assert_eq!(state.cancel(), None);
    assert_refused(&mut state, Some(BUILD), true, 2);
    assert!(!state.is_ready());
}

/// 操作の列の 1 手。
#[derive(Clone, Copy)]
enum Op {
    Begin(Option<u64>, bool),
    Finish(u64, Option<u64>),
    Cancel,
}

const OPS: [Op; 8] = [
    Op::Begin(Some(BUILD), true),
    Op::Begin(Some(OTHER_BUILD), true),
    Op::Begin(Some(BUILD), false),
    Op::Begin(None, true),
    Op::Finish(BUILD, Some(64)),
    Op::Finish(BUILD, None),
    Op::Finish(OTHER_BUILD, Some(64)),
    Op::Cancel,
];

const STEPS: u32 = 4;

#[test]
fn each_callback_comes_back_exactly_once() {
    for start in [
        BlasCompaction::<usize>::new,
        BlasCompaction::from_compaction,
    ] {
        for sequence in 0..OPS.len().pow(STEPS) {
            let mut state = start();
            let mut issued = [false; STEPS as usize];
            let mut returned = [0; STEPS as usize];
            let mut rest = sequence;
            for (step, issued) in issued.iter_mut().enumerate() {
                let back = match OPS[rest % OPS.len()] {
                    Op::Begin(build, allowed) => {
                        *issued = true;
                        let refused = state.begin(build, allowed, step);
                        refused.err().map(|(_, callback)| callback)
                    }
                    Op::Finish(build, size) => state.finish(build, size).map(|(c, _)| c),
                    Op::Cancel => state.cancel(),
                };
                if let Some(callback) = back {
                    returned[callback] += 1;
                }
                rest /= OPS.len();
            }
            if let Some(callback) = state.cancel() {
                returned[callback] += 1;
            }
            let expected = issued.map(u32::from);
            assert_eq!(returned, expected, "sequence {sequence}");
        }
    }
}
