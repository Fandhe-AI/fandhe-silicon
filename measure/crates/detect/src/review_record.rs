//! 審査の確認の記録の型と、JSON の読み込み・正規の形の書き出し。
//!
//! 記録は `ReviewRecord` で、`validate` が欄の形と重複を検査する。`parse` は JSON を厳格に読み、
//! `ReviewRecord::render_json` は並べ替えた 1 行の正規の形で書き出す。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1086（ポインタのみ）。

use std::collections::BTreeSet;
use std::fmt;

use measure_perf::jsonread::{self, Value};

use crate::manifest::ManifestError;

/// 確認の対象の 4 種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProhibitedKind {
    /// `out-of-allocation`。
    OutOfAllocation,
    /// `non-terminating-loop`。
    NonTerminatingLoop,
    /// `divergent-barrier`。
    DivergentBarrier,
    /// `over-limit-allocation`。
    OverLimitAllocation,
}

impl ProhibitedKind {
    /// 宣言の順の全値。
    pub const ALL: [Self; 4] = [
        Self::OutOfAllocation,
        Self::NonTerminatingLoop,
        Self::DivergentBarrier,
        Self::OverLimitAllocation,
    ];

    /// JSON のキーに使う識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OutOfAllocation => "out-of-allocation",
            Self::NonTerminatingLoop => "non-terminating-loop",
            Self::DivergentBarrier => "divergent-barrier",
            Self::OverLimitAllocation => "over-limit-allocation",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 種類ごとの確認の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Presence {
    /// `absent`。
    Absent,
    /// `present`。
    Present,
}

impl Presence {
    /// 宣言の順の全値。
    pub const ALL: [Self; 2] = [Self::Absent, Self::Present];

    /// JSON の値に使う識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Present => "present",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 注記の区別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Label {
    /// `fact`。
    Fact,
    /// `conjecture`。
    Conjecture,
}

impl Label {
    /// 宣言の順の全値。
    pub const ALL: [Self; 2] = [Self::Fact, Self::Conjecture];

    /// JSON の値に使う識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fact => "fact",
            Self::Conjecture => "conjecture",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 4 種類ごとの確認の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checks {
    /// `out-of-allocation` の結果。
    pub out_of_allocation: Presence,
    /// `non-terminating-loop` の結果。
    pub non_terminating_loop: Presence,
    /// `divergent-barrier` の結果。
    pub divergent_barrier: Presence,
    /// `over-limit-allocation` の結果。
    pub over_limit_allocation: Presence,
}

impl Checks {
    /// 種類に当たる結果。
    pub fn get(&self, kind: ProhibitedKind) -> Presence {
        match kind {
            ProhibitedKind::OutOfAllocation => self.out_of_allocation,
            ProhibitedKind::NonTerminatingLoop => self.non_terminating_loop,
            ProhibitedKind::DivergentBarrier => self.divergent_barrier,
            ProhibitedKind::OverLimitAllocation => self.over_limit_allocation,
        }
    }
}

/// 割り当ての大きさと終端のバイト数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// 割り当てのバイト数。
    pub alloc_bytes: u64,
    /// 到達する終端のバイト数。
    pub max_end_bytes: u64,
}

/// 変異体 1 件の確認の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewEntry {
    /// 変異体の ID。
    pub id: String,
    /// 4 種類の結果。
    pub checks: Checks,
    /// 打ち切りの秒数。
    pub timeout_secs: u64,
    /// 割り当ての大きさと終端。無ければ `None`。
    pub bounds: Option<Bounds>,
}

/// 注記 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// 注記の ID。
    pub id: String,
    /// 区別。
    pub label: Label,
    /// 中身の SHA-256（小文字 16 進 64 字）。
    pub detail_sha256: String,
}

/// 審査の確認の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewRecord {
    /// 書式の名前。
    pub schema: String,
    /// 変異体ごとの記録。
    pub entries: Vec<ReviewEntry>,
    /// 注記。
    pub notes: Vec<Note>,
}

/// 記録の読み込み・検査・書き出しの失敗。入力の値は含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReviewError {
    /// JSON として読めない。
    InvalidJson,
    /// object でない。
    NotObject,
    /// 必須のキーが無い。
    MissingField(&'static str),
    /// 未知のキーがある。
    UnknownField,
    /// 型が違う。
    WrongType(&'static str),
    /// 値の形が違う。
    InvalidValue(&'static str),
    /// `entries` の `id` が重複している。
    DuplicateEntryId,
    /// `notes` の `id` が重複している。
    DuplicateNoteId,
    /// 突き合わせる一覧の検査に失敗した。
    Manifest(ManifestError),
    /// 必須の注記の ID が重複している。
    DuplicateRequiredNote,
}

impl fmt::Display for ReviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("invalid json"),
            Self::NotObject => f.write_str("not an object"),
            Self::MissingField(n) => write!(f, "missing field: {n}"),
            Self::UnknownField => f.write_str("unknown field"),
            Self::WrongType(n) => write!(f, "wrong type: {n}"),
            Self::InvalidValue(n) => write!(f, "invalid value: {n}"),
            Self::DuplicateEntryId => f.write_str("duplicate entry id"),
            Self::DuplicateNoteId => f.write_str("duplicate note id"),
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::DuplicateRequiredNote => f.write_str("duplicate required note"),
        }
    }
}

impl std::error::Error for ReviewError {}

fn is_name64(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_id32(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl ReviewRecord {
    /// 欄の形と `id` の重複を検査する。最初の違反を返す。
    pub fn validate(&self) -> Result<(), ReviewError> {
        if !is_name64(&self.schema) {
            return Err(ReviewError::InvalidValue("schema"));
        }
        let mut ids = BTreeSet::new();
        for e in &self.entries {
            if !is_id32(&e.id) {
                return Err(ReviewError::InvalidValue("id"));
            }
            if !ids.insert(e.id.as_str()) {
                return Err(ReviewError::DuplicateEntryId);
            }
        }
        let mut note_ids = BTreeSet::new();
        for n in &self.notes {
            if !is_id32(&n.id) {
                return Err(ReviewError::InvalidValue("id"));
            }
            if !is_hex64(&n.detail_sha256) {
                return Err(ReviewError::InvalidValue("detail_sha256"));
            }
            if !note_ids.insert(n.id.as_str()) {
                return Err(ReviewError::DuplicateNoteId);
            }
        }
        Ok(())
    }

    /// 検査の後、`id` の昇順に並べた 1 行の正規の形で書き出す。`self` は変えない。
    pub fn render_json(&self) -> Result<String, ReviewError> {
        self.validate()?;
        let mut entries: Vec<&ReviewEntry> = self.entries.iter().collect();
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        let mut notes: Vec<&Note> = self.notes.iter().collect();
        notes.sort_by(|a, b| a.id.cmp(&b.id));

        let mut out = String::new();
        out.push_str("{\"schema\":");
        push_str(&mut out, &self.schema);
        out.push_str(",\"entries\":[");
        for (i, e) in entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            push_str(&mut out, &e.id);
            out.push_str(",\"checks\":{");
            for (j, k) in ProhibitedKind::ALL.into_iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                push_str(&mut out, k.as_str());
                out.push(':');
                push_str(&mut out, e.checks.get(k).as_str());
            }
            out.push_str("},\"timeout_secs\":");
            out.push_str(&e.timeout_secs.to_string());
            out.push_str(",\"bounds\":");
            match e.bounds {
                None => out.push_str("null"),
                Some(b) => {
                    out.push_str("{\"alloc_bytes\":");
                    out.push_str(&b.alloc_bytes.to_string());
                    out.push_str(",\"max_end_bytes\":");
                    out.push_str(&b.max_end_bytes.to_string());
                    out.push('}');
                }
            }
            out.push('}');
        }
        out.push_str("],\"notes\":[");
        for (i, n) in notes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            push_str(&mut out, &n.id);
            out.push_str(",\"label\":");
            push_str(&mut out, n.label.as_str());
            out.push_str(",\"detail_sha256\":");
            push_str(&mut out, &n.detail_sha256);
            out.push('}');
        }
        out.push_str("]}");
        Ok(out)
    }
}

fn push_str(out: &mut String, s: &str) {
    out.push('"');
    out.push_str(s);
    out.push('"');
}

fn check_keys(v: &Value, keys: &[&'static str]) -> Result<(), ReviewError> {
    let Value::Object(members) = v else {
        return Err(ReviewError::NotObject);
    };
    if members.iter().any(|(k, _)| !keys.contains(&k.as_str())) {
        return Err(ReviewError::UnknownField);
    }
    for &k in keys {
        if v.get(k).is_none() {
            return Err(ReviewError::MissingField(k));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, key: &'static str) -> Result<&'a Value, ReviewError> {
    v.get(key).ok_or(ReviewError::MissingField(key))
}

fn get_str(v: &Value, key: &'static str) -> Result<String, ReviewError> {
    field(v, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or(ReviewError::WrongType(key))
}

fn get_array<'a>(v: &'a Value, key: &'static str) -> Result<&'a [Value], ReviewError> {
    field(v, key)?.as_array().ok_or(ReviewError::WrongType(key))
}

fn get_u64(v: &Value, key: &'static str) -> Result<u64, ReviewError> {
    let n = field(v, key)?;
    if !matches!(n, Value::Num(_)) {
        return Err(ReviewError::WrongType(key));
    }
    n.as_u64().ok_or(ReviewError::InvalidValue(key))
}

fn parse_checks(v: &Value) -> Result<Checks, ReviewError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ReviewError::WrongType("checks"));
    }
    let keys = ProhibitedKind::ALL.map(ProhibitedKind::as_str);
    check_keys(v, &keys)?;
    let mut vals = [Presence::Absent; 4];
    for (slot, key) in vals.iter_mut().zip(keys) {
        let s = get_str(v, key)?;
        *slot = Presence::from_str_id(&s).ok_or(ReviewError::InvalidValue(key))?;
    }
    Ok(Checks {
        out_of_allocation: vals[0],
        non_terminating_loop: vals[1],
        divergent_barrier: vals[2],
        over_limit_allocation: vals[3],
    })
}

fn parse_bounds(v: &Value) -> Result<Option<Bounds>, ReviewError> {
    match v {
        Value::Null => Ok(None),
        Value::Object(_) => {
            check_keys(v, &["alloc_bytes", "max_end_bytes"])?;
            Ok(Some(Bounds {
                alloc_bytes: get_u64(v, "alloc_bytes")?,
                max_end_bytes: get_u64(v, "max_end_bytes")?,
            }))
        }
        _ => Err(ReviewError::WrongType("bounds")),
    }
}

fn parse_entry(v: &Value) -> Result<ReviewEntry, ReviewError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ReviewError::WrongType("entries"));
    }
    check_keys(v, &["id", "checks", "timeout_secs", "bounds"])?;
    let id = get_str(v, "id")?;
    let checks = parse_checks(field(v, "checks")?)?;
    let timeout_secs = get_u64(v, "timeout_secs")?;
    let bounds = parse_bounds(field(v, "bounds")?)?;
    Ok(ReviewEntry {
        id,
        checks,
        timeout_secs,
        bounds,
    })
}

fn parse_note(v: &Value) -> Result<Note, ReviewError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ReviewError::WrongType("notes"));
    }
    check_keys(v, &["id", "label", "detail_sha256"])?;
    let id = get_str(v, "id")?;
    let label_id = get_str(v, "label")?;
    let detail_sha256 = get_str(v, "detail_sha256")?;
    let label = Label::from_str_id(&label_id).ok_or(ReviewError::InvalidValue("label"))?;
    Ok(Note {
        id,
        label,
        detail_sha256,
    })
}

/// JSON を厳格に読み、検査を通した記録を返す。キーの順・要素の順・空白は問わない。
pub fn parse(input: &[u8]) -> Result<ReviewRecord, ReviewError> {
    let root = jsonread::parse(input).map_err(|_| ReviewError::InvalidJson)?;
    check_keys(&root, &["schema", "entries", "notes"])?;
    let schema = get_str(&root, "schema")?;
    // 親の配列の型を全部確かめてから、子の要素を解析する。
    let entries_raw = get_array(&root, "entries")?;
    let notes_raw = get_array(&root, "notes")?;
    let entries = entries_raw
        .iter()
        .map(parse_entry)
        .collect::<Result<Vec<_>, _>>()?;
    let notes = notes_raw
        .iter()
        .map(parse_note)
        .collect::<Result<Vec<_>, _>>()?;
    let record = ReviewRecord {
        schema,
        entries,
        notes,
    };
    record.validate()?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn sample() -> ReviewRecord {
        ReviewRecord {
            schema: "review-1".to_owned(),
            entries: vec![
                ReviewEntry {
                    id: "m-02".to_owned(),
                    checks: Checks {
                        out_of_allocation: Presence::Present,
                        non_terminating_loop: Presence::Absent,
                        divergent_barrier: Presence::Absent,
                        over_limit_allocation: Presence::Present,
                    },
                    timeout_secs: 300,
                    bounds: None,
                },
                ReviewEntry {
                    id: "m-01".to_owned(),
                    checks: Checks {
                        out_of_allocation: Presence::Absent,
                        non_terminating_loop: Presence::Absent,
                        divergent_barrier: Presence::Absent,
                        over_limit_allocation: Presence::Absent,
                    },
                    timeout_secs: 0,
                    bounds: Some(Bounds {
                        alloc_bytes: 4096,
                        max_end_bytes: 18446744073709551615,
                    }),
                },
            ],
            notes: vec![
                Note {
                    id: "note-b".to_owned(),
                    label: Label::Conjecture,
                    detail_sha256: h('b'),
                },
                Note {
                    id: "note-a".to_owned(),
                    label: Label::Fact,
                    detail_sha256: h('a'),
                },
            ],
        }
    }

    fn canonical() -> String {
        let a = h('a');
        let b = h('b');
        format!(
            "{{\"schema\":\"review-1\",\"entries\":[\
{{\"id\":\"m-01\",\"checks\":{{\"out-of-allocation\":\"absent\",\"non-terminating-loop\":\"absent\",\"divergent-barrier\":\"absent\",\"over-limit-allocation\":\"absent\"}},\"timeout_secs\":0,\"bounds\":{{\"alloc_bytes\":4096,\"max_end_bytes\":18446744073709551615}}}},\
{{\"id\":\"m-02\",\"checks\":{{\"out-of-allocation\":\"present\",\"non-terminating-loop\":\"absent\",\"divergent-barrier\":\"absent\",\"over-limit-allocation\":\"present\"}},\"timeout_secs\":300,\"bounds\":null}}],\
\"notes\":[{{\"id\":\"note-a\",\"label\":\"fact\",\"detail_sha256\":\"{a}\"}},{{\"id\":\"note-b\",\"label\":\"conjecture\",\"detail_sha256\":\"{b}\"}}]}}"
        )
    }

    fn p(s: &str) -> Result<ReviewRecord, ReviewError> {
        parse(s.as_bytes())
    }

    const CHK: &str = "{\"out-of-allocation\":\"absent\",\"non-terminating-loop\":\"absent\",\"divergent-barrier\":\"absent\",\"over-limit-allocation\":\"absent\"}";

    fn entry_json(id: &str, timeout: &str, bounds: &str) -> String {
        format!(
            "{{\"id\":\"{id}\",\"checks\":{CHK},\"timeout_secs\":{timeout},\"bounds\":{bounds}}}"
        )
    }

    fn rec(schema: &str, entries: &str, notes: &str) -> String {
        format!("{{\"schema\":\"{schema}\",\"entries\":[{entries}],\"notes\":[{notes}]}}")
    }

    fn note_json(id: &str, label: &str, sha: &str) -> String {
        format!("{{\"id\":\"{id}\",\"label\":\"{label}\",\"detail_sha256\":\"{sha}\"}}")
    }

    #[test]
    fn renders_canonical_form() {
        assert_eq!(sample().render_json().unwrap(), canonical());
    }

    #[test]
    fn round_trip_is_stable_and_does_not_mutate() {
        let r = sample();
        let before = r.clone();
        let s = r.render_json().unwrap();
        assert_eq!(r, before);
        let back = parse(s.as_bytes()).unwrap();
        assert_eq!(back.render_json().unwrap(), s);
    }

    #[test]
    fn key_order_whitespace_do_not_matter() {
        let a = h('a');
        let b = h('b');
        let reordered = format!(
            " {{ \"notes\" : [ {{\"detail_sha256\":\"{b}\",\"label\":\"conjecture\",\"id\":\"note-b\"}}, {{\"label\":\"fact\",\"id\":\"note-a\",\"detail_sha256\":\"{a}\"}} ],\n \"entries\":[\
{{\"bounds\":null,\"timeout_secs\":300,\"checks\":{{\"over-limit-allocation\":\"present\",\"divergent-barrier\":\"absent\",\"non-terminating-loop\":\"absent\",\"out-of-allocation\":\"present\"}},\"id\":\"m-02\"}},\
{{\"id\":\"m-01\",\"timeout_secs\":0,\"bounds\":{{\"max_end_bytes\":18446744073709551615,\"alloc_bytes\":4096}},\"checks\":{CHK}}}],\"schema\":\"review-1\"}}\n"
        );
        assert_eq!(p(&reordered).unwrap().render_json().unwrap(), canonical());
    }

    #[test]
    fn missing_fields() {
        assert_eq!(
            p("{\"entries\":[],\"notes\":[]}"),
            Err(ReviewError::MissingField("schema"))
        );
        assert_eq!(
            p("{\"schema\":\"s\",\"notes\":[]}"),
            Err(ReviewError::MissingField("entries"))
        );
        assert_eq!(
            p("{\"schema\":\"s\",\"entries\":[]}"),
            Err(ReviewError::MissingField("notes"))
        );
        for k in ["id", "checks", "timeout_secs", "bounds"] {
            let broken = match k {
                "id" => format!("{{\"checks\":{CHK},\"timeout_secs\":1,\"bounds\":null}}"),
                "checks" => "{\"id\":\"a\",\"timeout_secs\":1,\"bounds\":null}".to_owned(),
                "timeout_secs" => format!("{{\"id\":\"a\",\"checks\":{CHK},\"bounds\":null}}"),
                _ => format!("{{\"id\":\"a\",\"checks\":{CHK},\"timeout_secs\":1}}"),
            };
            assert_eq!(
                p(&rec("s", &broken, "")),
                Err(ReviewError::MissingField(match k {
                    "id" => "id",
                    "checks" => "checks",
                    "timeout_secs" => "timeout_secs",
                    _ => "bounds",
                }))
            );
        }
        for k in ProhibitedKind::ALL {
            let key = k.as_str();
            let without = CHK
                .replace(&format!("\"{key}\":\"absent\","), "")
                .replace(&format!(",\"{key}\":\"absent\""), "");
            let en =
                format!("{{\"id\":\"a\",\"checks\":{without},\"timeout_secs\":1,\"bounds\":null}}");
            assert_eq!(p(&rec("s", &en, "")), Err(ReviewError::MissingField(key)));
        }
        assert_eq!(
            p(&rec("s", &entry_json("a", "1", "{\"alloc_bytes\":1}"), "")),
            Err(ReviewError::MissingField("max_end_bytes"))
        );
        assert_eq!(
            p(&rec(
                "s",
                &entry_json("a", "1", "{\"max_end_bytes\":1}"),
                ""
            )),
            Err(ReviewError::MissingField("alloc_bytes"))
        );
        let sha = h('a');
        assert_eq!(
            p(&rec(
                "s",
                "",
                &format!("{{\"label\":\"fact\",\"detail_sha256\":\"{sha}\"}}")
            )),
            Err(ReviewError::MissingField("id"))
        );
        assert_eq!(
            p(&rec(
                "s",
                "",
                &format!("{{\"id\":\"n\",\"detail_sha256\":\"{sha}\"}}")
            )),
            Err(ReviewError::MissingField("label"))
        );
        assert_eq!(
            p(&rec("s", "", "{\"id\":\"n\",\"label\":\"fact\"}")),
            Err(ReviewError::MissingField("detail_sha256"))
        );
    }

    #[test]
    fn unknown_fields_come_before_missing() {
        assert_eq!(
            p("{\"schema\":\"s\",\"entries\":[],\"notes\":[],\"x\":1}"),
            Err(ReviewError::UnknownField)
        );
        assert_eq!(
            p("{\"schema\":\"s\",\"x\":1}"),
            Err(ReviewError::UnknownField)
        );
        let en =
            format!("{{\"id\":\"a\",\"checks\":{CHK},\"timeout_secs\":1,\"bounds\":null,\"x\":1}}");
        assert_eq!(p(&rec("s", &en, "")), Err(ReviewError::UnknownField));
        let chk = CHK.replace('}', ",\"x\":\"absent\"}");
        let en = format!("{{\"id\":\"a\",\"checks\":{chk},\"timeout_secs\":1,\"bounds\":null}}");
        assert_eq!(p(&rec("s", &en, "")), Err(ReviewError::UnknownField));
        assert_eq!(
            p(&rec(
                "s",
                &entry_json("a", "1", "{\"alloc_bytes\":1,\"max_end_bytes\":1,\"x\":1}"),
                ""
            )),
            Err(ReviewError::UnknownField)
        );
        let sha = h('a');
        assert_eq!(
            p(&rec(
                "s",
                "",
                &format!("{{\"id\":\"n\",\"label\":\"fact\",\"detail_sha256\":\"{sha}\",\"x\":1}}")
            )),
            Err(ReviewError::UnknownField)
        );
    }

    #[test]
    fn wrong_types() {
        assert_eq!(p("[]"), Err(ReviewError::NotObject));
        assert_eq!(p("1"), Err(ReviewError::NotObject));
        assert_eq!(
            p("{\"schema\":1,\"entries\":[],\"notes\":[]}"),
            Err(ReviewError::WrongType("schema"))
        );
        assert_eq!(
            p("{\"schema\":\"s\",\"entries\":{},\"notes\":[]}"),
            Err(ReviewError::WrongType("entries"))
        );
        assert_eq!(
            p("{\"schema\":\"s\",\"entries\":[],\"notes\":null}"),
            Err(ReviewError::WrongType("notes"))
        );
        // 親の配列の型が子の要素より先に見られる。
        assert_eq!(
            p("{\"schema\":\"s\",\"entries\":[1],\"notes\":true}"),
            Err(ReviewError::WrongType("notes"))
        );
        assert_eq!(
            p(&rec("s", "1", "")),
            Err(ReviewError::WrongType("entries"))
        );
        assert_eq!(
            p(&rec("s", "", "\"x\"")),
            Err(ReviewError::WrongType("notes"))
        );
        assert_eq!(
            p(&rec(
                "s",
                &format!("{{\"id\":1,\"checks\":{CHK},\"timeout_secs\":1,\"bounds\":null}}"),
                ""
            )),
            Err(ReviewError::WrongType("id"))
        );
        assert_eq!(
            p(&rec(
                "s",
                "{\"id\":\"a\",\"checks\":[],\"timeout_secs\":1,\"bounds\":null}",
                ""
            )),
            Err(ReviewError::WrongType("checks"))
        );
        let chk = CHK.replace("\"absent\"}", "1}");
        assert_eq!(
            p(&rec(
                "s",
                &format!("{{\"id\":\"a\",\"checks\":{chk},\"timeout_secs\":1,\"bounds\":null}}"),
                ""
            )),
            Err(ReviewError::WrongType("over-limit-allocation"))
        );
        for t in ["\"1\"", "true", "null", "[]", "{}"] {
            assert_eq!(
                p(&rec("s", &entry_json("a", t, "null"), "")),
                Err(ReviewError::WrongType("timeout_secs"))
            );
        }
        for b in ["1", "\"x\"", "true", "[]"] {
            assert_eq!(
                p(&rec("s", &entry_json("a", "1", b), "")),
                Err(ReviewError::WrongType("bounds"))
            );
        }
        assert_eq!(
            p(&rec(
                "s",
                &entry_json("a", "1", "{\"alloc_bytes\":\"1\",\"max_end_bytes\":1}"),
                ""
            )),
            Err(ReviewError::WrongType("alloc_bytes"))
        );
        assert_eq!(
            p(&rec(
                "s",
                "",
                "{\"id\":\"n\",\"label\":1,\"detail_sha256\":\"x\"}"
            )),
            Err(ReviewError::WrongType("label"))
        );
    }

    #[test]
    fn value_boundaries() {
        let ok32 = "a".repeat(32);
        assert!(p(&rec("s", &entry_json(&ok32, "1", "null"), "")).is_ok());
        for bad in [
            "a".repeat(33),
            String::new(),
            "a.b".to_owned(),
            "a b".to_owned(),
        ] {
            assert_eq!(
                p(&rec("s", &entry_json(&bad, "1", "null"), "")),
                Err(ReviewError::InvalidValue("id"))
            );
        }
        assert!(p(&rec(&"a".repeat(64), "", "")).is_ok());
        assert!(p(&rec("a.b_c-1", "", "")).is_ok());
        for bad in ["a".repeat(65), String::new(), "a b".to_owned()] {
            assert_eq!(
                p(&rec(&bad, "", "")),
                Err(ReviewError::InvalidValue("schema"))
            );
        }
        for bad in [h('A'), "a".repeat(63), "a".repeat(65), h('g')] {
            assert_eq!(
                p(&rec("s", "", &note_json("n", "fact", &bad))),
                Err(ReviewError::InvalidValue("detail_sha256"))
            );
        }
        assert_eq!(
            p(&rec("s", "", &note_json("n", "other", &h('a')))),
            Err(ReviewError::InvalidValue("label"))
        );
        let chk = CHK.replacen("\"absent\"", "\"maybe\"", 1);
        assert_eq!(
            p(&rec(
                "s",
                &format!("{{\"id\":\"a\",\"checks\":{chk},\"timeout_secs\":1,\"bounds\":null}}"),
                ""
            )),
            Err(ReviewError::InvalidValue("out-of-allocation"))
        );
        for bad in ["-1", "1.5", "1e3"] {
            assert_eq!(
                p(&rec("s", &entry_json("a", bad, "null"), "")),
                Err(ReviewError::InvalidValue("timeout_secs"))
            );
        }
        assert_eq!(
            p(&rec("s", &entry_json("a", "01", "null"), "")),
            Err(ReviewError::InvalidJson)
        );
        for ok in ["0", "18446744073709551615"] {
            assert!(p(&rec("s", &entry_json("a", ok, "null"), "")).is_ok());
        }
        assert_eq!(
            p(&rec(
                "s",
                &entry_json("a", "18446744073709551616", "null"),
                ""
            )),
            Err(ReviewError::InvalidValue("timeout_secs"))
        );
        for bad in ["-1", "1.5", "18446744073709551616"] {
            assert_eq!(
                p(&rec(
                    "s",
                    &entry_json(
                        "a",
                        "1",
                        &format!("{{\"alloc_bytes\":{bad},\"max_end_bytes\":1}}")
                    ),
                    ""
                )),
                Err(ReviewError::InvalidValue("alloc_bytes"))
            );
            assert_eq!(
                p(&rec(
                    "s",
                    &entry_json(
                        "a",
                        "1",
                        &format!("{{\"alloc_bytes\":1,\"max_end_bytes\":{bad}}}")
                    ),
                    ""
                )),
                Err(ReviewError::InvalidValue("max_end_bytes"))
            );
        }
    }

    #[test]
    fn duplicates_and_validation_order() {
        let e = format!(
            "{},{}",
            entry_json("a", "1", "null"),
            entry_json("a", "2", "null")
        );
        assert_eq!(p(&rec("s", &e, "")), Err(ReviewError::DuplicateEntryId));
        let n = format!(
            "{},{}",
            note_json("n", "fact", &h('a')),
            note_json("n", "fact", &h('b'))
        );
        assert_eq!(p(&rec("s", "", &n)), Err(ReviewError::DuplicateNoteId));

        let mut r = sample();
        r.schema = "bad schema".to_owned();
        r.entries[0].id = "bad id".to_owned();
        assert_eq!(r.validate(), Err(ReviewError::InvalidValue("schema")));
        let mut r = sample();
        r.entries[1].id = "bad id".to_owned();
        r.notes[0].detail_sha256 = "x".to_owned();
        assert_eq!(r.validate(), Err(ReviewError::InvalidValue("id")));
        let mut r = sample();
        r.entries[1].id = r.entries[0].id.clone();
        r.notes[0].detail_sha256 = "x".to_owned();
        assert_eq!(r.validate(), Err(ReviewError::DuplicateEntryId));
        assert_eq!(r.render_json(), Err(ReviewError::DuplicateEntryId));
    }

    #[test]
    fn invalid_json() {
        for s in [
            "",
            "{} x",
            "{\"schema\":\"s\",\"entries\":[],\"notes\":[],}",
            "{\"schema\":\"é\",\"entries\":[],\"notes\":[]}",
            "{\"schema\":\"s\",\"schema\":\"s\",\"entries\":[],\"notes\":[]}",
            "{\"schema\":",
        ] {
            assert_eq!(p(s), Err(ReviewError::InvalidJson), "{s}");
        }
    }

    #[test]
    fn empty_lists() {
        let r = p(&rec("s", "", "")).unwrap();
        assert_eq!(
            r.render_json().unwrap(),
            "{\"schema\":\"s\",\"entries\":[],\"notes\":[]}"
        );
    }

    #[test]
    fn identifiers_round_trip() {
        for k in ProhibitedKind::ALL {
            assert_eq!(ProhibitedKind::from_str_id(k.as_str()), Some(k));
        }
        for k in Presence::ALL {
            assert_eq!(Presence::from_str_id(k.as_str()), Some(k));
        }
        for k in Label::ALL {
            assert_eq!(Label::from_str_id(k.as_str()), Some(k));
        }
        assert_eq!(ProhibitedKind::from_str_id("x"), None);
        assert_eq!(Presence::from_str_id("Absent"), None);
        assert_eq!(Label::from_str_id(""), None);
        let c = sample().entries[0].checks;
        assert_eq!(c.get(ProhibitedKind::OutOfAllocation), Presence::Present);
        assert_eq!(c.get(ProhibitedKind::NonTerminatingLoop), Presence::Absent);
        assert_eq!(c.get(ProhibitedKind::DivergentBarrier), Presence::Absent);
        assert_eq!(
            c.get(ProhibitedKind::OverLimitAllocation),
            Presence::Present
        );
    }

    #[test]
    fn display_is_fixed_text() {
        assert_eq!(ReviewError::InvalidJson.to_string(), "invalid json");
        assert_eq!(ReviewError::NotObject.to_string(), "not an object");
        assert_eq!(
            ReviewError::MissingField("id").to_string(),
            "missing field: id"
        );
        assert_eq!(ReviewError::UnknownField.to_string(), "unknown field");
        assert_eq!(ReviewError::WrongType("id").to_string(), "wrong type: id");
        assert_eq!(
            ReviewError::InvalidValue("id").to_string(),
            "invalid value: id"
        );
        assert_eq!(
            ReviewError::DuplicateEntryId.to_string(),
            "duplicate entry id"
        );
        assert_eq!(
            ReviewError::DuplicateNoteId.to_string(),
            "duplicate note id"
        );
    }
}
