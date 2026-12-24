//! CUDA の背後実装のソースに、新しい CUDA Toolkit で無くなった、または無くなる名前と、使わないと決めた名前が
//! 無いことを固定する（TASK-1498 のポインタ）。
//!
//! 読むのは `src/` と `tests/` の下で、相対パスに `cuda` を含む `.rs` と `.cu`（カーネルの文字列とコメントも含む）。
//! ソースの文字列だけを読むので、feature・target によらず同じ結果になる。
//! 判定は純粋関数 `hits` に分け、名前を 1 つ足した入力を渡す陽性対照を置く。

use std::path::Path;

/// device の情報の構造体と、それを埋める関数、無くなった欄の名前。
const DEVICE_PROPERTY_NAMES: [&str; 13] = [
    "cudaDeviceProp",
    "cudaGetDeviceProperties",
    "cuDeviceGetProperties",
    "CUdevprop",
    "CUdevprop_st",
    "clockRate",
    "deviceOverlap",
    "kernelExecTimeoutEnabled",
    "computeMode",
    "maxTexture1DLinear",
    "memoryClockRate",
    "singleToDoublePrecisionPerfRatio",
    "cooperativeMultiDeviceLaunch",
];

/// 整列を名前に持たない、4 要素の 64 ビットのベクトル型。
/// 整列の語尾（`_16a`・`_32a`）を付けた形は無くなる名前ではないが、基盤のカーネルでは使わないので同じ一覧で断る。
const VECTOR_TYPES: [&str; 5] = ["double4", "long4", "ulong4", "longlong4", "ulonglong4"];

/// このファイル。名前の一覧を持つので読まない。
const THIS_FILE: &str = "tests/cuda_removed_api_names.rs";

/// `text` にある、使わない名前を出現の順に返す。ベクトル型は `make_` と、整列の語尾を付けた形も含む。
fn hits(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| {
            let base = word.strip_prefix("make_").unwrap_or(word);
            let base = base
                .strip_suffix("_16a")
                .or_else(|| base.strip_suffix("_32a"))
                .unwrap_or(base);
            DEVICE_PROPERTY_NAMES.contains(word) || VECTOR_TYPES.contains(&base)
        })
        .collect()
}

/// `dir` の下の `.rs` と `.cu` を（crate からの相対パス, 中身）で集める。
fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {dir:?}: {e}"));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("cannot list {dir:?}: {e}"))
            .path();
        if path.is_dir() {
            collect(root, &path, out);
        } else if path.extension().is_some_and(|x| x == "rs" || x == "cu") {
            let rel = path.strip_prefix(root).expect("path is under the root");
            let rel = rel.to_str().expect("utf-8 path").replace('\\', "/");
            let text =
                std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {rel}: {e}"));
            out.push((rel, text));
        }
    }
}

/// `src/` と `tests/` の全部の `.rs` と `.cu`。
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for dir in ["src", "tests"] {
        collect(root, &root.join(dir), &mut out);
    }
    out
}

// TASK-1498 のポインタ。
#[test]
fn cuda_sources_do_not_use_removed_names() {
    let mut read = Vec::new();
    for (path, text) in sources() {
        if path == THIS_FILE || !path.contains("cuda") {
            continue;
        }
        assert_eq!(hits(&text), Vec::<&str>::new(), "{path}");
        read.push(path);
    }
    for expected in [
        "src/backend_cuda.rs",
        "src/backend_cuda/native_kernels.cu",
        "src/backend_cuda/query.rs",
        "tests/backend_cuda_reach.rs",
    ] {
        assert!(read.iter().any(|p| p == expected), "{expected} is not read");
    }
}

/// 下位の束縛の crate を呼ぶのは、上の試験が読むファイルだけで、Runtime API の module は呼ばない。
// TASK-1498 のポインタ。
#[test]
fn only_the_checked_sources_call_the_driver_crate() {
    for (path, text) in sources() {
        if path != THIS_FILE && !path.contains("cuda") {
            assert!(!text.contains("cudarc::"), "{path}");
        }
        if path != THIS_FILE {
            assert!(!text.contains("cudarc::runtime"), "{path}");
        }
    }
}

// TASK-1498 のポインタ。
#[test]
fn a_removed_name_is_found_in_any_form() {
    for name in DEVICE_PROPERTY_NAMES {
        assert_eq!(hits(&format!("let x = p.{name};")), [name]);
        assert_eq!(hits(&format!("{name}X my_{name}")), Vec::<&str>::new());
    }
    for name in VECTOR_TYPES {
        for form in [
            name.to_string(),
            format!("make_{name}"),
            format!("{name}_16a"),
            format!("make_{name}_32a"),
        ] {
            let text = format!("extern \"C\" __global__ void k({form}* out) {{}}");
            assert_eq!(hits(&text), [form.as_str()]);
        }
        assert_eq!(
            hits(&format!("{name}x4 x{name} float4")),
            Vec::<&str>::new()
        );
    }
}
