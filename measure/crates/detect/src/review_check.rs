//! 一覧と審査の確認の記録を突き合わせて違反を返す純粋な検査。
//!
//! 一覧の `class` と必須の注記の ID は呼び手が `CheckOptions` で渡す。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1086（ポインタのみ）。

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::{Entry, Manifest};
use crate::review_record::{
    Label, Presence, ProhibitedKind, ReviewEntry, ReviewError, ReviewRecord,
};

/// 打ち切りの秒数の上限。
pub const RUN_TIMEOUT_GUARD_SECS: u64 = 300;

/// 検査に渡す識別子。
#[derive(Debug, Clone, Copy)]
pub struct CheckOptions<'a> {
    /// `bounds` を持つべき要素の一覧の `class`。
    pub bounded_class: &'a str,
    /// `notes` に `conjecture` で在るべき注記の `id`。
    pub required_notes: &'a [String],
}

/// 検査の違反 1 件。`id` は変異体または注記の ID。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// 一覧にあり記録に無い。
    MissingReview {
        /// 変異体の ID。
        id: String,
    },
    /// 記録にあり一覧に無い。
    UnknownReview {
        /// 変異体の ID。
        id: String,
    },
    /// 4 種類のうち `present` のもの。
    ProhibitedKind {
        /// 変異体の ID。
        id: String,
        /// 当たった種類。
        kind: ProhibitedKind,
    },
    /// 打ち切りの秒数が 0 または上限超え。
    TimeoutOutOfGuard {
        /// 変異体の ID。
        id: String,
    },
    /// `bounded_class` の要素に `bounds` が無い。
    BoundsMissing {
        /// 変異体の ID。
        id: String,
    },
    /// `bounded_class` でない要素に `bounds` がある。
    BoundsUnexpected {
        /// 変異体の ID。
        id: String,
    },
    /// 終端が割り当てを超える。
    OutsideAllocation {
        /// 変異体の ID。
        id: String,
    },
    /// 必須の注記が無い。
    NoteMissing {
        /// 注記の ID。
        id: String,
    },
    /// 必須の注記が `conjecture` でない。
    NoteNotConjecture {
        /// 注記の ID。
        id: String,
    },
}

impl Finding {
    /// 違反の種類の識別子。
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::MissingReview { .. } => "missing-review",
            Self::UnknownReview { .. } => "unknown-review",
            Self::ProhibitedKind { .. } => "prohibited-kind",
            Self::TimeoutOutOfGuard { .. } => "timeout-out-of-guard",
            Self::BoundsMissing { .. } => "bounds-missing",
            Self::BoundsUnexpected { .. } => "bounds-unexpected",
            Self::OutsideAllocation { .. } => "outside-allocation",
            Self::NoteMissing { .. } => "note-missing",
            Self::NoteNotConjecture { .. } => "note-not-conjecture",
        }
    }

    /// 対象の ID。
    pub fn id(&self) -> &str {
        match self {
            Self::MissingReview { id }
            | Self::UnknownReview { id }
            | Self::ProhibitedKind { id, .. }
            | Self::TimeoutOutOfGuard { id }
            | Self::BoundsMissing { id }
            | Self::BoundsUnexpected { id }
            | Self::OutsideAllocation { id }
            | Self::NoteMissing { id }
            | Self::NoteNotConjecture { id } => id,
        }
    }
}

fn is_id32(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// 一覧と記録を突き合わせ、違反を返す。
///
/// 入力の検査は一覧の `validate`、記録の `validate`、`bounded_class` の形、
/// `required_notes` は全要素の形を先に見てから重複を見る順で、最初の失敗を `Err` で返す。
/// 違反は種類の順（`MissingReview`・`UnknownReview`・`ProhibitedKind`・`TimeoutOutOfGuard`・
/// `BoundsMissing`・`BoundsUnexpected`・`OutsideAllocation`・`NoteMissing`・`NoteNotConjecture`）に
/// 並べ、種類の中は `id` の昇順にする。`ProhibitedKind` は要素ごとに `ProhibitedKind::ALL` の順。
/// 秒数・種類・`OutsideAllocation` は記録の全要素に、`Bounds*` は両方にある要素に当てる。
pub fn check(
    m: &Manifest,
    r: &ReviewRecord,
    opts: &CheckOptions<'_>,
) -> Result<Vec<Finding>, ReviewError> {
    m.validate().map_err(ReviewError::Manifest)?;
    r.validate()?;
    if !is_id32(opts.bounded_class) {
        return Err(ReviewError::InvalidValue("bounded_class"));
    }
    if !opts.required_notes.iter().all(|n| is_id32(n)) {
        return Err(ReviewError::InvalidValue("required_notes"));
    }
    let mut required = BTreeSet::new();
    for n in opts.required_notes {
        if !required.insert(n.as_str()) {
            return Err(ReviewError::DuplicateRequiredNote);
        }
    }

    let manifest_by_id: BTreeMap<&str, &Entry> =
        m.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let review_by_id: BTreeMap<&str, &ReviewEntry> =
        r.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let note_by_id: BTreeMap<&str, Label> =
        r.notes.iter().map(|n| (n.id.as_str(), n.label)).collect();

    let mut out = Vec::new();
    for id in manifest_by_id
        .keys()
        .filter(|k| !review_by_id.contains_key(*k))
    {
        out.push(Finding::MissingReview {
            id: (*id).to_owned(),
        });
    }
    for id in review_by_id
        .keys()
        .filter(|k| !manifest_by_id.contains_key(*k))
    {
        out.push(Finding::UnknownReview {
            id: (*id).to_owned(),
        });
    }
    for (id, e) in &review_by_id {
        for kind in ProhibitedKind::ALL {
            if e.checks.get(kind) == Presence::Present {
                out.push(Finding::ProhibitedKind {
                    id: (*id).to_owned(),
                    kind,
                });
            }
        }
    }
    for (id, e) in &review_by_id {
        if e.timeout_secs == 0 || e.timeout_secs > RUN_TIMEOUT_GUARD_SECS {
            out.push(Finding::TimeoutOutOfGuard {
                id: (*id).to_owned(),
            });
        }
    }
    for (id, e) in &review_by_id {
        if let Some(me) = manifest_by_id.get(id)
            && me.class == opts.bounded_class
            && e.bounds.is_none()
        {
            out.push(Finding::BoundsMissing {
                id: (*id).to_owned(),
            });
        }
    }
    for (id, e) in &review_by_id {
        if let Some(me) = manifest_by_id.get(id)
            && me.class != opts.bounded_class
            && e.bounds.is_some()
        {
            out.push(Finding::BoundsUnexpected {
                id: (*id).to_owned(),
            });
        }
    }
    for (id, e) in &review_by_id {
        if let Some(b) = e.bounds
            && b.max_end_bytes > b.alloc_bytes
        {
            out.push(Finding::OutsideAllocation {
                id: (*id).to_owned(),
            });
        }
    }
    for id in &required {
        if !note_by_id.contains_key(id) {
            out.push(Finding::NoteMissing {
                id: (*id).to_owned(),
            });
        }
    }
    for id in &required {
        if note_by_id.get(id).is_some_and(|l| *l != Label::Conjecture) {
            out.push(Finding::NoteNotConjecture {
                id: (*id).to_owned(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Classification, FileHash, ManifestError, ManifestRoute};
    use crate::review_record::{Bounds, Checks, Note};

    const H0: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn entry(id: &str, class: &str, c: Classification) -> Entry {
        Entry {
            id: id.into(),
            class: class.into(),
            route: ManifestRoute::Metal,
            feature: "feat-x".into(),
            classification: c,
            diff_sha256: H0.into(),
            detail_sha256: H1.into(),
            review_recorded: true,
            deviation: None,
        }
    }

    fn manifest(entries: Vec<Entry>) -> Manifest {
        Manifest {
            schema: "sch-1".into(),
            inherited_from: None,
            target_commit: "a".repeat(40),
            files: vec![FileHash {
                path: "a/x.txt".into(),
                sha256: H0.into(),
            }],
            addendum_ref: None,
            observations: vec![],
            entries,
        }
    }

    fn all_absent() -> Checks {
        Checks {
            out_of_allocation: Presence::Absent,
            non_terminating_loop: Presence::Absent,
            divergent_barrier: Presence::Absent,
            over_limit_allocation: Presence::Absent,
        }
    }

    fn rentry(id: &str, checks: Checks, timeout: u64, bounds: Option<Bounds>) -> ReviewEntry {
        ReviewEntry {
            id: id.into(),
            checks,
            timeout_secs: timeout,
            bounds,
        }
    }

    fn ok_entry(id: &str) -> ReviewEntry {
        rentry(id, all_absent(), 10, None)
    }

    fn note(id: &str, label: Label) -> Note {
        Note {
            id: id.into(),
            label,
            detail_sha256: H1.into(),
        }
    }

    fn record(entries: Vec<ReviewEntry>, notes: Vec<Note>) -> ReviewRecord {
        ReviewRecord {
            schema: "rev-1".into(),
            entries,
            notes,
        }
    }

    fn run(m: &Manifest, r: &ReviewRecord, req: &[&str]) -> Result<Vec<Finding>, ReviewError> {
        let req: Vec<String> = req.iter().map(|s| (*s).to_owned()).collect();
        check(
            m,
            r,
            &CheckOptions {
                bounded_class: "cls-b",
                required_notes: &req,
            },
        )
    }

    fn base() -> (Manifest, ReviewRecord) {
        (
            manifest(vec![entry("m-01", "cls-a", Classification::Valid)]),
            record(vec![ok_entry("m-01")], vec![]),
        )
    }

    fn kinds(v: &[Finding]) -> Vec<&'static str> {
        v.iter().map(Finding::kind_str).collect()
    }

    #[test]
    fn clean_passes() {
        let (m, r) = base();
        assert_eq!(run(&m, &r, &[]), Ok(vec![]));
    }

    #[test]
    fn missing_and_unknown() {
        let m = manifest(vec![
            entry("m-03", "cls-a", Classification::Valid),
            entry("m-01", "cls-a", Classification::Valid),
            entry("m-02", "cls-a", Classification::Valid),
        ]);
        let r = record(
            vec![ok_entry("m-02"), ok_entry("z-2"), ok_entry("z-1")],
            vec![],
        );
        let f = run(&m, &r, &[]).unwrap();
        assert_eq!(
            f,
            vec![
                Finding::MissingReview { id: "m-01".into() },
                Finding::MissingReview { id: "m-03".into() },
                Finding::UnknownReview { id: "z-1".into() },
                Finding::UnknownReview { id: "z-2".into() },
            ]
        );
    }

    #[test]
    fn each_prohibited_kind_alone() {
        for kind in ProhibitedKind::ALL {
            let mut c = all_absent();
            match kind {
                ProhibitedKind::OutOfAllocation => c.out_of_allocation = Presence::Present,
                ProhibitedKind::NonTerminatingLoop => c.non_terminating_loop = Presence::Present,
                ProhibitedKind::DivergentBarrier => c.divergent_barrier = Presence::Present,
                ProhibitedKind::OverLimitAllocation => c.over_limit_allocation = Presence::Present,
            }
            let (m, _) = base();
            let r = record(vec![rentry("m-01", c, 10, None)], vec![]);
            assert_eq!(
                run(&m, &r, &[]).unwrap(),
                vec![Finding::ProhibitedKind {
                    id: "m-01".into(),
                    kind
                }]
            );
        }
    }

    #[test]
    fn all_prohibited_kinds_in_order() {
        let c = Checks {
            out_of_allocation: Presence::Present,
            non_terminating_loop: Presence::Present,
            divergent_barrier: Presence::Present,
            over_limit_allocation: Presence::Present,
        };
        let (m, _) = base();
        let r = record(vec![rentry("m-01", c, 10, None)], vec![]);
        let got: Vec<ProhibitedKind> = run(&m, &r, &[])
            .unwrap()
            .into_iter()
            .map(|f| match f {
                Finding::ProhibitedKind { kind, .. } => kind,
                _ => panic!("unexpected finding"),
            })
            .collect();
        assert_eq!(got, ProhibitedKind::ALL.to_vec());
    }

    #[test]
    fn non_valid_classifications_still_need_review() {
        for c in [
            Classification::Harmless,
            Classification::Equivalent,
            Classification::Unknown,
        ] {
            let m = manifest(vec![entry("m-01", "cls-a", c)]);
            let r = record(vec![], vec![]);
            assert_eq!(
                run(&m, &r, &[]).unwrap(),
                vec![Finding::MissingReview { id: "m-01".into() }]
            );
            let mut ch = all_absent();
            ch.divergent_barrier = Presence::Present;
            let r = record(vec![rentry("m-01", ch, 10, None)], vec![]);
            assert_eq!(kinds(&run(&m, &r, &[]).unwrap()), vec!["prohibited-kind"]);
        }
    }

    #[test]
    fn timeout_boundaries() {
        let (m, _) = base();
        for (t, bad) in [
            (0, true),
            (1, false),
            (300, false),
            (301, true),
            (u64::MAX, true),
        ] {
            let r = record(vec![rentry("m-01", all_absent(), t, None)], vec![]);
            let f = run(&m, &r, &[]).unwrap();
            assert_eq!(f.is_empty(), !bad, "t={t}");
            if bad {
                assert_eq!(f, vec![Finding::TimeoutOutOfGuard { id: "m-01".into() }]);
            }
        }
    }

    #[test]
    fn bounds_missing_and_unexpected() {
        let b = Some(Bounds {
            alloc_bytes: 8,
            max_end_bytes: 8,
        });
        let m = manifest(vec![entry("m-01", "cls-b", Classification::Valid)]);
        let r = record(vec![rentry("m-01", all_absent(), 10, None)], vec![]);
        assert_eq!(
            run(&m, &r, &[]).unwrap(),
            vec![Finding::BoundsMissing { id: "m-01".into() }]
        );
        let r = record(vec![rentry("m-01", all_absent(), 10, b)], vec![]);
        assert_eq!(run(&m, &r, &[]), Ok(vec![]));

        let m = manifest(vec![entry("m-01", "cls-a", Classification::Valid)]);
        let r = record(vec![rentry("m-01", all_absent(), 10, b)], vec![]);
        assert_eq!(
            run(&m, &r, &[]).unwrap(),
            vec![Finding::BoundsUnexpected { id: "m-01".into() }]
        );
        let r = record(vec![rentry("m-01", all_absent(), 10, None)], vec![]);
        assert_eq!(run(&m, &r, &[]), Ok(vec![]));
    }

    #[test]
    fn outside_allocation_boundaries() {
        let m = manifest(vec![entry("m-01", "cls-b", Classification::Valid)]);
        for (a, e, bad) in [
            (8, 8, false),
            (8, 7, false),
            (8, 9, true),
            (0, 0, false),
            (0, 1, true),
        ] {
            let b = Some(Bounds {
                alloc_bytes: a,
                max_end_bytes: e,
            });
            let r = record(vec![rentry("m-01", all_absent(), 10, b)], vec![]);
            let f = run(&m, &r, &[]).unwrap();
            assert_eq!(f.is_empty(), !bad, "a={a} e={e}");
            if bad {
                assert_eq!(f, vec![Finding::OutsideAllocation { id: "m-01".into() }]);
            }
        }
    }

    #[test]
    fn notes() {
        let (m, _) = base();
        let r = record(vec![ok_entry("m-01")], vec![]);
        assert_eq!(run(&m, &r, &[]), Ok(vec![]));
        assert_eq!(
            run(&m, &r, &["note-a"]).unwrap(),
            vec![Finding::NoteMissing {
                id: "note-a".into()
            }]
        );
        let r = record(vec![ok_entry("m-01")], vec![note("note-a", Label::Fact)]);
        assert_eq!(
            run(&m, &r, &["note-a"]).unwrap(),
            vec![Finding::NoteNotConjecture {
                id: "note-a".into()
            }]
        );
        let r = record(
            vec![ok_entry("m-01")],
            vec![note("note-a", Label::Conjecture)],
        );
        assert_eq!(run(&m, &r, &["note-a"]), Ok(vec![]));
    }

    #[test]
    fn mixed_order() {
        let m = manifest(vec![
            entry("a-1", "cls-b", Classification::Valid),
            entry("a-2", "cls-a", Classification::Valid),
            entry("a-3", "cls-a", Classification::Valid),
        ]);
        let mut ch = all_absent();
        ch.out_of_allocation = Presence::Present;
        let over = Some(Bounds {
            alloc_bytes: 1,
            max_end_bytes: 2,
        });
        let r = record(
            vec![
                rentry("z-9", ch, 0, over),
                rentry("a-1", ch, 301, None),
                rentry("a-2", all_absent(), 10, over),
            ],
            vec![note("n-b", Label::Fact)],
        );
        let f = run(&m, &r, &["n-c", "n-b", "n-a"]).unwrap();
        assert_eq!(
            kinds(&f),
            vec![
                "missing-review",
                "unknown-review",
                "prohibited-kind",
                "prohibited-kind",
                "timeout-out-of-guard",
                "timeout-out-of-guard",
                "bounds-missing",
                "bounds-unexpected",
                "outside-allocation",
                "outside-allocation",
                "note-missing",
                "note-missing",
                "note-not-conjecture",
            ]
        );
        let ids: Vec<&str> = f.iter().map(Finding::id).collect();
        assert_eq!(
            ids,
            vec![
                "a-3", "z-9", "a-1", "z-9", "a-1", "z-9", "a-1", "a-2", "a-2", "z-9", "n-a", "n-c",
                "n-b"
            ]
        );
    }

    #[test]
    fn record_only_entries_get_value_checks_not_bounds() {
        let m = manifest(vec![]);
        let mut ch = all_absent();
        ch.divergent_barrier = Presence::Present;
        let over = Some(Bounds {
            alloc_bytes: 1,
            max_end_bytes: 2,
        });
        let r = record(vec![rentry("z-1", ch, 0, over)], vec![]);
        assert_eq!(
            kinds(&run(&m, &r, &[]).unwrap()),
            vec![
                "unknown-review",
                "prohibited-kind",
                "timeout-out-of-guard",
                "outside-allocation"
            ]
        );
    }

    #[test]
    fn option_errors() {
        let (m, r) = base();
        let dup = ["note-a", "note-a"];
        assert_eq!(run(&m, &r, &dup), Err(ReviewError::DuplicateRequiredNote));
        assert_eq!(
            run(&m, &r, &["note-a", "note-a", "bad.id"]),
            Err(ReviewError::InvalidValue("required_notes"))
        );
        for bad in ["", &"x".repeat(33), "a.b"] {
            assert_eq!(
                run(&m, &r, &[bad]),
                Err(ReviewError::InvalidValue("required_notes"))
            );
            let req: Vec<String> = vec![];
            let o = CheckOptions {
                bounded_class: bad,
                required_notes: &req,
            };
            assert_eq!(
                check(&m, &r, &o),
                Err(ReviewError::InvalidValue("bounded_class"))
            );
        }
    }

    #[test]
    fn validation_order() {
        let (m, r) = base();
        let mut bm = m.clone();
        bm.entries[0].class = "a.b".into();
        assert_eq!(
            run(&bm, &r, &[]),
            Err(ReviewError::Manifest(ManifestError::InvalidValue("class")))
        );
        let mut br = r.clone();
        br.entries.push(ok_entry("m-01"));
        assert_eq!(run(&m, &br, &[]), Err(ReviewError::DuplicateEntryId));
        assert_eq!(
            run(&bm, &br, &[]),
            Err(ReviewError::Manifest(ManifestError::InvalidValue("class")))
        );
        let o = CheckOptions {
            bounded_class: "",
            required_notes: &[],
        };
        assert_eq!(check(&m, &br, &o), Err(ReviewError::DuplicateEntryId));
    }

    #[test]
    fn finding_strings() {
        let id = || "m-01".to_owned();
        let all = [
            (Finding::MissingReview { id: id() }, "missing-review"),
            (Finding::UnknownReview { id: id() }, "unknown-review"),
            (
                Finding::ProhibitedKind {
                    id: id(),
                    kind: ProhibitedKind::DivergentBarrier,
                },
                "prohibited-kind",
            ),
            (
                Finding::TimeoutOutOfGuard { id: id() },
                "timeout-out-of-guard",
            ),
            (Finding::BoundsMissing { id: id() }, "bounds-missing"),
            (Finding::BoundsUnexpected { id: id() }, "bounds-unexpected"),
            (
                Finding::OutsideAllocation { id: id() },
                "outside-allocation",
            ),
            (Finding::NoteMissing { id: id() }, "note-missing"),
            (
                Finding::NoteNotConjecture { id: id() },
                "note-not-conjecture",
            ),
        ];
        for (f, k) in &all {
            assert_eq!(f.kind_str(), *k);
            assert_eq!(f.id(), "m-01");
        }
    }

    #[test]
    fn error_display_fixed() {
        assert_eq!(
            ReviewError::Manifest(ManifestError::InvalidValue("class")).to_string(),
            "manifest: invalid value: class"
        );
        assert_eq!(
            ReviewError::DuplicateRequiredNote.to_string(),
            "duplicate required note"
        );
    }

    #[cfg(unix)]
    #[test]
    fn guard_matches_supervise() {
        assert_eq!(RUN_TIMEOUT_GUARD_SECS, crate::supervise::D1_TIMEOUT_SECS);
    }
}
