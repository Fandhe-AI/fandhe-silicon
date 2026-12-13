//! 順序の記録の型と、JSON の読み込み・正規の形の書き出し。
//!
//! 記録は `OrderRecord` で、`validate` が欄の形と段の重複を検査する。`parse` は JSON を厳格に読み、
//! `OrderRecord::render_json` は段の順に並べた 1 行の正規の形で書き出す。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1087（ポインタのみ）。

use std::collections::BTreeSet;
use std::fmt;

use measure_perf::jsonread::{self, Value};

use crate::freeze::FreezeError;
use crate::manifest::ManifestError;

/// 順序の段。宣言の順が段の順。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// `target-copy`。
    TargetCopy,
    /// `harness-freeze`。
    HarnessFreeze,
    /// `mutant-creation`。
    MutantCreation,
    /// `review`。
    Review,
    /// `manifest-freeze`。
    ManifestFreeze,
    /// `run-start`。
    RunStart,
}

impl Stage {
    /// 宣言の順の全値。
    pub const ALL: [Self; 6] = [
        Self::TargetCopy,
        Self::HarnessFreeze,
        Self::MutantCreation,
        Self::Review,
        Self::ManifestFreeze,
        Self::RunStart,
    ];

    /// JSON の値に使う識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TargetCopy => "target-copy",
            Self::HarnessFreeze => "harness-freeze",
            Self::MutantCreation => "mutant-creation",
            Self::Review => "review",
            Self::ManifestFreeze => "manifest-freeze",
            Self::RunStart => "run-start",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 段 1 件の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageRecord {
    /// 段。
    pub stage: Stage,
    /// `YYYY-MM-DD` の形の文字列。
    pub on: String,
    /// その段の成果物の SHA-256（小文字 16 進 64 字）。
    pub sha256: String,
    /// 前の段の `sha256`。無ければ `None`。
    pub after_sha256: Option<String>,
}

/// 順序の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderRecord {
    /// 書式の名前。
    pub schema: String,
    /// 段ごとの記録。
    pub stages: Vec<StageRecord>,
}

/// 記録の読み込み・検査・書き出しの失敗。入力の値は含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderError {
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
    /// `stages` の `stage` が重複している。
    DuplicateStage,
    /// 一覧の検査・数え直しの失敗。
    Manifest(ManifestError),
    /// 凍結の記録の形の失敗。
    Freeze(FreezeError),
}

impl fmt::Display for OrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("invalid json"),
            Self::NotObject => f.write_str("not an object"),
            Self::MissingField(n) => write!(f, "missing field: {n}"),
            Self::UnknownField => f.write_str("unknown field"),
            Self::WrongType(n) => write!(f, "wrong type: {n}"),
            Self::InvalidValue(n) => write!(f, "invalid value: {n}"),
            Self::DuplicateStage => f.write_str("duplicate stage"),
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::Freeze(e) => write!(f, "freeze: {e}"),
        }
    }
}

impl std::error::Error for OrderError {}

fn is_name64(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 {
        return false;
    }
    let digits_ok = b.iter().enumerate().all(|(i, c)| {
        if i == 4 || i == 7 {
            *c == b'-'
        } else {
            c.is_ascii_digit()
        }
    });
    if !digits_ok {
        return false;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> { s.get(r)?.parse().ok() };
    matches!(num(5..7), Some(1..=12)) && matches!(num(8..10), Some(1..=31))
}

impl OrderRecord {
    /// 欄の形を `stages` の入力の順に検査し、その後に `stage` の重複を検査する。最初の違反を返す。
    pub fn validate(&self) -> Result<(), OrderError> {
        if !is_name64(&self.schema) {
            return Err(OrderError::InvalidValue("schema"));
        }
        for s in &self.stages {
            if !is_date(&s.on) {
                return Err(OrderError::InvalidValue("on"));
            }
            if !is_hex64(&s.sha256) {
                return Err(OrderError::InvalidValue("sha256"));
            }
            if let Some(a) = &s.after_sha256
                && !is_hex64(a)
            {
                return Err(OrderError::InvalidValue("after_sha256"));
            }
        }
        let mut seen = BTreeSet::new();
        for s in &self.stages {
            if !seen.insert(s.stage) {
                return Err(OrderError::DuplicateStage);
            }
        }
        Ok(())
    }

    /// 検査の後、段の順に並べた 1 行の正規の形で書き出す。`self` は変えない。
    pub fn render_json(&self) -> Result<String, OrderError> {
        self.validate()?;
        let mut stages: Vec<&StageRecord> = self.stages.iter().collect();
        stages.sort_by_key(|s| s.stage);

        let mut out = String::new();
        out.push_str("{\"schema\":");
        push_str(&mut out, &self.schema);
        out.push_str(",\"stages\":[");
        for (i, s) in stages.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"stage\":");
            push_str(&mut out, s.stage.as_str());
            out.push_str(",\"on\":");
            push_str(&mut out, &s.on);
            out.push_str(",\"sha256\":");
            push_str(&mut out, &s.sha256);
            out.push_str(",\"after_sha256\":");
            match &s.after_sha256 {
                None => out.push_str("null"),
                Some(a) => push_str(&mut out, a),
            }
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

fn check_keys(v: &Value, keys: &[&'static str]) -> Result<(), OrderError> {
    let Value::Object(members) = v else {
        return Err(OrderError::NotObject);
    };
    if members.iter().any(|(k, _)| !keys.contains(&k.as_str())) {
        return Err(OrderError::UnknownField);
    }
    for &k in keys {
        if v.get(k).is_none() {
            return Err(OrderError::MissingField(k));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, key: &'static str) -> Result<&'a Value, OrderError> {
    v.get(key).ok_or(OrderError::MissingField(key))
}

fn get_str(v: &Value, key: &'static str) -> Result<String, OrderError> {
    field(v, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or(OrderError::WrongType(key))
}

fn get_array<'a>(v: &'a Value, key: &'static str) -> Result<&'a [Value], OrderError> {
    field(v, key)?.as_array().ok_or(OrderError::WrongType(key))
}

fn parse_stage(v: &Value) -> Result<StageRecord, OrderError> {
    if !matches!(v, Value::Object(_)) {
        return Err(OrderError::WrongType("stages"));
    }
    check_keys(v, &["stage", "on", "sha256", "after_sha256"])?;
    let stage_id = get_str(v, "stage")?;
    let on = get_str(v, "on")?;
    let sha256 = get_str(v, "sha256")?;
    let after_sha256 = match field(v, "after_sha256")? {
        Value::Null => None,
        other => Some(
            other
                .as_str()
                .map(str::to_owned)
                .ok_or(OrderError::WrongType("after_sha256"))?,
        ),
    };
    let stage = Stage::from_str_id(&stage_id).ok_or(OrderError::InvalidValue("stage"))?;
    Ok(StageRecord {
        stage,
        on,
        sha256,
        after_sha256,
    })
}

/// JSON を厳格に読み、検査を通した記録を返す。キーの順・要素の順・空白は問わない。
pub fn parse(input: &[u8]) -> Result<OrderRecord, OrderError> {
    let root = jsonread::parse(input).map_err(|_| OrderError::InvalidJson)?;
    check_keys(&root, &["schema", "stages"])?;
    let schema = get_str(&root, "schema")?;
    let stages = get_array(&root, "stages")?
        .iter()
        .map(parse_stage)
        .collect::<Result<Vec<_>, _>>()?;
    let record = OrderRecord { schema, stages };
    record.validate()?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn rec(stage: Stage, on: &str, sha: char, after: Option<char>) -> StageRecord {
        StageRecord {
            stage,
            on: on.to_owned(),
            sha256: h(sha),
            after_sha256: after.map(h),
        }
    }

    /// 宣言の順と逆に並べた合成の記録。
    fn sample() -> OrderRecord {
        OrderRecord {
            schema: "order-1".to_owned(),
            stages: vec![
                rec(Stage::Review, "2000-01-03", '2', Some('1')),
                rec(Stage::TargetCopy, "2000-01-01", '0', None),
                rec(Stage::HarnessFreeze, "2000-01-02", '1', Some('0')),
            ],
        }
    }

    fn canonical() -> String {
        let (a, b, c) = (h('0'), h('1'), h('2'));
        format!(
            "{{\"schema\":\"order-1\",\"stages\":[\
{{\"stage\":\"target-copy\",\"on\":\"2000-01-01\",\"sha256\":\"{a}\",\"after_sha256\":null}},\
{{\"stage\":\"harness-freeze\",\"on\":\"2000-01-02\",\"sha256\":\"{b}\",\"after_sha256\":\"{a}\"}},\
{{\"stage\":\"review\",\"on\":\"2000-01-03\",\"sha256\":\"{c}\",\"after_sha256\":\"{b}\"}}]}}"
        )
    }

    fn stage_json(stage: &str, on: &str, sha: &str, after: &str) -> String {
        format!("{{\"stage\":{stage},\"on\":{on},\"sha256\":{sha},\"after_sha256\":{after}}}")
    }

    fn q(s: &str) -> String {
        format!("\"{s}\"")
    }

    fn doc_with(stage: &str) -> String {
        format!("{{\"schema\":\"s\",\"stages\":[{stage}]}}")
    }

    fn ok_stage() -> String {
        stage_json("\"review\"", "\"2000-01-01\"", &q(&h('a')), "null")
    }

    fn parse_str(s: &str) -> Result<OrderRecord, OrderError> {
        parse(s.as_bytes())
    }

    #[test]
    fn render_is_canonical() {
        // MAINT-3
        assert_eq!(sample().render_json().unwrap(), canonical());
    }

    #[test]
    fn round_trip_is_byte_identical() {
        // MAINT-3
        let first = sample().render_json().unwrap();
        let again = parse_str(&first).unwrap().render_json().unwrap();
        assert_eq!(first, again);
    }

    #[test]
    fn input_order_does_not_matter() {
        // MAINT-3
        let (a, b) = (h('0'), h('1'));
        let shuffled = format!(
            "{{ \"stages\" : [ {{\"after_sha256\":\"{a}\",\"sha256\":\"{b}\",\"on\":\"2000-01-02\",\"stage\":\"harness-freeze\"}},\
{{\"sha256\":\"{a}\",\"after_sha256\":null,\"stage\":\"target-copy\",\"on\":\"2000-01-01\"}} ], \"schema\":\"order-1\" }}"
        );
        let got = parse_str(&shuffled).unwrap().render_json().unwrap();
        let want = OrderRecord {
            schema: "order-1".to_owned(),
            stages: vec![
                rec(Stage::TargetCopy, "2000-01-01", '0', None),
                rec(Stage::HarnessFreeze, "2000-01-02", '1', Some('0')),
            ],
        }
        .render_json()
        .unwrap();
        assert_eq!(got, want);
    }

    #[test]
    fn render_sorts_by_stage_order() {
        // MAINT-3
        let r = OrderRecord {
            schema: "s".to_owned(),
            stages: vec![
                rec(Stage::RunStart, "2000-01-01", '5', Some('4')),
                rec(Stage::MutantCreation, "2000-01-01", '2', Some('1')),
                rec(Stage::ManifestFreeze, "2000-01-01", '4', Some('3')),
            ],
        };
        let json = r.render_json().unwrap();
        let pos = |id: &str| json.find(id).unwrap();
        assert!(pos("mutant-creation") < pos("manifest-freeze"));
        assert!(pos("manifest-freeze") < pos("run-start"));
        assert_eq!(r.stages[0].stage, Stage::RunStart);
    }

    #[test]
    fn empty_stages_is_accepted() {
        // MAINT-3
        let r = parse_str("{\"schema\":\"s\",\"stages\":[]}").unwrap();
        assert!(r.stages.is_empty());
        assert_eq!(r.render_json().unwrap(), "{\"schema\":\"s\",\"stages\":[]}");
    }

    #[test]
    fn stage_ids_round_trip() {
        // MAINT-3
        for s in Stage::ALL {
            assert_eq!(Stage::from_str_id(s.as_str()), Some(s));
        }
        assert_eq!(Stage::from_str_id("Review"), None);
        assert_eq!(Stage::from_str_id(""), None);
        assert!(Stage::ALL.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn missing_and_extra_keys() {
        // MAINT-3
        assert_eq!(
            parse_str("{\"stages\":[]}"),
            Err(OrderError::MissingField("schema"))
        );
        assert_eq!(
            parse_str("{\"schema\":\"s\"}"),
            Err(OrderError::MissingField("stages"))
        );
        assert_eq!(
            parse_str("{\"schema\":\"s\",\"stages\":[],\"x\":1}"),
            Err(OrderError::UnknownField)
        );
        assert_eq!(parse_str("[]"), Err(OrderError::NotObject));
        let sha = q(&h('a'));
        let without = [
            (
                format!("{{\"on\":\"2000-01-01\",\"sha256\":{sha},\"after_sha256\":null}}"),
                "stage",
            ),
            (
                format!("{{\"stage\":\"review\",\"sha256\":{sha},\"after_sha256\":null}}"),
                "on",
            ),
            (
                "{\"stage\":\"review\",\"on\":\"2000-01-01\",\"after_sha256\":null}".to_owned(),
                "sha256",
            ),
            (
                format!("{{\"stage\":\"review\",\"on\":\"2000-01-01\",\"sha256\":{sha}}}"),
                "after_sha256",
            ),
        ];
        for (s, key) in without {
            assert_eq!(parse_str(&doc_with(&s)), Err(OrderError::MissingField(key)));
        }
        let extra = ok_stage().replace('}', ",\"x\":1}");
        assert_eq!(parse_str(&doc_with(&extra)), Err(OrderError::UnknownField));
        assert_eq!(
            parse_str(&doc_with("1")),
            Err(OrderError::WrongType("stages"))
        );
    }

    #[test]
    fn wrong_types() {
        // MAINT-3
        assert_eq!(
            parse_str("{\"schema\":1,\"stages\":[]}"),
            Err(OrderError::WrongType("schema"))
        );
        assert_eq!(
            parse_str("{\"schema\":null,\"stages\":[]}"),
            Err(OrderError::WrongType("schema"))
        );
        assert_eq!(
            parse_str("{\"schema\":\"s\",\"stages\":{}}"),
            Err(OrderError::WrongType("stages"))
        );
        assert_eq!(
            parse_str("{\"schema\":\"s\",\"stages\":null}"),
            Err(OrderError::WrongType("stages"))
        );
        let sha = q(&h('a'));
        let cases = [
            (stage_json("1", "\"2000-01-01\"", &sha, "null"), "stage"),
            (stage_json("true", "\"2000-01-01\"", &sha, "null"), "stage"),
            (stage_json("\"review\"", "1", &sha, "null"), "on"),
            (stage_json("\"review\"", "null", &sha, "null"), "on"),
            (
                stage_json("\"review\"", "\"2000-01-01\"", "false", "null"),
                "sha256",
            ),
            (
                stage_json("\"review\"", "\"2000-01-01\"", "null", "null"),
                "sha256",
            ),
            (
                stage_json("\"review\"", "\"2000-01-01\"", &sha, "1"),
                "after_sha256",
            ),
            (
                stage_json("\"review\"", "\"2000-01-01\"", &sha, "true"),
                "after_sha256",
            ),
        ];
        for (s, key) in cases {
            assert_eq!(parse_str(&doc_with(&s)), Err(OrderError::WrongType(key)));
        }
    }

    #[test]
    fn schema_length_boundary() {
        // MAINT-3
        let ok = format!("{{\"schema\":\"{}\",\"stages\":[]}}", "a".repeat(64));
        assert!(parse_str(&ok).is_ok());
        let long = format!("{{\"schema\":\"{}\",\"stages\":[]}}", "a".repeat(65));
        assert_eq!(parse_str(&long), Err(OrderError::InvalidValue("schema")));
        assert_eq!(
            parse_str("{\"schema\":\"\",\"stages\":[]}"),
            Err(OrderError::InvalidValue("schema"))
        );
        assert_eq!(
            parse_str("{\"schema\":\"a b\",\"stages\":[]}"),
            Err(OrderError::InvalidValue("schema"))
        );
    }

    #[test]
    fn date_shape_boundaries() {
        // MAINT-3
        for good in ["2000-01-01", "2000-12-31", "0000-01-01"] {
            let s = stage_json("\"review\"", &q(good), &q(&h('a')), "null");
            assert!(parse_str(&doc_with(&s)).is_ok(), "{good}");
        }
        for bad in [
            "2000-13-01",
            "2000-00-01",
            "2000-01-32",
            "2000-01-00",
            "2000-1-01",
            "20000-01-01",
            "2000/01/01",
            "2000-01-011",
            "2000-01-0a",
            "",
            " 2000-01-01",
        ] {
            let s = stage_json("\"review\"", &q(bad), &q(&h('a')), "null");
            assert_eq!(
                parse_str(&doc_with(&s)),
                Err(OrderError::InvalidValue("on")),
                "{bad}"
            );
        }
    }

    #[test]
    fn hex_shape_boundaries() {
        // MAINT-3
        let good = h('a');
        let mut bads = vec![
            "a".repeat(63),
            "a".repeat(65),
            "A".repeat(64),
            "g".repeat(64),
            String::new(),
        ];
        bads.push(format!("{} ", "a".repeat(63)));
        for bad in &bads {
            let s = stage_json("\"review\"", "\"2000-01-01\"", &q(bad), "null");
            assert_eq!(
                parse_str(&doc_with(&s)),
                Err(OrderError::InvalidValue("sha256"))
            );
            let s = stage_json("\"review\"", "\"2000-01-01\"", &q(&good), &q(bad));
            assert_eq!(
                parse_str(&doc_with(&s)),
                Err(OrderError::InvalidValue("after_sha256"))
            );
        }
        let s = stage_json("\"review\"", "\"2000-01-01\"", &q(&good), &q(&h('0')));
        assert!(parse_str(&doc_with(&s)).is_ok());
    }

    #[test]
    fn unknown_stage_is_rejected() {
        // MAINT-3
        for bad in ["unknown", "Review", "", "review "] {
            let s = stage_json(&q(bad), "\"2000-01-01\"", &q(&h('a')), "null");
            assert_eq!(
                parse_str(&doc_with(&s)),
                Err(OrderError::InvalidValue("stage"))
            );
        }
    }

    #[test]
    fn duplicate_stage_is_rejected() {
        // MAINT-3
        let one = ok_stage();
        assert_eq!(
            parse_str(&doc_with(&format!("{one},{one}"))),
            Err(OrderError::DuplicateStage)
        );
        let mut r = sample();
        r.stages.push(rec(Stage::Review, "2000-01-09", '9', None));
        assert_eq!(r.validate(), Err(OrderError::DuplicateStage));
        assert_eq!(r.render_json(), Err(OrderError::DuplicateStage));
    }

    #[test]
    fn shape_violation_is_reported_before_duplicate() {
        // MAINT-3
        let mut r = OrderRecord {
            schema: "s".to_owned(),
            stages: vec![
                rec(Stage::Review, "2000-01-01", 'a', None),
                rec(Stage::Review, "2000-01-01", 'a', None),
                rec(Stage::RunStart, "2000-13-01", 'b', None),
            ],
        };
        assert_eq!(r.validate(), Err(OrderError::InvalidValue("on")));
        r.stages.pop();
        assert_eq!(r.validate(), Err(OrderError::DuplicateStage));
    }

    #[test]
    fn after_sha256_null_is_not_checked_here() {
        // MAINT-3
        let r = OrderRecord {
            schema: "s".to_owned(),
            stages: vec![
                rec(Stage::TargetCopy, "2000-01-01", '0', Some('9')),
                rec(Stage::HarnessFreeze, "2000-01-01", '1', None),
            ],
        };
        assert!(r.validate().is_ok());
    }

    #[test]
    fn invalid_json_inputs() {
        // MAINT-3
        let cases: [&[u8]; 6] = [
            b"",
            b"{\"schema\":\"s\",\"stages\":[]} x",
            b"{\"schema\":\"\xc3\xa9\",\"stages\":[]}",
            b"{\"schema\":\"s\",\"schema\":\"t\",\"stages\":[]}",
            b"{\"schema\":\"s\",",
            b"not json",
        ];
        for c in cases {
            assert_eq!(parse(c), Err(OrderError::InvalidJson));
        }
    }

    #[test]
    fn display_is_fixed_english() {
        // MAINT-3
        let cases = [
            (OrderError::InvalidJson, "invalid json"),
            (OrderError::NotObject, "not an object"),
            (OrderError::MissingField("on"), "missing field: on"),
            (OrderError::UnknownField, "unknown field"),
            (OrderError::WrongType("on"), "wrong type: on"),
            (OrderError::InvalidValue("on"), "invalid value: on"),
            (OrderError::DuplicateStage, "duplicate stage"),
        ];
        for (e, s) in cases {
            assert_eq!(e.to_string(), s);
        }
    }
}
