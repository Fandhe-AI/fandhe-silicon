//! 一覧の SHA-256 と、凍結の記録の型・JSON の書き出し・読み込み・照らし。
//!
//! `manifest_digest` は一覧の正規の形のバイト列の SHA-256 を返す。
//! `freeze` は一覧から記録を作り、`verify` は記録と一覧を照らす。
//! ファイル・環境変数・時計・乱数を使わない。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1085（ポインタのみ）。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use measure_perf::jsonread::{self, Value};

use crate::manifest::{Manifest, ManifestError};

/// 凍結の記録の失敗。入力の値は含めない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FreezeError {
    /// 一覧の検査の失敗。
    Manifest(ManifestError),
    /// JSON として読めない。
    InvalidJson,
    /// 頭が object でない。
    NotObject,
    /// 欠けたキー。
    MissingField(&'static str),
    /// 未知のキーがある。
    UnknownField,
    /// 型が違う欄。
    WrongType(&'static str),
    /// 形・範囲が違う欄。
    InvalidValue(&'static str),
    /// 一覧の SHA-256 が記録と違う。
    DigestMismatch,
}

impl fmt::Display for FreezeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::InvalidJson => f.write_str("invalid json"),
            Self::NotObject => f.write_str("not an object"),
            Self::MissingField(n) => write!(f, "missing field: {n}"),
            Self::UnknownField => f.write_str("unknown field"),
            Self::WrongType(n) => write!(f, "wrong type: {n}"),
            Self::InvalidValue(n) => write!(f, "invalid value: {n}"),
            Self::DigestMismatch => f.write_str("digest mismatch"),
        }
    }
}

impl std::error::Error for FreezeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Manifest(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ManifestError> for FreezeError {
    fn from(e: ManifestError) -> Self {
        Self::Manifest(e)
    }
}

/// 凍結の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeRecord {
    /// 一覧の SHA-256。小文字 16 進 64 字。
    pub manifest_sha256: String,
    /// 呼び手が渡す値。
    pub seed: u64,
    /// 小文字 16 進 64 字。
    pub harness_sha256: String,
    /// `YYYY-MM-DD`。月は 01〜12、日は 01〜31 の範囲だけを見る。
    pub frozen_on: String,
}

/// 32 バイトを小文字 16 進 64 字にする。
fn to_hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for b in bytes {
        for nibble in [b >> 4, b & 0x0f] {
            out.push(char::from_digit(u32::from(nibble), 16).unwrap_or('0'));
        }
    }
    out
}

/// 一覧の正規の形のバイト列の SHA-256 を、小文字 16 進 64 字で返す。
///
/// 一覧が `validate` を通らなければ、その失敗を返す。
pub fn manifest_digest(m: &Manifest) -> Result<String, ManifestError> {
    let json = m.render_json()?;
    Ok(to_hex(&sha256_bytes(json.as_bytes())))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `YYYY-MM-DD` の形。月日は範囲だけを見る。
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

fn check_harness_and_date(harness_sha256: &str, frozen_on: &str) -> Result<(), FreezeError> {
    if !is_hex64(harness_sha256) {
        return Err(FreezeError::InvalidValue("harness_sha256"));
    }
    if !is_date(frozen_on) {
        return Err(FreezeError::InvalidValue("frozen_on"));
    }
    Ok(())
}

impl FreezeRecord {
    /// 記録の形を検査する。
    fn check_shape(&self) -> Result<(), FreezeError> {
        if !is_hex64(&self.manifest_sha256) {
            return Err(FreezeError::InvalidValue("manifest_sha256"));
        }
        check_harness_and_date(&self.harness_sha256, &self.frozen_on)
    }

    /// 形を検査してから 1 行で書き出す。空白と末尾の改行を含まない。
    pub fn render_json(&self) -> Result<String, FreezeError> {
        self.check_shape()?;
        Ok(format!(
            "{{\"manifest_sha256\":\"{}\",\"seed\":{},\"harness_sha256\":\"{}\",\"frozen_on\":\"{}\"}}",
            self.manifest_sha256, self.seed, self.harness_sha256, self.frozen_on
        ))
    }
}

const KEYS: [&str; 4] = ["manifest_sha256", "seed", "harness_sha256", "frozen_on"];

fn get_str(v: &Value, key: &'static str) -> Result<String, FreezeError> {
    v.get(key)
        .ok_or(FreezeError::MissingField(key))?
        .as_str()
        .map(str::to_owned)
        .ok_or(FreezeError::WrongType(key))
}

/// 記録の JSON を読む。キーの順は問わない。
///
/// 未知のキーを先に、欠けたキーを表の順に見て、型、形の順に検査する。
pub fn parse(input: &[u8]) -> Result<FreezeRecord, FreezeError> {
    let v = jsonread::parse(input).map_err(|_| FreezeError::InvalidJson)?;
    let Value::Object(members) = &v else {
        return Err(FreezeError::NotObject);
    };
    if members.iter().any(|(k, _)| !KEYS.contains(&k.as_str())) {
        return Err(FreezeError::UnknownField);
    }
    for k in KEYS {
        if v.get(k).is_none() {
            return Err(FreezeError::MissingField(k));
        }
    }
    let manifest_sha256 = get_str(&v, "manifest_sha256")?;
    let harness_sha256 = get_str(&v, "harness_sha256")?;
    let frozen_on = get_str(&v, "frozen_on")?;
    let seed = match v.get("seed") {
        Some(n @ Value::Num(_)) => n.as_u64().ok_or(FreezeError::InvalidValue("seed"))?,
        _ => return Err(FreezeError::WrongType("seed")),
    };
    let record = FreezeRecord {
        manifest_sha256,
        seed,
        harness_sha256,
        frozen_on,
    };
    record.check_shape()?;
    Ok(record)
}

/// 一覧から記録を作る。
///
/// 一覧の検査、`harness_sha256` の形、`frozen_on` の形の順に見る。
pub fn freeze(
    m: &Manifest,
    seed: u64,
    harness_sha256: &str,
    frozen_on: &str,
) -> Result<FreezeRecord, FreezeError> {
    let manifest_sha256 = manifest_digest(m)?;
    check_harness_and_date(harness_sha256, frozen_on)?;
    Ok(FreezeRecord {
        manifest_sha256,
        seed,
        harness_sha256: harness_sha256.to_owned(),
        frozen_on: frozen_on.to_owned(),
    })
}

/// 記録と一覧を照らす。
///
/// 一覧の検査、記録の形の検査、SHA-256 の比べの順に見る。
pub fn verify(m: &Manifest, record: &FreezeRecord) -> Result<(), FreezeError> {
    let digest = manifest_digest(m)?;
    record.check_shape()?;
    if digest == record.manifest_sha256 {
        Ok(())
    } else {
        Err(FreezeError::DigestMismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Classification, DeviationKind, Entry, FileHash, ManifestRoute};

    const H0: &str = "0000000000000000000000000000000000000000000000000000000000000000";
    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn sample() -> Manifest {
        Manifest {
            schema: "sch-1".into(),
            inherited_from: None,
            target_commit: "a".repeat(40),
            files: vec![
                FileHash {
                    path: "b/y.txt".into(),
                    sha256: H1.into(),
                },
                FileHash {
                    path: "a/x.txt".into(),
                    sha256: H0.into(),
                },
            ],
            addendum_ref: None,
            observations: vec!["obs-2".into(), "obs-1".into()],
            entries: vec![
                Entry {
                    id: "m-02".into(),
                    class: "cls-a".into(),
                    route: ManifestRoute::Cuda,
                    feature: "feat-x".into(),
                    classification: Classification::Harmless,
                    diff_sha256: H1.into(),
                    detail_sha256: H0.into(),
                    review_recorded: true,
                    deviation: Some(DeviationKind::RebuiltAfterFreeze),
                },
                Entry {
                    id: "m-01".into(),
                    class: "cls-a".into(),
                    route: ManifestRoute::Metal,
                    feature: "feat-x".into(),
                    classification: Classification::Valid,
                    diff_sha256: H0.into(),
                    detail_sha256: H1.into(),
                    review_recorded: false,
                    deviation: None,
                },
            ],
        }
    }

    const CANONICAL: &str = concat!(
        "{\"schema\":\"sch-1\",\"inherited_from\":null,",
        "\"target_commit\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",",
        "\"files\":[{\"path\":\"a/x.txt\",\"sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\"},",
        "{\"path\":\"b/y.txt\",\"sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\"}],",
        "\"addendum_ref\":null,\"observations\":[\"obs-1\",\"obs-2\"],",
        "\"entries\":[{\"id\":\"m-01\",\"class\":\"cls-a\",\"route\":\"metal\",\"feature\":\"feat-x\",",
        "\"classification\":\"valid\",",
        "\"diff_sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\",",
        "\"detail_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",",
        "\"review_recorded\":false,\"deviation\":null},",
        "{\"id\":\"m-02\",\"class\":\"cls-a\",\"route\":\"cuda\",\"feature\":\"feat-x\",",
        "\"classification\":\"harmless\",",
        "\"diff_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",",
        "\"detail_sha256\":\"0000000000000000000000000000000000000000000000000000000000000000\",",
        "\"review_recorded\":true,\"deviation\":\"rebuilt-after-freeze\"}]}"
    );
    const CANONICAL_SHA256: &str =
        "18b85ed20bafcde924216ce250b96ddf678ee858de79b3ade19a80c62ab591db";

    #[test]
    fn canonical_form_matches_literal() {
        assert_eq!(sample().render_json().unwrap(), CANONICAL);
    }

    #[test]
    fn literal_bytes_hash_to_fixed_value() {
        assert_eq!(
            to_hex(&sha256_bytes(CANONICAL.as_bytes())),
            CANONICAL_SHA256
        );
    }

    #[test]
    fn digest_matches_fixed_value() {
        assert_eq!(manifest_digest(&sample()).unwrap(), CANONICAL_SHA256);
    }

    #[test]
    fn digest_ignores_input_order() {
        let mut m = sample();
        m.files.reverse();
        m.observations.reverse();
        m.entries.reverse();
        assert_eq!(manifest_digest(&m).unwrap(), CANONICAL_SHA256);
    }

    fn flip(h: &str) -> String {
        if h == H0 { H1.into() } else { H0.into() }
    }

    #[test]
    fn digest_changes_for_every_field() {
        let base = manifest_digest(&sample()).unwrap();
        let mut variants: Vec<(&str, Manifest)> = Vec::new();
        let mut push = |name, f: &dyn Fn(&mut Manifest)| {
            let mut m = sample();
            f(&mut m);
            variants.push((name, m));
        };
        push("schema", &|m| m.schema = "sch-2".into());
        push("inherited_from", &|m| {
            m.inherited_from = Some("sch-0".into())
        });
        push("target_commit", &|m| m.target_commit = "b".repeat(40));
        push("addendum_ref", &|m| m.addendum_ref = Some("add-1".into()));
        push("file path", &|m| m.files[0].path = "c/z.txt".into());
        push("file sha", &|m| {
            m.files[0].sha256 = flip(&m.files[0].sha256)
        });
        push("file added", &|m| {
            m.files.push(FileHash {
                path: "c/z.txt".into(),
                sha256: H0.into(),
            })
        });
        push("file removed", &|m| {
            m.files.pop();
        });
        push("observation", &|m| m.observations[0] = "obs-3".into());
        push("observation added", &|m| {
            m.observations.push("obs-3".into())
        });
        push("observation removed", &|m| {
            m.observations.pop();
        });
        push("id", &|m| m.entries[0].id = "m-03".into());
        push("class", &|m| m.entries[0].class = "cls-b".into());
        push("route", &|m| m.entries[0].route = ManifestRoute::Vulkan);
        push("feature", &|m| m.entries[0].feature = "feat-y".into());
        push("classification", &|m| {
            m.entries[0].classification = Classification::Unknown
        });
        push("diff_sha256", &|m| {
            m.entries[0].diff_sha256 = flip(&m.entries[0].diff_sha256)
        });
        push("detail_sha256", &|m| {
            m.entries[0].detail_sha256 = flip(&m.entries[0].detail_sha256)
        });
        push("review_recorded", &|m| {
            m.entries[0].review_recorded = !m.entries[0].review_recorded
        });
        push("deviation", &|m| m.entries[0].deviation = None);
        push("deviation set", &|m| {
            m.entries[1].deviation = Some(DeviationKind::RebuiltAfterFreeze)
        });
        push("entry added", &|m| {
            let mut e = m.entries[0].clone();
            e.id = "m-09".into();
            m.entries.push(e);
        });
        push("entry removed", &|m| {
            m.entries.pop();
        });
        for (name, m) in &variants {
            assert_ne!(manifest_digest(m).unwrap(), base, "{name}");
        }
    }

    fn rec() -> FreezeRecord {
        freeze(&sample(), 42, H1, "2000-01-31").unwrap()
    }

    #[test]
    fn freeze_then_verify_passes() {
        let r = rec();
        assert_eq!(r.manifest_sha256, CANONICAL_SHA256);
        assert_eq!(verify(&sample(), &r), Ok(()));
        let mut reordered = sample();
        reordered.entries.reverse();
        assert_eq!(verify(&reordered, &r), Ok(()));
    }

    #[test]
    fn verify_detects_changes() {
        let r = rec();
        let mut m = sample();
        m.entries[0].review_recorded = !m.entries[0].review_recorded;
        assert_eq!(verify(&m, &r), Err(FreezeError::DigestMismatch));
        let mut r3 = r;
        let last = r3.manifest_sha256.pop().unwrap();
        r3.manifest_sha256.push(if last == '0' { '1' } else { '0' });
        assert_eq!(verify(&sample(), &r3), Err(FreezeError::DigestMismatch));
    }

    #[test]
    fn freeze_rejects_bad_harness() {
        for bad in ["A".repeat(64).as_str(), &H1[..63], &format!("{H1}1"), ""] {
            assert_eq!(
                freeze(&sample(), 1, bad, "2000-01-01"),
                Err(FreezeError::InvalidValue("harness_sha256")),
                "{bad}"
            );
        }
    }

    #[test]
    fn freeze_date_boundaries() {
        for bad in [
            "2000-13-01",
            "2000-00-01",
            "2000-01-32",
            "2000-01-00",
            "2000-1-01",
            "2000-01-1",
            "2000/01/01",
            "20000101",
            "2000-01-0a",
            "a000-01-01",
            "2000-01-011",
            "+000-01-01",
        ] {
            assert_eq!(
                freeze(&sample(), 1, H1, bad),
                Err(FreezeError::InvalidValue("frozen_on")),
                "{bad}"
            );
        }
        for ok in ["2000-02-31", "0000-01-01", "9999-12-31"] {
            assert!(freeze(&sample(), 1, H1, ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn freeze_rejects_bad_manifest() {
        let mut m = sample();
        m.schema = String::new();
        assert_eq!(
            freeze(&m, 1, H1, "2000-01-01"),
            Err(FreezeError::Manifest(ManifestError::InvalidValue("schema")))
        );
    }

    #[test]
    fn verify_order_of_checks() {
        let mut m = sample();
        m.schema = String::new();
        let mut bad = rec();
        bad.frozen_on = "bad".into();
        assert!(matches!(verify(&m, &bad), Err(FreezeError::Manifest(_))));
        assert_eq!(
            verify(&sample(), &bad),
            Err(FreezeError::InvalidValue("frozen_on"))
        );
        bad.manifest_sha256 = "x".into();
        assert_eq!(
            verify(&sample(), &bad),
            Err(FreezeError::InvalidValue("manifest_sha256"))
        );
    }

    #[test]
    fn record_json_round_trip() {
        let r = rec();
        let json = r.render_json().unwrap();
        let expect = format!(
            "{{\"manifest_sha256\":\"{CANONICAL_SHA256}\",\"seed\":42,\"harness_sha256\":\"{H1}\",\"frozen_on\":\"2000-01-31\"}}"
        );
        assert_eq!(json, expect);
        let back = parse(json.as_bytes()).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.render_json().unwrap(), json);
        let shuffled = format!(
            "{{\"frozen_on\":\"2000-01-31\",\"harness_sha256\":\"{H1}\",\"seed\":42,\"manifest_sha256\":\"{CANONICAL_SHA256}\"}}"
        );
        assert_eq!(parse(shuffled.as_bytes()).unwrap(), r);
    }

    #[test]
    fn render_rejects_bad_record() {
        let mut r = rec();
        r.frozen_on = "2000-13-01".into();
        assert_eq!(r.render_json(), Err(FreezeError::InvalidValue("frozen_on")));
    }

    fn with_seed(seed: &str) -> String {
        format!(
            "{{\"manifest_sha256\":\"{H0}\",\"seed\":{seed},\"harness_sha256\":\"{H1}\",\"frozen_on\":\"2000-01-01\"}}"
        )
    }

    #[test]
    fn parse_seed_boundaries() {
        assert_eq!(parse(with_seed("0").as_bytes()).unwrap().seed, 0);
        assert_eq!(
            parse(with_seed("18446744073709551615").as_bytes())
                .unwrap()
                .seed,
            u64::MAX
        );
        for bad in ["18446744073709551616", "-1", "1.5", "1e3"] {
            assert_eq!(
                parse(with_seed(bad).as_bytes()),
                Err(FreezeError::InvalidValue("seed")),
                "{bad}"
            );
        }
        for bad in ["\"1\"", "null", "true"] {
            assert_eq!(
                parse(with_seed(bad).as_bytes()),
                Err(FreezeError::WrongType("seed")),
                "{bad}"
            );
        }
        assert_eq!(
            parse(with_seed("01").as_bytes()),
            Err(FreezeError::InvalidJson)
        );
    }

    #[test]
    fn parse_keys_and_types() {
        let full = [
            ("manifest_sha256", format!("\"{H0}\"")),
            ("seed", "1".to_owned()),
            ("harness_sha256", format!("\"{H1}\"")),
            ("frozen_on", "\"2000-01-01\"".to_owned()),
        ];
        let build = |skip: Option<usize>, extra: bool, num_at: Option<usize>| {
            let mut parts: Vec<String> = Vec::new();
            for (i, (k, v)) in full.iter().enumerate() {
                if Some(i) == skip {
                    continue;
                }
                let v = if Some(i) == num_at {
                    "5".to_owned()
                } else {
                    v.clone()
                };
                parts.push(format!("\"{k}\":{v}"));
            }
            if extra {
                parts.push("\"extra\":1".to_owned());
            }
            format!("{{{}}}", parts.join(","))
        };
        assert!(parse(build(None, false, None).as_bytes()).is_ok());
        for (i, (k, _)) in full.iter().enumerate() {
            assert_eq!(
                parse(build(Some(i), false, None).as_bytes()),
                Err(FreezeError::MissingField(k))
            );
        }
        assert_eq!(
            parse(build(None, true, None).as_bytes()),
            Err(FreezeError::UnknownField)
        );
        for i in [0usize, 2, 3] {
            assert_eq!(
                parse(build(None, false, Some(i)).as_bytes()),
                Err(FreezeError::WrongType(full[i].0))
            );
        }
        assert_eq!(parse(b"[]"), Err(FreezeError::NotObject));
        assert_eq!(parse(b"1"), Err(FreezeError::NotObject));
        for bad in [&b""[..], b"{} x", "{\"a\":\"\u{3042}\"}".as_bytes()] {
            assert_eq!(parse(bad), Err(FreezeError::InvalidJson));
        }
        let upper = build(None, false, None).replace(H0, &"A".repeat(64));
        assert_eq!(
            parse(upper.as_bytes()),
            Err(FreezeError::InvalidValue("manifest_sha256"))
        );
        let bad_date = build(None, false, None).replace("2000-01-01", "2000-13-01");
        assert_eq!(
            parse(bad_date.as_bytes()),
            Err(FreezeError::InvalidValue("frozen_on"))
        );
    }

    #[test]
    fn display_hides_values() {
        let e = FreezeError::Manifest(ManifestError::InvalidValue("schema"));
        assert_eq!(e.to_string(), "manifest: invalid value: schema");
        assert_eq!(
            FreezeError::InvalidValue("seed").to_string(),
            "invalid value: seed"
        );
        assert_eq!(FreezeError::DigestMismatch.to_string(), "digest mismatch");
        let mut m = sample();
        m.schema = "secret value!".into();
        let msg = freeze(&m, 1, H1, "2000-01-01").unwrap_err().to_string();
        assert!(!msg.contains("secret"));
    }
}
