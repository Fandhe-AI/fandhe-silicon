//! `crates/contract/Cargo.toml` の `ash`・`cudarc`・`libloading` の宣言を固定する試験（TASK-230）。
//!
//! `ash` を静的リンクの feature（`linked`）にすると Vulkan のローダが無い環境でリンクに失敗するため、
//! `loaded` で実行時に読み込む。`cudarc` は `fallback-dynamic-loading` で CUDA のドライバを実行時に読み込む。
//! `libloading` は GL のライブラリを実行時に開く部品で、feature は `std` だけ。
//! どれも `default-features = false` で、feature の集合が期待と完全に一致することを確かめる。
//! manifest は手で字句解析せず、`cargo metadata --no-deps` の JSON（cargo が TOML を解釈した結果）を読む。
//! 判定は純粋関数 `problems` に分け、実物の JSON の該当の項目だけを変えた入力を渡す陽性対照を常設する。
//! JSON の読み取りは試験の中の小さな部品で行い、依存は足さない。device には触らない。
//! 想定外の形は黙って通さず、問題として積んで落とす。

use std::collections::BTreeSet;
use std::process::Command;

const PACKAGE: &str = "fandhe-silicon-contract";
const ASH: (&str, &[&str]) = ("ash", &["loaded", "std"]);
const CUDARC: (&str, &[&str]) = (
    "cudarc",
    &[
        "driver",
        "nvrtc",
        "cublas",
        "fallback-dynamic-loading",
        "cuda-12060",
    ],
);
const LIBLOADING: (&str, &[&str]) = ("libloading", &["std"]);
/// 宣言を固定する依存と、期待する feature の集合。
const EXPECTED: [(&str, &[&str]); 3] = [ASH, CUDARC, LIBLOADING];

/// JSON の値。数は文字列のまま持つ（この試験は数を読まない）。
#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Obj(kv) => kv.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected `{}` at byte {}", c as char, self.i))
        }
    }
    fn lit(&mut self, word: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(format!("bad literal at byte {}", self.i))
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let s = self
            .b
            .get(self.i..self.i + 4)
            .and_then(|h| std::str::from_utf8(h).ok())
            .ok_or("short \\u escape")?;
        self.i += 4;
        u32::from_str_radix(s, 16).map_err(|e| e.to_string())
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or("unterminated string")?;
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or("unterminated escape")?;
                    self.i += 1;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) {
                                if self.b.get(self.i..self.i + 2) != Some(b"\\u") {
                                    return Err("lone surrogate".into());
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xD800) << 10) + lo.wrapping_sub(0xDC00);
                            }
                            char::from_u32(cp).ok_or("bad code point")?
                        }
                        _ => return Err("bad escape".into()),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|e| e.to_string())
    }
    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match self.b.get(self.i).ok_or("unexpected end")? {
            b'{' => {
                self.i += 1;
                let mut kv = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(kv));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.eat(b':')?;
                    kv.push((k, self.value()?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(kv));
                        }
                        _ => return Err(format!("bad object at byte {}", self.i)),
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(a));
                }
                loop {
                    a.push(self.value()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(a));
                        }
                        _ => return Err(format!("bad array at byte {}", self.i)),
                    }
                }
            }
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => self.lit("true", Json::Bool(true)),
            b'f' => self.lit("false", Json::Bool(false)),
            b'n' => self.lit("null", Json::Null),
            _ => {
                let start = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                if start == self.i {
                    return Err(format!("unexpected byte at {start}"));
                }
                Ok(Json::Num(
                    String::from_utf8_lossy(&self.b[start..self.i]).into_owned(),
                ))
            }
        }
    }
}

fn parse(text: &str) -> Result<Json, String> {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.i == p.b.len() {
        Ok(v)
    } else {
        Err("trailing data".into())
    }
}

fn is_contract(p: &Json) -> bool {
    p.get("name").and_then(Json::as_str) == Some(PACKAGE)
}

/// 契約の crate の package の項目を返す。ちょうど 1 つでなければ `Err`。
fn package_mut(meta: &mut Json) -> Result<&mut Json, String> {
    let Some(Json::Arr(pkgs)) = meta.get_mut("packages") else {
        return Err("no `packages` array".into());
    };
    let mut it = pkgs.iter_mut().filter(|p| is_contract(p));
    match (it.next(), it.next()) {
        (Some(p), None) => Ok(p),
        _ => Err(format!("expected exactly one package `{PACKAGE}`")),
    }
}

/// 違反を文字列で返す。空なら宣言は期待どおり。
fn problems(meta: &Json) -> Vec<String> {
    let mut out = Vec::new();
    let found_pkgs: Vec<&Json> = meta
        .get("packages")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter(|p| is_contract(p))
        .collect();
    if found_pkgs.len() != 1 {
        return vec![format!("expected exactly one package `{PACKAGE}`")];
    }
    let pkg = found_pkgs[0];
    let deps = pkg
        .get("dependencies")
        .and_then(Json::as_arr)
        .unwrap_or(&[]);
    // 照合する名前は package 名と、`rename` で付けた別名（`vk = { package = "ash" }` など）。
    let mut aliases: BTreeSet<&str> = EXPECTED.iter().map(|(n, _)| *n).collect();
    for d in deps {
        let is_target = d
            .get("name")
            .and_then(Json::as_str)
            .is_some_and(|n| EXPECTED.iter().any(|(e, _)| *e == n));
        if let (true, Some(alias)) = (is_target, d.get("rename").and_then(Json::as_str)) {
            aliases.insert(alias);
        }
    }
    // `[features]` が依存の feature を追加指定している項目（`ash/x`・`ash?/x` など）。
    match pkg.get("features") {
        Some(Json::Obj(table)) => {
            for (feat, items) in table {
                for item in items
                    .as_arr()
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(Json::as_str)
                {
                    let (head, _) = item.split_once('/').unwrap_or((item, ""));
                    if aliases.contains(head.strip_suffix('?').unwrap_or(head))
                        && item.contains('/')
                    {
                        out.push(format!(
                            "feature `{feat}` adds a dependency feature: `{item}`"
                        ));
                    }
                }
            }
        }
        _ => out.push("no `features` table".into()),
    }
    for (name, expected) in EXPECTED {
        let found: Vec<&Json> = deps
            .iter()
            .filter(|d| d.get("name").and_then(Json::as_str) == Some(name))
            .collect();
        if found.len() != 1 {
            out.push(format!(
                "expected one `{name}` dependency, found {}",
                found.len()
            ));
            continue;
        }
        let dep = found[0];
        if dep.get("uses_default_features") != Some(&Json::Bool(false)) {
            out.push(format!("`{name}` does not set `default-features = false`"));
        }
        let Some(list) = dep.get("features").and_then(Json::as_arr) else {
            out.push(format!("`{name}` has no readable features list"));
            continue;
        };
        let set: BTreeSet<&str> = list.iter().filter_map(Json::as_str).collect();
        let want: BTreeSet<&str> = expected.iter().copied().collect();
        if set != want || set.len() != list.len() {
            out.push(format!("`{name}` features are {set:?}, expected {want:?}"));
        }
        if name == "ash" && set.contains("linked") {
            out.push("`ash` enables the static-linking feature `linked`".to_string());
        }
    }
    out
}

/// 指定の manifest を `cargo metadata --no-deps` で読む。
fn metadata_of(manifest: &std::path::Path, offline: bool) -> Json {
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["metadata", "--format-version", "1", "--no-deps"]);
    if offline {
        cmd.arg("--offline");
    }
    let out = cmd
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata starts");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    parse(std::str::from_utf8(&out.stdout).expect("utf-8")).expect("metadata parses")
}

/// 実物の契約の crate の manifest の読み取り結果。
fn real_metadata() -> Json {
    metadata_of(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")),
        false,
    )
}

/// 依存 `name` の項目へ `f` を当てた入力を返す。
fn with_dep_changed(name: &str, f: impl FnOnce(&mut Vec<(String, Json)>)) -> Json {
    let mut meta = real_metadata();
    let pkg = package_mut(&mut meta).expect("package");
    let Some(Json::Arr(deps)) = pkg.get_mut("dependencies") else {
        panic!("dependencies");
    };
    let dep = deps
        .iter_mut()
        .find(|d| d.get("name").and_then(Json::as_str) == Some(name))
        .expect("dependency");
    let Json::Obj(kv) = dep else { panic!("object") };
    f(kv);
    meta
}

fn set_key(kv: &mut [(String, Json)], key: &str, v: Json) {
    kv.iter_mut().find(|(k, _)| k == key).expect("key").1 = v;
}

fn strs(items: &[&str]) -> Json {
    Json::Arr(items.iter().map(|s| Json::Str(s.to_string())).collect())
}

/// `[features]` へ項目を足した入力を返す。
fn with_feature_item(item: &str) -> Json {
    let mut meta = real_metadata();
    let pkg = package_mut(&mut meta).expect("package");
    let Some(Json::Obj(table)) = pkg.get_mut("features") else {
        panic!("features");
    };
    table.push(("extra".into(), strs(&[item])));
    meta
}

// BUILD-7
#[test]
fn the_manifest_declares_the_dynamic_loading_features() {
    let meta = real_metadata();
    assert_eq!(problems(&meta), Vec::<String>::new());
}

#[test]
fn a_static_linking_feature_is_reported() {
    let meta = with_dep_changed("ash", |kv| {
        set_key(kv, "features", strs(&["loaded", "std", "linked"]));
    });
    assert!(!problems(&meta).is_empty());
}

#[test]
fn a_changed_cudarc_feature_set_is_reported() {
    let removed = with_dep_changed("cudarc", |kv| {
        set_key(
            kv,
            "features",
            strs(&["driver", "cublas", "fallback-dynamic-loading", "cuda-12060"]),
        );
    });
    assert!(!problems(&removed).is_empty());
    let added = with_dep_changed("cudarc", |kv| {
        set_key(
            kv,
            "features",
            strs(&[
                "driver",
                "nvrtc",
                "cublas",
                "fallback-dynamic-loading",
                "cuda-12060",
                "static-linking",
            ]),
        );
    });
    assert!(!problems(&added).is_empty());
}

#[test]
fn a_changed_libloading_feature_set_is_reported() {
    for features in [&[][..], &["std", "extra"][..]] {
        let meta = with_dep_changed("libloading", |kv| {
            set_key(kv, "features", strs(features));
        });
        assert!(!problems(&meta).is_empty(), "{features:?}");
    }
}

#[test]
fn default_features_left_on_is_reported() {
    for name in ["ash", "cudarc", "libloading"] {
        let meta = with_dep_changed(name, |kv| {
            set_key(kv, "uses_default_features", Json::Bool(true))
        });
        assert!(!problems(&meta).is_empty(), "{name}");
    }
}

#[test]
fn unreadable_shapes_are_reported() {
    let renamed = with_dep_changed("ash", |kv| {
        set_key(kv, "name", Json::Str("ash_gone".into()))
    });
    assert!(!problems(&renamed).is_empty());
    let mut twice = real_metadata();
    let pkg = package_mut(&mut twice).expect("package");
    let Some(Json::Arr(deps)) = pkg.get_mut("dependencies") else {
        panic!("dependencies");
    };
    let copy = deps
        .iter()
        .find(|d| d.get("name").and_then(Json::as_str) == Some("ash"))
        .expect("ash")
        .clone();
    deps.push(copy);
    assert!(!problems(&twice).is_empty());
    let broken = with_dep_changed("cudarc", |kv| set_key(kv, "features", Json::Null));
    assert!(!problems(&broken).is_empty());
    assert!(!problems(&Json::Null).is_empty());
}

#[test]
fn a_feature_added_through_the_features_table_is_reported() {
    for item in [
        "ash/linked",
        "ash?/linked",
        "cudarc/static-linking",
        "cudarc?/static-linking",
        "libloading/extra",
        "libloading?/extra",
    ] {
        assert!(!problems(&with_feature_item(item)).is_empty(), "{item}");
    }
}

#[test]
fn a_feature_added_through_a_renamed_dependency_is_reported() {
    for alias in ["vk", "ash_alias"] {
        let mut meta = with_dep_changed("ash", |kv| {
            set_key(kv, "rename", Json::Str(alias.into()));
        });
        let pkg = package_mut(&mut meta).expect("package");
        let Some(Json::Obj(table)) = pkg.get_mut("features") else {
            panic!("features");
        };
        table.push(("extra".into(), strs(&[&format!("{alias}/linked")])));
        assert!(!problems(&meta).is_empty(), "{alias}");
    }
}

/// cargo が見出し・文字列のエスケープを解釈した後の JSON を読むので、
/// 手書きの解析が見逃す形（`["features"]` の見出し・`/` のエスケープ）も同じ検査に届く。
#[test]
fn escaped_or_quoted_toml_forms_reach_the_same_check() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("loader_features_{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir).expect("mkdir");
    std::fs::create_dir(dir.join("src")).expect("mkdir src");
    std::fs::write(dir.join("src/lib.rs"), "").expect("lib");
    let cases = [
        "[\"features\"]\nextra = [\"ash/linked\"]\n",
        "['features']\nextra = ['ash/linked']\n",
        "[ features ]\nextra = [\"ash/linked\"]\n",
        "[features]\nextra = [\"ash\\u002flinked\"]\n",
    ];
    let head = format!(
        "[package]\nname = \"{PACKAGE}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
[dependencies]\nash = {{ version = \"=0.38.0\", optional = true, default-features = false, features = [\"loaded\", \"std\"] }}\n\n"
    );
    for body in cases {
        std::fs::write(dir.join("Cargo.toml"), format!("{head}{body}")).expect("manifest");
        let meta = metadata_of(&dir.join("Cargo.toml"), true);
        let found = problems(&meta);
        assert!(
            found
                .iter()
                .any(|p| p.contains("adds a dependency feature")),
            "{body}: {found:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
