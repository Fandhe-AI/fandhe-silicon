//! 表を返す能力の問合せの型（TASK-2496。ポインタ）。
//!
//! 鍵の単位の値 1 つと、要素（[`CapabilityElement`]）ごとの値の列を持つ [`CapabilityEntries`] を、
//! feature の条件なしで公開する。値は純粋なデータで、背後実装の型を含まない。
//! 組み立ての口 [`CapabilityEntries::new`] は共通の規則に外れる入力を `Err` で拒む。
//! 一覧に無い要素は [`UNLISTED_FEATURE_QUERY`] を返す。

use std::collections::HashSet;

use crate::capability::{CapabilityLevel, CapabilityQuery};
use crate::capability_table::UNLISTED_FEATURE_QUERY;
use crate::compute_extension::MemoryScope;
use crate::error::ContractError;

/// 1 つの [`CapabilityEntries`] が持てる要素の数の上限。
pub const MAX_CAPABILITY_ENTRIES: usize = 1024;

/// 数値の型。`non_exhaustive` なので、外の crate の `match` は `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::capability_entries::NumericType;
///
/// fn f(t: NumericType) -> u8 {
///     match t {
///         NumericType::Sint8 => 0,
///         NumericType::Uint8 => 0,
///         NumericType::Sint16 => 0,
///         NumericType::Uint16 => 0,
///         NumericType::Sint32 => 0,
///         NumericType::Uint32 => 0,
///         NumericType::Sint64 => 0,
///         NumericType::Uint64 => 0,
///         NumericType::Float16 => 0,
///         NumericType::Float32 => 0,
///         NumericType::Float64 => 0,
///         NumericType::Bfloat16 => 0,
///         NumericType::Tf32 => 0,
///         NumericType::Float8E4M3 => 0,
///         NumericType::Float8E5M2 => 0,
///         NumericType::Float6E2M3 => 0,
///         NumericType::Float6E3M2 => 0,
///         NumericType::Float4E2M1 => 0,
///         NumericType::Sint4 => 0,
///         NumericType::Uint4 => 0,
///         NumericType::Sint2 => 0,
///         NumericType::Uint2 => 0,
///         NumericType::ScaleE8M0 => 0,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NumericType {
    /// 数値の型 `Sint8`。
    Sint8,
    /// 数値の型 `Uint8`。
    Uint8,
    /// 数値の型 `Sint16`。
    Sint16,
    /// 数値の型 `Uint16`。
    Uint16,
    /// 数値の型 `Sint32`。
    Sint32,
    /// 数値の型 `Uint32`。
    Uint32,
    /// 数値の型 `Sint64`。
    Sint64,
    /// 数値の型 `Uint64`。
    Uint64,
    /// 数値の型 `Float16`。
    Float16,
    /// 数値の型 `Float32`。
    Float32,
    /// 数値の型 `Float64`。
    Float64,
    /// 数値の型 `Bfloat16`。
    Bfloat16,
    /// 数値の型 `Tf32`。
    Tf32,
    /// 数値の型 `Float8E4M3`。
    Float8E4M3,
    /// 数値の型 `Float8E5M2`。
    Float8E5M2,
    /// 数値の型 `Float6E2M3`。
    Float6E2M3,
    /// 数値の型 `Float6E3M2`。
    Float6E3M2,
    /// 数値の型 `Float4E2M1`。
    Float4E2M1,
    /// 数値の型 `Sint4`。
    Sint4,
    /// 数値の型 `Uint4`。
    Uint4,
    /// 数値の型 `Sint2`。
    Sint2,
    /// 数値の型 `Uint2`。
    Uint2,
    /// 数値の型 `ScaleE8M0`。
    ScaleE8M0,
}

/// 数値の型の用途。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NumericUsage {
    /// 演算に使う。
    Arithmetic,
    /// 格納に使う。
    Storage,
    /// subgroup 演算に使う。
    SubgroupOperation,
    /// 非正規化数を保つ。
    DenormPreserve,
    /// 非正規化数を 0 に落とす。
    DenormFlushToZero,
}

/// 行列演算まわりの拡張の仕事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MatrixExtensionWork {
    /// 縮約。
    Reduction,
    /// workgroup の範囲での演算。
    WorkgroupScope,
    /// 型の変換。
    Conversion,
    /// 読み込みと書き出し。
    LoadStore,
}

/// 行列演算の組。`new` の後に欄を書き換えて絞り込む。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct MatrixOperation {
    /// 左の入力の型。
    pub a: NumericType,
    /// 右の入力の型。
    pub b: NumericType,
    /// 加算する入力の型。無ければ `None`。
    pub c: Option<NumericType>,
    /// 結果の型。
    pub result: NumericType,
    /// 大きさ（M・N・K）。指定しなければ `None`。
    pub size: Option<[u32; 3]>,
    /// 演算の範囲。指定しなければ `None`。
    pub scope: Option<MemoryScope>,
    /// 累算が飽和するか。
    pub saturating_accumulation: bool,
}

impl MatrixOperation {
    /// 3 つの型を指定して作る。残りの欄は `None`・`None`・`None`・`false`。
    #[must_use]
    pub const fn new(a: NumericType, b: NumericType, result: NumericType) -> Self {
        Self {
            a,
            b,
            c: None,
            result,
            size: None,
            scope: None,
            saturating_accumulation: false,
        }
    }
}

/// 値を引く要素。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CapabilityElement {
    /// 数値の型。`usage` が `None` なら型だけを表す。
    Numeric {
        /// 数値の型。
        numeric: NumericType,
        /// 用途。
        usage: Option<NumericUsage>,
    },
    /// 行列演算の組。
    Matrix(MatrixOperation),
    /// 行列演算まわりの拡張の仕事。
    Extension(MatrixExtensionWork),
}

/// 要素 1 つと、その能力の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapabilityEntry {
    /// 要素。
    pub element: CapabilityElement,
    /// 要素の能力の値。
    pub query: CapabilityQuery,
}

/// 鍵の単位の値と、要素ごとの値の列。
///
/// 欄は非公開で、[`CapabilityEntries::new`] と [`CapabilityEntries::capture_failed`] だけが作る。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::capability_entries::CapabilityEntries;
/// use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
///
/// let _ = CapabilityEntries { key_query: UNLISTED_FEATURE_QUERY, entries: Vec::new() };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityEntries {
    key_query: CapabilityQuery,
    entries: Vec<CapabilityEntry>,
}

impl CapabilityEntries {
    /// 鍵の単位の値と要素の列から組み立てる。
    ///
    /// # Errors
    ///
    /// 次の順に照らし、最初に外れた 1 件を `InvalidArgument` で返す。
    ///
    /// 1. 要素の数が [`MAX_CAPABILITY_ENTRIES`] を超える（ちょうどは通る）。
    /// 2. 鍵の単位の値が共通の規則に外れる（`S0` が理由か根拠を持つ・`Unsupported` に理由が無い・
    ///    `S1`〜`S6` に理由がある・`S3`〜`S6` に根拠が無い）。
    /// 3. 鍵の単位が `S0` か `Unsupported` で、要素が 1 つ以上ある。
    /// 4. 要素を渡された順に、段階が `S0`・同じ規則に外れる・同じ要素が 2 回目に出る。
    ///
    /// # Examples
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
    /// use fandhe_silicon_core::capability_entries::{
    ///     CapabilityElement, CapabilityEntries, CapabilityEntry, MatrixOperation, NumericType,
    /// };
    /// use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
    ///
    /// let s1 = CapabilityQuery { level: CapabilityLevel::S1, unsupported_reason: None, evidence: None };
    /// let mut op = MatrixOperation::new(NumericType::Float16, NumericType::Float16, NumericType::Float32);
    /// op.size = Some([16, 16, 16]);
    /// let element = CapabilityElement::Matrix(op);
    /// let entries = CapabilityEntries::new(s1, vec![CapabilityEntry { element, query: s1 }]).unwrap();
    /// assert_eq!(entries.element(element), s1);
    ///
    /// let mut other = op;
    /// other.size = None;
    /// assert_eq!(entries.element(CapabilityElement::Matrix(other)), UNLISTED_FEATURE_QUERY);
    /// ```
    ///
    /// 段階 `S0` の鍵の単位に要素を渡すと拒まれる。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
    /// use fandhe_silicon_core::capability_entries::{
    ///     CapabilityElement, CapabilityEntries, CapabilityEntry, MatrixExtensionWork,
    /// };
    /// use fandhe_silicon_core::error::ContractError;
    ///
    /// let s0 = CapabilityQuery { level: CapabilityLevel::S0, unsupported_reason: None, evidence: None };
    /// let s1 = CapabilityQuery { level: CapabilityLevel::S1, unsupported_reason: None, evidence: None };
    /// let entry = CapabilityEntry { element: CapabilityElement::Extension(MatrixExtensionWork::Reduction), query: s1 };
    /// let r = CapabilityEntries::new(s0, vec![entry]);
    /// assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    /// ```
    pub fn new(
        key_query: CapabilityQuery,
        entries: Vec<CapabilityEntry>,
    ) -> Result<Self, ContractError> {
        if entries.len() > MAX_CAPABILITY_ENTRIES {
            return Err(invalid(format!(
                "entry count: {} exceeds the limit {MAX_CAPABILITY_ENTRIES}",
                entries.len()
            )));
        }
        check_reason_and_evidence(&key_query).map_err(|m| invalid(format!("key query: {m}")))?;
        if matches!(
            key_query.level,
            CapabilityLevel::S0 | CapabilityLevel::Unsupported
        ) && !entries.is_empty()
        {
            return Err(invalid(format!(
                "key level: {:?} must not carry entries",
                key_query.level
            )));
        }
        let mut seen = HashSet::with_capacity(entries.len());
        for e in &entries {
            let element = e.element;
            if e.query.level == CapabilityLevel::S0 {
                return Err(invalid(format!("element {element:?}: S0 is not allowed")));
            }
            check_reason_and_evidence(&e.query)
                .map_err(|m| invalid(format!("element {element:?}: {m}")))?;
            if !seen.insert(element) {
                return Err(invalid(format!("element {element:?}: duplicated")));
            }
        }
        Ok(Self { key_query, entries })
    }

    /// 取得に失敗した値。鍵の単位が `S0`（理由・根拠なし）で、要素は無い。
    #[must_use]
    pub const fn capture_failed() -> Self {
        Self {
            key_query: CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
            entries: Vec::new(),
        }
    }

    /// 鍵の単位の値。個々の要素が使えることを表さない。
    #[must_use]
    pub fn key_query(&self) -> CapabilityQuery {
        self.key_query
    }

    /// 要素ごとの値。渡された順。
    #[must_use]
    pub fn entries(&self) -> &[CapabilityEntry] {
        &self.entries
    }

    /// 要素の値。一覧に無ければ [`UNLISTED_FEATURE_QUERY`]。
    #[must_use]
    pub fn element(&self, element: CapabilityElement) -> CapabilityQuery {
        self.entries
            .iter()
            .find(|e| e.element == element)
            .map_or(UNLISTED_FEATURE_QUERY, |e| e.query)
    }
}

fn invalid(msg: String) -> ContractError {
    ContractError::InvalidArgument(msg)
}

/// 値の理由と根拠を段階に照らす。`S0` の扱いは呼ぶ側が決める。
fn check_reason_and_evidence(q: &CapabilityQuery) -> Result<(), &'static str> {
    match q.level {
        CapabilityLevel::S0 => {
            if q.unsupported_reason.is_some() || q.evidence.is_some() {
                return Err("S0 must not carry a reason or evidence");
            }
        }
        CapabilityLevel::Unsupported => {
            if q.unsupported_reason.is_none() {
                return Err("Unsupported must carry a reason");
            }
        }
        CapabilityLevel::S1 | CapabilityLevel::S2 => {
            if q.unsupported_reason.is_some() {
                return Err("a supported level must not carry a reason");
            }
        }
        CapabilityLevel::S3 | CapabilityLevel::S4 | CapabilityLevel::S5 | CapabilityLevel::S6 => {
            if q.unsupported_reason.is_some() {
                return Err("a supported level must not carry a reason");
            }
            if q.evidence.is_none() {
                return Err("S3..S6 must carry evidence");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_failed_is_s0_without_entries() {
        let c = CapabilityEntries::capture_failed();
        let q = c.key_query();
        assert_eq!(q.level, CapabilityLevel::S0);
        assert!(q.unsupported_reason.is_none());
        assert!(q.evidence.is_none());
        assert!(c.entries().is_empty());
    }

    #[test]
    fn matrix_operation_new_leaves_other_fields_empty() {
        let m = MatrixOperation::new(NumericType::Sint8, NumericType::Uint8, NumericType::Sint32);
        assert_eq!(m.a, NumericType::Sint8);
        assert_eq!(m.b, NumericType::Uint8);
        assert_eq!(m.result, NumericType::Sint32);
        assert!(m.c.is_none());
        assert!(m.size.is_none());
        assert!(m.scope.is_none());
        assert!(!m.saturating_accumulation);
    }

    use crate::capability::CapabilityEvidence;
    use crate::error::UnsupportedReason;

    fn q(level: CapabilityLevel) -> CapabilityQuery {
        CapabilityQuery {
            level,
            unsupported_reason: None,
            evidence: None,
        }
    }

    fn ext(w: MatrixExtensionWork, query: CapabilityQuery) -> CapabilityEntry {
        CapabilityEntry {
            element: CapabilityElement::Extension(w),
            query,
        }
    }

    fn msg(r: Result<CapabilityEntries, ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn numeric(n: NumericType) -> CapabilityElement {
        CapabilityElement::Numeric {
            numeric: n,
            usage: None,
        }
    }

    #[test]
    fn entry_count_boundary() {
        let make = |n: usize| -> Vec<CapabilityEntry> {
            (0..n)
                .map(|i| CapabilityEntry {
                    element: CapabilityElement::Matrix({
                        let mut m = MatrixOperation::new(
                            NumericType::Sint8,
                            NumericType::Sint8,
                            NumericType::Sint32,
                        );
                        m.size = Some([u32::try_from(i).unwrap(), 1, 1]);
                        m
                    }),
                    query: q(CapabilityLevel::S1),
                })
                .collect()
        };
        let ok = CapabilityEntries::new(q(CapabilityLevel::S1), make(MAX_CAPABILITY_ENTRIES));
        assert_eq!(ok.unwrap().entries().len(), MAX_CAPABILITY_ENTRIES);
        let m = msg(CapabilityEntries::new(
            q(CapabilityLevel::S1),
            make(MAX_CAPABILITY_ENTRIES + 1),
        ));
        assert!(m.starts_with("entry count"), "{m}");
    }

    #[test]
    fn key_query_rule_violations_are_rejected() {
        let reason = Some(UnsupportedReason::NoApi);
        let ev = Some(CapabilityEvidence::RuntimeApi);
        let bad = [
            CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: reason,
                evidence: None,
            },
            CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: ev,
            },
            q(CapabilityLevel::Unsupported),
            CapabilityQuery {
                level: CapabilityLevel::S1,
                unsupported_reason: reason,
                evidence: None,
            },
            CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: reason,
                evidence: None,
            },
            q(CapabilityLevel::S3),
            q(CapabilityLevel::S4),
            q(CapabilityLevel::S5),
            q(CapabilityLevel::S6),
            CapabilityQuery {
                level: CapabilityLevel::S3,
                unsupported_reason: reason,
                evidence: ev,
            },
        ];
        for b in bad {
            let m = msg(CapabilityEntries::new(b, Vec::new()));
            assert!(m.starts_with("key query"), "{b:?}: {m}");
        }
        let good = [
            q(CapabilityLevel::S0),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: reason,
                evidence: None,
            },
            q(CapabilityLevel::S1),
            CapabilityQuery {
                level: CapabilityLevel::S3,
                unsupported_reason: None,
                evidence: ev,
            },
        ];
        for g in good {
            assert!(CapabilityEntries::new(g, Vec::new()).is_ok(), "{g:?}");
        }
    }

    #[test]
    fn s0_and_unsupported_key_reject_entries() {
        let e = vec![ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S1))];
        let m = msg(CapabilityEntries::new(q(CapabilityLevel::S0), e.clone()));
        assert!(m.starts_with("key level"), "{m}");
        let unsupported = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        };
        let m = msg(CapabilityEntries::new(unsupported, e));
        assert!(m.starts_with("key level"), "{m}");
    }

    #[test]
    fn element_rule_violations_are_rejected() {
        let s1 = q(CapabilityLevel::S1);
        let m = msg(CapabilityEntries::new(
            s1,
            vec![ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S0))],
        ));
        assert!(m.contains("S0 is not allowed"), "{m}");
        // S0 は理由・根拠ありでも、要素の枝（S0 不可）が先に当たる。
        let s0_with_reason = CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        };
        let m = msg(CapabilityEntries::new(
            s1,
            vec![ext(MatrixExtensionWork::Reduction, s0_with_reason)],
        ));
        assert!(m.contains("S0 is not allowed"), "{m}");
        for level in [
            CapabilityLevel::S3,
            CapabilityLevel::S4,
            CapabilityLevel::S5,
            CapabilityLevel::S6,
        ] {
            let m = msg(CapabilityEntries::new(
                s1,
                vec![ext(MatrixExtensionWork::Reduction, q(level))],
            ));
            assert!(m.contains("must carry evidence"), "{level:?}: {m}");
        }
        let m = msg(CapabilityEntries::new(
            s1,
            vec![ext(
                MatrixExtensionWork::Reduction,
                q(CapabilityLevel::Unsupported),
            )],
        ));
        assert!(m.contains("must carry a reason"), "{m}");
        let with_reason = CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        };
        let m = msg(CapabilityEntries::new(
            s1,
            vec![ext(MatrixExtensionWork::Reduction, with_reason)],
        ));
        assert!(m.contains("must not carry a reason"), "{m}");
    }

    #[test]
    fn duplicate_elements_are_rejected() {
        let s1 = q(CapabilityLevel::S1);
        let dup = vec![
            ext(MatrixExtensionWork::Reduction, s1),
            ext(MatrixExtensionWork::LoadStore, s1),
            ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S2)),
        ];
        let m = msg(CapabilityEntries::new(s1, dup));
        assert!(m.contains("duplicated"), "{m}");
    }

    #[test]
    fn checks_run_in_documented_order() {
        let s0 = q(CapabilityLevel::S0);
        let bad_key = q(CapabilityLevel::S3);
        let over: Vec<CapabilityEntry> = (0..=MAX_CAPABILITY_ENTRIES)
            .map(|_| ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S1)))
            .collect();
        // 1 件数 が 2 鍵の規則・4 重複より先。
        assert!(msg(CapabilityEntries::new(bad_key, over.clone())).starts_with("entry count"));
        // 2 鍵の規則 が 3 より先。
        let e = vec![ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S1))];
        let bad_s0 = CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        };
        assert!(msg(CapabilityEntries::new(bad_s0, e.clone())).starts_with("key query"));
        // 3 鍵の単位への要素 が 4 要素の検査より先。
        let bad_elem = vec![ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S0))];
        assert!(msg(CapabilityEntries::new(s0, bad_elem)).starts_with("key level"));
        // 4 渡された順に最初の 1 件: 規則違反が重複より先に並ぶ。
        let seq = vec![
            ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S1)),
            ext(MatrixExtensionWork::Conversion, q(CapabilityLevel::S3)),
            ext(MatrixExtensionWork::Reduction, q(CapabilityLevel::S1)),
        ];
        let m = msg(CapabilityEntries::new(q(CapabilityLevel::S1), seq));
        assert!(m.contains("must carry evidence"), "{m}");
    }

    #[test]
    fn element_lookup_defaults_and_order() {
        let s1 = q(CapabilityLevel::S1);
        let s2 = q(CapabilityLevel::S2);
        let entries = CapabilityEntries::new(
            s1,
            vec![
                CapabilityEntry {
                    element: numeric(NumericType::Float16),
                    query: s2,
                },
                ext(MatrixExtensionWork::Conversion, s1),
            ],
        )
        .unwrap();
        assert_eq!(entries.key_query(), s1);
        assert_eq!(entries.entries().len(), 2);
        assert_eq!(entries.entries()[0].element, numeric(NumericType::Float16));
        assert_eq!(entries.element(numeric(NumericType::Float16)), s2);
        // 用途付きは別の要素。
        let with_usage = CapabilityElement::Numeric {
            numeric: NumericType::Float16,
            usage: Some(NumericUsage::Storage),
        };
        assert_eq!(entries.element(with_usage), UNLISTED_FEATURE_QUERY);
        assert_eq!(
            entries.element(CapabilityElement::Extension(MatrixExtensionWork::LoadStore)),
            UNLISTED_FEATURE_QUERY
        );
        assert_eq!(
            CapabilityEntries::capture_failed().element(numeric(NumericType::Sint8)),
            UNLISTED_FEATURE_QUERY
        );
    }
}
