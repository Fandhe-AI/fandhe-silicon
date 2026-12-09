//! N・G のソースをオフラインでコンパイルし、中間表現を core の検索で数える試験（TASK-937）。
//!
//! 純粋な部品（入口名の表・`xcrun` の引数）とその試験はどの OS でも流れる。
//! device の要る試験は macOS の `device` module にあり、`#[ignore]` 付き。

use std::ffi::OsString;
use std::path::Path;

use fandhe_silicon_core::air_search::{
    ATOMIC_ADD_PATTERN, F16_FMA_PATTERN, SUBGROUP_SUM_F32_PATTERN, SUBGROUP_SUM_U32_PATTERN,
};

use fandhe_silicon_core::air_search::{AirArchiveVerdict, AirRoute, OP_PATTERNS, count_bytes};

/// 実行時と同じバイトの N・G のカーネルのソース。
const NATIVE_KERNELS_SOURCE: &str = include_str!("backend_metal/native_kernels.metal");

/// `xcrun` の実行ファイル。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const XCRUN: &str = "/usr/bin/xcrun";

/// `(操作の id, N の入口名, G の入口名)`。id は core のパターンの定数から取る。
const ENTRY_TABLE: [(&str, &str, &str); 4] = [
    (
        F16_FMA_PATTERN.id,
        "fandhe_native_f16_fma_n",
        "fandhe_native_f16_fma_g",
    ),
    (
        SUBGROUP_SUM_U32_PATTERN.id,
        "fandhe_native_subgroup_sum_u32_n",
        "fandhe_native_subgroup_sum_u32_g",
    ),
    (
        SUBGROUP_SUM_F32_PATTERN.id,
        "fandhe_native_subgroup_sum_f32_n",
        "fandhe_native_subgroup_sum_f32_g",
    ),
    (
        ATOMIC_ADD_PATTERN.id,
        "fandhe_native_atomic_add_f32_n",
        "fandhe_native_atomic_add_f32_g",
    ),
];

/// 数学モード safe でソースを `.air` にコンパイルする `xcrun` の引数。
fn compile_args(air: &Path, metal: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-sdk",
        "macosx",
        "metal",
        "-c",
        "-fmetal-math-mode=safe",
        "-o",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(air.as_os_str().to_owned());
    args.push(metal.as_os_str().to_owned());
    args
}

/// `.air` を逆アセンブルする `xcrun` の引数。
fn disassemble_args(air: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-sdk", "macosx", "metal-objdump", "--disassemble"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(air.as_os_str().to_owned());
    args
}

/// archive のバイト列から、4 操作 × N・G の件数を `ENTRY_TABLE` の順に数える。
///
/// `archives` は `(入口名, バイト列)`。8 入口のどれかが無ければ `None`。
fn archive_counts(archives: &[(&str, &[u8])]) -> Option<Vec<(&'static str, AirRoute, u64)>> {
    let mut out = Vec::with_capacity(ENTRY_TABLE.len() * 2);
    for (id, n_entry, g_entry) in ENTRY_TABLE {
        let symbol = OP_PATTERNS.iter().find(|p| p.id == id)?.symbol;
        for (route, entry) in [(AirRoute::N, n_entry), (AirRoute::G, g_entry)] {
            let bytes = archives.iter().find(|(name, _)| *name == entry)?.1;
            out.push((id, route, count_bytes(bytes, symbol)));
        }
    }
    Some(out)
}

/// 件数の 1 行。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn archive_count_line(op: &str, route: AirRoute, count: u64) -> String {
    format!("op={op} route={} archive_count={count}", route.as_str())
}

/// 判定の 1 行。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn archive_verdict_line(verdict: AirArchiveVerdict) -> String {
    format!("archive_verdict={}", verdict.as_str())
}

#[cfg(test)]
mod pure_tests {
    use std::collections::HashSet;
    use std::path::Path;

    use fandhe_silicon_core::air_search::{
        OP_PATTERNS, judge_archive, judge_routes, route_line, search,
    };

    use super::*;

    #[test]
    fn entry_names_exist_in_source() {
        for (_, n, g) in ENTRY_TABLE {
            for name in [n, g] {
                let needle = format!("kernel void {name}(");
                assert!(NATIVE_KERNELS_SOURCE.contains(&needle), "{name}");
            }
        }
    }

    #[test]
    fn entry_names_are_distinct_and_suffixed() {
        let mut seen = HashSet::new();
        for (_, n, g) in ENTRY_TABLE {
            assert!(n.ends_with("_n"), "{n}");
            assert!(g.ends_with("_g"), "{g}");
            assert!(seen.insert(n));
            assert!(seen.insert(g));
        }
        assert_eq!(seen.len(), 8);
    }

    #[test]
    fn table_ids_follow_op_patterns() {
        let table: Vec<&str> = ENTRY_TABLE.iter().map(|e| e.0).collect();
        let patterns: Vec<&str> = OP_PATTERNS.iter().map(|p| p.id).collect();
        assert_eq!(table, patterns);
    }

    #[test]
    fn compile_args_are_exact() {
        let args = compile_args(Path::new("/t/a.air"), Path::new("/t/a.metal"));
        let expected: Vec<OsString> = [
            "-sdk",
            "macosx",
            "metal",
            "-c",
            "-fmetal-math-mode=safe",
            "-o",
            "/t/a.air",
            "/t/a.metal",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
        for a in &args {
            let s = a.to_string_lossy();
            assert!(!s.starts_with("-std="), "{s}");
            assert!(!s.starts_with("-fmetal-math-fp32-functions"), "{s}");
        }
    }

    #[test]
    fn disassemble_args_are_exact() {
        let args = disassemble_args(Path::new("/t/a.air"));
        let expected: Vec<OsString> = [
            "-sdk",
            "macosx",
            "metal-objdump",
            "--disassemble",
            "/t/a.air",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
    }

    /// 合成の archive。N の入口には symbol を埋め、`broken_g` / `blank_n` の添字で G に埋める・N から外す。
    fn synthetic_archives(
        broken_g: Option<usize>,
        blank_n: Option<usize>,
    ) -> Vec<(&'static str, Vec<u8>)> {
        let mut out = Vec::new();
        for (i, (_, n, g)) in ENTRY_TABLE.iter().enumerate() {
            let symbol = OP_PATTERNS[i].symbol;
            let n_bytes = if blank_n == Some(i) {
                b"\0\0".to_vec()
            } else {
                format!("\0{symbol}\0").into_bytes()
            };
            let g_bytes = if broken_g == Some(i) {
                format!("\0{symbol}\0").into_bytes()
            } else {
                b"\0\0".to_vec()
            };
            out.push((*n, n_bytes));
            out.push((*g, g_bytes));
        }
        out
    }

    fn verdict_of(archives: &[(&'static str, Vec<u8>)]) -> AirArchiveVerdict {
        let refs: Vec<(&str, &[u8])> = archives.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        let counts = archive_counts(&refs).expect("counts");
        assert_eq!(counts.len(), 8);
        judge_archive(&counts).expect("judge")
    }

    #[test]
    fn archive_counts_follow_entry_table_order() {
        let archives = synthetic_archives(None, None);
        let refs: Vec<(&str, &[u8])> = archives.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        let counts = archive_counts(&refs).expect("counts");
        for (i, (id, _, _)) in ENTRY_TABLE.iter().enumerate() {
            assert_eq!(counts[2 * i], (*id, AirRoute::N, 1));
            assert_eq!(counts[2 * i + 1], (*id, AirRoute::G, 0));
        }
        assert_eq!(verdict_of(&archives), AirArchiveVerdict::Consistent);
    }

    #[test]
    fn archive_verdicts_follow_counts() {
        assert_eq!(
            verdict_of(&synthetic_archives(Some(2), None)),
            AirArchiveVerdict::Contradicts
        );
        assert_eq!(
            verdict_of(&synthetic_archives(None, Some(3))),
            AirArchiveVerdict::NotObservable
        );
    }

    #[test]
    fn archive_counts_missing_entry_is_none() {
        let archives = synthetic_archives(None, None);
        let refs: Vec<(&str, &[u8])> = archives
            .iter()
            .take(7)
            .map(|(n, b)| (*n, b.as_slice()))
            .collect();
        assert!(archive_counts(&refs).is_none());
    }

    #[test]
    fn archive_lines_have_fixed_shape() {
        assert_eq!(
            archive_count_line("f16-fma", AirRoute::N, 3),
            "op=f16-fma route=N archive_count=3"
        );
        assert_eq!(
            archive_count_line("atomic-add", AirRoute::G, 0),
            "op=atomic-add route=G archive_count=0"
        );
        assert_eq!(
            archive_verdict_line(AirArchiveVerdict::NotObservable),
            "archive_verdict=not-observable"
        );
    }

    /// 最小の IR。N には呼び出しを置き、`broken_g` の添字の G にも呼び出しを置く。
    fn synthetic_ir(broken_g: Option<usize>) -> String {
        let mut text = String::new();
        for (i, (_, n, g)) in ENTRY_TABLE.iter().enumerate() {
            let symbol = OP_PATTERNS[i].symbol;
            text.push_str(&format!(
                "define void @{n}(float %0) {{\n  %1 = call float @{symbol}(float %0)\n  ret void\n}}\n"
            ));
            let body = if broken_g == Some(i) {
                format!("  %1 = call float @{symbol}(float %0)\n")
            } else {
                String::new()
            };
            text.push_str(&format!(
                "define void @{g}(float %0) {{\n{body}  ret void\n}}\n"
            ));
        }
        text
    }

    #[test]
    fn wiring_yields_eight_ok_rows() {
        let text = synthetic_ir(None);
        let report = search(&text, &OP_PATTERNS).expect("search");
        let rows = judge_routes(&report, &ENTRY_TABLE).expect("judge");
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|r| r.ok));
        assert_eq!(
            route_line(&rows[0]),
            format!(
                "op={} route=N function=fandhe_native_f16_fma_n count=1 expected=at-least-1 ok=true",
                F16_FMA_PATTERN.id
            )
        );
    }

    #[test]
    fn call_in_g_entry_is_flagged() {
        let text = synthetic_ir(Some(1));
        let report = search(&text, &OP_PATTERNS).expect("search");
        let rows = judge_routes(&report, &ENTRY_TABLE).expect("judge");
        let bad: Vec<_> = rows.iter().filter(|r| !r.ok).collect();
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0].function, "fandhe_native_subgroup_sum_u32_g");
    }
}

#[cfg(target_os = "macos")]
mod device {
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use fandhe_silicon_core::air_search::{OP_PATTERNS, judge_routes, route_line, search};

    use super::*;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// 終わりに消す一時ディレクトリ。
    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "fandhe-air-search-{}-{}-{}",
                std::process::id(),
                nanos,
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("create scratch dir");
            Self(dir)
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // FB-20
    #[test]
    #[ignore = "touches the Metal toolchain; run only in a dedicated device session"]
    fn offline_compiled_air_has_expected_route_counts() {
        let dir = ScratchDir::new();
        let metal = dir.0.join("native_kernels.metal");
        let air = dir.0.join("native_kernels.air");
        std::fs::write(&metal, NATIVE_KERNELS_SOURCE).expect("write source");

        let compiled = Command::new(XCRUN)
            .args(compile_args(&air, &metal))
            .output()
            .expect("run xcrun metal");
        assert!(
            compiled.status.success(),
            "metal failed: {}",
            String::from_utf8_lossy(&compiled.stderr)
        );

        let disassembled = Command::new(XCRUN)
            .args(disassemble_args(&air))
            .output()
            .expect("run xcrun metal-objdump");
        assert!(
            disassembled.status.success(),
            "metal-objdump failed: {}",
            String::from_utf8_lossy(&disassembled.stderr)
        );
        let text = String::from_utf8(disassembled.stdout).expect("utf-8 disassembly");

        let report = match search(&text, &OP_PATTERNS) {
            Ok(r) => r,
            Err(e) => panic!("search failed: {}", e.as_str()),
        };
        let rows = match judge_routes(&report, &ENTRY_TABLE) {
            Ok(r) => r,
            Err(e) => panic!("judge failed: {}", e.as_str()),
        };
        for row in &rows {
            println!("{}", route_line(row));
        }
        assert_eq!(rows.len(), 8);
        for row in &rows {
            assert!(row.ok, "{}", route_line(row));
        }
    }

    #[cfg(feature = "artifact-inspection")]
    mod archive {
        use fandhe_silicon_core::air_search::judge_archive;
        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::device::{
            DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
        };
        use fandhe_silicon_core::execution::MslMathMode;

        use super::*;
        use crate::backend_metal::MetalDeviceProvider;

        // FB-20
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn runtime_archives_report_name_counts() {
            let device = match MetalDeviceProvider::request(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            }) {
                Ok(d) => d,
                Err(e) => panic!("request failed: {e:?}"),
            };
            let hooks = device.artifact_hooks().expect("artifact hooks");
            let dir = ScratchDir::new();
            let mut archives: Vec<(&str, Vec<u8>)> = Vec::new();
            for (_, n, g) in ENTRY_TABLE {
                for entry in [n, g] {
                    let path = dir.0.join(format!("{entry}.archive"));
                    let bytes = match hooks.compile_and_write_binary_archive(
                        NATIVE_KERNELS_SOURCE,
                        entry,
                        MslMathMode::Safe,
                        &path,
                    ) {
                        Ok(b) => b,
                        Err(e) => panic!("archive failed for {entry}: {e:?}"),
                    };
                    assert!(!bytes.is_empty(), "{entry}");
                    assert_eq!(
                        bytes,
                        std::fs::read(&path).expect("read archive"),
                        "{entry}"
                    );
                    archives.push((entry, bytes));
                }
            }
            let refs: Vec<(&str, &[u8])> =
                archives.iter().map(|(n, b)| (*n, b.as_slice())).collect();
            let counts = archive_counts(&refs).expect("all entries present");
            for (op, route, count) in &counts {
                println!("{}", archive_count_line(op, *route, *count));
            }
            match judge_archive(&counts) {
                Ok(v) => println!("{}", archive_verdict_line(v)),
                Err(e) => panic!("judge failed: {}", e.as_str()),
            }
        }
    }
}
