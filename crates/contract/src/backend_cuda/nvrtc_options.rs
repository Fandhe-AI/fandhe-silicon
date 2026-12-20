//! NVRTC に渡す引数の列を `CudaCOptions` から組み立てる純粋な部品。device にも NVRTC にも触れない（TASK-526）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{CudaCOptions, CudaDefine, FunctionConstantValue};

use super::BACKEND;

/// compute capability と `CudaCOptions` から NVRTC の引数の列を作る。
///
/// 列の順は固定: `--gpu-architecture=compute_<major><minor>`、置き場所ごとの
/// `--include-path=<置き場所>`（渡した順・1 置き場所 1 要素で分割しない）、`fmad` が偽のときだけ
/// `--fmad=false`、`seed` があるときだけ `--frandom-seed=<10 進>`、続けて定義ごとに
/// `-D<名前>=<値の字句>`（渡した順・1 定義 1 要素）。
///
/// 置き場所が空の文字列か NUL を含むときは `InvalidArgument`（理由には添字だけを入れる）。
/// 定義は名前が空・NUL を含む・C の識別子でない・前の定義と同じ、または `F32` が有限でないときに
/// `InvalidArgument`（理由には添字だけ）。
/// capability に負の値があるときは `BackendFailure`。置き場所、定義、capability の順に検査する。
pub(super) fn nvrtc_options(
    capability: (i32, i32),
    options: &CudaCOptions<'_>,
) -> Result<Vec<String>, ContractError> {
    for (i, path) in options.include_paths.iter().enumerate() {
        if path.is_empty() {
            return Err(ContractError::InvalidArgument(format!(
                "include path {i} is empty"
            )));
        }
        if path.contains('\0') {
            return Err(ContractError::InvalidArgument(format!(
                "include path {i} contains a NUL byte"
            )));
        }
    }
    check_defines(options.defines)?;
    let (major, minor) = capability;
    if major < 0 || minor < 0 {
        return Err(ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail: format!("invalid compute capability {major}.{minor}"),
        });
    }
    let mut list = Vec::with_capacity(
        options
            .include_paths
            .len()
            .saturating_add(options.defines.len())
            .saturating_add(3),
    );
    list.push(format!("--gpu-architecture=compute_{major}{minor}"));
    for path in options.include_paths {
        list.push(format!("--include-path={path}"));
    }
    if !options.fmad {
        list.push("--fmad=false".to_string());
    }
    if let Some(seed) = options.seed {
        list.push(format!("--frandom-seed={seed}"));
    }
    for define in options.defines {
        list.push(format!("-D{}={}", define.name, value_lexeme(define.value)?));
    }
    Ok(list)
}

/// `specialization_hash` の材料の文字列を作る。
///
/// 先頭は `entry=<入口名>`。定義ごとに、渡した順で `;define=<名前>:<値のタグ>` を続ける（定義が空なら `entry=<入口名>` のまま）。
/// 値のタグは `U32(<10 進>)`・`Bool(true|false)`・`I32(<10 進>)`・`F32(0x<to_bits の小文字 16 進 8 桁>)`。
/// 知らない値の型があるときは `None`。名前の検査はしないので、先に `nvrtc_options` を通す。
pub(super) fn specialization_tag(entry_point: &str, defines: &[CudaDefine<'_>]) -> Option<String> {
    let mut tag = format!("entry={entry_point}");
    for define in defines {
        let value = match define.value {
            FunctionConstantValue::Bool(b) => format!("Bool({b})"),
            FunctionConstantValue::U32(v) => format!("U32({v})"),
            FunctionConstantValue::I32(v) => format!("I32({v})"),
            FunctionConstantValue::F32(v) => format!("F32(0x{:08x})", v.to_bits()),
            _ => return None,
        };
        tag.push_str(";define=");
        tag.push_str(define.name);
        tag.push(':');
        tag.push_str(&value);
    }
    Some(tag)
}

/// 定義の名前と値を添字の順に検査する。
fn check_defines(defines: &[CudaDefine<'_>]) -> Result<(), ContractError> {
    for (i, define) in defines.iter().enumerate() {
        let name = define.name;
        if name.is_empty() {
            return Err(ContractError::InvalidArgument(format!(
                "define {i} name is empty"
            )));
        }
        if name.contains('\0') {
            return Err(ContractError::InvalidArgument(format!(
                "define {i} name contains a NUL byte"
            )));
        }
        if !is_c_identifier(name) {
            return Err(ContractError::InvalidArgument(format!(
                "define {i} name is not a C identifier"
            )));
        }
        if defines[..i].iter().any(|earlier| earlier.name == name) {
            return Err(ContractError::InvalidArgument(format!(
                "define {i} name repeats an earlier define"
            )));
        }
        if let FunctionConstantValue::F32(v) = define.value
            && !v.is_finite()
        {
            return Err(ContractError::InvalidArgument(format!(
                "define {i} value is not finite"
            )));
        }
    }
    Ok(())
}

/// ASCII の英字か `_` で始まり、ASCII の英数字と `_` だけでできた名前か。
fn is_c_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// 値の型から C の字句を作る。負の値は括弧で囲み、`F32` は `f` を付ける。
fn value_lexeme(value: FunctionConstantValue) -> Result<String, ContractError> {
    Ok(match value {
        FunctionConstantValue::Bool(b) => if b { "1" } else { "0" }.to_string(),
        FunctionConstantValue::U32(v) => format!("{v}u"),
        FunctionConstantValue::I32(i32::MIN) => "(-2147483647-1)".to_string(),
        FunctionConstantValue::I32(v) if v < 0 => format!("({v})"),
        FunctionConstantValue::I32(v) => v.to_string(),
        FunctionConstantValue::F32(v) => {
            let mut text = v.abs().to_string();
            if !text.contains('.') {
                text.push_str(".0");
            }
            text.push('f');
            if v.is_sign_negative() {
                format!("(-{text})")
            } else {
                text
            }
        }
        _ => {
            return Err(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BACKEND,
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with<'a>(paths: &'a [&'a str], fmad: bool, seed: Option<u64>) -> CudaCOptions<'a> {
        let mut o = CudaCOptions::new();
        o.include_paths = paths;
        o.fmad = fmad;
        o.seed = seed;
        o
    }

    #[test]
    fn default_options_match_the_cuda_c_list() {
        for cap in [(12, 1), (8, 6)] {
            let l = nvrtc_options(cap, &CudaCOptions::new()).ok().unwrap();
            assert_eq!(l.len(), 1);
            assert_eq!(l, super::super::compile_options(cap).ok().unwrap().options);
            let d = nvrtc_options(cap, &CudaCOptions::default()).ok().unwrap();
            assert_eq!(d, l);
        }
    }

    #[test]
    fn all_options_follow_the_fixed_order() {
        let paths = ["inc/a", "inc b"];
        let l = nvrtc_options((12, 1), &with(&paths, false, Some(42)))
            .ok()
            .unwrap();
        assert_eq!(
            l,
            vec![
                "--gpu-architecture=compute_121",
                "--include-path=inc/a",
                "--include-path=inc b",
                "--fmad=false",
                "--frandom-seed=42",
            ]
        );
    }

    #[test]
    fn include_paths_keep_the_given_order() {
        let paths = ["z", "a", "z", "x y=1"];
        let l = nvrtc_options((8, 0), &with(&paths, true, None))
            .ok()
            .unwrap();
        assert_eq!(
            l[1..],
            [
                "--include-path=z",
                "--include-path=a",
                "--include-path=z",
                "--include-path=x y=1"
            ]
        );
    }

    #[test]
    fn fmad_true_adds_nothing_and_false_adds_one() {
        let t = nvrtc_options((8, 0), &with(&[], true, None)).ok().unwrap();
        assert!(t.iter().all(|e| !e.starts_with("--fmad")));
        let f = nvrtc_options((8, 0), &with(&[], false, None)).ok().unwrap();
        assert_eq!(f.iter().filter(|e| e.starts_with("--fmad")).count(), 1);
    }

    #[test]
    fn seed_is_written_in_decimal() {
        let l = nvrtc_options((8, 0), &with(&[], true, Some(0)))
            .ok()
            .unwrap();
        assert_eq!(l.last().unwrap(), "--frandom-seed=0");
        let l = nvrtc_options((8, 0), &with(&[], true, Some(u64::MAX)))
            .ok()
            .unwrap();
        assert_eq!(l.last().unwrap(), "--frandom-seed=18446744073709551615");
        let l = nvrtc_options((8, 0), &with(&[], true, None)).ok().unwrap();
        assert!(l.iter().all(|e| !e.starts_with("--frandom-seed")));
    }

    #[test]
    fn empty_include_path_is_invalid_argument() {
        for paths in [&[""][..], &["ok", ""][..]] {
            let e = nvrtc_options((8, 0), &with(paths, true, None))
                .err()
                .unwrap();
            assert!(matches!(e, ContractError::InvalidArgument(_)));
        }
        let e = nvrtc_options((8, 0), &with(&["ok", ""], true, None))
            .err()
            .unwrap();
        match e {
            ContractError::InvalidArgument(m) => assert!(m.contains('1')),
            _ => panic!("unexpected error"),
        }
    }

    #[test]
    fn include_path_with_nul_is_invalid_argument() {
        for paths in [&["a\0b"][..], &["ok", "\0"][..]] {
            let e = nvrtc_options((8, 0), &with(paths, true, None))
                .err()
                .unwrap();
            assert!(matches!(e, ContractError::InvalidArgument(_)));
        }
    }

    #[test]
    fn negative_capability_is_backend_failure() {
        for cap in [(-1, 0), (0, -1)] {
            let e = nvrtc_options(cap, &CudaCOptions::new()).err().unwrap();
            assert!(matches!(
                e,
                ContractError::BackendFailure {
                    op: "create_pipeline",
                    ..
                }
            ));
        }
    }

    fn defined<'a>(defs: &'a [CudaDefine<'a>]) -> CudaCOptions<'a> {
        CudaCOptions::new().with_defines(defs)
    }

    fn d(name: &'static str, value: FunctionConstantValue) -> CudaDefine<'static> {
        CudaDefine { name, value }
    }

    // ART-135
    #[test]
    fn defines_follow_the_seed_in_the_given_order() {
        let defs = [
            d("B", FunctionConstantValue::Bool(true)),
            d("A", FunctionConstantValue::U32(16)),
        ];
        let paths = ["inc"];
        let mut o = defined(&defs);
        o.include_paths = &paths;
        o.fmad = false;
        o.seed = Some(42);
        let l = nvrtc_options((12, 1), &o).ok().unwrap();
        assert_eq!(l[l.len() - 3], "--frandom-seed=42");
        assert_eq!(l[l.len() - 2..], ["-DB=1", "-DA=16u"]);
        let swapped = [defs[1], defs[0]];
        let l = nvrtc_options((12, 1), &defined(&swapped)).ok().unwrap();
        assert_eq!(l[l.len() - 2..], ["-DA=16u", "-DB=1"]);
    }

    // ART-135
    #[test]
    fn empty_defines_keep_the_list() {
        let l = nvrtc_options((8, 6), &defined(&[])).ok().unwrap();
        assert_eq!(
            l,
            super::super::compile_options((8, 6)).ok().unwrap().options
        );
    }

    fn lexeme(value: FunctionConstantValue) -> String {
        let defs = [d("X", value)];
        let l = nvrtc_options((8, 0), &defined(&defs)).ok().unwrap();
        l.last().unwrap().strip_prefix("-DX=").unwrap().to_string()
    }

    // ART-135
    #[test]
    fn value_lexemes_follow_the_type() {
        use FunctionConstantValue::{Bool, F32, I32, U32};
        let cases = [
            (Bool(false), "0"),
            (U32(u32::MAX), "4294967295u"),
            (I32(5), "5"),
            (I32(-5), "(-5)"),
            (I32(i32::MIN), "(-2147483647-1)"),
            (F32(1.5), "1.5f"),
            (F32(2.0), "2.0f"),
            (F32(0.0), "0.0f"),
            (F32(-0.0), "(-0.0f)"),
            (F32(-1.5), "(-1.5f)"),
            (F32(0.1), "0.1f"),
        ];
        for (value, text) in cases {
            assert_eq!(lexeme(value), text);
        }
    }

    // ART-135
    #[test]
    fn f32_lexemes_round_trip() {
        for v in [
            f32::MAX,
            f32::MIN,
            f32::MIN_POSITIVE,
            f32::from_bits(1),
            1e20,
            -1e-7,
            0.1,
        ] {
            let text = lexeme(FunctionConstantValue::F32(v));
            let negative = text.starts_with('(');
            let body = text.trim_start_matches("(-").trim_end_matches(')');
            let body = body.strip_suffix('f').unwrap();
            let parsed: f32 = body.parse().unwrap();
            let parsed = if negative { -parsed } else { parsed };
            assert_eq!(parsed.to_bits(), v.to_bits());
        }
    }

    // ART-135
    #[test]
    fn invalid_define_names_are_invalid_argument() {
        for name in ["", "a\0b", "1a", "a-b", "a b", "é"] {
            let defs = [d(name, FunctionConstantValue::U32(1))];
            let e = nvrtc_options((8, 0), &defined(&defs)).err().unwrap();
            assert!(matches!(e, ContractError::InvalidArgument(_)), "{name:?}");
        }
        for name in ["_", "_a1", "A_B"] {
            let defs = [d(name, FunctionConstantValue::U32(1))];
            assert!(nvrtc_options((8, 0), &defined(&defs)).is_ok(), "{name:?}");
        }
    }

    // ART-135
    #[test]
    fn repeated_define_name_is_invalid_argument() {
        let defs = [
            d("N", FunctionConstantValue::U32(1)),
            d("N", FunctionConstantValue::U32(1)),
        ];
        match nvrtc_options((8, 0), &defined(&defs)).err().unwrap() {
            ContractError::InvalidArgument(m) => {
                assert!(m.contains('1'));
                assert!(!m.contains('N'));
            }
            _ => panic!("unexpected error"),
        }
    }

    // ART-135
    #[test]
    fn non_finite_f32_is_invalid_argument() {
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let defs = [d("X", FunctionConstantValue::F32(v))];
            let e = nvrtc_options((8, 0), &defined(&defs)).err().unwrap();
            assert!(matches!(e, ContractError::InvalidArgument(_)));
        }
    }

    // ART-135
    #[test]
    fn defines_are_checked_after_include_paths_and_before_capability() {
        let defs = [d("", FunctionConstantValue::U32(1))];
        let paths = [""];
        let mut o = defined(&defs);
        o.include_paths = &paths;
        match nvrtc_options((8, 0), &o).err().unwrap() {
            ContractError::InvalidArgument(m) => assert!(m.contains("include path")),
            _ => panic!("unexpected error"),
        }
        let e = nvrtc_options((-1, 0), &defined(&defs)).err().unwrap();
        assert!(matches!(e, ContractError::InvalidArgument(_)));
    }

    #[test]
    fn include_paths_are_checked_before_capability() {
        let e = nvrtc_options((-1, 0), &with(&[""], true, None))
            .err()
            .unwrap();
        assert!(matches!(e, ContractError::InvalidArgument(_)));
    }
}
