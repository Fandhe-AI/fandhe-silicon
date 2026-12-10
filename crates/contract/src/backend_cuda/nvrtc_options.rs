//! NVRTC に渡す引数の列を `CudaCOptions` から組み立てる純粋な部品。device にも NVRTC にも触れない（TASK-526）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CudaCOptions;

use super::BACKEND;

/// compute capability と `CudaCOptions` から NVRTC の引数の列を作る。
///
/// 列の順は固定: `--gpu-architecture=compute_<major><minor>`、置き場所ごとの
/// `--include-path=<置き場所>`（渡した順・1 置き場所 1 要素で分割しない）、`fmad` が偽のときだけ
/// `--fmad=false`、`seed` があるときだけ `--frandom-seed=<10 進>`。
///
/// 置き場所が空の文字列か NUL を含むときは `InvalidArgument`（理由には添字だけを入れる）。
/// capability に負の値があるときは `BackendFailure`。置き場所を先に検査する。
#[cfg_attr(not(test), allow(dead_code))]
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
    let (major, minor) = capability;
    if major < 0 || minor < 0 {
        return Err(ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail: format!("invalid compute capability {major}.{minor}"),
        });
    }
    let mut list = Vec::with_capacity(options.include_paths.len().saturating_add(3));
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
    Ok(list)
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

    #[test]
    fn include_paths_are_checked_before_capability() {
        let e = nvrtc_options((-1, 0), &with(&[""], true, None))
            .err()
            .unwrap();
        assert!(matches!(e, ContractError::InvalidArgument(_)));
    }
}
