//! CUDA の N・G の 8 入口の PTX を入口ごとに検索して期待に照らす純粋な部品とその試験（TASK-956 のポインタ）。
//!
//! 対応表・判定・結果の行は device に触れない。入力は PTX のテキストだけで、検索は core の `ptx_search` が行う。

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRoute};
use fandhe_silicon_core::ptx_search::{
    BUILTIN_PATTERNS, F16_INSTRUCTIONS, F32_ATOMIC_ADD_INSTRUCTIONS, PtxSearchError,
    SUBGROUP_INSTRUCTIONS, UnitKind, search,
};

/// 8 入口の 1 行。入口名・経路・操作と、期待の件数を数えるパターンの id。
pub(crate) struct NativePtxEntry {
    pub(crate) name: &'static str,
    pub(crate) op: NativeKernelOp,
    pub(crate) route: NativeKernelRoute,
    pub(crate) pattern: &'static str,
}

/// 8 入口の対応表。並びは `.cu` のソースの順（N の 4 本、続けて G の 4 本）。
pub(crate) const NATIVE_PTX_ENTRIES: [NativePtxEntry; 8] = [
    NativePtxEntry {
        name: "fandhe_native_f16_fma_n",
        op: NativeKernelOp::F16Fma,
        route: NativeKernelRoute::Native,
        pattern: F16_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_subgroup_sum_u32_n",
        op: NativeKernelOp::SubgroupSumU32,
        route: NativeKernelRoute::Native,
        pattern: SUBGROUP_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_subgroup_sum_f32_n",
        op: NativeKernelOp::SubgroupSumF32,
        route: NativeKernelRoute::Native,
        pattern: SUBGROUP_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_atomic_add_f32_n",
        op: NativeKernelOp::AtomicAdd,
        route: NativeKernelRoute::Native,
        pattern: F32_ATOMIC_ADD_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_f16_fma_g",
        op: NativeKernelOp::F16Fma,
        route: NativeKernelRoute::GpuEmulated,
        pattern: F16_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_subgroup_sum_u32_g",
        op: NativeKernelOp::SubgroupSumU32,
        route: NativeKernelRoute::GpuEmulated,
        pattern: SUBGROUP_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_subgroup_sum_f32_g",
        op: NativeKernelOp::SubgroupSumF32,
        route: NativeKernelRoute::GpuEmulated,
        pattern: SUBGROUP_INSTRUCTIONS.id,
    },
    NativePtxEntry {
        name: "fandhe_native_atomic_add_f32_g",
        op: NativeKernelOp::AtomicAdd,
        route: NativeKernelRoute::GpuEmulated,
        pattern: F32_ATOMIC_ADD_INSTRUCTIONS.id,
    },
];

/// 経路の字（N は `N`、G は `G`）。
pub(crate) fn route_label(route: NativeKernelRoute) -> &'static str {
    match route {
        NativeKernelRoute::Native => "N",
        _ => "G",
    }
}

/// 入口 1 つの判定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EntryOutcome {
    /// N は 1 件以上、G は 0 件。
    Ok,
    /// 入口が PTX に無い。
    Missing,
    /// 同じ名前の入口が 2 つ以上ある。
    Duplicate,
    /// N なのに当てるパターンが 0 件。
    NativeNotFound,
    /// G なのに当てるパターンが 1 件以上。
    EmulatedFound,
    /// 検索が `Err` を返した。件数 0 の `Ok` とは区別する。
    SearchFailed(PtxSearchError),
}

/// 入口 1 つの検索の結果と判定。
pub(crate) struct EntryCheck {
    pub(crate) entry: &'static NativePtxEntry,
    /// `BUILTIN_PATTERNS` の順の件数。入口が見つからないときと検索が失敗したときは `None`。
    pub(crate) counts: Option<[u64; 4]>,
    pub(crate) outcome: EntryOutcome,
}

impl EntryCheck {
    /// 当てるパターンの件数。
    pub(crate) fn count(&self) -> Option<u64> {
        let i = BUILTIN_PATTERNS
            .iter()
            .position(|p| p.id == self.entry.pattern)?;
        self.counts.map(|c| c[i])
    }

    pub(crate) fn is_ok(&self) -> bool {
        self.outcome == EntryOutcome::Ok
    }
}

/// PTX を 1 回検索し、対応表の順に 8 入口を判定する。
pub(crate) fn check_ptx(ptx: &str) -> Vec<EntryCheck> {
    let report = match search(ptx, &BUILTIN_PATTERNS) {
        Ok(r) => r,
        Err(e) => {
            return NATIVE_PTX_ENTRIES
                .iter()
                .map(|entry| EntryCheck {
                    entry,
                    counts: None,
                    outcome: EntryOutcome::SearchFailed(e.clone()),
                })
                .collect();
        }
    };
    NATIVE_PTX_ENTRIES
        .iter()
        .map(|entry| {
            let units: Vec<_> = report
                .units
                .iter()
                .filter(|u| u.kind == UnitKind::Entry && u.name == entry.name)
                .collect();
            let (counts, outcome) = match units.as_slice() {
                [] => (None, EntryOutcome::Missing),
                [unit] => {
                    let mut c = [0u64; 4];
                    for (slot, p) in c.iter_mut().zip(BUILTIN_PATTERNS.iter()) {
                        *slot = unit
                            .counts
                            .iter()
                            .find(|pc| pc.id == p.id)
                            .map_or(0, |pc| pc.count);
                    }
                    let own = BUILTIN_PATTERNS
                        .iter()
                        .position(|p| p.id == entry.pattern)
                        .map_or(0, |i| c[i]);
                    let outcome = match (entry.route, own) {
                        (NativeKernelRoute::Native, 0) => EntryOutcome::NativeNotFound,
                        (NativeKernelRoute::Native, _) => EntryOutcome::Ok,
                        (_, 0) => EntryOutcome::Ok,
                        _ => EntryOutcome::EmulatedFound,
                    };
                    (Some(c), outcome)
                }
                _ => (None, EntryOutcome::Duplicate),
            };
            EntryCheck {
                entry,
                counts,
                outcome,
            }
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 結果の行。1 行目は PTX の sha256、続けて入口ごとに 1 行。件数が無い欄は `-`。
pub(crate) fn result_lines(ptx: &str, checks: &[EntryCheck]) -> Vec<String> {
    let mut lines = vec![format!("ptx sha256={}", hex(&sha256_bytes(ptx.as_bytes())))];
    for c in checks {
        let cell = |v: Option<u64>| v.map_or_else(|| "-".to_string(), |n| n.to_string());
        let own = cell(c.count());
        let by = |i: usize| cell(c.counts.map(|k| k[i]));
        lines.push(format!(
            "entry={} route={} pattern={} count={} verdict={} f16={} subgroup={} f32-atomic-add={} matrix-mma={}",
            c.entry.name,
            route_label(c.entry.route),
            c.entry.pattern,
            own,
            if c.is_ok() { "ok" } else { "ng" },
            by(0),
            by(1),
            by(2),
            by(3),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 入口ごとの基本の本文。N は当てる命令を持ち、G は当てない命令だけを持つ。
    fn base_body(name: &str) -> &'static str {
        match name {
            "fandhe_native_f16_fma_n" => "fma.rn.f16 %h1, %h2, %h3, %h4;",
            "fandhe_native_subgroup_sum_u32_n" | "fandhe_native_subgroup_sum_f32_n" => {
                "shfl.sync.bfly.b32 %r1, %r2, 1, 31, -1;"
            }
            "fandhe_native_atomic_add_f32_n" => "red.global.add.f32 [%rd1], %f1;",
            "fandhe_native_atomic_add_f32_g" => "atom.global.cas.b32 %r1, [%rd1], %r2, %r3;",
            _ => "add.f32 %f1, %f2, %f3;\n    ld.shared.u32 %r1, [%rd1];\n    bar.sync 0;",
        }
    }

    /// 8 入口の PTX を作る。`edits` は入口名ごとの本文の置き換え、`omit` は除く入口。
    fn build(edits: &[(&str, &str)], omit: &[&str]) -> String {
        let mut s = String::from(".version 8.0\n.target sm_80\n.address_size 64\n\n");
        for e in &NATIVE_PTX_ENTRIES {
            if omit.contains(&e.name) {
                continue;
            }
            let body = edits
                .iter()
                .find(|(n, _)| *n == e.name)
                .map_or_else(|| base_body(e.name).to_string(), |(_, b)| (*b).to_string());
            s.push_str(&format!(
                ".visible .entry {}(.param .u64 p)\n{{\n    {}\n    ret;\n}}\n\n",
                e.name, body
            ));
        }
        s
    }

    fn find<'a>(checks: &'a [EntryCheck], name: &str) -> &'a EntryCheck {
        checks.iter().find(|c| c.entry.name == name).unwrap()
    }

    // FB-21
    #[test]
    fn base_input_passes_all_eight_entries() {
        let checks = check_ptx(&build(&[], &[]));
        assert_eq!(checks.len(), 8);
        for c in &checks {
            assert!(c.is_ok(), "{}: {:?}", c.entry.name, c.outcome);
            match c.entry.route {
                NativeKernelRoute::Native => assert!(c.count().unwrap() >= 1),
                _ => assert_eq!(c.count(), Some(0)),
            }
        }
    }

    #[test]
    fn emulated_entry_with_f16_instruction_is_flagged() {
        let ptx = build(
            &[("fandhe_native_f16_fma_g", "cvt.rn.f16.f32 %h1, %f1;")],
            &[],
        );
        let checks = check_ptx(&ptx);
        for c in &checks {
            let want = if c.entry.name == "fandhe_native_f16_fma_g" {
                EntryOutcome::EmulatedFound
            } else {
                EntryOutcome::Ok
            };
            assert_eq!(c.outcome, want, "{}", c.entry.name);
        }
    }

    #[test]
    fn native_entry_without_instruction_is_flagged() {
        let ptx = build(
            &[("fandhe_native_subgroup_sum_u32_n", "add.u32 %r1, %r2, %r3;")],
            &[],
        );
        let checks = check_ptx(&ptx);
        let c = find(&checks, "fandhe_native_subgroup_sum_u32_n");
        assert_eq!(c.outcome, EntryOutcome::NativeNotFound);
        assert_eq!(c.count(), Some(0));
        assert_eq!(checks.iter().filter(|c| c.is_ok()).count(), 7);
    }

    #[test]
    fn missing_entry_has_no_counts() {
        let ptx = build(&[], &["fandhe_native_atomic_add_f32_g"]);
        let checks = check_ptx(&ptx);
        let c = find(&checks, "fandhe_native_atomic_add_f32_g");
        assert_eq!(c.outcome, EntryOutcome::Missing);
        assert!(c.counts.is_none());
        assert_eq!(c.count(), None);
        assert_eq!(checks.iter().filter(|c| c.is_ok()).count(), 7);
    }

    #[test]
    fn duplicate_entry_names_fail_every_entry() {
        let mut ptx = build(&[], &[]);
        ptx.push_str(".visible .entry fandhe_native_f16_fma_n(.param .u64 p)\n{\n    ret;\n}\n");
        let checks = check_ptx(&ptx);
        for c in &checks {
            assert_eq!(
                c.outcome,
                EntryOutcome::SearchFailed(PtxSearchError::DuplicateFunctionName)
            );
            assert!(c.counts.is_none());
        }
    }

    #[test]
    fn unbalanced_braces_fail_every_entry() {
        let mut ptx = build(&[], &[]);
        ptx.push_str(".visible .entry open_one(.param .u64 p)\n{\n    ret;\n");
        let checks = check_ptx(&ptx);
        for c in &checks {
            assert_eq!(
                c.outcome,
                EntryOutcome::SearchFailed(PtxSearchError::UnbalancedBraces)
            );
        }
    }

    #[test]
    fn other_patterns_do_not_mix_into_own_count() {
        let ptx = build(
            &[
                (
                    "fandhe_native_subgroup_sum_u32_g",
                    "red.global.add.f32 [%rd1], %f1;",
                ),
                (
                    "fandhe_native_f16_fma_n",
                    "fma.rn.f16 %h1, %h2, %h3, %h4;\n    shfl.sync.bfly.b32 %r1, %r2, 1, 31, -1;",
                ),
            ],
            &[],
        );
        let checks = check_ptx(&ptx);
        let g = find(&checks, "fandhe_native_subgroup_sum_u32_g");
        assert_eq!(g.outcome, EntryOutcome::Ok);
        assert_eq!(g.count(), Some(0));
        assert_eq!(g.counts.unwrap()[2], 1);
        let n = find(&checks, "fandhe_native_f16_fma_n");
        assert_eq!(n.outcome, EntryOutcome::Ok);
        assert_eq!(n.count(), Some(1));
        assert_eq!(n.counts.unwrap()[1], 1);
    }

    #[test]
    fn result_lines_have_fixed_shape() {
        let ptx = build(&[], &["fandhe_native_atomic_add_f32_g"]);
        let checks = check_ptx(&ptx);
        let lines = result_lines(&ptx, &checks);
        assert_eq!(lines.len(), 9);
        let hash = lines[0].strip_prefix("ptx sha256=").unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(
            lines[1],
            "entry=fandhe_native_f16_fma_n route=N pattern=f16 count=1 verdict=ok f16=1 subgroup=0 f32-atomic-add=0 matrix-mma=0"
        );
        assert_eq!(
            lines[8],
            "entry=fandhe_native_atomic_add_f32_g route=G pattern=f32-atomic-add count=- verdict=ng f16=- subgroup=- f32-atomic-add=- matrix-mma=-"
        );
        for (line, e) in lines[1..].iter().zip(NATIVE_PTX_ENTRIES.iter()) {
            assert!(line.starts_with(&format!("entry={} ", e.name)));
        }
    }

    #[test]
    fn result_line_hash_matches_known_value() {
        let lines = result_lines("", &[]);
        assert_eq!(
            lines,
            ["ptx sha256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"]
        );
    }

    #[test]
    fn entry_table_shape() {
        for (i, a) in NATIVE_PTX_ENTRIES.iter().enumerate() {
            assert!(
                NATIVE_PTX_ENTRIES
                    .iter()
                    .skip(i + 1)
                    .all(|b| b.name != a.name)
            );
            assert!(BUILTIN_PATTERNS.iter().any(|p| p.id == a.pattern));
            let suffix = match a.route {
                NativeKernelRoute::Native => "_n",
                _ => "_g",
            };
            assert!(a.name.ends_with(suffix), "{}", a.name);
        }
        for route in [NativeKernelRoute::Native, NativeKernelRoute::GpuEmulated] {
            let ops: Vec<_> = NATIVE_PTX_ENTRIES
                .iter()
                .filter(|e| e.route == route)
                .map(|e| e.op)
                .collect();
            assert_eq!(ops.len(), 4);
            for op in [
                NativeKernelOp::F16Fma,
                NativeKernelOp::SubgroupSumU32,
                NativeKernelOp::SubgroupSumF32,
                NativeKernelOp::AtomicAdd,
            ] {
                assert_eq!(ops.iter().filter(|o| **o == op).count(), 1);
            }
        }
    }
}
