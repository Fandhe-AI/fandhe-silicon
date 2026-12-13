//! 順序の記録を一覧と凍結の記録に照らして、違反の列を返す検査。
//!
//! ファイル・環境変数・時計を使わない。日付は形の整った文字列の比べだけで扱う。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1087（ポインタのみ）。

use crate::freeze::{FreezeRecord, manifest_digest};
use crate::manifest::Manifest;
use crate::order_record::{OrderError, OrderRecord, Stage, StageRecord};

/// 順序の検査の違反 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderFinding {
    /// 記録に無い段。
    StageMissing {
        /// 無い段。
        stage: Stage,
    },
    /// 直前に記録のある段より `on` が小さい段。
    DateReversed {
        /// 逆転した段。
        stage: Stage,
    },
    /// `after_sha256` が連鎖と合わない段。
    ChainBroken {
        /// 切れた段。
        stage: Stage,
    },
    /// `harness-freeze` の `sha256` が凍結の記録と違う。
    HarnessDigestMismatch,
    /// 一覧の数え直しか `manifest-freeze` の `sha256` が凍結の記録と違う。
    ManifestDigestMismatch,
    /// `manifest-freeze` の `on` が凍結の記録の `frozen_on` と違う。
    FreezeDateMismatch,
    /// `deviation` の印のある一覧の要素。
    RebuiltAfterFreeze {
        /// 要素の `id`。
        id: String,
    },
}

impl OrderFinding {
    /// 違反の種類の識別子。
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::StageMissing { .. } => "stage-missing",
            Self::DateReversed { .. } => "date-reversed",
            Self::ChainBroken { .. } => "chain-broken",
            Self::HarnessDigestMismatch => "harness-digest-mismatch",
            Self::ManifestDigestMismatch => "manifest-digest-mismatch",
            Self::FreezeDateMismatch => "freeze-date-mismatch",
            Self::RebuiltAfterFreeze { .. } => "rebuilt-after-freeze",
        }
    }

    /// 違反が指す段。無ければ `None`。
    pub fn stage(&self) -> Option<Stage> {
        match self {
            Self::StageMissing { stage }
            | Self::DateReversed { stage }
            | Self::ChainBroken { stage } => Some(*stage),
            _ => None,
        }
    }

    /// 違反が指す一覧の `id`。無ければ `None`。
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::RebuiltAfterFreeze { id } => Some(id),
            _ => None,
        }
    }
}

/// 順序の記録を一覧と凍結の記録に照らす。違反が無ければ空を返す。
///
/// 一覧・凍結の記録・順序の記録の形が誤りなら `Err`。違反は種類の順に並べ、
/// 種類の中は段の順（`RebuiltAfterFreeze` は `id` の昇順）。
pub fn check_order(
    record: &OrderRecord,
    m: &Manifest,
    freeze: &FreezeRecord,
) -> Result<Vec<OrderFinding>, OrderError> {
    m.validate().map_err(OrderError::Manifest)?;
    freeze.render_json().map_err(OrderError::Freeze)?;
    record.validate()?;
    let digest = manifest_digest(m).map_err(OrderError::Manifest)?;

    let slots: Vec<(Stage, Option<&StageRecord>)> = Stage::ALL
        .iter()
        .map(|&s| (s, record.stages.iter().find(|r| r.stage == s)))
        .collect();
    let stage_rec = |s: Stage| record.stages.iter().find(|r| r.stage == s);

    let mut out = Vec::new();

    for (s, r) in &slots {
        if r.is_none() {
            out.push(OrderFinding::StageMissing { stage: *s });
        }
    }

    let mut prev_on: Option<&str> = None;
    for (s, r) in &slots {
        let Some(r) = r else { continue };
        if prev_on.is_some_and(|p| r.on.as_str() < p) {
            out.push(OrderFinding::DateReversed { stage: *s });
        }
        prev_on = Some(r.on.as_str());
    }

    for (i, (s, r)) in slots.iter().enumerate() {
        let Some(r) = r else { continue };
        let broken = if i == 0 {
            r.after_sha256.is_some()
        } else {
            match slots.get(i - 1).and_then(|(_, p)| *p) {
                Some(p) => r.after_sha256.as_deref() != Some(p.sha256.as_str()),
                None => false,
            }
        };
        if broken {
            out.push(OrderFinding::ChainBroken { stage: *s });
        }
    }

    if stage_rec(Stage::HarnessFreeze).is_some_and(|r| r.sha256 != freeze.harness_sha256) {
        out.push(OrderFinding::HarnessDigestMismatch);
    }

    let mf = stage_rec(Stage::ManifestFreeze);
    if digest != freeze.manifest_sha256 || mf.is_some_and(|r| r.sha256 != freeze.manifest_sha256) {
        out.push(OrderFinding::ManifestDigestMismatch);
    }

    if mf.is_some_and(|r| r.on != freeze.frozen_on) {
        out.push(OrderFinding::FreezeDateMismatch);
    }

    let mut ids: Vec<&str> = m
        .entries
        .iter()
        .filter(|e| e.deviation.is_some())
        .map(|e| e.id.as_str())
        .collect();
    ids.sort_unstable();
    out.extend(
        ids.into_iter()
            .map(|id| OrderFinding::RebuiltAfterFreeze { id: id.to_owned() }),
    );

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freeze::{FreezeError, freeze};
    use crate::manifest::{
        Classification, DeviationKind, Entry, FileHash, ManifestError, ManifestRoute,
    };

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn entry(id: &str, deviation: Option<DeviationKind>) -> Entry {
        Entry {
            id: id.into(),
            class: "cls-a".into(),
            route: ManifestRoute::Metal,
            feature: "feat-x".into(),
            classification: Classification::Valid,
            diff_sha256: h('0'),
            detail_sha256: h('1'),
            review_recorded: false,
            deviation,
        }
    }

    fn manifest(devs: [Option<DeviationKind>; 3]) -> Manifest {
        Manifest {
            schema: "sch-1".into(),
            inherited_from: None,
            target_commit: "a".repeat(40),
            files: vec![FileHash {
                path: "a/x.txt".into(),
                sha256: h('0'),
            }],
            addendum_ref: None,
            observations: vec![],
            entries: vec![
                entry("m-03", devs[2]),
                entry("m-01", devs[0]),
                entry("m-02", devs[1]),
            ],
        }
    }

    fn clean() -> Manifest {
        manifest([None, None, None])
    }

    fn rec(stage: Stage, on: &str, sha: &str, after: Option<&str>) -> StageRecord {
        StageRecord {
            stage,
            on: on.into(),
            sha256: sha.into(),
            after_sha256: after.map(str::to_owned),
        }
    }

    /// 凍結の記録と、それに合う 6 段の記録を作る。
    fn good(m: &Manifest) -> (OrderRecord, FreezeRecord) {
        let fr = freeze(m, 7, &h('9'), "2000-01-03").unwrap();
        let shas = [
            h('1'),
            h('9'),
            h('3'),
            h('4'),
            fr.manifest_sha256.clone(),
            h('6'),
        ];
        let ons = [
            "2000-01-01",
            "2000-01-02",
            "2000-01-02",
            "2000-01-03",
            "2000-01-03",
            "2000-01-04",
        ];
        let stages = Stage::ALL
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let after = if i == 0 {
                    None
                } else {
                    Some(shas[i - 1].as_str())
                };
                rec(s, ons[i], &shas[i], after)
            })
            .collect();
        (
            OrderRecord {
                schema: "ord-1".into(),
                stages,
            },
            fr,
        )
    }

    fn run(r: &OrderRecord, m: &Manifest, f: &FreezeRecord) -> Vec<OrderFinding> {
        check_order(r, m, f).unwrap()
    }

    fn kinds(v: &[OrderFinding]) -> Vec<&'static str> {
        v.iter().map(OrderFinding::kind_str).collect()
    }

    fn get(r: &mut OrderRecord, s: Stage) -> &mut StageRecord {
        r.stages.iter_mut().find(|x| x.stage == s).unwrap()
    }

    #[test]
    fn aligned_record_has_no_findings() {
        // MAINT-3
        let m = clean();
        let (r, f) = good(&m);
        assert!(run(&r, &m, &f).is_empty());
    }

    #[test]
    fn missing_stages_are_listed_in_stage_order() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::Review);
        assert_eq!(
            run(&r, &m, &f),
            vec![OrderFinding::StageMissing {
                stage: Stage::Review
            }]
        );
        r.stages
            .retain(|s| !matches!(s.stage, Stage::TargetCopy | Stage::RunStart));
        let v = run(&r, &m, &f);
        let missing: Vec<_> = v.iter().filter_map(OrderFinding::stage).collect();
        assert_eq!(
            missing,
            vec![Stage::TargetCopy, Stage::Review, Stage::RunStart]
        );
        r.stages.clear();
        let v = run(&r, &m, &f);
        assert_eq!(v.len(), 6);
        assert!(v.iter().all(|x| x.kind_str() == "stage-missing"));
    }

    #[test]
    fn date_reversal_cases() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        get(&mut r, Stage::Review).on = "2000-01-01".into();
        let v = run(&r, &m, &f);
        assert_eq!(
            v,
            vec![OrderFinding::DateReversed {
                stage: Stage::Review
            }]
        );
        // 同じ日は逆転でない。
        let (mut r, f) = good(&m);
        get(&mut r, Stage::HarnessFreeze).on = "2000-01-01".into();
        assert!(run(&r, &m, &f).is_empty());
        // 隣り合う 2 段の入れ替え。
        let (mut r, f) = good(&m);
        get(&mut r, Stage::RunStart).on = "2000-01-03".into();
        get(&mut r, Stage::ManifestFreeze).on = "2000-01-04".into();
        let v = run(&r, &m, &f);
        assert!(v.contains(&OrderFinding::DateReversed {
            stage: Stage::RunStart
        }));
        // 1 つだけ遅い段は、その次の段が逆転になる。
        let (mut r, f) = good(&m);
        get(&mut r, Stage::MutantCreation).on = "2000-01-09".into();
        let v = run(&r, &m, &f);
        assert_eq!(
            v,
            vec![OrderFinding::DateReversed {
                stage: Stage::Review
            }]
        );
    }

    #[test]
    fn date_compares_with_nearest_recorded_stage() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::MutantCreation);
        get(&mut r, Stage::Review).on = "2000-01-01".into();
        let v = run(&r, &m, &f);
        assert!(v.contains(&OrderFinding::DateReversed {
            stage: Stage::Review
        }));
        assert!(v.contains(&OrderFinding::StageMissing {
            stage: Stage::MutantCreation
        }));
    }

    #[test]
    fn same_day_swap_breaks_chain() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        let a = r
            .stages
            .iter()
            .position(|s| s.stage == Stage::HarnessFreeze)
            .unwrap();
        let b = r
            .stages
            .iter()
            .position(|s| s.stage == Stage::MutantCreation)
            .unwrap();
        let (sa, sb) = (r.stages[a].sha256.clone(), r.stages[b].sha256.clone());
        r.stages[a].sha256 = sb;
        r.stages[b].sha256 = sa;
        let v = run(&r, &m, &f);
        assert!(v.iter().any(|x| x.kind_str() == "chain-broken"));
    }

    #[test]
    fn chain_cases() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        get(&mut r, Stage::Review).after_sha256 = Some(format!("{}0", &h('3')[..63]));
        assert_eq!(
            run(&r, &m, &f),
            vec![OrderFinding::ChainBroken {
                stage: Stage::Review
            }]
        );
        let (mut r, f) = good(&m);
        get(&mut r, Stage::Review).after_sha256 = None;
        assert_eq!(
            run(&r, &m, &f),
            vec![OrderFinding::ChainBroken {
                stage: Stage::Review
            }]
        );
        let (mut r, f) = good(&m);
        get(&mut r, Stage::TargetCopy).after_sha256 = Some(h('5'));
        assert_eq!(
            run(&r, &m, &f),
            vec![OrderFinding::ChainBroken {
                stage: Stage::TargetCopy
            }]
        );
        // 直前の段が無ければ見ない。
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::Review);
        get(&mut r, Stage::ManifestFreeze).after_sha256 = Some(h('5'));
        assert_eq!(kinds(&run(&r, &m, &f)), vec!["stage-missing"]);
    }

    #[test]
    fn harness_digest_cases() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        get(&mut r, Stage::HarnessFreeze).sha256 = h('8');
        let v = run(&r, &m, &f);
        assert!(v.contains(&OrderFinding::HarnessDigestMismatch));
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::HarnessFreeze);
        assert!(!run(&r, &m, &f).contains(&OrderFinding::HarnessDigestMismatch));
    }

    #[test]
    fn manifest_digest_cases() {
        // MAINT-3
        let m = clean();
        let (r, f) = good(&m);
        let mut changed = clean();
        changed.entries[0].feature = "feat-y".into();
        assert_eq!(
            run(&r, &changed, &f),
            vec![OrderFinding::ManifestDigestMismatch]
        );
        let (mut r, f) = good(&m);
        get(&mut r, Stage::ManifestFreeze).sha256 = h('8');
        let v = run(&r, &m, &f);
        assert_eq!(
            v.iter()
                .filter(|x| x.kind_str() == "manifest-digest-mismatch")
                .count(),
            1
        );
        // 両方に当たっても 1 件。
        let (mut r, f) = good(&m);
        get(&mut r, Stage::ManifestFreeze).sha256 = h('8');
        let v = run(&r, &changed, &f);
        assert_eq!(
            v.iter()
                .filter(|x| x.kind_str() == "manifest-digest-mismatch")
                .count(),
            1
        );
        // 段が無くても数え直しの比べは行う。
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::ManifestFreeze);
        assert!(run(&r, &changed, &f).contains(&OrderFinding::ManifestDigestMismatch));
    }

    #[test]
    fn freeze_date_cases() {
        // MAINT-3
        let m = clean();
        let (mut r, f) = good(&m);
        get(&mut r, Stage::ManifestFreeze).on = "2000-01-04".into();
        assert_eq!(run(&r, &m, &f), vec![OrderFinding::FreezeDateMismatch]);
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::ManifestFreeze);
        assert!(!run(&r, &m, &f).contains(&OrderFinding::FreezeDateMismatch));
    }

    #[test]
    fn rebuilt_marks_sorted_by_id() {
        // MAINT-3
        let d = Some(DeviationKind::RebuiltAfterFreeze);
        let m = manifest([d, None, d]);
        let (r, f) = good(&m);
        let v = run(&r, &m, &f);
        assert_eq!(
            v,
            vec![
                OrderFinding::RebuiltAfterFreeze { id: "m-01".into() },
                OrderFinding::RebuiltAfterFreeze { id: "m-03".into() },
            ]
        );
        assert_eq!(v[0].id(), Some("m-01"));
        assert_eq!(v[0].stage(), None);
        assert_eq!(OrderFinding::FreezeDateMismatch.id(), None);
    }

    #[test]
    fn findings_follow_kind_order() {
        // MAINT-3
        let d = Some(DeviationKind::RebuiltAfterFreeze);
        let m = manifest([None, d, None]);
        let (mut r, f) = good(&m);
        r.stages.retain(|s| s.stage != Stage::RunStart);
        get(&mut r, Stage::Review).on = "2000-01-01".into();
        get(&mut r, Stage::MutantCreation).after_sha256 = None;
        get(&mut r, Stage::HarnessFreeze).sha256 = h('8');
        get(&mut r, Stage::ManifestFreeze).on = "2000-01-09".into();
        let mut other = manifest([None, d, None]);
        other.entries[0].feature = "feat-y".into();
        assert_eq!(
            kinds(&run(&r, &other, &f)),
            vec![
                "stage-missing",
                "date-reversed",
                "chain-broken",
                "harness-digest-mismatch",
                "manifest-digest-mismatch",
                "freeze-date-mismatch",
                "rebuilt-after-freeze",
            ]
        );
    }

    #[test]
    fn input_errors_are_err() {
        // MAINT-3
        let m = clean();
        let (r, f) = good(&m);
        let mut bad_m = clean();
        bad_m.schema = "bad schema".into();
        assert!(matches!(
            check_order(&r, &bad_m, &f),
            Err(OrderError::Manifest(ManifestError::InvalidValue("schema")))
        ));
        let mut bad_r = r.clone();
        bad_r.schema = String::new();
        assert_eq!(
            check_order(&bad_r, &m, &f),
            Err(OrderError::InvalidValue("schema"))
        );
        let mut bad_f = f.clone();
        bad_f.frozen_on = "2000-13-01".into();
        assert!(matches!(
            check_order(&r, &m, &bad_f),
            Err(OrderError::Freeze(FreezeError::InvalidValue("frozen_on")))
        ));
    }

    #[test]
    fn wrapped_errors_display_without_values() {
        // MAINT-3
        let e = OrderError::Manifest(ManifestError::InvalidValue("schema"));
        assert_eq!(e.to_string(), "manifest: invalid value: schema");
        let e = OrderError::Freeze(FreezeError::InvalidValue("frozen_on"));
        assert_eq!(e.to_string(), "freeze: invalid value: frozen_on");
    }

    #[test]
    fn kind_strings() {
        // MAINT-3
        let s = Stage::Review;
        let all = [
            (OrderFinding::StageMissing { stage: s }, "stage-missing"),
            (OrderFinding::DateReversed { stage: s }, "date-reversed"),
            (OrderFinding::ChainBroken { stage: s }, "chain-broken"),
            (
                OrderFinding::HarnessDigestMismatch,
                "harness-digest-mismatch",
            ),
            (
                OrderFinding::ManifestDigestMismatch,
                "manifest-digest-mismatch",
            ),
            (OrderFinding::FreezeDateMismatch, "freeze-date-mismatch"),
            (
                OrderFinding::RebuiltAfterFreeze { id: "m-01".into() },
                "rebuilt-after-freeze",
            ),
        ];
        for (f, k) in all {
            assert_eq!(f.kind_str(), k);
        }
        assert_eq!(OrderFinding::ChainBroken { stage: s }.stage(), Some(s));
    }
}
