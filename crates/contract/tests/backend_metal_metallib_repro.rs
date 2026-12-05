//! 同じ MSL のソースから Metal のツールチェーンで作る metallib のバイト列が再現することを確かめる（TASK-498 のポインタ）。
//!
//! どの試験もツールチェーン（`xcrun metal`・`xcrun metallib`）を呼ぶので `#[ignore]` を付ける。macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use fandhe_silicon_core::hash::sha256_bytes;

/// 1 コマンドの待ちの上限。
const COMMAND_LIMIT: Duration = Duration::from_secs(120);

// 3 演算の MSL（`crates/contract/src/backend_metal.rs` の同名の定数と同じ字句）。
const GEMM_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct GemmDims { uint m; uint k; uint n; };\n\
        kernel void gemm_f32(device const float* a [[buffer(0)]],\n\
                            device const float* b [[buffer(1)]],\n\
                            device float* c [[buffer(2)]],\n\
                            constant GemmDims& dims [[buffer(3)]],\n\
                            uint2 gid [[thread_position_in_grid]]) {\n\
            uint col = gid.x;\n\
            uint row = gid.y;\n\
            if (row >= dims.m || col >= dims.n) { return; }\n\
            float acc = 0.0f;\n\
            for (uint i = 0; i < dims.k; i++) {\n\
                acc = fma(a[row * dims.k + i], b[i * dims.n + col], acc);\n\
            }\n\
            c[row * dims.n + col] = acc;\n\
        }\n";

const RELU_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        kernel void relu_f32(device const float* x [[buffer(0)]],\n\
                            device float* y [[buffer(1)]],\n\
                            constant uint& len [[buffer(2)]],\n\
                            uint gid [[thread_position_in_grid]]) {\n\
            if (gid >= len) { return; }\n\
            y[gid] = x[gid] > 0.0f ? x[gid] : 0.0f;\n\
        }\n";

const TOPK_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct TopkParams { uint len; uint k; };\n\
        static int order_key(float s) {\n\
            int v = as_type<int>(s);\n\
            if (v < 0) { v ^= 0x7fffffff; }\n\
            return v;\n\
        }\n\
        kernel void topk_f32(device const float* scores [[buffer(0)]],\n\
                            device uint* out_slots [[buffer(1)]],\n\
                            device float* out_scores [[buffer(2)]],\n\
                            device uint* out_count [[buffer(3)]],\n\
                            constant TopkParams& params [[buffer(4)]],\n\
                            uint gid [[thread_position_in_grid]]) {\n\
            if (gid != 0) { return; }\n\
            uint finite = 0;\n\
            for (uint i = 0; i < params.len; i++) {\n\
                if (isfinite(scores[i])) { finite++; }\n\
            }\n\
            uint want = min(params.k, finite);\n\
            int prev_key = 0;\n\
            uint prev_idx = 0;\n\
            for (uint r = 0; r < want; r++) {\n\
                bool found = false;\n\
                int best_key = 0;\n\
                uint best_idx = 0;\n\
                for (uint i = 0; i < params.len; i++) {\n\
                    float s = scores[i];\n\
                    if (!isfinite(s)) { continue; }\n\
                    int key = order_key(s);\n\
                    if (r > 0 && !(key < prev_key || (key == prev_key && i > prev_idx))) { continue; }\n\
                    if (!found || key > best_key) {\n\
                        found = true;\n\
                        best_key = key;\n\
                        best_idx = i;\n\
                    }\n\
                }\n\
                out_slots[r] = best_idx;\n\
                out_scores[r] = scores[best_idx];\n\
                prev_key = best_key;\n\
                prev_idx = best_idx;\n\
            }\n\
            out_count[0] = want;\n\
        }\n";

static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

/// 呼び出しごとに新しく作る一時のディレクトリ。`Drop` で中身ごと消す。
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// プロセス ID と連番を含む名前で作る。同じ名前が既にあれば失敗させる。
    fn new() -> Self {
        let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "fandhe-silicon-metallib-repro-{}-{}",
            std::process::id(),
            n
        ));
        std::fs::create_dir(&path).expect("create scratch dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// `cmd` を流して終わりを待つ。標準エラーは `err_path` のファイルへ向ける。
/// [`COMMAND_LIMIT`] を超えたら子を `kill` して回収し、panic する。0 以外の終了でも panic する。
fn run_bounded(cmd: &mut Command, what: &str, err_path: &Path) {
    let err = File::create(err_path).expect("create stderr file");
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::from(err))
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {what}: {e}"));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll child") {
            break status;
        }
        if start.elapsed() > COMMAND_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{what} exceeded {COMMAND_LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "{what} failed ({status}): {}",
        String::from_utf8_lossy(&std::fs::read(err_path).unwrap_or_default())
    );
}

/// `compile` の結果。
struct Output {
    air: Vec<u8>,
    metallib: Vec<u8>,
}

/// `source` を `.metal` に書いて `.air` と metallib にし、2 つのバイト列を返す。
fn compile(source: &str, dir: &ScratchDir, name: &str) -> Output {
    let metal = dir.path().join(format!("{name}.metal"));
    let air = dir.path().join(format!("{name}.air"));
    let lib = dir.path().join(format!("{name}.metallib"));
    std::fs::write(&metal, source).expect("write metal source");
    run_bounded(
        Command::new("/usr/bin/xcrun")
            .args([
                "-sdk",
                "macosx",
                "metal",
                "-c",
                "-fmetal-math-mode=safe",
                "-o",
            ])
            .arg(&air)
            .arg(&metal),
        "xcrun metal",
        &dir.path().join(format!("{name}.metal.err")),
    );
    run_bounded(
        Command::new("/usr/bin/xcrun")
            .args(["-sdk", "macosx", "metallib", "-o"])
            .arg(&lib)
            .arg(&air),
        "xcrun metallib",
        &dir.path().join(format!("{name}.metallib.err")),
    );
    Output {
        air: std::fs::read(&air).expect("read air"),
        metallib: std::fs::read(&lib).expect("read metallib"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

// ART-33
#[test]
#[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
fn serial_metallibs_of_the_three_kernels_are_identical() {
    for (op, source) in [("gemm", GEMM_MSL), ("topk", TOPK_MSL), ("relu", RELU_MSL)] {
        let first = {
            let dir = ScratchDir::new();
            sha256_bytes(&compile(source, &dir, op).metallib)
        };
        let second = {
            let dir = ScratchDir::new();
            sha256_bytes(&compile(source, &dir, op).metallib)
        };
        let same = first == second;
        println!("repro serial op={op} sha256={} same={same}", hex(&first));
        assert!(same, "metallib of {op} differs between two serial builds");
    }
}

// ART-33
#[test]
#[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
fn a_metallib_holds_no_absolute_path_and_an_air_does() {
    let dir = ScratchDir::new();
    let out = compile(RELU_MSL, &dir, "relu");
    let needle = dir
        .path()
        .to_str()
        .expect("scratch path is UTF-8")
        .as_bytes()
        .to_vec();
    assert!(
        !contains(&out.metallib, &needle),
        "metallib holds the scratch directory path"
    );
    assert!(
        contains(&out.air, &needle),
        "air does not hold the scratch directory path"
    );
}

/// 並行に走らせる連鎖の本数。
const CONCURRENT_CHAINS: usize = 4;
/// 並行の回の数。
const CONCURRENT_ROUNDS: usize = 5;

/// 2 つのバイト列が違う最初の位置。一致なら `None`。前置きだけ一致して長さが違うときは短い方の長さ。
fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    match a.iter().zip(b).position(|(x, y)| x != y) {
        Some(i) => Some(i),
        None if a.len() != b.len() => Some(a.len().min(b.len())),
        None => None,
    }
}

// ART-33
#[test]
#[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
fn concurrent_metallibs_match_the_serial_baseline() {
    let mut failures = Vec::new();
    for (op, source) in [("gemm", GEMM_MSL), ("topk", TOPK_MSL), ("relu", RELU_MSL)] {
        let baseline = compile(source, &ScratchDir::new(), op).metallib;
        // ((ラウンド, 本), metallib)。直列の 2 件目は (0, 0)。
        let mut builds: Vec<((usize, usize), Vec<u8>)> =
            vec![((0, 0), compile(source, &ScratchDir::new(), op).metallib)];
        for round in 1..=CONCURRENT_ROUNDS {
            // スレッドの中で作ると、揃う前の失敗で残りが待ち続けるので先に作る。
            let dirs: Vec<ScratchDir> = (0..CONCURRENT_CHAINS).map(|_| ScratchDir::new()).collect();
            let barrier = std::sync::Barrier::new(CONCURRENT_CHAINS);
            let libs: Vec<Vec<u8>> = std::thread::scope(|scope| {
                let handles: Vec<_> = dirs
                    .iter()
                    .map(|dir| {
                        let barrier = &barrier;
                        scope.spawn(move || {
                            barrier.wait();
                            compile(source, dir, op).metallib
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("chain thread"))
                    .collect()
            });
            for (i, lib) in libs.into_iter().enumerate() {
                builds.push(((round, i + 1), lib));
            }
        }
        let total = 1 + builds.len();
        assert_eq!(
            total,
            2 + CONCURRENT_CHAINS * CONCURRENT_ROUNDS,
            "unexpected build count for {op}"
        );
        let baseline_hash = sha256_bytes(&baseline);
        let differing: Vec<_> = builds
            .iter()
            .filter(|(_, lib)| sha256_bytes(lib) != baseline_hash)
            .collect();
        println!(
            "repro concurrent op={op} total={total} differing={}",
            differing.len()
        );
        if let Some(((round, chain), lib)) = differing.first() {
            let at = first_difference(&baseline, lib);
            println!(
                "repro concurrent op={op} first_diff_round={round} first_diff_chain={chain} first_diff_byte={at:?}"
            );
            failures.push(format!("{op}: {} differing", differing.len()));
        }
    }
    assert!(
        failures.is_empty(),
        "metallibs differ from the serial baseline: {failures:?}"
    );
}
