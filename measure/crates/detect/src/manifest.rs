//! 変異体の一覧の型と、JSON の読み込み・正規の形の書き出し。
//!
//! 一覧は `Manifest` で、`validate` が欄の形と重複を検査する。`parse` は JSON を厳格に読み、
//! `Manifest::render_json` は並べ替えた 1 行の正規の形で書き出す。
//! ファイル・環境変数・時計を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1085（ポインタのみ）。

use std::collections::BTreeSet;
use std::fmt;

use measure_perf::jsonread::{self, Value};

/// 一覧の経路。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ManifestRoute {
    /// `metal`。
    Metal,
    /// `vulkan`。
    Vulkan,
    /// `cuda`。
    Cuda,
    /// `interop`。
    Interop,
}

impl ManifestRoute {
    /// 宣言の順の全値。
    pub const ALL: [Self; 4] = [Self::Metal, Self::Vulkan, Self::Cuda, Self::Interop];

    /// JSON の識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metal => "metal",
            Self::Vulkan => "vulkan",
            Self::Cuda => "cuda",
            Self::Interop => "interop",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 一覧の要素の分類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Classification {
    /// `valid`。
    Valid,
    /// `unknown`。
    Unknown,
    /// `equivalent`。
    Equivalent,
    /// `harmless`。
    Harmless,
}

impl Classification {
    /// 宣言の順の全値。
    pub const ALL: [Self; 4] = [Self::Valid, Self::Unknown, Self::Equivalent, Self::Harmless];

    /// JSON の識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Unknown => "unknown",
            Self::Equivalent => "equivalent",
            Self::Harmless => "harmless",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.as_str() == s)
    }
}

/// 一覧の要素の逸脱の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeviationKind {
    /// `rebuilt-after-freeze`。
    RebuiltAfterFreeze,
}

impl DeviationKind {
    /// JSON の識別子。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RebuiltAfterFreeze => "rebuilt-after-freeze",
        }
    }

    /// 識別子から値を引く。未知なら `None`。
    pub fn from_str_id(s: &str) -> Option<Self> {
        match s {
            "rebuilt-after-freeze" => Some(Self::RebuiltAfterFreeze),
            _ => None,
        }
    }
}

/// `files` の要素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHash {
    /// `[A-Za-z0-9._/-]` の 1〜200 字。先頭が `/` でなく、`..` の要素を含まない。
    pub path: String,
    /// 小文字 16 進 64 字。
    pub sha256: String,
}

/// `entries` の要素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `[A-Za-z0-9_-]` の 1〜32 字。一覧の中で重複しない。
    pub id: String,
    /// `id` と同じ形。
    pub class: String,
    /// 経路。
    pub route: ManifestRoute,
    /// `id` と同じ形。
    pub feature: String,
    /// 分類。
    pub classification: Classification,
    /// 小文字 16 進 64 字。
    pub diff_sha256: String,
    /// 小文字 16 進 64 字。
    pub detail_sha256: String,
    /// 真偽。
    pub review_recorded: bool,
    /// `None` または逸脱の種類。
    pub deviation: Option<DeviationKind>,
}

/// 変異体の一覧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// `[A-Za-z0-9._-]` の 1〜64 字。
    pub schema: String,
    /// `None` または `schema` と同じ形。
    pub inherited_from: Option<String>,
    /// 小文字 16 進 40 字。
    pub target_commit: String,
    /// `path` が重複しない。
    pub files: Vec<FileHash>,
    /// `None` または `schema` と同じ形。
    pub addendum_ref: Option<String>,
    /// 各要素は `id` と同じ形で、重複しない。
    pub observations: Vec<String>,
    /// 要素の `id` が重複しない。
    pub entries: Vec<Entry>,
}

/// 一覧の読み込み・検査・書き出しの失敗。入力の値は含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ManifestError {
    /// JSON として読めない（大きさ・深さ・非 ASCII・重複キーを含む）。
    InvalidJson,
    /// 頭が object でない。
    NotObject,
    /// 欠けたキー。
    MissingField(&'static str),
    /// 未知のキーがある。
    UnknownField,
    /// 型が違う欄。
    WrongType(&'static str),
    /// 形・識別子が違う欄。
    InvalidValue(&'static str),
    /// `entries` の `id` が重複している。
    DuplicateEntryId,
    /// `files` の `path` が重複している。
    DuplicateFilePath,
    /// `observations` が重複している。
    DuplicateObservation,
    /// 期待に同じ経路と分類の組が 2 つ以上ある。
    DuplicateExpectation,
    /// 件数の計算があふれた。
    Overflow,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("invalid json"),
            Self::NotObject => f.write_str("not an object"),
            Self::MissingField(n) => write!(f, "missing field: {n}"),
            Self::UnknownField => f.write_str("unknown field"),
            Self::WrongType(n) => write!(f, "wrong type: {n}"),
            Self::InvalidValue(n) => write!(f, "invalid value: {n}"),
            Self::DuplicateEntryId => f.write_str("duplicate entry id"),
            Self::DuplicateFilePath => f.write_str("duplicate file path"),
            Self::DuplicateObservation => f.write_str("duplicate observation"),
            Self::DuplicateExpectation => f.write_str("duplicate expectation"),
            Self::Overflow => f.write_str("arithmetic overflow"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// `[A-Za-z0-9._-]` の 1〜64 字。
fn is_name64(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `[A-Za-z0-9_-]` の 1〜32 字。
fn is_id32(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// 小文字 16 進のちょうど `n` 字。
fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `[A-Za-z0-9._/-]` の 1〜200 字で、先頭が `/` でなく、`..` の要素を含まない。
fn is_rel_path(s: &str) -> bool {
    (1..=200).contains(&s.len())
        && !s.starts_with('/')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !s.split('/').any(|p| p == "..")
}

impl Manifest {
    /// 欄の形と重複を検査する。最初に当たった違反を返す。
    ///
    /// 順は頭の欄（`schema`・`inherited_from`・`target_commit`・`addendum_ref`）、
    /// `files`、`observations`、`entries`。
    pub fn validate(&self) -> Result<(), ManifestError> {
        if !is_name64(&self.schema) {
            return Err(ManifestError::InvalidValue("schema"));
        }
        if self
            .inherited_from
            .as_deref()
            .is_some_and(|s| !is_name64(s))
        {
            return Err(ManifestError::InvalidValue("inherited_from"));
        }
        if !is_hex(&self.target_commit, 40) {
            return Err(ManifestError::InvalidValue("target_commit"));
        }
        if self.addendum_ref.as_deref().is_some_and(|s| !is_name64(s)) {
            return Err(ManifestError::InvalidValue("addendum_ref"));
        }
        let mut paths = BTreeSet::new();
        for f in &self.files {
            if !is_rel_path(&f.path) {
                return Err(ManifestError::InvalidValue("path"));
            }
            if !is_hex(&f.sha256, 64) {
                return Err(ManifestError::InvalidValue("sha256"));
            }
            if !paths.insert(f.path.as_str()) {
                return Err(ManifestError::DuplicateFilePath);
            }
        }
        let mut obs = BTreeSet::new();
        for o in &self.observations {
            if !is_id32(o) {
                return Err(ManifestError::InvalidValue("observations"));
            }
            if !obs.insert(o.as_str()) {
                return Err(ManifestError::DuplicateObservation);
            }
        }
        let mut ids = BTreeSet::new();
        for e in &self.entries {
            if !is_id32(&e.id) {
                return Err(ManifestError::InvalidValue("id"));
            }
            if !is_id32(&e.class) {
                return Err(ManifestError::InvalidValue("class"));
            }
            if !is_id32(&e.feature) {
                return Err(ManifestError::InvalidValue("feature"));
            }
            if !is_hex(&e.diff_sha256, 64) {
                return Err(ManifestError::InvalidValue("diff_sha256"));
            }
            if !is_hex(&e.detail_sha256, 64) {
                return Err(ManifestError::InvalidValue("detail_sha256"));
            }
            if !ids.insert(e.id.as_str()) {
                return Err(ManifestError::DuplicateEntryId);
            }
        }
        Ok(())
    }

    /// `validate` の後に、並べ替えた 1 行の正規の形で書き出す。
    ///
    /// `files` は `path`、`observations` は文字列、`entries` は `id` の昇順（バイト順）。
    /// 空白・末尾の改行を含まない。`self` は変えない。
    pub fn render_json(&self) -> Result<String, ManifestError> {
        self.validate()?;
        let mut files: Vec<&FileHash> = self.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut obs: Vec<&String> = self.observations.iter().collect();
        obs.sort();
        let mut entries: Vec<&Entry> = self.entries.iter().collect();
        entries.sort_by(|a, b| a.id.cmp(&b.id));

        let mut out = String::new();
        out.push_str("{\"schema\":");
        push_str(&mut out, &self.schema);
        out.push_str(",\"inherited_from\":");
        push_opt(&mut out, self.inherited_from.as_deref());
        out.push_str(",\"target_commit\":");
        push_str(&mut out, &self.target_commit);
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
        out.push_str("],\"addendum_ref\":");
        push_opt(&mut out, self.addendum_ref.as_deref());
        out.push_str(",\"observations\":[");
        for (i, o) in obs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_str(&mut out, o);
        }
        out.push_str("],\"entries\":[");
        for (i, e) in entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            push_str(&mut out, &e.id);
            out.push_str(",\"class\":");
            push_str(&mut out, &e.class);
            out.push_str(",\"route\":");
            push_str(&mut out, e.route.as_str());
            out.push_str(",\"feature\":");
            push_str(&mut out, &e.feature);
            out.push_str(",\"classification\":");
            push_str(&mut out, e.classification.as_str());
            out.push_str(",\"diff_sha256\":");
            push_str(&mut out, &e.diff_sha256);
            out.push_str(",\"detail_sha256\":");
            push_str(&mut out, &e.detail_sha256);
            out.push_str(",\"review_recorded\":");
            out.push_str(if e.review_recorded { "true" } else { "false" });
            out.push_str(",\"deviation\":");
            push_opt(&mut out, e.deviation.map(DeviationKind::as_str));
            out.push('}');
        }
        out.push_str("]}");
        Ok(out)
    }
}

/// 検査を通った文字列を引用符で囲んで足す（エスケープを要する文字は検査が拒む）。
fn push_str(out: &mut String, s: &str) {
    out.push('"');
    out.push_str(s);
    out.push('"');
}

fn push_opt(out: &mut String, s: Option<&str>) {
    match s {
        Some(s) => push_str(out, s),
        None => out.push_str("null"),
    }
}

/// object のキーの集合が `keys` と過不足なく一致するかを見る。
/// 未知のキーを先に、欠けたキーを `keys` の順に調べる。
fn check_keys(v: &Value, keys: &[&'static str]) -> Result<(), ManifestError> {
    let Value::Object(members) = v else {
        return Err(ManifestError::NotObject);
    };
    if members.iter().any(|(k, _)| !keys.contains(&k.as_str())) {
        return Err(ManifestError::UnknownField);
    }
    for &k in keys {
        if v.get(k).is_none() {
            return Err(ManifestError::MissingField(k));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, key: &'static str) -> Result<&'a Value, ManifestError> {
    v.get(key).ok_or(ManifestError::MissingField(key))
}

fn get_str(v: &Value, key: &'static str) -> Result<String, ManifestError> {
    field(v, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or(ManifestError::WrongType(key))
}

fn get_opt_str(v: &Value, key: &'static str) -> Result<Option<String>, ManifestError> {
    match field(v, key)? {
        Value::Null => Ok(None),
        Value::Str(s) => Ok(Some(s.clone())),
        _ => Err(ManifestError::WrongType(key)),
    }
}

fn get_array<'a>(v: &'a Value, key: &'static str) -> Result<&'a [Value], ManifestError> {
    field(v, key)?
        .as_array()
        .ok_or(ManifestError::WrongType(key))
}

fn parse_file(v: &Value) -> Result<FileHash, ManifestError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ManifestError::WrongType("files"));
    }
    check_keys(v, &["path", "sha256"])?;
    Ok(FileHash {
        path: get_str(v, "path")?,
        sha256: get_str(v, "sha256")?,
    })
}

fn parse_entry(v: &Value) -> Result<Entry, ManifestError> {
    if !matches!(v, Value::Object(_)) {
        return Err(ManifestError::WrongType("entries"));
    }
    check_keys(
        v,
        &[
            "id",
            "class",
            "route",
            "feature",
            "classification",
            "diff_sha256",
            "detail_sha256",
            "review_recorded",
            "deviation",
        ],
    )?;
    let id = get_str(v, "id")?;
    let class = get_str(v, "class")?;
    let route_id = get_str(v, "route")?;
    let feature = get_str(v, "feature")?;
    let classification_id = get_str(v, "classification")?;
    let diff_sha256 = get_str(v, "diff_sha256")?;
    let detail_sha256 = get_str(v, "detail_sha256")?;
    let review_recorded = match field(v, "review_recorded")? {
        Value::Bool(b) => *b,
        _ => return Err(ManifestError::WrongType("review_recorded")),
    };
    let deviation_id = get_opt_str(v, "deviation")?;
    let route =
        ManifestRoute::from_str_id(&route_id).ok_or(ManifestError::InvalidValue("route"))?;
    let classification = Classification::from_str_id(&classification_id)
        .ok_or(ManifestError::InvalidValue("classification"))?;
    let deviation = match deviation_id {
        None => None,
        Some(s) => {
            Some(DeviationKind::from_str_id(&s).ok_or(ManifestError::InvalidValue("deviation"))?)
        }
    };
    Ok(Entry {
        id,
        class,
        route,
        feature,
        classification,
        diff_sha256,
        detail_sha256,
        review_recorded,
        deviation,
    })
}

/// 一覧の JSON を厳格に読み、`validate` を通して返す。キーの順・要素の順は問わない。
///
/// 各 object は、未知のキー、欠けたキー（表の順）、型、形の順に見る。
/// 頭の欄の型と 3 つの配列の型を先に見てから、配列の子の要素を解析する。
pub fn parse(input: &[u8]) -> Result<Manifest, ManifestError> {
    let root = jsonread::parse(input).map_err(|_| ManifestError::InvalidJson)?;
    check_keys(
        &root,
        &[
            "schema",
            "inherited_from",
            "target_commit",
            "files",
            "addendum_ref",
            "observations",
            "entries",
        ],
    )?;
    let schema = get_str(&root, "schema")?;
    let inherited_from = get_opt_str(&root, "inherited_from")?;
    let target_commit = get_str(&root, "target_commit")?;
    let addendum_ref = get_opt_str(&root, "addendum_ref")?;
    // 親の配列の型を全部確かめてから、子の要素を解析する。
    let files_raw = get_array(&root, "files")?;
    let observations_raw = get_array(&root, "observations")?;
    let entries_raw = get_array(&root, "entries")?;
    let files = files_raw
        .iter()
        .map(parse_file)
        .collect::<Result<Vec<_>, _>>()?;
    let observations = observations_raw
        .iter()
        .map(|o| {
            o.as_str()
                .map(str::to_owned)
                .ok_or(ManifestError::WrongType("observations"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let entries = entries_raw
        .iter()
        .map(parse_entry)
        .collect::<Result<Vec<_>, _>>()?;
    let m = Manifest {
        schema,
        inherited_from,
        target_commit,
        files,
        addendum_ref,
        observations,
        entries,
    };
    m.validate()?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn entry(id: &str, route: ManifestRoute, cl: Classification) -> Entry {
        Entry {
            id: id.into(),
            class: "cls-a".into(),
            route,
            feature: "feat-x".into(),
            classification: cl,
            diff_sha256: h('0'),
            detail_sha256: h('1'),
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
                    path: "b/y.rs".into(),
                    sha256: h('1'),
                },
                FileHash {
                    path: "a/x.rs".into(),
                    sha256: h('0'),
                },
            ],
            addendum_ref: Some("add-1".into()),
            observations: vec!["o-2".into(), "o-1".into()],
            entries: vec![
                {
                    let mut e = entry("m-02", ManifestRoute::Cuda, Classification::Harmless);
                    e.review_recorded = true;
                    e.deviation = Some(DeviationKind::RebuiltAfterFreeze);
                    e
                },
                entry("m-01", ManifestRoute::Metal, Classification::Valid),
            ],
        }
    }

    fn canonical() -> String {
        let (z, o, c) = (h('0'), h('1'), "a".repeat(40));
        let parts = [
            format!("{{\"schema\":\"sch-1\",\"inherited_from\":null,\"target_commit\":\"{c}\","),
            format!("\"files\":[{{\"path\":\"a/x.rs\",\"sha256\":\"{z}\"}},"),
            format!("{{\"path\":\"b/y.rs\",\"sha256\":\"{o}\"}}],"),
            "\"addendum_ref\":\"add-1\",\"observations\":[\"o-1\",\"o-2\"],".to_string(),
            "\"entries\":[{\"id\":\"m-01\",\"class\":\"cls-a\",\"route\":\"metal\",".to_string(),
            format!("\"feature\":\"feat-x\",\"classification\":\"valid\",\"diff_sha256\":\"{z}\","),
            format!("\"detail_sha256\":\"{o}\",\"review_recorded\":false,\"deviation\":null}},"),
            "{\"id\":\"m-02\",\"class\":\"cls-a\",\"route\":\"cuda\",\"feature\":\"feat-x\","
                .to_string(),
            format!(
                "\"classification\":\"harmless\",\"diff_sha256\":\"{z}\",\"detail_sha256\":\"{o}\","
            ),
            "\"review_recorded\":true,\"deviation\":\"rebuilt-after-freeze\"}]}".to_string(),
        ];
        parts.concat()
    }

    /// 正規の JSON の文字列に置換を当てた入力を読む。
    fn parse_with(from: &str, to: &str) -> Result<Manifest, ManifestError> {
        let s = canonical();
        assert!(s.contains(from), "fixture lacks {from}");
        parse(s.replacen(from, to, 1).as_bytes())
    }

    #[test]
    fn canonical_exact() {
        let s = sample().render_json().unwrap();
        assert_eq!(s, canonical());
        assert!(!s.contains('\n') && !s.contains(' '));
    }

    #[test]
    fn round_trip_is_byte_identical() {
        let s = sample().render_json().unwrap();
        let again = parse(s.as_bytes()).unwrap().render_json().unwrap();
        assert_eq!(s, again);
    }

    #[test]
    fn render_does_not_mutate() {
        let m = sample();
        let before = m.clone();
        m.render_json().unwrap();
        assert_eq!(m, before);
    }

    #[test]
    fn input_order_is_normalized() {
        let z = h('0');
        let o = h('1');
        let c = "a".repeat(40);
        let parts = [
            "{\"entries\":[{\"deviation\":\"rebuilt-after-freeze\",\"review_recorded\":true,"
                .to_string(),
            format!(
                "\"detail_sha256\":\"{o}\",\"diff_sha256\":\"{z}\",\"classification\":\"harmless\","
            ),
            "\"feature\":\"feat-x\",\"route\":\"cuda\",\"class\":\"cls-a\",\"id\":\"m-02\"},"
                .to_string(),
            "{\"id\":\"m-01\",\"class\":\"cls-a\",\"route\":\"metal\",\"feature\":\"feat-x\","
                .to_string(),
            format!(
                "\"classification\":\"valid\",\"diff_sha256\":\"{z}\",\"detail_sha256\":\"{o}\","
            ),
            "\"review_recorded\":false,\"deviation\":null}],".to_string(),
            "\"observations\":[\"o-2\",\"o-1\"],\"addendum_ref\":\"add-1\",".to_string(),
            format!("\"files\":[{{\"sha256\":\"{o}\",\"path\":\"b/y.rs\"}},"),
            format!("{{\"path\":\"a/x.rs\",\"sha256\":\"{z}\"}}],"),
            format!("\"target_commit\":\"{c}\",\"inherited_from\":null,\"schema\":\"sch-1\"}}"),
        ];
        let shuffled = parts.concat();
        let m = parse(shuffled.as_bytes()).unwrap();
        assert_eq!(m.render_json().unwrap(), canonical());
    }

    /// 頭（`under` が `None`）または `under` 配列の先頭要素から `k` を外した JSON。
    fn without(under: Option<&str>, k: &str) -> String {
        let mut v = jsonread::parse(canonical().as_bytes()).unwrap();
        let Value::Object(m) = &mut v else { panic!() };
        match under {
            None => m.retain(|(key, _)| key != k),
            Some(u) => {
                for (_, val) in m.iter_mut().filter(|(key, _)| key == u) {
                    let Value::Array(a) = val else { panic!() };
                    let Value::Object(f) = &mut a[0] else {
                        panic!()
                    };
                    f.retain(|(kk, _)| kk != k);
                }
            }
        }
        render_value(&v)
    }

    #[test]
    fn missing_keys() {
        let head = [
            "schema",
            "inherited_from",
            "target_commit",
            "files",
            "addendum_ref",
            "observations",
            "entries",
        ];
        let file = ["path", "sha256"];
        let entry = [
            "id",
            "class",
            "route",
            "feature",
            "classification",
            "diff_sha256",
            "detail_sha256",
            "review_recorded",
            "deviation",
        ];
        for (under, keys) in [
            (None, &head[..]),
            (Some("files"), &file[..]),
            (Some("entries"), &entry[..]),
        ] {
            for k in keys {
                assert_eq!(
                    parse(without(under, k).as_bytes()),
                    Err(ManifestError::MissingField(k_static(k)))
                );
            }
        }
    }

    fn k_static(k: &str) -> &'static str {
        [
            "schema",
            "inherited_from",
            "target_commit",
            "files",
            "addendum_ref",
            "observations",
            "entries",
            "path",
            "sha256",
            "id",
            "class",
            "route",
            "feature",
            "classification",
            "diff_sha256",
            "detail_sha256",
            "review_recorded",
            "deviation",
        ]
        .into_iter()
        .find(|s| *s == k)
        .unwrap()
    }

    /// 試験用の `Value` の再書き出し（文字列は検査済みの ASCII だけ）。
    fn render_value(v: &Value) -> String {
        match v {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => n.clone(),
            Value::Str(s) => format!("\"{s}\""),
            Value::Array(a) => format!(
                "[{}]",
                a.iter().map(render_value).collect::<Vec<_>>().join(",")
            ),
            Value::Object(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("\"{k}\":{}", render_value(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }

    #[test]
    fn unknown_keys() {
        assert_eq!(
            parse_with("{\"schema\"", "{\"extra\":1,\"schema\""),
            Err(ManifestError::UnknownField)
        );
        assert_eq!(
            parse_with("{\"path\":\"a/x.rs\"", "{\"extra\":1,\"path\":\"a/x.rs\""),
            Err(ManifestError::UnknownField)
        );
        assert_eq!(
            parse_with("{\"id\":\"m-01\"", "{\"extra\":1,\"id\":\"m-01\""),
            Err(ManifestError::UnknownField)
        );
        // 未知と欠けが同時なら未知が先。
        assert_eq!(
            parse_with("\"schema\":\"sch-1\"", "\"other\":\"sch-1\""),
            Err(ManifestError::UnknownField)
        );
    }

    #[test]
    fn wrong_types() {
        let cases: [(&str, &str, &str); 5] = [
            ("\"schema\":\"sch-1\"", "\"schema\":1", "schema"),
            (
                "\"inherited_from\":null",
                "\"inherited_from\":true",
                "inherited_from",
            ),
            (
                "\"review_recorded\":false",
                "\"review_recorded\":\"true\"",
                "review_recorded",
            ),
            (
                "\"observations\":[\"o-1\"",
                "\"observations\":[1",
                "observations",
            ),
            (
                "\"addendum_ref\":\"add-1\"",
                "\"addendum_ref\":[]",
                "addendum_ref",
            ),
        ];
        for (from, to, name) in cases {
            assert_eq!(
                parse_with(from, to),
                Err(ManifestError::WrongType(k_static(name))),
                "{name}"
            );
        }
        // 頭の型の取り違えを値ごと置き換えて試す。
        let mut root = jsonread::parse(canonical().as_bytes()).unwrap();
        let swap = |root: &mut Value, key: &str, new: Value| {
            if let Value::Object(m) = root {
                for (k, v) in m.iter_mut() {
                    if k == key {
                        *v = new.clone();
                    }
                }
            }
        };
        let orig = root.clone();
        for (key, new) in [
            ("target_commit", Value::Null),
            ("files", Value::Object(vec![])),
            ("entries", Value::Null),
            ("observations", Value::Str("x".into())),
        ] {
            root = orig.clone();
            swap(&mut root, key, new);
            assert_eq!(
                parse(render_value(&root).as_bytes()),
                Err(ManifestError::WrongType(k_static(key))),
                "{key}"
            );
        }
        root = orig.clone();
        swap(
            &mut root,
            "entries",
            Value::Array(vec![Value::Str("x".into())]),
        );
        assert_eq!(
            parse(render_value(&root).as_bytes()),
            Err(ManifestError::WrongType("entries"))
        );
        root = orig;
        swap(
            &mut root,
            "files",
            Value::Array(vec![Value::Num("1".into())]),
        );
        assert_eq!(
            parse(render_value(&root).as_bytes()),
            Err(ManifestError::WrongType("files"))
        );
        assert_eq!(parse(b"[]"), Err(ManifestError::NotObject));
        assert_eq!(parse(b"1"), Err(ManifestError::NotObject));
    }

    #[test]
    fn parent_array_types_are_checked_before_children() {
        let mut root = jsonread::parse(canonical().as_bytes()).unwrap();
        if let Value::Object(m) = &mut root {
            for (k, v) in m.iter_mut() {
                match k.as_str() {
                    "files" => *v = Value::Array(vec![Value::Object(vec![])]),
                    "entries" => *v = Value::Null,
                    _ => {}
                }
            }
        }
        assert_eq!(
            parse(render_value(&root).as_bytes()),
            Err(ManifestError::WrongType("entries"))
        );
    }

    #[test]
    fn id_length_boundary() {
        let id32 = "m".repeat(32);
        assert!(parse_with("\"m-01\"", &format!("\"{id32}\"")).is_ok());
        assert_eq!(
            parse_with("\"m-01\"", &format!("\"{}\"", "m".repeat(33))),
            Err(ManifestError::InvalidValue("id"))
        );
        assert_eq!(
            parse_with("\"m-01\"", "\"\""),
            Err(ManifestError::InvalidValue("id"))
        );
    }

    #[test]
    fn schema_length_boundary() {
        assert!(parse_with("\"sch-1\"", &format!("\"{}\"", "s".repeat(64))).is_ok());
        assert_eq!(
            parse_with("\"sch-1\"", &format!("\"{}\"", "s".repeat(65))),
            Err(ManifestError::InvalidValue("schema"))
        );
    }

    #[test]
    fn path_shape() {
        for bad in ["../x", "a/../x", "/a", "a b", "a*", &"p".repeat(201)] {
            assert_eq!(
                parse_with("\"a/x.rs\"", &format!("\"{bad}\"")),
                Err(ManifestError::InvalidValue("path")),
                "{bad}"
            );
        }
        assert!(parse_with("\"a/x.rs\"", &format!("\"{}\"", "p".repeat(200))).is_ok());
        assert!(parse_with("\"a/x.rs\"", "\"a/..x/y\"").is_ok());
    }

    #[test]
    fn hex_shape() {
        let up = "A".repeat(64);
        let c = "a".repeat(40);
        assert_eq!(
            parse_with(&c, &"A".repeat(40)),
            Err(ManifestError::InvalidValue("target_commit"))
        );
        assert_eq!(
            parse_with(&c, &"a".repeat(39)),
            Err(ManifestError::InvalidValue("target_commit"))
        );
        assert_eq!(
            parse_with(&c, &"a".repeat(41)),
            Err(ManifestError::InvalidValue("target_commit"))
        );
        // `sha256` の先頭の値（`a/x.rs` の行）と各欄を順に取り違える。
        let z = h('0');
        assert_eq!(
            parse_with(
                &format!("\"sha256\":\"{z}\""),
                &format!("\"sha256\":\"{up}\"")
            ),
            Err(ManifestError::InvalidValue("sha256"))
        );
        assert_eq!(
            parse_with(
                &format!("\"diff_sha256\":\"{z}\""),
                &format!("\"diff_sha256\":\"{up}\"")
            ),
            Err(ManifestError::InvalidValue("diff_sha256"))
        );
        let o = h('1');
        assert_eq!(
            parse_with(
                &format!("\"detail_sha256\":\"{o}\""),
                &format!("\"detail_sha256\":\"{up}\"")
            ),
            Err(ManifestError::InvalidValue("detail_sha256"))
        );
    }

    #[test]
    fn unknown_enum_values() {
        assert_eq!(
            parse_with("\"route\":\"metal\"", "\"route\":\"dx12\""),
            Err(ManifestError::InvalidValue("route"))
        );
        assert_eq!(
            parse_with(
                "\"classification\":\"valid\"",
                "\"classification\":\"other\""
            ),
            Err(ManifestError::InvalidValue("classification"))
        );
        assert_eq!(
            parse_with("\"deviation\":null", "\"deviation\":\"other\""),
            Err(ManifestError::InvalidValue("deviation"))
        );
    }

    #[test]
    fn duplicates() {
        assert_eq!(
            parse_with("\"id\":\"m-02\"", "\"id\":\"m-01\""),
            Err(ManifestError::DuplicateEntryId)
        );
        assert_eq!(
            parse_with("\"path\":\"b/y.rs\"", "\"path\":\"a/x.rs\""),
            Err(ManifestError::DuplicateFilePath)
        );
        assert_eq!(
            parse_with("\"o-2\"", "\"o-1\""),
            Err(ManifestError::DuplicateObservation)
        );
        let mut m = sample();
        m.entries[0].id = "m-01".into();
        assert_eq!(m.validate(), Err(ManifestError::DuplicateEntryId));
        assert_eq!(m.render_json(), Err(ManifestError::DuplicateEntryId));
        let mut m = sample();
        m.files[0].path = "a/x.rs".into();
        assert_eq!(m.render_json(), Err(ManifestError::DuplicateFilePath));
        let mut m = sample();
        m.observations[0] = "o-1".into();
        assert_eq!(m.render_json(), Err(ManifestError::DuplicateObservation));
    }

    #[test]
    fn validate_reports_first_field() {
        let mut m = sample();
        m.schema = String::new();
        m.target_commit = "x".into();
        m.entries[0].id = String::new();
        assert_eq!(m.validate(), Err(ManifestError::InvalidValue("schema")));
        m.schema = "s".into();
        assert_eq!(
            m.validate(),
            Err(ManifestError::InvalidValue("target_commit"))
        );
        m.target_commit = "a".repeat(40);
        m.files[0].sha256 = "x".into();
        m.observations[0] = "!".into();
        assert_eq!(m.validate(), Err(ManifestError::InvalidValue("sha256")));
        m.files[0].sha256 = h('0');
        assert_eq!(
            m.validate(),
            Err(ManifestError::InvalidValue("observations"))
        );
        m.observations[0] = "o".into();
        assert_eq!(m.validate(), Err(ManifestError::InvalidValue("id")));
    }

    #[test]
    fn invalid_json() {
        assert_eq!(parse(b""), Err(ManifestError::InvalidJson));
        let s = canonical();
        assert_eq!(
            parse(format!("{s}x").as_bytes()),
            Err(ManifestError::InvalidJson)
        );
        assert_eq!(
            parse(s.replacen("sch-1", "sch-\u{e9}", 1).as_bytes()),
            Err(ManifestError::InvalidJson)
        );
        assert_eq!(
            parse(
                s.replacen("{\"schema\"", "{\"schema\":\"a\",\"schema\"", 1)
                    .as_bytes()
            ),
            Err(ManifestError::InvalidJson)
        );
        assert_eq!(
            parse(&vec![b' '; jsonread::MAX_BYTES + 1]),
            Err(ManifestError::InvalidJson)
        );
    }

    #[test]
    fn empty_collections_are_accepted() {
        let mut m = sample();
        m.files.clear();
        m.observations.clear();
        m.entries.clear();
        let s = m.render_json().unwrap();
        assert!(s.contains("\"files\":[]") && s.contains("\"observations\":[]"));
        assert!(s.ends_with("\"entries\":[]}"));
        assert_eq!(parse(s.as_bytes()).unwrap(), m);
    }

    #[test]
    fn ids_round_trip() {
        for r in ManifestRoute::ALL {
            assert_eq!(ManifestRoute::from_str_id(r.as_str()), Some(r));
        }
        for c in Classification::ALL {
            assert_eq!(Classification::from_str_id(c.as_str()), Some(c));
        }
        let d = DeviationKind::RebuiltAfterFreeze;
        assert_eq!(DeviationKind::from_str_id(d.as_str()), Some(d));
        assert_eq!(ManifestRoute::from_str_id("x"), None);
        assert_eq!(Classification::from_str_id(""), None);
        assert_eq!(DeviationKind::from_str_id("x"), None);
        assert_eq!(
            ManifestRoute::ALL.map(ManifestRoute::as_str),
            ["metal", "vulkan", "cuda", "interop"]
        );
        assert_eq!(
            Classification::ALL.map(Classification::as_str),
            ["valid", "unknown", "equivalent", "harmless"]
        );
    }

    #[test]
    fn display_is_fixed() {
        assert_eq!(ManifestError::InvalidJson.to_string(), "invalid json");
        assert_eq!(
            ManifestError::MissingField("id").to_string(),
            "missing field: id"
        );
        assert_eq!(ManifestError::WrongType("id").to_string(), "wrong type: id");
        assert_eq!(
            ManifestError::InvalidValue("id").to_string(),
            "invalid value: id"
        );
        assert_eq!(
            ManifestError::DuplicateEntryId.to_string(),
            "duplicate entry id"
        );
        let e = parse_with("\"m-01\"", "\"m 01\"").unwrap_err();
        assert!(!e.to_string().contains("m 01"));
    }
}
