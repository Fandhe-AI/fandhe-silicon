//! 0 次元の GEMM の 8 ケースの入力・参照・書き出しの試験（spec TASK-2449 のポインタ）。
//! 期待は空の列と全語 `+0.0` のビット列の字面で置き、GEMM や参照の関数を呼んで作らない。

use std::fs;
use std::path::{Path, PathBuf};

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_inputs::{GEMM_INPUT_SEED, SplitMix64};
use wasm_parity_host::{
    GEMM_ZERO_CASES, GenError, build_gemm_zero_cases, check_gemm_zero_output, generate,
};

/// 試験ごとの一時ディレクトリ。破棄で消す。
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "wasm-parity-host-zero-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir(&path).unwrap();
        TempDir(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
}

/// manifest の中の名前 `name` の要素の (鍵, 値) の組。
fn entry(text: &str, name: &str) -> Vec<(String, String)> {
    let head = format!("\"name\": \"{name}\"");
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if line == "    {" {
            inside = false;
            out.clear();
        } else if line == "    }" || line == "    }," {
            if inside {
                return out;
            }
        } else if let Some(rest) = t.strip_prefix('"') {
            if t.trim_end_matches(',') == head {
                inside = true;
            }
            let (key, value) = rest.split_once("\": ").unwrap();
            out.push((
                key.to_string(),
                value.trim_end_matches(',').trim_matches('"').to_string(),
            ));
        }
    }
    panic!("manifest entry not found: {name}");
}

fn value<'a>(entry: &'a [(String, String)], key: &str) -> &'a str {
    &entry.iter().find(|(k, _)| k == key).unwrap().1
}

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

#[test]
fn zero_case_table_has_the_expected_shapes() {
    let want = [
        ("zero-gemm-m0", 0, 3, 2),
        ("zero-gemm-n0", 2, 3, 0),
        ("zero-gemm-k0", 2, 0, 3),
        ("zero-gemm-m0-k0", 0, 0, 2),
        ("zero-gemm-k0-n0", 2, 0, 0),
        ("zero-gemm-m0-n0", 0, 3, 0),
        ("zero-gemm-m0-k0-n0", 0, 0, 0),
        ("zero-gemm-k0-wide", 5, 0, 7),
    ];
    assert_eq!(GEMM_ZERO_CASES.len(), want.len());
    for (spec, (name, m, k, n)) in GEMM_ZERO_CASES.iter().zip(want) {
        assert_eq!((spec.name, spec.m, spec.k, spec.n), (name, m, k, n));
        assert!(m == 0 || k == 0 || n == 0, "{name}");
        assert!(
            name.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-'),
            "{name}"
        );
    }
    for (i, a) in GEMM_ZERO_CASES.iter().enumerate() {
        for b in &GEMM_ZERO_CASES[i + 1..] {
            assert_ne!(a.name, b.name);
        }
    }
}

#[test]
fn zero_case_inputs_follow_fresh_generator() {
    for case in build_gemm_zero_cases().unwrap() {
        assert_eq!(case.a.len(), case.m * case.k, "{}", case.name);
        assert_eq!(case.b.len(), case.k * case.n, "{}", case.name);
        let mut rng = SplitMix64::new(GEMM_INPUT_SEED);
        let expected: Vec<u32> = (0..case.a.len() + case.b.len())
            .map(|_| rng.next_signed_unit_f32().to_bits())
            .collect();
        let actual: Vec<u32> = case
            .a
            .iter()
            .chain(case.b.iter())
            .map(|x| x.to_bits())
            .collect();
        assert_eq!(actual, expected, "{}", case.name);
    }
}

#[test]
fn zero_manifest_entries_and_files_match() {
    let dir = TempDir::new("manifest");
    generate(dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("manifest.json")).unwrap();
    for spec in &GEMM_ZERO_CASES {
        let e = entry(&text, spec.name);
        assert_eq!(value(&e, "kind"), "gemm-zero", "{}", spec.name);
        assert_eq!(value(&e, "m"), spec.m.to_string());
        assert_eq!(value(&e, "k"), spec.k.to_string());
        assert_eq!(value(&e, "n"), spec.n.to_string());
        let mut keys: Vec<&str> = e.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort_unstable();
        let mut want = vec![
            "a_file",
            "a_sha256",
            "b_file",
            "b_sha256",
            "k",
            "kind",
            "m",
            "n",
            "name",
            "native_scalar_file",
            "native_scalar_sha256",
        ];
        if cfg!(all(target_arch = "aarch64", target_feature = "neon")) {
            want.extend(["native_neon_file", "native_neon_sha256"]);
        }
        want.sort_unstable();
        assert_eq!(keys, want, "{}", spec.name);
        let lens = [
            ("a_file", "a_sha256", spec.m * spec.k),
            ("b_file", "b_sha256", spec.k * spec.n),
            (
                "native_scalar_file",
                "native_scalar_sha256",
                spec.m * spec.n,
            ),
        ];
        for (file_key, hash_key, words) in lens {
            let bytes = fs::read(dir.path().join(value(&e, file_key))).unwrap();
            assert_eq!(bytes.len(), words * 4, "{} {file_key}", spec.name);
            assert_eq!(hex(&sha256_bytes(&bytes)), value(&e, hash_key));
            if words == 0 {
                assert_eq!(value(&e, hash_key), EMPTY_SHA256);
            }
        }
    }
}

#[test]
fn zero_reference_bytes_are_all_zero_or_empty() {
    let dir = TempDir::new("reference");
    generate(dir.path()).unwrap();
    for spec in &GEMM_ZERO_CASES {
        let bytes = fs::read(dir.path().join(format!("{}.native-scalar.bin", spec.name))).unwrap();
        if spec.m == 0 || spec.n == 0 {
            assert!(bytes.is_empty(), "{}", spec.name);
        } else {
            assert!(!bytes.is_empty(), "{}", spec.name);
            assert!(bytes.iter().all(|b| *b == 0), "{}", spec.name);
        }
    }
    let len = |name: &str| {
        fs::metadata(dir.path().join(format!("{name}.native-scalar.bin")))
            .unwrap()
            .len()
    };
    assert_eq!(len("zero-gemm-k0"), 24);
    assert_eq!(len("zero-gemm-k0-wide"), 140);
}

#[test]
fn check_function_accepts_only_the_expected_bits() {
    assert_eq!(check_gemm_zero_output(0, 3, &[]), Ok(()));
    assert_eq!(check_gemm_zero_output(2, 0, &[]), Ok(()));
    assert_eq!(check_gemm_zero_output(2, 3, &[0.0; 6]), Ok(()));
    let bad = GenError::ZeroDimsOutputMismatch;
    let mut one_negative = [0.0f32; 6];
    one_negative[4] = f32::from_bits(0x8000_0000);
    assert_eq!(check_gemm_zero_output(2, 3, &one_negative), Err(bad));
    let mut one_sentinel = [0.0f32; 6];
    one_sentinel[0] = f32::from_bits(0x7fc0_beef);
    assert_eq!(check_gemm_zero_output(2, 3, &one_sentinel), Err(bad));
    assert_eq!(check_gemm_zero_output(2, 3, &[1.0; 6]), Err(bad));
    assert_eq!(check_gemm_zero_output(0, 3, &[0.0]), Err(bad));
    assert_eq!(check_gemm_zero_output(2, 3, &[0.0; 5]), Err(bad));
    assert_eq!(check_gemm_zero_output(2, 3, &[0.0; 7]), Err(bad));
    assert_eq!(check_gemm_zero_output(2, 0, &[0.0; 2]), Err(bad));
}

#[test]
fn zero_dims_error_text() {
    assert_eq!(
        GenError::ZeroDimsOutputMismatch.to_string(),
        "error: zero-dimension gemm output is not all +0.0"
    );
}

/// aarch64 で `neon` が有効なビルド: 0 次元の 8 ケースの `native-neon` の参照が、manifest と合い、
/// `native-scalar` のファイルとバイト列まで同じ。
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[test]
fn zero_neon_reference_matches_scalar() {
    let dir = TempDir::new("neon");
    generate(dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("manifest.json")).unwrap();
    for spec in &GEMM_ZERO_CASES {
        let e = entry(&text, spec.name);
        assert_eq!(
            value(&e, "native_neon_file"),
            format!("{}.native-neon.bin", spec.name)
        );
        let neon = fs::read(dir.path().join(value(&e, "native_neon_file"))).unwrap();
        assert_eq!(neon.len(), spec.m * spec.n * 4, "{}", spec.name);
        assert_eq!(hex(&sha256_bytes(&neon)), value(&e, "native_neon_sha256"));
        let scalar = fs::read(dir.path().join(format!("{}.native-scalar.bin", spec.name))).unwrap();
        assert_eq!(neon, scalar, "{}", spec.name);
    }
}

/// neon でないビルド: 0 次元のケースに neon の鍵がない。
#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
#[test]
fn zero_neon_reference_is_absent() {
    let dir = TempDir::new("no-neon");
    generate(dir.path()).unwrap();
    let text = fs::read_to_string(dir.path().join("manifest.json")).unwrap();
    for spec in &GEMM_ZERO_CASES {
        let e = entry(&text, spec.name);
        assert!(e.iter().all(|(k, _)| !k.contains("neon")), "{}", spec.name);
        assert!(
            !dir.path()
                .join(format!("{}.native-neon.bin", spec.name))
                .exists()
        );
    }
}
