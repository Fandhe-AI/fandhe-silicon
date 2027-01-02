//! 契約の crate の `default` feature と、テスト・診断専用 feature の関係の確認。
//!
//! `cargo metadata --no-deps` で契約の crate の features を読み（外部 crate なしの小さな JSON 読み取り）、
//! `default` の中身の完全一致・既定で無効な feature の不在・テスト・診断専用の 7 つが
//! `default` と本番の組の含意に入らないことを確かめる（spec TASK-226、BUILD-8・BUILD-65、本番の組は
//! BUILD-1〜BUILD-4 のポインタ）。`feature_gate_scope.rs`（TASK-233）は別の範囲として残す。
//! `cargo metadata` は有効な feature に左右されないので、どの feature の組で流しても結果は同じになる。
//! 判定は純粋関数 `violations` に分け、実物の features を 1 か所だけ変えた入力を渡す陽性対照を常設する。
//! 想定外の形は黙って通さず panic で止める。
//! feature `vulkan-shader-arith`（TASK-942）は既定で無効で、`backend-vulkan` を含意し、足した組がテスト・診断専用に届かないことも確かめる。
//! feature `backend-vulkan-portability`（TASK-1514）は中身が `backend-vulkan` だけで、既定と本番の組から届かず、
//! 足した組がテスト・診断専用に届かないことと、`build-profiles.sh` の native・wasm32 の組にあることも確かめる。

use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Stdio};

type Features = BTreeMap<String, Vec<String>>;

const PACKAGE: &str = "fandhe-silicon-contract";
const DEFAULT_EXPECTED: [&str; 3] = ["contract-core", "cpu-isa", "cpu-ops"];
const OFF_BY_DEFAULT: [&str; 11] = [
    "backend-metal",
    "backend-vulkan",
    "backend-vulkan-portability",
    "backend-cuda",
    "backend-gl",
    "graphics",
    "ext-interop",
    "native-blocking-wait",
    "vulkan-shader-arith",
    "native-handles",
    "sync-request",
];
const TEST_ONLY: [&str; 7] = [
    "test-support",
    "fault-injection",
    "artifact-inspection",
    "pvrtc-probe",
    "api-validation",
    "shader-validation",
    "hot-reload",
];
/// `scripts/build-profiles.sh` の `NATIVE_SETS` の BUILD-1〜BUILD-4 の注記がある 4 行の写し。
const PRODUCTION_SETS: [&str; 4] = [
    "contract-core,cpu-isa,cpu-ops",
    "contract-core,cpu-isa,cpu-ops,backend-metal",
    "contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics",
    "contract-core,cpu-isa,cpu-ops,backend-vulkan,backend-cuda,graphics,ext-interop",
];

/// `scripts/build-profiles.sh` の `NATIVE_SETS` にある `vulkan-shader-arith` の組（TASK-942）の写し。
const SHADER_ARITH_SET: &str =
    "contract-core,cpu-isa,cpu-ops,backend-vulkan,graphics,vulkan-shader-arith";

/// `scripts/build-profiles.sh` の `NATIVE_SETS` にある `backend-vulkan-portability` の組（TASK-1514）の写し。
const PORTABILITY_NATIVE_SET: &str = "backend-vulkan-portability";
/// 同じく `WASM_SETS` にある組の写し。
const PORTABILITY_WASM_SET: &str = "contract-core,cpu-isa,cpu-ops,backend-vulkan-portability";

// ---- 起動 ----

/// `cargo metadata --no-deps` の出力を返す。依存の解決もネットワークも要らない。
fn cargo_metadata_json() -> String {
    let out = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--manifest-path",
        ])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .stdin(Stdio::null())
        .output()
        .expect("cargo metadata must start");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("cargo metadata output must be UTF-8")
}

// ---- JSON 読み取り ----

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at {}", c as char, self.i))
        }
    }

    fn lit(&mut self, s: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Ok(v)
        } else {
            Err(format!("bad literal at {}", self.i))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match self.b.get(self.i) {
            None => Err("unexpected end".into()),
            Some(b'n') => self.lit("null", Json::Null),
            Some(b't') => self.lit("true", Json::Bool(true)),
            Some(b'f') => self.lit("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err(format!("bad array at {}", self.i)),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Object(items));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    self.eat(b':')?;
                    items.push((k, self.value()?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Object(items));
                        }
                        _ => return Err(format!("bad object at {}", self.i)),
                    }
                }
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let s = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                Ok(Json::Number(
                    String::from_utf8_lossy(&self.b[s..self.i]).into(),
                ))
            }
            Some(_) => Err(format!("unexpected byte at {}", self.i)),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .b
            .get(self.i..self.i + 4)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or_else(|| format!("bad \\u escape at {}", self.i))?;
        self.i += 4;
        Ok(h)
    }

    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or("unterminated string")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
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
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                self.eat(b'\\')?;
                                self.eat(b'u')?;
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err("bad surrogate pair".into());
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                hi
                            };
                            char::from_u32(cp).ok_or("bad code point")?
                        }
                        _ => return Err(format!("bad escape at {}", self.i)),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(c),
            }
        }
    }
}

fn parse_json(s: &str) -> Result<Json, String> {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("trailing data at {}", p.i));
    }
    Ok(v)
}

fn get<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
    match v {
        Json::Object(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// `packages[].name` がちょうど 1 件一致する package の `features` を返す。0 件・2 件以上・形の違いは panic。
fn contract_features(json: &str) -> Features {
    let root = parse_json(json).expect("metadata must be valid JSON");
    let Some(Json::Array(pkgs)) = get(&root, "packages") else {
        panic!("packages must be an array");
    };
    let hits: Vec<&Json> = pkgs
        .iter()
        .filter(|p| matches!(get(p, "name"), Some(Json::Str(n)) if n == PACKAGE))
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "exactly one package named {PACKAGE} expected"
    );
    let Some(Json::Object(feats)) = get(hits[0], "features") else {
        panic!("features must be an object");
    };
    feats
        .iter()
        .map(|(k, v)| {
            let Json::Array(items) = v else {
                panic!("feature {k} must be an array");
            };
            let list = items
                .iter()
                .map(|i| match i {
                    Json::Str(s) => s.clone(),
                    _ => panic!("feature {k} items must be strings"),
                })
                .collect();
            (k.clone(), list)
        })
        .collect()
}

// ---- 判定 ----

/// 有効化リストを辿った閉包。他の crate への転送（`/` を含む）と `dep:` は辿らない。
/// 辿る名前が宣言に無ければ `problems` に積む。
fn closure(map: &Features, roots: &[String], problems: &mut Vec<String>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<String> = roots.to_vec();
    while let Some(n) = stack.pop() {
        if n.contains('/') || n.starts_with("dep:") || !seen.insert(n.clone()) {
            continue;
        }
        match map.get(&n) {
            Some(next) => stack.extend(next.iter().cloned()),
            None => problems.push(format!("feature {n} is referenced but not declared")),
        }
    }
    seen
}

fn split_set(s: &str) -> Vec<String> {
    s.split(',').map(str::to_string).collect()
}

fn violations(map: &Features) -> Vec<String> {
    let mut v = Vec::new();
    for n in OFF_BY_DEFAULT.iter().chain(TEST_ONLY.iter()) {
        if !map.contains_key(*n) {
            v.push(format!("feature {n} is not declared"));
        }
    }
    let Some(default) = map.get("default") else {
        v.push("default is not declared".into());
        return v;
    };
    let got: BTreeSet<&str> = default.iter().map(String::as_str).collect();
    let want: BTreeSet<&str> = DEFAULT_EXPECTED.into_iter().collect();
    if got != want || default.len() != DEFAULT_EXPECTED.len() {
        v.push(format!("default must be exactly {want:?}, got {default:?}"));
    }
    let mut scopes: Vec<(String, Vec<String>)> = vec![("default".into(), default.clone())];
    for s in PRODUCTION_SETS {
        scopes.push((format!("production set {s}"), split_set(s)));
    }
    for (label, roots) in &scopes {
        let reach = closure(map, roots, &mut v);
        let forbidden: &[&str] = if label == "default" {
            &[&OFF_BY_DEFAULT[..], &TEST_ONLY[..]].concat()
        } else {
            &TEST_ONLY
        };
        for f in forbidden {
            if reach.contains(*f) {
                v.push(format!("{f} is reachable from {label}"));
            }
        }
    }
    // vulkan-shader-arith は本番の組の含意に入らず、backend-vulkan を含意し、足した組はテスト・診断専用に届かない。
    let reach = closure(map, &split_set(SHADER_ARITH_SET), &mut v);
    for f in TEST_ONLY {
        if reach.contains(f) {
            v.push(format!("{f} is reachable from the vulkan-shader-arith set"));
        }
    }
    match map.get("vulkan-shader-arith") {
        Some(l) if l.iter().any(|i| i == "backend-vulkan") => {}
        _ => v.push("vulkan-shader-arith must require backend-vulkan".into()),
    }
    // backend-vulkan-portability は backend-vulkan の有効化だけで依存を足さず、足した組はテスト・診断専用に届かない。
    match map.get("backend-vulkan-portability") {
        Some(l) if l == &["backend-vulkan"] => {}
        _ => v.push(r#"backend-vulkan-portability must be exactly ["backend-vulkan"]"#.into()),
    }
    let reach = closure(map, &split_set(PORTABILITY_WASM_SET), &mut v);
    for f in TEST_ONLY {
        if reach.contains(f) {
            v.push(format!(
                "{f} is reachable from the backend-vulkan-portability set"
            ));
        }
    }
    for (label, roots) in &scopes {
        let reach = closure(map, roots, &mut Vec::new());
        for f in [
            "vulkan-shader-arith",
            "native-handles",
            "backend-vulkan-portability",
        ] {
            if reach.contains(f) {
                v.push(format!("{f} is reachable from {label}"));
            }
        }
    }
    // 背後実装の feature は sync-request に届き、CPU だけの本番の組（PRODUCTION_SETS の先頭）は届かない。
    for name in map.keys().filter(|n| n.starts_with("backend-")) {
        let roots = [name.clone()];
        if !closure(map, &roots, &mut Vec::new()).contains("sync-request") {
            v.push(format!("{name} must reach sync-request"));
        }
    }
    if closure(map, &split_set(PRODUCTION_SETS[0]), &mut Vec::new()).contains("sync-request") {
        v.push("sync-request is reachable from the CPU-only production set".into());
    }
    match map.get("artifact-inspection") {
        Some(l) if l.iter().any(|i| i == "backend-metal") => {}
        _ => v.push("artifact-inspection must require backend-metal".into()),
    }
    match map.get("pvrtc-probe") {
        Some(l) if l.iter().any(|i| i == "backend-metal") => {}
        _ => v.push("pvrtc-probe must require backend-metal".into()),
    }
    v
}

/// `name=(` から `)` までの行の、引用符の中身を返す。開始行が 1 つでない・閉じていない・引用符が無い行は失敗。
fn script_array<'a>(text: &'a str, name: &str) -> Result<Vec<&'a str>, String> {
    let open = format!("{name}=(");
    let mut lines = text.lines().map(str::trim);
    if lines.clone().filter(|l| *l == open).count() != 1 {
        return Err(format!("expected exactly one {open} line"));
    }
    lines.find(|l| *l == open);
    let mut sets = Vec::new();
    for line in lines {
        if line == ")" {
            return Ok(sets);
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let set = line
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .ok_or_else(|| format!("no quoted set in line: {line}"))?;
        sets.push(set.0);
    }
    Err(format!("{name} is not closed"))
}

/// `backend-vulkan-portability` の組が、各区画にちょうど 1 行あるかの違反。
fn portability_set_problems(script: &str) -> Vec<String> {
    let mut v = Vec::new();
    for (name, want) in [
        ("NATIVE_SETS", PORTABILITY_NATIVE_SET),
        ("WASM_SETS", PORTABILITY_WASM_SET),
    ] {
        match script_array(script, name) {
            Ok(sets) => {
                let n = sets.iter().filter(|s| **s == want).count();
                if n != 1 {
                    v.push(format!("{want} appears {n} times in {name}"));
                }
            }
            Err(e) => v.push(e),
        }
    }
    v
}

// ---- 試験 ----

fn real() -> Features {
    contract_features(&cargo_metadata_json())
}

#[test]
fn real_manifest_has_no_violations() {
    let v = violations(&real());
    assert!(v.is_empty(), "violations: {v:#?}");
}

#[test]
fn production_sets_match_build_profiles_script() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/build-profiles.sh"
    );
    let text = std::fs::read_to_string(path).expect("build-profiles.sh must be readable");
    for (n, want) in PRODUCTION_SETS.iter().enumerate() {
        let tag = format!("# spec BUILD-{}", n + 1);
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| l.trim_end().ends_with(&tag))
            .collect();
        assert_eq!(lines.len(), 1, "exactly one line tagged {tag} expected");
        let inner = lines[0]
            .split('"')
            .nth(1)
            .unwrap_or_else(|| panic!("no quoted set on line: {}", lines[0]));
        assert_eq!(inner, *want, "set for {tag} differs");
    }
}

#[test]
fn build_profiles_script_has_one_shader_arith_set() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/build-profiles.sh"
    );
    let text = std::fs::read_to_string(path).expect("build-profiles.sh must be readable");
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("# spec TASK-220") && l.contains("vulkan-shader-arith"))
        .collect();
    assert_eq!(
        lines.len(),
        1,
        "exactly one TASK-220 shader-arith line expected"
    );
    assert_eq!(lines[0].split('"').nth(1), Some(SHADER_ARITH_SET));
}

fn real_script() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/build-profiles.sh"
    ))
    .expect("build-profiles.sh must be readable")
}

#[test]
fn build_profiles_script_has_portability_sets() {
    let v = portability_set_problems(&real_script());
    assert!(v.is_empty(), "violations: {v:#?}");
}

#[test]
fn script_array_rejects_malformed_inputs() {
    for bad in [
        "nothing\n",
        "A=(\nA=(\n)\n",
        "A=(\n  \"a\"\n",
        "A=(\n  bare\n)\n",
    ] {
        assert!(script_array(bad, "A").is_err(), "must reject: {bad}");
    }
    assert_eq!(
        script_array("x\nA=(\n  # c\n\n  \"a,b\"  # note\n)\n", "A"),
        Ok(vec!["a,b"])
    );
}

#[test]
fn control_portability_set_removed_or_moved_in_script() {
    let script = real_script();
    for (name, set, other) in [
        ("NATIVE_SETS", PORTABILITY_NATIVE_SET, "WASM_SETS"),
        ("WASM_SETS", PORTABILITY_WASM_SET, "NATIVE_SETS"),
    ] {
        let line = script
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("\"{set}\"")))
            .unwrap_or_else(|| panic!("{name} row must exist"));
        let row = format!("{line}\n");
        let removed = script.replacen(&row, "", 1);
        assert_ne!(removed, script, "mutation must change the text");
        let open = format!("{other}=(\n");
        let moved = removed.replacen(&open, &format!("{open}{row}"), 1);
        assert_ne!(moved, removed, "mutation must change the text");
        let duplicated = script.replacen(&row, &row.repeat(2), 1);
        assert_ne!(duplicated, script, "mutation must change the text");
        for (text, n) in [(removed, 0), (moved, 0), (duplicated, 2)] {
            let want = format!("{set} appears {n} times in {name}");
            assert!(portability_set_problems(&text).contains(&want), "{want}");
        }
    }
}

#[test]
fn json_reader_handles_nesting_and_escapes() {
    let j = parse_json(
        r#" {"a":[1,-2.5e3,true,false,null,{"b":"x\"\\\/\b\f\n\r\t\u0041\ud83d\ude00"}],"c":{}} "#,
    )
    .expect("valid");
    let Some(Json::Array(a)) = get(&j, "a") else {
        panic!()
    };
    assert_eq!(a.len(), 6);
    assert_eq!(a[1], Json::Number("-2.5e3".into()));
    assert_eq!(
        get(&a[5], "b"),
        Some(&Json::Str("x\"\\/\u{8}\u{c}\n\r\tA\u{1F600}".into()))
    );
    assert_eq!(get(&j, "c"), Some(&Json::Object(vec![])));
}

#[test]
fn json_reader_rejects_malformed_input() {
    for bad in [
        "{",
        "[1,",
        "{\"a\":1} x",
        "\"abc",
        "{\"a\" 1}",
        "[1 2]",
        "\"\\ud83d\"",
        "tru",
    ] {
        assert!(parse_json(bad).is_err(), "must reject: {bad}");
    }
}

fn pkg(name: &str, feat: &str) -> String {
    format!(r#"{{"name":"{name}","features":{{{feat}}}}}"#)
}

#[test]
fn contract_features_picks_the_named_package() {
    let json = format!(
        r#"{{"packages":[{},{}]}}"#,
        pkg("other", r#""x":["y"]"#),
        pkg(PACKAGE, r#""default":["a"],"a":[]"#)
    );
    let m = contract_features(&json);
    assert_eq!(m.len(), 2);
    assert_eq!(m["default"], vec!["a".to_string()]);
}

#[test]
#[should_panic(expected = "exactly one package")]
fn contract_features_panics_without_the_package() {
    contract_features(&format!(r#"{{"packages":[{}]}}"#, pkg("other", "")));
}

#[test]
#[should_panic(expected = "exactly one package")]
fn contract_features_panics_with_duplicate_packages() {
    let p = pkg(PACKAGE, "");
    contract_features(&format!(r#"{{"packages":[{p},{p}]}}"#));
}

#[test]
#[should_panic(expected = "items must be strings")]
fn contract_features_panics_on_non_string_items() {
    contract_features(&format!(
        r#"{{"packages":[{}]}}"#,
        pkg(PACKAGE, r#""a":[1]"#)
    ));
}

// ---- 陽性対照（実物の features を 1 か所だけ変えると落ちること） ----

fn assert_caught(mutate: impl FnOnce(&mut Features), what: &str) {
    let mut m = real();
    mutate(&mut m);
    assert!(!violations(&m).is_empty(), "not caught: {what}");
}

/// 違反の中に `expected` で始まるものがあることを確かめる（別の判定だけで通らないようにする）。
fn assert_reports(mutate: impl FnOnce(&mut Features), expected: &str) {
    let mut m = real();
    mutate(&mut m);
    let v = violations(&m);
    assert!(
        v.iter().any(|s| s.starts_with(expected)),
        "not reported: {expected}: {v:#?}"
    );
}

#[test]
fn control_off_by_default_feature_added_to_default() {
    for f in OFF_BY_DEFAULT {
        assert_caught(|m| m.get_mut("default").unwrap().push(f.into()), f);
    }
}

#[test]
fn control_test_only_feature_added_to_default() {
    for f in TEST_ONLY {
        assert_caught(|m| m.get_mut("default").unwrap().push(f.into()), f);
    }
}

#[test]
fn control_test_only_feature_implied_through_default() {
    assert_caught(
        |m| m.get_mut("cpu-ops").unwrap().push("fault-injection".into()),
        "cpu-ops -> fault-injection",
    );
}

#[test]
fn control_test_only_feature_implied_through_production_sets() {
    assert_caught(
        |m| {
            m.get_mut("backend-vulkan")
                .unwrap()
                .push("test-support".into())
        },
        "backend-vulkan -> test-support",
    );
    assert_caught(
        |m| {
            m.get_mut("backend-metal")
                .unwrap()
                .push("artifact-inspection".into())
        },
        "backend-metal -> artifact-inspection",
    );
    assert_caught(
        |m| {
            m.get_mut("backend-metal")
                .unwrap()
                .push("pvrtc-probe".into())
        },
        "backend-metal -> pvrtc-probe",
    );
    assert_caught(
        |m| {
            m.get_mut("backend-vulkan")
                .unwrap()
                .push("api-validation".into())
        },
        "backend-vulkan -> api-validation",
    );
    assert_caught(
        |m| {
            m.get_mut("backend-metal")
                .unwrap()
                .push("shader-validation".into())
        },
        "backend-metal -> shader-validation",
    );
    assert_caught(
        |m| {
            m.get_mut("backend-metal")
                .unwrap()
                .push("hot-reload".into())
        },
        "backend-metal -> hot-reload",
    );
}

#[test]
fn control_artifact_inspection_loses_backend_metal() {
    assert_caught(
        |m| m.get_mut("artifact-inspection").unwrap().clear(),
        "artifact-inspection emptied",
    );
}

#[test]
fn control_pvrtc_probe_loses_backend_metal() {
    assert_caught(
        |m| m.get_mut("pvrtc-probe").unwrap().clear(),
        "pvrtc-probe emptied",
    );
}

#[test]
fn control_default_removed_or_shrunk() {
    assert_caught(|m| drop(m.remove("default")), "default removed");
    assert_caught(
        |m| m.get_mut("default").unwrap().retain(|i| i != "cpu-ops"),
        "cpu-ops dropped from default",
    );
}

#[test]
fn control_gated_feature_removed() {
    assert_caught(|m| drop(m.remove("graphics")), "graphics removed");
    assert_caught(|m| drop(m.remove("test-support")), "test-support removed");
}

#[test]
fn control_shader_arith_implied_by_backend_vulkan() {
    assert_caught(
        |m| {
            m.get_mut("backend-vulkan")
                .unwrap()
                .push("vulkan-shader-arith".into())
        },
        "backend-vulkan -> vulkan-shader-arith",
    );
}

#[test]
fn control_shader_arith_reaches_test_only_feature() {
    assert_caught(
        |m| {
            m.get_mut("vulkan-shader-arith")
                .unwrap()
                .push("test-support".into())
        },
        "vulkan-shader-arith -> test-support",
    );
}

#[test]
fn control_shader_arith_loses_backend_vulkan() {
    assert_caught(
        |m| m.get_mut("vulkan-shader-arith").unwrap().clear(),
        "vulkan-shader-arith emptied",
    );
}

#[test]
fn control_native_handles_implied_by_production_set_member() {
    assert_caught(
        |m| {
            m.get_mut("backend-metal")
                .unwrap()
                .push("native-handles".into())
        },
        "backend-metal -> native-handles",
    );
}

#[test]
fn control_backend_feature_loses_sync_request() {
    assert_caught(
        |m| {
            m.get_mut("backend-gl")
                .unwrap()
                .retain(|i| i != "sync-request")
        },
        "backend-gl without sync-request",
    );
}

#[test]
fn control_sync_request_implied_by_cpu_only_set() {
    let mut m = real();
    m.get_mut("cpu-ops").unwrap().push("sync-request".into());
    assert!(
        violations(&m)
            .contains(&"sync-request is reachable from the CPU-only production set".to_string())
    );
}

#[test]
fn control_portability_feature_is_not_exactly_backend_vulkan() {
    let want = r#"backend-vulkan-portability must be exactly ["backend-vulkan"]"#;
    assert_reports(
        |m| {
            m.get_mut("backend-vulkan-portability")
                .unwrap()
                .push("dep:libloading".into())
        },
        want,
    );
    assert_reports(
        |m| m.get_mut("backend-vulkan-portability").unwrap().clear(),
        want,
    );
}

#[test]
fn control_portability_implied_by_production_set_member() {
    assert_reports(
        |m| {
            m.get_mut("backend-vulkan")
                .unwrap()
                .push("backend-vulkan-portability".into())
        },
        "backend-vulkan-portability is reachable from production set",
    );
}

#[test]
fn control_portability_implied_through_default() {
    assert_reports(
        |m| {
            m.get_mut("cpu-ops")
                .unwrap()
                .push("backend-vulkan-portability".into())
        },
        "backend-vulkan-portability is reachable from default",
    );
}

#[test]
fn control_portability_reaches_test_only_feature() {
    assert_reports(
        |m| {
            m.get_mut("backend-vulkan-portability")
                .unwrap()
                .push("test-support".into())
        },
        "test-support is reachable from the backend-vulkan-portability set",
    );
}
