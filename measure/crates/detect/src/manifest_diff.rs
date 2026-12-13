//! 2 つの一覧の差を種類別に返す。
//!
//! `diff` は検査済みの 2 つの一覧を比べ、頭の欄・要素の追加・削除・差し替え・分類の変更・
//! そのほかの欄の変更を `Change` の列で返す。`entries`・`files`・`observations` の並び順の違いは差にしない。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1085（ポインタのみ）。

use std::collections::{BTreeMap, BTreeSet};

use crate::manifest::{Entry, Manifest, ManifestError};

/// 2 つの一覧の差の 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// 頭の欄（`schema`・`inherited_from`・`target_commit`・`files`・`addendum_ref`・`observations`）の変更。
    HeaderChanged,
    /// 新しい側だけにある要素。
    Added {
        /// 要素の `id`。
        id: String,
    },
    /// 古い側だけにある要素。
    Removed {
        /// 要素の `id`。
        id: String,
    },
    /// `diff_sha256` または `detail_sha256` の変更。
    Replaced {
        /// 要素の `id`。
        id: String,
    },
    /// `classification` の変更。
    Reclassified {
        /// 要素の `id`。
        id: String,
    },
    /// `class`・`route`・`feature`・`review_recorded`・`deviation` のどれかの変更。
    Modified {
        /// 要素の `id`。
        id: String,
    },
}

impl Change {
    /// 種類の識別子。
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::HeaderChanged => "header-changed",
            Self::Added { .. } => "added",
            Self::Removed { .. } => "removed",
            Self::Replaced { .. } => "replaced",
            Self::Reclassified { .. } => "reclassified",
            Self::Modified { .. } => "modified",
        }
    }

    /// 要素の `id`。`HeaderChanged` は `None`。
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::HeaderChanged => None,
            Self::Added { id }
            | Self::Removed { id }
            | Self::Replaced { id }
            | Self::Reclassified { id }
            | Self::Modified { id } => Some(id),
        }
    }
}

/// 頭の欄が両方で等しいか。`files`・`observations` は並び順を見ない（検査済みで重複が無い）。
fn same_header(old: &Manifest, new: &Manifest) -> bool {
    fn files(m: &Manifest) -> Vec<(&str, &str)> {
        let mut v: Vec<(&str, &str)> = m
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.sha256.as_str()))
            .collect();
        v.sort_unstable();
        v
    }
    fn observations(m: &Manifest) -> Vec<&str> {
        let mut v: Vec<&str> = m.observations.iter().map(String::as_str).collect();
        v.sort_unstable();
        v
    }
    old.schema == new.schema
        && old.inherited_from == new.inherited_from
        && old.target_commit == new.target_commit
        && old.addendum_ref == new.addendum_ref
        && files(old) == files(new)
        && observations(old) == observations(new)
}

/// 両方にある要素の差を `out` へ足す。順は `Replaced`・`Reclassified`・`Modified`。
fn diff_entry(old: &Entry, new: &Entry, out: &mut Vec<Change>) {
    let id = &old.id;
    if old.diff_sha256 != new.diff_sha256 || old.detail_sha256 != new.detail_sha256 {
        out.push(Change::Replaced { id: id.clone() });
    }
    if old.classification != new.classification {
        out.push(Change::Reclassified { id: id.clone() });
    }
    if old.class != new.class
        || old.route != new.route
        || old.feature != new.feature
        || old.review_recorded != new.review_recorded
        || old.deviation != new.deviation
    {
        out.push(Change::Modified { id: id.clone() });
    }
}

/// 2 つの一覧の差を返す。
///
/// `old`、`new` の順に `Manifest::validate` を当て、最初の失敗を返す。
/// 出力は `HeaderChanged`（あれば先頭に 1 件）、続いて `id` の昇順。
/// 同じ `id` の中は `Replaced`・`Reclassified`・`Modified` の順。差が無ければ空。
pub fn diff(old: &Manifest, new: &Manifest) -> Result<Vec<Change>, ManifestError> {
    old.validate()?;
    new.validate()?;
    let mut out = Vec::new();
    if !same_header(old, new) {
        out.push(Change::HeaderChanged);
    }
    let old_map: BTreeMap<&str, &Entry> = old.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let new_map: BTreeMap<&str, &Entry> = new.entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let ids: BTreeSet<&str> = old_map.keys().chain(new_map.keys()).copied().collect();
    for id in ids {
        match (old_map.get(id), new_map.get(id)) {
            (Some(o), Some(n)) => diff_entry(o, n, &mut out),
            (None, Some(_)) => out.push(Change::Added { id: id.to_string() }),
            (Some(_), None) => out.push(Change::Removed { id: id.to_string() }),
            (None, None) => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freeze::{self, FreezeError};
    use crate::manifest::{Classification, DeviationKind, Entry, FileHash, ManifestRoute};

    const H0: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn entry(id: &str) -> Entry {
        Entry {
            id: id.into(),
            class: "cls-a".into(),
            route: ManifestRoute::Metal,
            feature: "feat-x".into(),
            classification: Classification::Valid,
            diff_sha256: H0.into(),
            detail_sha256: H1.into(),
            review_recorded: false,
            deviation: None,
        }
    }

    fn sample() -> Manifest {
        Manifest {
            schema: "sch-1".into(),
            inherited_from: None,
            target_commit: "a".repeat(40),
            files: vec![
                FileHash {
                    path: "b/y.txt".into(),
                    sha256: H1.into(),
                },
                FileHash {
                    path: "a/x.txt".into(),
                    sha256: H0.into(),
                },
            ],
            addendum_ref: None,
            observations: vec!["obs-2".into(), "obs-1".into()],
            entries: vec![entry("m-02"), entry("m-01")],
        }
    }

    fn rec() -> freeze::FreezeRecord {
        freeze::freeze(&sample(), 0, H1, "2000-01-01").unwrap()
    }

    fn id(s: &str) -> String {
        s.to_string()
    }

    /// 改変した一覧が `verify` で拒否され、`diff` が期待どおりになることを確かめる。
    fn check(changed: &Manifest, expected: Vec<Change>) {
        assert_eq!(
            freeze::verify(changed, &rec()),
            Err(FreezeError::DigestMismatch)
        );
        assert_eq!(diff(&sample(), changed), Ok(expected));
    }

    fn entry_mut(m: &mut Manifest, id: &str) -> usize {
        m.entries.iter().position(|e| e.id == id).unwrap()
    }

    #[test]
    fn unchanged_and_reordered_are_empty() {
        assert_eq!(freeze::verify(&sample(), &rec()), Ok(()));
        assert_eq!(diff(&sample(), &sample()), Ok(vec![]));
        let mut r = sample();
        r.entries.reverse();
        r.files.reverse();
        r.observations.reverse();
        assert_eq!(freeze::verify(&r, &rec()), Ok(()));
        assert_eq!(diff(&sample(), &r), Ok(vec![]));
    }

    #[test]
    fn added_and_removed() {
        let mut m = sample();
        m.entries.push(entry("m-03"));
        check(&m, vec![Change::Added { id: id("m-03") }]);
        let mut m = sample();
        m.entries.retain(|e| e.id != "m-01");
        check(&m, vec![Change::Removed { id: id("m-01") }]);
    }

    #[test]
    fn same_count_swap() {
        let mut m = sample();
        m.entries.retain(|e| e.id != "m-01");
        m.entries.push(entry("m-03"));
        check(
            &m,
            vec![
                Change::Removed { id: id("m-01") },
                Change::Added { id: id("m-03") },
            ],
        );
    }

    #[test]
    fn replaced() {
        let mut m = sample();
        let i = entry_mut(&mut m, "m-01");
        m.entries[i].diff_sha256 = H2.into();
        check(&m, vec![Change::Replaced { id: id("m-01") }]);
        let mut m = sample();
        let i = entry_mut(&mut m, "m-02");
        m.entries[i].detail_sha256 = H2.into();
        check(&m, vec![Change::Replaced { id: id("m-02") }]);
    }

    #[test]
    fn reclassified() {
        for to in [Classification::Unknown, Classification::Harmless] {
            let mut m = sample();
            let i = entry_mut(&mut m, "m-01");
            m.entries[i].classification = to;
            check(&m, vec![Change::Reclassified { id: id("m-01") }]);
        }
    }

    #[test]
    fn modified_each_field() {
        let edits: [fn(&mut Entry); 5] = [
            |e| e.class = "cls-b".into(),
            |e| e.route = ManifestRoute::Cuda,
            |e| e.feature = "feat-y".into(),
            |e| e.review_recorded = true,
            |e| e.deviation = Some(DeviationKind::RebuiltAfterFreeze),
        ];
        for edit in edits {
            let mut m = sample();
            let i = entry_mut(&mut m, "m-01");
            edit(&mut m.entries[i]);
            check(&m, vec![Change::Modified { id: id("m-01") }]);
        }
    }

    #[test]
    fn header_fields() {
        let edits: [fn(&mut Manifest); 9] = [
            |m| m.schema = "sch-2".into(),
            |m| m.inherited_from = Some("sch-0".into()),
            |m| m.target_commit = "b".repeat(40),
            |m| m.files[0].sha256 = H2.into(),
            |m| {
                m.files.push(FileHash {
                    path: "c/z.txt".into(),
                    sha256: H0.into(),
                })
            },
            |m| {
                m.files.pop();
            },
            |m| m.addendum_ref = Some("add-1".into()),
            |m| m.observations[0] = "obs-9".into(),
            |m| m.observations.push("obs-3".into()),
        ];
        for edit in edits {
            let mut m = sample();
            edit(&mut m);
            check(&m, vec![Change::HeaderChanged]);
        }
        let mut m = sample();
        m.observations.pop();
        check(&m, vec![Change::HeaderChanged]);
    }

    #[test]
    fn combined_order() {
        let mut m = sample();
        m.schema = "sch-2".into();
        m.entries.push(entry("m-03"));
        m.entries.retain(|e| e.id != "m-02");
        let i = entry_mut(&mut m, "m-01");
        m.entries[i].detail_sha256 = H2.into();
        m.entries[i].classification = Classification::Unknown;
        m.entries[i].review_recorded = true;
        check(
            &m,
            vec![
                Change::HeaderChanged,
                Change::Replaced { id: id("m-01") },
                Change::Reclassified { id: id("m-01") },
                Change::Modified { id: id("m-01") },
                Change::Removed { id: id("m-02") },
                Change::Added { id: id("m-03") },
            ],
        );
    }

    #[test]
    fn errors_old_first() {
        let mut bad_old = sample();
        bad_old.target_commit = "a".repeat(39);
        assert_eq!(
            diff(&bad_old, &sample()),
            Err(ManifestError::InvalidValue("target_commit"))
        );
        let mut bad_new = sample();
        bad_new.entries.push(entry("m-01"));
        assert_eq!(
            diff(&sample(), &bad_new),
            Err(ManifestError::DuplicateEntryId)
        );
        assert_eq!(
            diff(&bad_old, &bad_new),
            Err(ManifestError::InvalidValue("target_commit"))
        );
    }

    #[test]
    fn kind_and_id() {
        let cases = [
            (Change::HeaderChanged, "header-changed", None),
            (Change::Added { id: id("a") }, "added", Some("a")),
            (Change::Removed { id: id("b") }, "removed", Some("b")),
            (Change::Replaced { id: id("c") }, "replaced", Some("c")),
            (
                Change::Reclassified { id: id("d") },
                "reclassified",
                Some("d"),
            ),
            (Change::Modified { id: id("e") }, "modified", Some("e")),
        ];
        for (c, k, i) in cases {
            assert_eq!(c.kind_str(), k);
            assert_eq!(c.id(), i);
        }
    }
}
