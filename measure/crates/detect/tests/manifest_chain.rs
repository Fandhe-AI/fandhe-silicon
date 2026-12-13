//! 合成の記入例の一覧と凍結の記録を、公開のパスだけで通す試験（TASK-1085）。

use measure_detect::freeze::{self, FreezeError};
use measure_detect::manifest::{self, Classification, DeviationKind, Manifest, ManifestRoute};
use measure_detect::manifest_check::{self, ExpectedCount, Violation};
use measure_detect::manifest_diff::{self, Change};

const MANIFEST: &str = include_str!("../../../../docs/detection-manifest.example.json");
const FREEZE: &str = include_str!("../../../../docs/detection-freeze.example.json");

fn harness() -> String {
    "9".repeat(64)
}

fn sample() -> Manifest {
    manifest::parse(MANIFEST.as_bytes()).expect("example manifest parses")
}

fn expected() -> Vec<ExpectedCount> {
    use Classification::*;
    use ManifestRoute::*;
    [
        (Metal, Valid),
        (Vulkan, Unknown),
        (Cuda, Equivalent),
        (Interop, Harmless),
        (Metal, Harmless),
        (Cuda, Valid),
    ]
    .into_iter()
    .map(|(route, classification)| ExpectedCount {
        route,
        classification,
        count: 1,
    })
    .collect()
}

#[test]
fn freeze_matches_example_record() {
    let m = sample();
    let rec = freeze::freeze(&m, 0, &harness(), "2000-01-01").unwrap();
    let json = rec.render_json().unwrap();
    assert_eq!(format!("{json}\n"), FREEZE);
    assert_eq!(freeze::parse(FREEZE.as_bytes()).unwrap(), rec);
}

#[test]
fn verify_passes_for_example_pair() {
    let rec = freeze::parse(FREEZE.as_bytes()).unwrap();
    assert_eq!(freeze::verify(&sample(), &rec), Ok(()));
}

#[test]
fn check_passes_with_synthetic_expectation() {
    let v = manifest_check::check(&sample(), &expected(), Some(6)).unwrap();
    assert!(v.is_empty());
}

#[test]
fn each_alteration_breaks_verify_and_is_diffed() {
    let rec = freeze::parse(FREEZE.as_bytes()).unwrap();
    let base = sample();
    type Edit = fn(&mut Manifest);
    let cases: [(&str, Edit, Change); 5] = [
        (
            "added",
            |m| {
                let mut e = m.entries[0].clone();
                e.id = "m-07".into();
                m.entries.push(e);
            },
            Change::Added { id: "m-07".into() },
        ),
        (
            "removed",
            |m| {
                m.entries.remove(1);
            },
            Change::Removed { id: "m-02".into() },
        ),
        (
            "replaced",
            |m| m.entries[0].diff_sha256 = "f".repeat(64),
            Change::Replaced { id: "m-01".into() },
        ),
        (
            "reclassified",
            |m| m.entries[0].classification = Classification::Unknown,
            Change::Reclassified { id: "m-01".into() },
        ),
        (
            "modified",
            |m| m.entries[0].feature = "feat-w".into(),
            Change::Modified { id: "m-01".into() },
        ),
    ];
    for (name, edit, change) in cases {
        let mut m = base.clone();
        edit(&mut m);
        assert_eq!(
            freeze::verify(&m, &rec),
            Err(FreezeError::DigestMismatch),
            "{name}"
        );
        assert_eq!(
            manifest_diff::diff(&base, &m).unwrap(),
            vec![change],
            "{name}"
        );
    }
}

#[test]
fn rebuilt_mark_breaks_verify_until_refrozen() {
    let rec = freeze::parse(FREEZE.as_bytes()).unwrap();
    let mut m = sample();
    m.entries[0].deviation = Some(DeviationKind::RebuiltAfterFreeze);
    assert_eq!(freeze::verify(&m, &rec), Err(FreezeError::DigestMismatch));
    let refrozen = freeze::freeze(&m, 0, &harness(), "2000-01-01").unwrap();
    assert_eq!(freeze::verify(&m, &refrozen), Ok(()));
}

#[test]
fn shifted_expectation_yields_count_mismatch() {
    let mut exp = expected();
    exp[0].count = 2;
    let v = manifest_check::check(&sample(), &exp, None).unwrap();
    assert_eq!(
        v,
        vec![Violation::CountMismatch {
            route: ManifestRoute::Metal,
            classification: Classification::Valid,
            expected: 2,
            actual: 1,
        }]
    );
}
