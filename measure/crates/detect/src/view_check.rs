//! 作業の場の記録・規則の型、JSON の読み込み・正規の形の書き出し、見てはいけない物の混入の検査。
//!
//! 記録は役割とファイルの path・SHA-256 の一覧、規則は禁止の path の接頭辞・禁止の SHA-256・許可の SHA-256。
//! 規則の値はこの module に持たず、呼び手が渡す。`check_view` は違反を添字で返す。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1087（ポインタのみ）。

use std::collections::BTreeSet;
use std::fmt;

use measure_perf::jsonread::{self, Value};

/// 作業の場の役割。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// `maker`。禁止の一覧で見る。
    Maker,
    /// `reviewer`。許可の一覧で見る。
    Reviewer,
}

impl Role {
    /// 宣言の順の全値。
    pub const ALL: [Self; 2] = [Self::Maker, Self::Reviewer];

    /// JSON の値に使う識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Maker => "maker",
            Self::Reviewer => "reviewer",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 作業の場にあるファイル 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewFile {
    /// 相対 path。
    pub path: String,
    /// 内容の SHA-256（小文字 16 進 64 字）。
    pub sha256: String,
}

/// 作業の場の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRecord {
    /// 書式の名前。
    pub schema: String,
    /// 役割。
    pub role: Role,
    /// ファイルの一覧。
    pub files: Vec<ViewFile>,
}

/// 混入の検査の規則。値は呼び手が渡す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewRules {
    /// 書式の名前。
    pub schema: String,
    /// 見てはいけない path の接頭辞。
    pub forbidden_prefixes: Vec<String>,
    /// 見てはいけない SHA-256。
    pub forbidden_sha256: Vec<String>,
    /// 見てよい SHA-256。
    pub allowed_sha256: Vec<String>,
}

/// 混入の違反。`index` は `files` を `path` の昇順に並べた位置（0 始まり）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewFinding {
    /// `path` が禁止の接頭辞に当たる。
    ForbiddenPath {
        /// ファイルの添字。
        index: usize,
    },
    /// `sha256` が禁止の SHA-256 にある。
    ForbiddenHash {
        /// ファイルの添字。
        index: usize,
    },
    /// `sha256` が許可の SHA-256 に無い。
    NotAllowed {
        /// ファイルの添字。
        index: usize,
    },
}

impl ViewFinding {
    /// 違反の種類の識別子。
    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::ForbiddenPath { .. } => "forbidden-path",
            Self::ForbiddenHash { .. } => "forbidden-hash",
            Self::NotAllowed { .. } => "not-allowed",
        }
    }

    /// ファイルの添字。
    pub fn index(&self) -> usize {
        match self {
            Self::ForbiddenPath { index }
            | Self::ForbiddenHash { index }
            | Self::NotAllowed { index } => *index,
        }
    }
}

/// 読み込み・検査の失敗。入力の値は含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewError {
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
    /// `files` の `path` が重複している。
    DuplicatePath,
    /// 規則の配列の要素が重複している。
    DuplicateRule,
    /// 役割に要る規則の配列が空で、何も検査できない。
    EmptyRules,
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("invalid json"),
            Self::NotObject => f.write_str("not an object"),
            Self::MissingField(n) => write!(f, "missing field: {n}"),
            Self::UnknownField => f.write_str("unknown field"),
            Self::WrongType(n) => write!(f, "wrong type: {n}"),
            Self::InvalidValue(n) => write!(f, "invalid value: {n}"),
            Self::DuplicatePath => f.write_str("duplicate path"),
            Self::DuplicateRule => f.write_str("duplicate rule"),
            Self::EmptyRules => f.write_str("empty rules"),
        }
    }
}

impl std::error::Error for ViewError {}

fn is_name64(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_rel_path(s: &str) -> bool {
    (1..=200).contains(&s.len())
        && !s.starts_with('/')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        && !s.split('/').any(|c| c == "..")
}

fn has_duplicate(items: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().any(|s| !seen.insert(s.as_str()))
}

impl ViewRecord {
    /// 欄の形を入力の順に検査し、その後に `path` の重複を検査する。最初の違反を返す。
    pub fn validate(&self) -> Result<(), ViewError> {
        if !is_name64(&self.schema) {
            return Err(ViewError::InvalidValue("schema"));
        }
        for f in &self.files {
            if !is_rel_path(&f.path) {
                return Err(ViewError::InvalidValue("path"));
            }
            if !is_hex64(&f.sha256) {
                return Err(ViewError::InvalidValue("sha256"));
            }
        }
        let mut seen = BTreeSet::new();
        if self.files.iter().any(|f| !seen.insert(f.path.as_str())) {
            return Err(ViewError::DuplicatePath);
        }
        Ok(())
    }

    /// 検査の後、`files` を `path` の昇順に並べた 1 行の正規の形で書き出す。`self` は変えない。
    pub fn render_json(&self) -> Result<String, ViewError> {
        self.validate()?;
        let mut files: Vec<&ViewFile> = self.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));

        let mut out = String::from("{\"schema\":");
        push_str(&mut out, &self.schema);
        out.push_str(",\"role\":");
        push_str(&mut out, self.role.as_str());
        out.push_str(",\"files\":[");
        for (i, f) in files.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"path\":");
            push_str(&mut out, &f.path);
            out.push_str(",\"sha256\":");
            push_str(&mut out, &f.sha256);
            out.push('}');
        }
        out.push_str("]}");
        Ok(out)
    }
}

impl ViewRules {
    /// 欄の形を `schema`・接頭辞・禁止・許可の順に検査し、その後に各配列の重複を検査する。最初の違反を返す。
    pub fn validate(&self) -> Result<(), ViewError> {
        if !is_name64(&self.schema) {
            return Err(ViewError::InvalidValue("schema"));
        }
        if !self.forbidden_prefixes.iter().all(|p| is_rel_path(p)) {
            return Err(ViewError::InvalidValue("forbidden_prefixes"));
        }
        if !self.forbidden_sha256.iter().all(|h| is_hex64(h)) {
            return Err(ViewError::InvalidValue("forbidden_sha256"));
        }
        if !self.allowed_sha256.iter().all(|h| is_hex64(h)) {
            return Err(ViewError::InvalidValue("allowed_sha256"));
        }
        if has_duplicate(&self.forbidden_prefixes)
            || has_duplicate(&self.forbidden_sha256)
            || has_duplicate(&self.allowed_sha256)
        {
            return Err(ViewError::DuplicateRule);
        }
        Ok(())
    }

    /// 検査の後、各配列を昇順に並べた 1 行の正規の形で書き出す。`self` は変えない。
    pub fn render_json(&self) -> Result<String, ViewError> {
        self.validate()?;
        let mut out = String::from("{\"schema\":");
        push_str(&mut out, &self.schema);
        push_array(&mut out, "forbidden_prefixes", &self.forbidden_prefixes);
        push_array(&mut out, "forbidden_sha256", &self.forbidden_sha256);
        push_array(&mut out, "allowed_sha256", &self.allowed_sha256);
        out.push('}');
        Ok(out)
    }
}

fn push_str(out: &mut String, s: &str) {
    out.push('"');
    out.push_str(s);
    out.push('"');
}

fn push_array(out: &mut String, key: &str, items: &[String]) {
    let mut sorted: Vec<&String> = items.iter().collect();
    sorted.sort();
    out.push_str(",\"");
    out.push_str(key);
    out.push_str("\":[");
    for (i, s) in sorted.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_str(out, s);
    }
    out.push(']');
}

fn check_keys(v: &Value, keys: &[&'static str]) -> Result<(), ViewError> {
    let Value::Object(members) = v else {
        return Err(ViewError::NotObject);
    };
    if members.iter().any(|(k, _)| !keys.contains(&k.as_str())) {
        return Err(ViewError::UnknownField);
    }
    for &k in keys {
        if v.get(k).is_none() {
            return Err(ViewError::MissingField(k));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, key: &'static str) -> Result<&'a Value, ViewError> {
    v.get(key).ok_or(ViewError::MissingField(key))
}

fn get_str(v: &Value, key: &'static str) -> Result<String, ViewError> {
    field(v, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or(ViewError::WrongType(key))
}

fn get_array<'a>(v: &'a Value, key: &'static str) -> Result<&'a [Value], ViewError> {
    field(v, key)?.as_array().ok_or(ViewError::WrongType(key))
}

fn get_str_array(v: &Value, key: &'static str) -> Result<Vec<String>, ViewError> {
    get_array(v, key)?
        .iter()
        .map(|e| {
            e.as_str()
                .map(str::to_owned)
                .ok_or(ViewError::WrongType(key))
        })
        .collect()
}

fn parse_file(v: &Value) -> Result<ViewFile, ViewError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ViewError::WrongType("files"));
    }
    check_keys(v, &["path", "sha256"])?;
    Ok(ViewFile {
        path: get_str(v, "path")?,
        sha256: get_str(v, "sha256")?,
    })
}

/// 作業の場の記録の JSON を厳格に読み、検査を通した記録を返す。キーの順・要素の順・空白は問わない。
pub fn parse_record(input: &[u8]) -> Result<ViewRecord, ViewError> {
    let root = jsonread::parse(input).map_err(|_| ViewError::InvalidJson)?;
    check_keys(&root, &["schema", "role", "files"])?;
    let schema = get_str(&root, "schema")?;
    let role_id = get_str(&root, "role")?;
    let files = get_array(&root, "files")?
        .iter()
        .map(parse_file)
        .collect::<Result<Vec<_>, _>>()?;
    let role = Role::from_str_id(&role_id).ok_or(ViewError::InvalidValue("role"))?;
    let record = ViewRecord {
        schema,
        role,
        files,
    };
    record.validate()?;
    Ok(record)
}

/// 規則の JSON を厳格に読み、検査を通した規則を返す。キーの順・要素の順・空白は問わない。
pub fn parse_rules(input: &[u8]) -> Result<ViewRules, ViewError> {
    let root = jsonread::parse(input).map_err(|_| ViewError::InvalidJson)?;
    check_keys(
        &root,
        &[
            "schema",
            "forbidden_prefixes",
            "forbidden_sha256",
            "allowed_sha256",
        ],
    )?;
    let rules = ViewRules {
        schema: get_str(&root, "schema")?,
        forbidden_prefixes: get_str_array(&root, "forbidden_prefixes")?,
        forbidden_sha256: get_str_array(&root, "forbidden_sha256")?,
        allowed_sha256: get_str_array(&root, "allowed_sha256")?,
    };
    rules.validate()?;
    Ok(rules)
}

fn matches_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// 記録に見てはいけない物が混ざっていないかを検査し、違反を添字の昇順（同じ添字の中は種類の順）で返す。
///
/// 記録と規則の `validate` を先に行う。`maker` は禁止の 2 配列がどちらも空、`reviewer` は
/// `allowed_sha256` が空なら `EmptyRules`。`maker` は `allowed_sha256`、`reviewer` は禁止の 2 配列を見ない。
pub fn check_view(record: &ViewRecord, rules: &ViewRules) -> Result<Vec<ViewFinding>, ViewError> {
    record.validate()?;
    rules.validate()?;
    let empty = match record.role {
        Role::Maker => rules.forbidden_prefixes.is_empty() && rules.forbidden_sha256.is_empty(),
        Role::Reviewer => rules.allowed_sha256.is_empty(),
    };
    if empty {
        return Err(ViewError::EmptyRules);
    }
    let mut files: Vec<&ViewFile> = record.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let mut out = Vec::new();
    for (index, f) in files.iter().enumerate() {
        match record.role {
            Role::Maker => {
                if rules
                    .forbidden_prefixes
                    .iter()
                    .any(|p| matches_prefix(&f.path, p))
                {
                    out.push(ViewFinding::ForbiddenPath { index });
                }
                if rules.forbidden_sha256.contains(&f.sha256) {
                    out.push(ViewFinding::ForbiddenHash { index });
                }
            }
            Role::Reviewer => {
                if !rules.allowed_sha256.contains(&f.sha256) {
                    out.push(ViewFinding::NotAllowed { index });
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn q(s: &str) -> String {
        format!("\"{s}\"")
    }

    fn file(path: &str, c: char) -> ViewFile {
        ViewFile {
            path: path.to_owned(),
            sha256: h(c),
        }
    }

    fn record(role: Role, files: Vec<ViewFile>) -> ViewRecord {
        ViewRecord {
            schema: "view-1".to_owned(),
            role,
            files,
        }
    }

    fn rules(prefixes: &[&str], forbidden: &[char], allowed: &[char]) -> ViewRules {
        ViewRules {
            schema: "rules-1".to_owned(),
            forbidden_prefixes: prefixes.iter().map(|s| (*s).to_owned()).collect(),
            forbidden_sha256: forbidden.iter().map(|c| h(*c)).collect(),
            allowed_sha256: allowed.iter().map(|c| h(*c)).collect(),
        }
    }

    fn sample_record() -> ViewRecord {
        record(
            Role::Maker,
            vec![
                file("example/dir/file-two.txt", '1'),
                file("example/dir/file-one.txt", '0'),
            ],
        )
    }

    fn sample_rules() -> ViewRules {
        rules(&["forbidden/b", "forbidden/a"], &['9', '8'], &['2', '1'])
    }

    fn pr(s: &str) -> Result<ViewRecord, ViewError> {
        parse_record(s.as_bytes())
    }

    fn pu(s: &str) -> Result<ViewRules, ViewError> {
        parse_rules(s.as_bytes())
    }

    fn rec_doc(file_json: &str) -> String {
        format!("{{\"schema\":\"s\",\"role\":\"maker\",\"files\":[{file_json}]}}")
    }

    fn file_json(path: &str, sha: &str) -> String {
        format!("{{\"path\":{path},\"sha256\":{sha}}}")
    }

    fn rules_doc(prefixes: &str, forbidden: &str, allowed: &str) -> String {
        format!(
            "{{\"schema\":\"s\",\"forbidden_prefixes\":{prefixes},\"forbidden_sha256\":{forbidden},\"allowed_sha256\":{allowed}}}"
        )
    }

    #[test]
    fn record_render_is_canonical() {
        // MAINT-3
        let (a, b) = (h('0'), h('1'));
        let want = format!(
            "{{\"schema\":\"view-1\",\"role\":\"maker\",\"files\":[\
{{\"path\":\"example/dir/file-one.txt\",\"sha256\":\"{a}\"}},\
{{\"path\":\"example/dir/file-two.txt\",\"sha256\":\"{b}\"}}]}}"
        );
        assert_eq!(sample_record().render_json().unwrap(), want);
    }

    #[test]
    fn rules_render_is_canonical() {
        // MAINT-3
        let (a, b, c, d) = (h('8'), h('9'), h('1'), h('2'));
        let want = format!(
            "{{\"schema\":\"rules-1\",\"forbidden_prefixes\":[\"forbidden/a\",\"forbidden/b\"],\
\"forbidden_sha256\":[\"{a}\",\"{b}\"],\"allowed_sha256\":[\"{c}\",\"{d}\"]}}"
        );
        assert_eq!(sample_rules().render_json().unwrap(), want);
    }

    #[test]
    fn round_trips_are_byte_identical() {
        // MAINT-3
        let r = sample_record().render_json().unwrap();
        assert_eq!(pr(&r).unwrap().render_json().unwrap(), r);
        let u = sample_rules().render_json().unwrap();
        assert_eq!(pu(&u).unwrap().render_json().unwrap(), u);
    }

    #[test]
    fn input_order_does_not_matter() {
        // MAINT-3
        let (a, b) = (h('0'), h('1'));
        let shuffled = format!(
            "{{ \"files\":[{{\"sha256\":\"{b}\",\"path\":\"example/dir/file-two.txt\"}},\
{{\"path\":\"example/dir/file-one.txt\",\"sha256\":\"{a}\"}}], \"role\":\"maker\", \"schema\":\"view-1\" }}"
        );
        assert_eq!(
            pr(&shuffled).unwrap().render_json().unwrap(),
            sample_record().render_json().unwrap()
        );
        let swapped = ViewRules {
            forbidden_prefixes: vec!["forbidden/a".to_owned(), "forbidden/b".to_owned()],
            ..sample_rules()
        };
        assert_eq!(
            swapped.render_json().unwrap(),
            sample_rules().render_json().unwrap()
        );
    }

    #[test]
    fn empty_arrays_are_accepted() {
        // MAINT-3
        let r = pr("{\"schema\":\"s\",\"role\":\"reviewer\",\"files\":[]}").unwrap();
        assert!(r.files.is_empty());
        assert_eq!(
            r.render_json().unwrap(),
            "{\"schema\":\"s\",\"role\":\"reviewer\",\"files\":[]}"
        );
        let u = pu(&rules_doc("[]", "[]", "[]")).unwrap();
        assert_eq!(u.render_json().unwrap(), rules_doc("[]", "[]", "[]"));
    }

    #[test]
    fn role_ids_round_trip() {
        // MAINT-3
        for r in Role::ALL {
            assert_eq!(Role::from_str_id(r.as_str()), Some(r));
        }
        assert_eq!(Role::from_str_id("Maker"), None);
        assert_eq!(Role::from_str_id(""), None);
    }

    #[test]
    fn missing_and_extra_keys() {
        // MAINT-3
        assert_eq!(
            pr("{\"role\":\"maker\",\"files\":[]}"),
            Err(ViewError::MissingField("schema"))
        );
        assert_eq!(
            pr("{\"schema\":\"s\",\"files\":[]}"),
            Err(ViewError::MissingField("role"))
        );
        assert_eq!(
            pr("{\"schema\":\"s\",\"role\":\"maker\"}"),
            Err(ViewError::MissingField("files"))
        );
        assert_eq!(
            pr("{\"schema\":\"s\",\"role\":\"maker\",\"files\":[],\"x\":1}"),
            Err(ViewError::UnknownField)
        );
        assert_eq!(pr("[]"), Err(ViewError::NotObject));
        let sha = q(&h('a'));
        assert_eq!(
            pr(&rec_doc(&format!("{{\"sha256\":{sha}}}"))),
            Err(ViewError::MissingField("path"))
        );
        assert_eq!(
            pr(&rec_doc("{\"path\":\"a\"}")),
            Err(ViewError::MissingField("sha256"))
        );
        assert_eq!(
            pr(&rec_doc(&format!(
                "{{\"path\":\"a\",\"sha256\":{sha},\"x\":1}}"
            ))),
            Err(ViewError::UnknownField)
        );
        assert_eq!(pr(&rec_doc("1")), Err(ViewError::WrongType("files")));
        for (key, doc) in [
            (
                "schema",
                "{\"forbidden_prefixes\":[],\"forbidden_sha256\":[],\"allowed_sha256\":[]}",
            ),
            (
                "forbidden_prefixes",
                "{\"schema\":\"s\",\"forbidden_sha256\":[],\"allowed_sha256\":[]}",
            ),
            (
                "forbidden_sha256",
                "{\"schema\":\"s\",\"forbidden_prefixes\":[],\"allowed_sha256\":[]}",
            ),
            (
                "allowed_sha256",
                "{\"schema\":\"s\",\"forbidden_prefixes\":[],\"forbidden_sha256\":[]}",
            ),
        ] {
            assert_eq!(pu(doc), Err(ViewError::MissingField(key)));
        }
        assert_eq!(
            pu(&rules_doc("[]", "[]", "[]").replace("}", ",\"x\":1}")),
            Err(ViewError::UnknownField)
        );
        assert_eq!(pu("1"), Err(ViewError::NotObject));
    }

    #[test]
    fn wrong_types() {
        // MAINT-3
        assert_eq!(
            pr("{\"schema\":1,\"role\":\"maker\",\"files\":[]}"),
            Err(ViewError::WrongType("schema"))
        );
        assert_eq!(
            pr("{\"schema\":\"s\",\"role\":null,\"files\":[]}"),
            Err(ViewError::WrongType("role"))
        );
        assert_eq!(
            pr("{\"schema\":\"s\",\"role\":\"maker\",\"files\":{}}"),
            Err(ViewError::WrongType("files"))
        );
        let sha = q(&h('a'));
        assert_eq!(
            pr(&rec_doc(&file_json("1", &sha))),
            Err(ViewError::WrongType("path"))
        );
        assert_eq!(
            pr(&rec_doc(&file_json("\"a\"", "null"))),
            Err(ViewError::WrongType("sha256"))
        );
        assert_eq!(
            pu(&rules_doc("{}", "[]", "[]")),
            Err(ViewError::WrongType("forbidden_prefixes"))
        );
        assert_eq!(
            pu(&rules_doc("[1]", "[]", "[]")),
            Err(ViewError::WrongType("forbidden_prefixes"))
        );
        assert_eq!(
            pu(&rules_doc("[]", "[null]", "[]")),
            Err(ViewError::WrongType("forbidden_sha256"))
        );
        assert_eq!(
            pu(&rules_doc("[]", "[]", "[true]")),
            Err(ViewError::WrongType("allowed_sha256"))
        );
        assert_eq!(
            pu(&rules_doc("[]", "[]", "\"x\"")),
            Err(ViewError::WrongType("allowed_sha256"))
        );
    }

    #[test]
    fn schema_and_role_boundaries() {
        // MAINT-3
        let doc = |s: &str| format!("{{\"schema\":\"{s}\",\"role\":\"maker\",\"files\":[]}}");
        assert!(pr(&doc(&"a".repeat(64))).is_ok());
        assert_eq!(
            pr(&doc(&"a".repeat(65))),
            Err(ViewError::InvalidValue("schema"))
        );
        assert_eq!(pr(&doc("")), Err(ViewError::InvalidValue("schema")));
        assert_eq!(pr(&doc("a b")), Err(ViewError::InvalidValue("schema")));
        let rdoc = |s: &str| rules_doc("[]", "[]", "[]").replace("\"s\"", &q(s));
        assert!(pu(&rdoc(&"a".repeat(64))).is_ok());
        assert_eq!(
            pu(&rdoc(&"a".repeat(65))),
            Err(ViewError::InvalidValue("schema"))
        );
        for bad in ["unknown", "Maker", ""] {
            assert_eq!(
                pr(&format!(
                    "{{\"schema\":\"s\",\"role\":\"{bad}\",\"files\":[]}}"
                )),
                Err(ViewError::InvalidValue("role"))
            );
        }
    }

    #[test]
    fn path_shape_boundaries() {
        // MAINT-3
        let sha = q(&h('a'));
        let max = "a".repeat(200);
        for good in ["a", "a/b.c-d_e", max.as_str(), "a..b", ".hidden"] {
            assert!(pr(&rec_doc(&file_json(&q(good), &sha))).is_ok(), "{good}");
        }
        let long = "a".repeat(201);
        for bad in [
            "",
            "/a",
            "a/../b",
            "..",
            "../a",
            "a/..",
            long.as_str(),
            "a b",
            "a\\b",
        ] {
            assert_eq!(
                pr(&rec_doc(&file_json(&q(bad), &sha))),
                Err(ViewError::InvalidValue("path")),
                "{bad}"
            );
            assert_eq!(
                pu(&rules_doc(&format!("[{}]", q(bad)), "[]", "[]")),
                Err(ViewError::InvalidValue("forbidden_prefixes")),
                "{bad}"
            );
        }
    }

    #[test]
    fn trailing_slash_prefix_is_accepted_and_matches_nothing_below() {
        // MAINT-3
        let u = rules(&["forbidden/"], &[], &[]);
        assert!(u.validate().is_ok());
        let r = record(Role::Maker, vec![file("forbidden/x.txt", '0')]);
        assert_eq!(check_view(&r, &u), Ok(vec![]));
    }

    #[test]
    fn hex_shape_boundaries() {
        // MAINT-3
        let good = q(&h('a'));
        let bads = [
            "a".repeat(63),
            "a".repeat(65),
            "A".repeat(64),
            "g".repeat(64),
            String::new(),
        ];
        for bad in &bads {
            assert_eq!(
                pr(&rec_doc(&file_json("\"a\"", &q(bad)))),
                Err(ViewError::InvalidValue("sha256"))
            );
            assert_eq!(
                pu(&rules_doc("[]", &format!("[{}]", q(bad)), "[]")),
                Err(ViewError::InvalidValue("forbidden_sha256"))
            );
            assert_eq!(
                pu(&rules_doc("[]", "[]", &format!("[{}]", q(bad)))),
                Err(ViewError::InvalidValue("allowed_sha256"))
            );
        }
        assert!(pu(&rules_doc("[]", &format!("[{good}]"), &format!("[{good}]"))).is_ok());
    }

    #[test]
    fn duplicates_are_rejected() {
        // MAINT-3
        let sha = q(&h('a'));
        let one = file_json("\"a\"", &sha);
        assert_eq!(
            pr(&rec_doc(&format!("{one},{one}"))),
            Err(ViewError::DuplicatePath)
        );
        let s = q(&h('a'));
        assert_eq!(
            pu(&rules_doc("[\"a\",\"a\"]", "[]", "[]")),
            Err(ViewError::DuplicateRule)
        );
        assert_eq!(
            pu(&rules_doc("[]", &format!("[{s},{s}]"), "[]")),
            Err(ViewError::DuplicateRule)
        );
        assert_eq!(
            pu(&rules_doc("[]", "[]", &format!("[{s},{s}]"))),
            Err(ViewError::DuplicateRule)
        );
        // 同じ値が別の配列にあるだけなら重複でない。
        assert!(pu(&rules_doc("[]", &format!("[{s}]"), &format!("[{s}]"))).is_ok());
    }

    #[test]
    fn shape_is_reported_before_duplicate() {
        // MAINT-3
        let r = record(
            Role::Maker,
            vec![file("a", '0'), file("a", '0'), file("/b", '1')],
        );
        assert_eq!(r.validate(), Err(ViewError::InvalidValue("path")));
        let u = ViewRules {
            forbidden_prefixes: vec!["a".to_owned(), "a".to_owned()],
            allowed_sha256: vec!["x".to_owned()],
            ..rules(&[], &[], &[])
        };
        assert_eq!(u.validate(), Err(ViewError::InvalidValue("allowed_sha256")));
    }

    #[test]
    fn invalid_json_inputs() {
        // MAINT-3
        let cases: [&[u8]; 6] = [
            b"",
            b"{\"schema\":\"s\",\"role\":\"maker\",\"files\":[]} x",
            b"{\"schema\":\"\xc3\xa9\",\"role\":\"maker\",\"files\":[]}",
            b"{\"schema\":\"s\",\"schema\":\"t\",\"role\":\"maker\",\"files\":[]}",
            b"{\"schema\":\"s\",",
            b"not json",
        ];
        for c in cases {
            assert_eq!(parse_record(c), Err(ViewError::InvalidJson));
            assert_eq!(parse_rules(c), Err(ViewError::InvalidJson));
        }
    }

    #[test]
    fn display_is_fixed_english() {
        // MAINT-3
        let cases = [
            (ViewError::InvalidJson, "invalid json"),
            (ViewError::NotObject, "not an object"),
            (ViewError::MissingField("role"), "missing field: role"),
            (ViewError::UnknownField, "unknown field"),
            (ViewError::WrongType("files"), "wrong type: files"),
            (ViewError::InvalidValue("path"), "invalid value: path"),
            (ViewError::DuplicatePath, "duplicate path"),
            (ViewError::DuplicateRule, "duplicate rule"),
            (ViewError::EmptyRules, "empty rules"),
        ];
        for (e, s) in cases {
            assert_eq!(e.to_string(), s);
        }
    }

    #[test]
    fn maker_clean_record_has_no_findings() {
        // MAINT-3
        assert_eq!(check_view(&sample_record(), &sample_rules()), Ok(vec![]));
        assert_eq!(
            check_view(&record(Role::Maker, vec![]), &sample_rules()),
            Ok(vec![])
        );
    }

    #[test]
    fn maker_prefix_matching() {
        // MAINT-3
        let u = rules(&["forbidden"], &[], &[]);
        let r = record(
            Role::Maker,
            vec![
                file("forbidden", '0'),
                file("forbidden/x.txt", '1'),
                file("forbidden-x/y.txt", '2'),
                file("forbiddenx", '3'),
                file("other/forbidden", '4'),
            ],
        );
        // path の昇順: forbidden, forbidden-x/y.txt, forbidden/x.txt, forbiddenx, other/forbidden
        assert_eq!(
            check_view(&r, &u),
            Ok(vec![
                ViewFinding::ForbiddenPath { index: 0 },
                ViewFinding::ForbiddenPath { index: 2 },
            ])
        );
    }

    #[test]
    fn maker_multiple_prefixes_give_one_finding() {
        // MAINT-3
        let u = rules(&["forbidden", "forbidden/dir"], &[], &[]);
        let r = record(Role::Maker, vec![file("forbidden/dir/x.txt", '0')]);
        assert_eq!(
            check_view(&r, &u),
            Ok(vec![ViewFinding::ForbiddenPath { index: 0 }])
        );
    }

    #[test]
    fn maker_renamed_copy_is_found_by_hash() {
        // MAINT-3
        let u = rules(&[], &['9'], &[]);
        let r = record(
            Role::Maker,
            vec![
                file("example/renamed-copy.txt", '9'),
                file("example/ok.txt", '0'),
            ],
        );
        assert_eq!(
            check_view(&r, &u),
            Ok(vec![ViewFinding::ForbiddenHash { index: 1 }])
        );
    }

    #[test]
    fn maker_both_hits_give_two_findings_in_order() {
        // MAINT-3
        let u = rules(&["forbidden"], &['9'], &[]);
        let r = record(Role::Maker, vec![file("forbidden/x.txt", '9')]);
        let got = check_view(&r, &u).unwrap();
        assert_eq!(
            got,
            vec![
                ViewFinding::ForbiddenPath { index: 0 },
                ViewFinding::ForbiddenHash { index: 0 },
            ]
        );
        assert_eq!(got[0].kind_str(), "forbidden-path");
        assert_eq!(got[1].kind_str(), "forbidden-hash");
    }

    #[test]
    fn findings_are_indexed_by_sorted_path() {
        // MAINT-3
        let u = rules(&["forbidden"], &['9'], &[]);
        let r = record(
            Role::Maker,
            vec![
                file("z/ok.txt", '0'),
                file("forbidden/b.txt", '1'),
                file("m/copy.txt", '9'),
                file("a/ok.txt", '2'),
            ],
        );
        // 昇順: a/ok.txt(0), forbidden/b.txt(1), m/copy.txt(2), z/ok.txt(3)
        assert_eq!(
            check_view(&r, &u),
            Ok(vec![
                ViewFinding::ForbiddenPath { index: 1 },
                ViewFinding::ForbiddenHash { index: 2 },
            ])
        );
        let f = ViewFinding::NotAllowed { index: 7 };
        assert_eq!(f.index(), 7);
        assert_eq!(f.kind_str(), "not-allowed");
    }

    #[test]
    fn maker_with_both_forbidden_arrays_empty_is_an_error() {
        // MAINT-3
        let r = record(Role::Maker, vec![file("a", '0')]);
        assert_eq!(
            check_view(&r, &rules(&[], &[], &['0'])),
            Err(ViewError::EmptyRules)
        );
        assert!(check_view(&r, &rules(&["x"], &[], &[])).is_ok());
        assert!(check_view(&r, &rules(&[], &['1'], &[])).is_ok());
    }

    #[test]
    fn reviewer_checks_allowed_only() {
        // MAINT-3
        let u = rules(&["example"], &['0'], &['0', '1']);
        let inside = record(
            Role::Reviewer,
            vec![file("example/a.txt", '0'), file("example/b.txt", '1')],
        );
        assert_eq!(check_view(&inside, &u), Ok(vec![]));
        let outside = record(
            Role::Reviewer,
            vec![
                file("example/b.txt", '2'),
                file("example/a.txt", '0'),
                file("z", '3'),
            ],
        );
        assert_eq!(
            check_view(&outside, &u),
            Ok(vec![
                ViewFinding::NotAllowed { index: 1 },
                ViewFinding::NotAllowed { index: 2 },
            ])
        );
        assert_eq!(check_view(&record(Role::Reviewer, vec![]), &u), Ok(vec![]));
    }

    #[test]
    fn reviewer_with_empty_allowed_is_an_error() {
        // MAINT-3
        let r = record(Role::Reviewer, vec![file("a", '0')]);
        assert_eq!(
            check_view(&r, &rules(&["x"], &['1'], &[])),
            Err(ViewError::EmptyRules)
        );
    }

    #[test]
    fn maker_ignores_allowed_and_reviewer_ignores_forbidden() {
        // MAINT-3
        let files = vec![file("forbidden/x.txt", '9')];
        let u = rules(&["forbidden"], &['9'], &['9']);
        let maker = check_view(&record(Role::Maker, files.clone()), &u).unwrap();
        assert_eq!(maker.len(), 2);
        assert_eq!(check_view(&record(Role::Reviewer, files), &u), Ok(vec![]));
    }

    #[test]
    fn validation_errors_come_before_empty_rules() {
        // MAINT-3
        let bad_record = record(Role::Maker, vec![file("/a", '0')]);
        assert_eq!(
            check_view(&bad_record, &rules(&[], &[], &[])),
            Err(ViewError::InvalidValue("path"))
        );
        let good = record(Role::Maker, vec![file("a", '0')]);
        let bad_rules = ViewRules {
            schema: String::new(),
            ..rules(&[], &[], &[])
        };
        assert_eq!(
            check_view(&good, &bad_rules),
            Err(ViewError::InvalidValue("schema"))
        );
    }
}
