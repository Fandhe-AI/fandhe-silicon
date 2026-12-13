//! 順序の逆転・混入・凍結の後の作り直しの見本を、公開のパスだけから検査に流す試験（TASK-1087）。
//!
//! 入力は合成の記入例と、試験の中で改変した記録だけ。

use measure_detect::freeze::{self, FreezeError, FreezeRecord};
use measure_detect::manifest::{self, DeviationKind, Manifest};
use measure_detect::order_check::{OrderFinding, check_order};
use measure_detect::order_record::{self, OrderRecord, Stage, StageRecord};
use measure_detect::view_check::{
    self, Role, ViewFile, ViewFinding, ViewRecord, ViewRules, check_view,
};

const MANIFEST: &str = include_str!("../../../../docs/detection-manifest.example.json");
const FREEZE: &str = include_str!("../../../../docs/detection-freeze.example.json");
const ORDER: &str = include_str!("../../../../docs/detection-order.example.json");
const VIEW: &str = include_str!("../../../../docs/detection-view.example.json");
const RULES: &str = include_str!("../../../../docs/detection-view-rules.example.json");

fn h(c: char) -> String {
    c.to_string().repeat(64)
}

fn example_manifest() -> Manifest {
    manifest::parse(MANIFEST.as_bytes()).unwrap()
}

fn example_freeze() -> FreezeRecord {
    freeze::parse(FREEZE.as_bytes()).unwrap()
}

fn example_order() -> OrderRecord {
    order_record::parse(ORDER.as_bytes()).unwrap()
}

/// 作り直しの印を全部外した一覧。
fn clean_manifest() -> Manifest {
    let mut m = example_manifest();
    for e in &mut m.entries {
        e.deviation = None;
    }
    m
}

fn stage_mut(rec: &mut OrderRecord, stage: Stage) -> &mut StageRecord {
    rec.stages.iter_mut().find(|s| s.stage == stage).unwrap()
}

/// 凍結の後の数え直しの値に、`manifest-freeze` の `sha256` と `run-start` の `after_sha256` を合わせる。
fn rechain(rec: &mut OrderRecord, digest: &str) {
    stage_mut(rec, Stage::ManifestFreeze).sha256 = digest.to_owned();
    stage_mut(rec, Stage::RunStart).after_sha256 = Some(digest.to_owned());
}

fn rebuilt(id: &str) -> OrderFinding {
    OrderFinding::RebuiltAfterFreeze { id: id.to_owned() }
}

/// 印の無い一覧を凍結し、順序の記録を合わせた組。
fn aligned() -> (Manifest, FreezeRecord, OrderRecord) {
    let m = clean_manifest();
    let fr = freeze::freeze(&m, 0, &h('9'), "2000-01-01").unwrap();
    let mut rec = example_order();
    rechain(&mut rec, &fr.manifest_sha256);
    (m, fr, rec)
}

// MAINT-3
#[test]
fn date_reversal_and_same_day_swap() {
    let (m, fr) = (example_manifest(), example_freeze());

    let mut rec = example_order();
    stage_mut(&mut rec, Stage::HarnessFreeze).on = "1999-12-29".into();
    stage_mut(&mut rec, Stage::MutantCreation).on = "1999-12-28".into();
    assert_eq!(
        check_order(&rec, &m, &fr).unwrap(),
        vec![
            OrderFinding::DateReversed {
                stage: Stage::MutantCreation
            },
            rebuilt("m-05"),
        ]
    );

    let mut rec = example_order();
    stage_mut(&mut rec, Stage::Review).on = "1999-12-29".into();
    assert_eq!(check_order(&rec, &m, &fr).unwrap(), vec![rebuilt("m-05")]);

    for s in [Stage::MutantCreation, Stage::Review] {
        let r = stage_mut(&mut rec, s);
        let after = r.after_sha256.take().unwrap();
        r.after_sha256 = Some(std::mem::replace(&mut r.sha256, after));
    }
    assert_eq!(
        check_order(&rec, &m, &fr).unwrap(),
        vec![
            OrderFinding::ChainBroken {
                stage: Stage::MutantCreation
            },
            OrderFinding::ChainBroken {
                stage: Stage::Review
            },
            OrderFinding::ChainBroken {
                stage: Stage::ManifestFreeze
            },
            rebuilt("m-05"),
        ]
    );
}

fn view_record(role: Role, extra: &[(&str, char)]) -> ViewRecord {
    let mut rec = view_check::parse_record(VIEW.as_bytes()).unwrap();
    rec.role = role;
    for (path, c) in extra {
        rec.files.push(ViewFile {
            path: (*path).to_owned(),
            sha256: h(*c),
        });
    }
    rec
}

fn example_rules() -> ViewRules {
    view_check::parse_rules(RULES.as_bytes()).unwrap()
}

// MAINT-3
#[test]
fn maker_and_reviewer_mixing() {
    let rules = example_rules();
    let check = |rec: &ViewRecord| check_view(rec, &rules).unwrap();

    let rec = view_record(Role::Maker, &[("forbidden/x.txt", '1')]);
    assert_eq!(check(&rec), vec![ViewFinding::ForbiddenPath { index: 3 }]);

    let rec = view_record(Role::Maker, &[("example/dir/copy.txt", '5')]);
    assert_eq!(check(&rec), vec![ViewFinding::ForbiddenHash { index: 0 }]);

    let rec = view_record(
        Role::Maker,
        &[("forbidden/x.txt", '1'), ("example/dir/copy.txt", '5')],
    );
    assert_eq!(
        check(&rec),
        vec![
            ViewFinding::ForbiddenHash { index: 0 },
            ViewFinding::ForbiddenPath { index: 4 },
        ]
    );

    assert_eq!(check(&view_record(Role::Reviewer, &[])), vec![]);
    let rec = view_record(Role::Reviewer, &[("example/dir/extra.txt", '1')]);
    assert_eq!(check(&rec), vec![ViewFinding::NotAllowed { index: 0 }]);
}

// MAINT-3
#[test]
fn rebuild_after_freeze() {
    let (mut m, fr, rec) = aligned();
    assert_eq!(check_order(&rec, &m, &fr).unwrap(), vec![]);

    m.entries[0].diff_sha256 = h('0');
    assert_eq!(
        check_order(&rec, &m, &fr).unwrap(),
        vec![OrderFinding::ManifestDigestMismatch]
    );
    assert_eq!(freeze::verify(&m, &fr), Err(FreezeError::DigestMismatch));

    let id = m.entries[0].id.clone();
    m.entries[0].deviation = Some(DeviationKind::RebuiltAfterFreeze);
    assert_eq!(
        check_order(&rec, &m, &fr).unwrap(),
        vec![OrderFinding::ManifestDigestMismatch, rebuilt(&id)]
    );

    let fr2 = freeze::freeze(&m, 0, &h('9'), "2000-01-01").unwrap();
    let mut rec2 = rec.clone();
    rechain(&mut rec2, &fr2.manifest_sha256);
    assert_eq!(freeze::verify(&m, &fr2), Ok(()));
    assert_eq!(check_order(&rec2, &m, &fr2).unwrap(), vec![rebuilt(&id)]);
}

// MAINT-3
#[test]
fn aligned_sample_passes() {
    let (m, fr, rec) = aligned();
    assert_eq!(check_order(&rec, &m, &fr).unwrap(), vec![]);
    assert_eq!(freeze::verify(&m, &fr), Ok(()));
}

// MAINT-3
#[test]
fn examples_report_only_rebuilt_mark() {
    assert_eq!(
        check_order(&example_order(), &example_manifest(), &example_freeze()).unwrap(),
        vec![rebuilt("m-05")]
    );
}

// MAINT-3
#[test]
fn example_view_passes() {
    let rec = view_check::parse_record(VIEW.as_bytes()).unwrap();
    assert_eq!(check_view(&rec, &example_rules()).unwrap(), vec![]);
}
