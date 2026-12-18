//! 表を返す能力の問合せの型の組み立ての規則を、別の crate から固定する公開テスト（TASK-2496）。

use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::capability_entries::{
    CapabilityElement, CapabilityEntries, CapabilityEntry, MAX_CAPABILITY_ENTRIES,
    MatrixExtensionWork, MatrixOperation, NumericType, NumericUsage,
};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::compute_extension::MemoryScope;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
    CapabilityLevel::Unsupported,
];

fn q(
    level: CapabilityLevel,
    reason: Option<UnsupportedReason>,
    evidence: Option<CapabilityEvidence>,
) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: reason,
        evidence,
    }
}

/// 段階ごとに規則に合う値（`S3` 以上は根拠つき、`Unsupported` は理由つき）。
fn valid(level: CapabilityLevel) -> CapabilityQuery {
    match level {
        CapabilityLevel::Unsupported => q(level, Some(UnsupportedReason::NoApi), None),
        CapabilityLevel::S3 | CapabilityLevel::S4 | CapabilityLevel::S5 | CapabilityLevel::S6 => {
            q(level, None, Some(CapabilityEvidence::RuntimeApi))
        }
        _ => q(level, None, None),
    }
}

/// 段階 `level`・理由・根拠の組が規則に合うか（規則から書いた期待）。
fn is_valid(level: CapabilityLevel, reason: bool, evidence: bool) -> bool {
    match level {
        CapabilityLevel::S0 => !reason && !evidence,
        CapabilityLevel::Unsupported => reason,
        CapabilityLevel::S1 | CapabilityLevel::S2 => !reason,
        _ => !reason && evidence,
    }
}

fn all_combinations() -> Vec<(CapabilityQuery, bool)> {
    let mut v = Vec::new();
    for level in LEVELS {
        for reason in [Some(UnsupportedReason::NoApi), None] {
            for evidence in [Some(CapabilityEvidence::RuntimeApi), None] {
                v.push((
                    q(level, reason, evidence),
                    is_valid(level, reason.is_some(), evidence.is_some()),
                ));
            }
        }
    }
    v
}

fn reject_msg(r: Result<CapabilityEntries, ContractError>) -> String {
    match r {
        Err(ContractError::InvalidArgument(m)) => m,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

fn s1() -> CapabilityQuery {
    valid(CapabilityLevel::S1)
}

fn numeric(usage: Option<NumericUsage>) -> CapabilityElement {
    CapabilityElement::Numeric {
        numeric: NumericType::Float16,
        usage,
    }
}

fn matrix() -> MatrixOperation {
    MatrixOperation::new(
        NumericType::Float16,
        NumericType::Float16,
        NumericType::Float32,
    )
}

fn entry(element: CapabilityElement, query: CapabilityQuery) -> CapabilityEntry {
    CapabilityEntry { element, query }
}

/// 3 種の要素（互いに異なる）。
fn three_kinds() -> [CapabilityElement; 3] {
    [
        numeric(Some(NumericUsage::Arithmetic)),
        CapabilityElement::Matrix(matrix()),
        CapabilityElement::Extension(MatrixExtensionWork::Reduction),
    ]
}

fn matrix_with_index(i: usize) -> CapabilityElement {
    let mut op = matrix();
    op.size = Some([u32::try_from(i).unwrap(), 1, 1]);
    CapabilityElement::Matrix(op)
}

fn many(n: usize) -> Vec<CapabilityEntry> {
    (0..n).map(|i| entry(matrix_with_index(i), s1())).collect()
}

#[test]
fn key_query_rule_over_all_combinations() {
    let combos = all_combinations();
    assert_eq!(combos.len(), 32);
    let mut accepted = 0;
    for (key, ok) in combos {
        let r = CapabilityEntries::new(key, Vec::new());
        if ok {
            accepted += 1;
            let e = r.unwrap_or_else(|e| panic!("{key:?} must pass: {e:?}"));
            assert_eq!(e.key_query(), key);
        } else {
            let m = reject_msg(r);
            assert!(m.starts_with("key query"), "{key:?}: {m}");
        }
    }
    assert_eq!(accepted, 11);
}

#[test]
fn s0_and_unsupported_keys_reject_any_entry() {
    let keys = [
        valid(CapabilityLevel::S0),
        q(
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NoApi),
            None,
        ),
        q(
            CapabilityLevel::Unsupported,
            Some(UnsupportedReason::NotSupported),
            Some(CapabilityEvidence::RuntimeApi),
        ),
    ];
    for key in keys {
        for element in three_kinds() {
            let m = reject_msg(CapabilityEntries::new(key, vec![entry(element, s1())]));
            assert!(m.starts_with("key level"), "{key:?}: {m}");
        }
    }
}

#[test]
fn supported_keys_accept_empty_entries() {
    for level in [
        CapabilityLevel::S1,
        CapabilityLevel::S2,
        CapabilityLevel::S3,
        CapabilityLevel::S4,
        CapabilityLevel::S5,
        CapabilityLevel::S6,
    ] {
        let key = valid(level);
        let e = CapabilityEntries::new(key, Vec::new()).unwrap();
        assert_eq!(e.key_query(), key);
        assert!(e.entries().is_empty());
    }
}

#[test]
fn element_rule_over_all_combinations() {
    let element = numeric(None);
    let mut accepted = 0;
    for (value, ok) in all_combinations() {
        let ok = ok && value.level != CapabilityLevel::S0;
        let r = CapabilityEntries::new(s1(), vec![entry(element, value)]);
        if ok {
            accepted += 1;
            let e = r.unwrap_or_else(|e| panic!("{value:?} must pass: {e:?}"));
            assert_eq!(e.element(element), value);
        } else {
            let m = reject_msg(r);
            assert!(m.starts_with("element "), "{value:?}: {m}");
        }
    }
    assert_eq!(accepted, 10);
}

#[test]
fn duplicate_element_is_rejected_for_each_kind() {
    let s2 = valid(CapabilityLevel::S2);
    for element in three_kinds() {
        let m = reject_msg(CapabilityEntries::new(
            s1(),
            vec![entry(element, s1()), entry(element, s2)],
        ));
        assert!(m.starts_with(&format!("element {element:?}")), "{m}");
        assert!(m.contains("duplicated"), "{m}");
    }

    // 用途だけ・大きさだけ違う要素は重なりにならない。
    let a = numeric(Some(NumericUsage::Arithmetic));
    let b = numeric(Some(NumericUsage::Storage));
    let e = CapabilityEntries::new(s1(), vec![entry(a, s1()), entry(b, s1())]).unwrap();
    assert_eq!(e.entries().len(), 2);
    let e = CapabilityEntries::new(
        s1(),
        vec![
            entry(matrix_with_index(1), s1()),
            entry(matrix_with_index(2), s1()),
        ],
    )
    .unwrap();
    assert_eq!(e.entries().len(), 2);
}

#[test]
fn entry_count_limit() {
    assert_eq!(MAX_CAPABILITY_ENTRIES, 1024);
    let e = CapabilityEntries::new(s1(), many(1024)).unwrap();
    assert_eq!(e.entries().len(), 1024);
    let m = reject_msg(CapabilityEntries::new(s1(), many(1025)));
    assert!(m.starts_with("entry count"), "{m}");
}

#[test]
fn element_returns_value_or_unlisted() {
    let [n, m, x] = three_kinds();
    let (v1, v2, v3) = (
        valid(CapabilityLevel::S1),
        valid(CapabilityLevel::S2),
        valid(CapabilityLevel::S3),
    );
    let e = CapabilityEntries::new(s1(), vec![entry(n, v1), entry(m, v2), entry(x, v3)]).unwrap();
    assert_eq!(e.element(n), v1);
    assert_eq!(e.element(m), v2);
    assert_eq!(e.element(x), v3);

    // 入れていない要素と、用途だけ違う要素。
    assert_eq!(
        e.element(CapabilityElement::Extension(MatrixExtensionWork::LoadStore)),
        UNLISTED_FEATURE_QUERY
    );
    assert_eq!(
        e.element(numeric(Some(NumericUsage::Storage))),
        UNLISTED_FEATURE_QUERY
    );

    // 行列の組は欄が 1 つ違えば別の要素。
    let mut base = matrix();
    base.size = Some([16, 16, 16]);
    base.scope = Some(MemoryScope::Subgroup);
    base.c = Some(NumericType::Float32);
    let e = CapabilityEntries::new(s1(), vec![entry(CapabilityElement::Matrix(base), v2)]).unwrap();
    assert_eq!(e.element(CapabilityElement::Matrix(base)), v2);
    let variants: [fn(&mut MatrixOperation); 7] = [
        |o| o.a = NumericType::Float32,
        |o| o.b = NumericType::Float32,
        |o| o.c = None,
        |o| o.result = NumericType::Float16,
        |o| o.size = Some([8, 16, 16]),
        |o| o.scope = Some(MemoryScope::Workgroup),
        |o| o.saturating_accumulation = true,
    ];
    for change in variants {
        let mut o = base;
        change(&mut o);
        assert_ne!(o, base);
        assert_eq!(
            e.element(CapabilityElement::Matrix(o)),
            UNLISTED_FEATURE_QUERY
        );
    }

    assert_eq!(
        CapabilityEntries::capture_failed().element(n),
        UNLISTED_FEATURE_QUERY
    );
}

#[test]
fn entries_keep_order_and_first_rule_wins() {
    let [n, m, x] = three_kinds();
    let given = vec![entry(x, s1()), entry(n, s1()), entry(m, s1())];
    let e = CapabilityEntries::new(s1(), given.clone()).unwrap();
    assert_eq!(e.entries(), given.as_slice());

    let s3_no_evidence = q(CapabilityLevel::S3, None, None);
    let s0 = valid(CapabilityLevel::S0);
    let s0_reason = q(CapabilityLevel::S0, Some(UnsupportedReason::NoApi), None);

    // 件数が鍵の規則より先。
    let m1 = reject_msg(CapabilityEntries::new(s3_no_evidence, many(1025)));
    assert!(m1.starts_with("entry count"), "{m1}");
    // 件数が要素の重なりより先。
    let same = vec![entry(n, s1()); 1025];
    let m2 = reject_msg(CapabilityEntries::new(s1(), same));
    assert!(m2.starts_with("entry count"), "{m2}");
    // 鍵の値の規則が鍵の段階の規則より先。
    let m3 = reject_msg(CapabilityEntries::new(s0_reason, vec![entry(n, s1())]));
    assert!(m3.starts_with("key query"), "{m3}");
    // 鍵の段階の規則が要素の規則より先。
    let m4 = reject_msg(CapabilityEntries::new(s0, vec![entry(n, s0)]));
    assert!(m4.starts_with("key level"), "{m4}");

    // 要素の中は渡した順の最初の 1 件。
    let m5 = reject_msg(CapabilityEntries::new(
        s1(),
        vec![entry(n, s1()), entry(m, s0), entry(n, s1())],
    ));
    assert!(m5.starts_with(&format!("element {m:?}")), "{m5}");
    assert!(!m5.contains("duplicated"), "{m5}");
    let m6 = reject_msg(CapabilityEntries::new(
        s1(),
        vec![entry(n, s1()), entry(n, s1()), entry(m, s0)],
    ));
    assert!(m6.starts_with(&format!("element {n:?}")), "{m6}");
    assert!(m6.contains("duplicated"), "{m6}");
}
