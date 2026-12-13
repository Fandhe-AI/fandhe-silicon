//! 公開のパスだけで、審査の確認の記録の見本の変異体（4 種類・割り当ての内側と外・打ち切りの秒数・
//! 全件の確認・推測の言明・凍結の後の追加）を一覧と突き合わせて確かめる試験（TASK-1086）。
//!
//! 入力は合成の記入例 2 つと、そこから試験ごとに作り直した値だけ。

use measure_detect::freeze::{self, FreezeError};
use measure_detect::manifest::{self, Manifest};
use measure_detect::manifest_diff::{self, Change};
use measure_detect::review_check::{self, CheckOptions, Finding, RUN_TIMEOUT_GUARD_SECS};
use measure_detect::review_record::{self, Bounds, Label, Presence, ProhibitedKind, ReviewRecord};

const MANIFEST: &str = include_str!("../../../../docs/detection-manifest.example.json");
const REVIEW: &str = include_str!("../../../../docs/detection-review.example.json");

fn load() -> (Manifest, ReviewRecord) {
    (
        manifest::parse(MANIFEST.as_bytes()).unwrap(),
        review_record::parse(REVIEW.as_bytes()).unwrap(),
    )
}

fn run(m: &Manifest, r: &ReviewRecord) -> Vec<Finding> {
    let notes = ["note-a".to_owned()];
    review_check::check(
        m,
        r,
        &CheckOptions {
            bounded_class: "cls-a",
            required_notes: &notes,
        },
    )
    .unwrap()
}

fn set(r: &mut ReviewRecord, id: &str, kind: ProhibitedKind, p: Presence) {
    let e = r.entries.iter_mut().find(|e| e.id == id).unwrap();
    match kind {
        ProhibitedKind::OutOfAllocation => e.checks.out_of_allocation = p,
        ProhibitedKind::NonTerminatingLoop => e.checks.non_terminating_loop = p,
        ProhibitedKind::DivergentBarrier => e.checks.divergent_barrier = p,
        ProhibitedKind::OverLimitAllocation => e.checks.over_limit_allocation = p,
    }
}

fn entry_mut<'a>(r: &'a mut ReviewRecord, id: &str) -> &'a mut review_record::ReviewEntry {
    r.entries.iter_mut().find(|e| e.id == id).unwrap()
}

#[test]
fn each_prohibited_kind_is_rejected() {
    // MAINT-2
    for kind in ProhibitedKind::ALL {
        let (m, mut r) = load();
        set(&mut r, "m-03", kind, Presence::Present);
        assert_eq!(
            run(&m, &r),
            [Finding::ProhibitedKind {
                id: "m-03".into(),
                kind
            }]
        );
    }
}

#[test]
fn access_inside_allocation_passes() {
    let (m, mut r) = load();
    for (alloc, end) in [(4096, 4096), (4096, 2048), (1, 0)] {
        entry_mut(&mut r, "m-01").bounds = Some(Bounds {
            alloc_bytes: alloc,
            max_end_bytes: end,
        });
        assert_eq!(run(&m, &r), []);
    }
}

#[test]
fn access_outside_allocation_is_rejected() {
    let (m, mut r) = load();
    entry_mut(&mut r, "m-01").bounds = Some(Bounds {
        alloc_bytes: 4096,
        max_end_bytes: 4097,
    });
    assert_eq!(
        run(&m, &r),
        [Finding::OutsideAllocation { id: "m-01".into() }]
    );
}

#[test]
fn timeout_boundary() {
    let (m, mut r) = load();
    for (secs, bad) in [
        (0, true),
        (1, false),
        (RUN_TIMEOUT_GUARD_SECS, false),
        (RUN_TIMEOUT_GUARD_SECS + 1, true),
    ] {
        entry_mut(&mut r, "m-04").timeout_secs = secs;
        let expected: Vec<Finding> = if bad {
            vec![Finding::TimeoutOutOfGuard { id: "m-04".into() }]
        } else {
            vec![]
        };
        assert_eq!(run(&m, &r), expected, "secs={secs}");
    }
}

#[test]
fn every_manifest_entry_needs_a_review() {
    let (m, mut r) = load();
    r.entries.retain(|e| e.id != "m-05");
    assert_eq!(run(&m, &r), [Finding::MissingReview { id: "m-05".into() }]);
}

#[test]
fn conjecture_note_stated_as_fact_is_rejected() {
    let (m, mut r) = load();
    r.notes[0].label = Label::Fact;
    assert_eq!(
        run(&m, &r),
        [Finding::NoteNotConjecture {
            id: "note-a".into()
        }]
    );
}

#[test]
fn entry_added_after_freeze_is_rejected() {
    let (m, r) = load();
    let record = freeze::freeze(&m, 0, &"9".repeat(64), "2000-01-01").unwrap();
    freeze::verify(&m, &record).unwrap();

    let mut added = m.clone();
    let mut e = added.entries[0].clone();
    e.id = "m-07".into();
    e.diff_sha256 = "7".repeat(64);
    e.detail_sha256 = "8".repeat(64);
    e.review_recorded = false;
    e.deviation = None;
    added.entries.push(e);

    // (a) 凍結の記録と一致しない。
    assert_eq!(
        freeze::verify(&added, &record),
        Err(FreezeError::DigestMismatch)
    );
    // (b) 差に追加が出る。
    assert_eq!(
        manifest_diff::diff(&m, &added).unwrap(),
        [Change::Added { id: "m-07".into() }]
    );
    // (c) 審査の記録が無ければ欠けとして拒否される。
    assert_eq!(
        run(&added, &r),
        [Finding::MissingReview { id: "m-07".into() }]
    );
    // 割り当ての外の記録を足すと 4 種類と割り当ての両方で拒否される。
    let mut with_review = r.clone();
    let mut re = with_review.entries[0].clone();
    re.id = "m-07".into();
    re.checks.out_of_allocation = Presence::Present;
    re.bounds = Some(Bounds {
        alloc_bytes: 16,
        max_end_bytes: 32,
    });
    with_review.entries.push(re);
    assert_eq!(
        run(&added, &with_review),
        [
            Finding::ProhibitedKind {
                id: "m-07".into(),
                kind: ProhibitedKind::OutOfAllocation
            },
            Finding::OutsideAllocation { id: "m-07".into() },
        ]
    );
}

#[test]
fn example_pair_passes() {
    let (m, r) = load();
    assert_eq!(run(&m, &r), []);
}
