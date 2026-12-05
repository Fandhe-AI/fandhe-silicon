//! 2 つのフロー（GEMM→加算→Relu と、バッチの積和→部分 Top-k）の試験が背後実装をまたいで使う、入力・CPU の参照・
//! バッチの起動の形・候補の併合・判定と出力の行（TASK-433 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device に触らず、どの OS でも流れる。device の試験のファイルは、
//! ここで作った入力を `dispatch_flow` に渡し、戻った出力をここの判定に渡す。エラーは固定の英語の文言で、値を含めない。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::cpu_reference::{ReferenceError, reference_gemm_f32};
use fandhe_silicon_core::parity::gemm_inputs::SplitMix64;
use fandhe_silicon_core::parity::tolerance::{T1, compare_f32};
use fandhe_silicon_core::parity::topk::{TopKEntry, compare_topk, reference_topk_f32};
use fandhe_silicon_core::test_frame::Verdict;

/// 加算の第 2 項を作る擬似乱数の seed。
const ADDEND_SEED: u64 = 0x5EED_0A11_0000_0001;
/// クエリと文書を作る擬似乱数の seed。
pub(crate) const INPUT_SEED: u64 = 0x5EED_0B47_0000_0001;
/// 取り出す上位の件数。
pub(crate) const TOP_K: usize = 10;
/// 部分 Top-k の局所の配列の上限。カーネルの `MAX_K` と同じ値。
pub(crate) const MAX_K: usize = 16;
/// 部分 Top-k の threadgroup あたりのスレッド数。
const TOPK_THREADS: u32 = 256;
/// 得点の threadgroup の一辺のスレッド数。
const SCORE_TILE: u32 = 16;

/// 部分 Top-k が埋まらない枠に書く番号。
const SENTINEL_INDEX: u32 = u32::MAX;

/// 試験の規模。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scale {
    /// 文書の数。
    pub(crate) n_docs: usize,
    /// 次元。
    pub(crate) dim: usize,
    /// クエリの数。
    pub(crate) n_queries: usize,
}

/// 小さい方の規模。
pub(crate) const SMALL: Scale = Scale {
    n_docs: 20_000,
    dim: 128,
    n_queries: 64,
};
/// 大きい方の規模。
pub(crate) const LARGE: Scale = Scale {
    n_docs: 100_000,
    dim: 128,
    n_queries: 64,
};

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaseError {
    /// 要素数・バイト数・添字が表せる範囲を超えた。
    SizeOverflow,
    /// 規模に 0 がある。
    EmptyScale,
    /// 列の長さが期待と違う。
    LengthMismatch,
    /// `k` が 0 か上限を超えた。
    InvalidK,
    /// 列の確保に失敗した。
    AllocationFailed,
}

impl fmt::Display for CaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::SizeOverflow => "size exceeds the supported range",
            Self::EmptyScale => "scale has a zero dimension",
            Self::LengthMismatch => "sequence length does not match",
            Self::InvalidK => "k is outside the supported range",
            Self::AllocationFailed => "allocation failed",
        };
        f.write_str(msg)
    }
}

impl CaseError {
    /// 失敗の行に出す固定の語。
    pub(crate) fn kind(self) -> &'static str {
        match self {
            Self::SizeOverflow => "size-overflow",
            Self::EmptyScale => "empty-scale",
            Self::LengthMismatch => "length-mismatch",
            Self::InvalidK => "invalid-k",
            Self::AllocationFailed => "allocation-failed",
        }
    }
}

impl Scale {
    /// 規模の各積が `u32` の添字に収まることを確かめる。0 の規模と、積のあふれは `Err`。
    fn check(&self, k: usize) -> Result<(), CaseError> {
        if self.n_docs == 0 || self.dim == 0 || self.n_queries == 0 {
            return Err(CaseError::EmptyScale);
        }
        check_k(k)?;
        let products = [
            self.n_queries.checked_mul(self.dim),
            self.n_docs.checked_mul(self.dim),
            self.n_queries.checked_mul(self.n_docs),
            self.n_queries
                .checked_mul(TOPK_THREADS as usize)
                .and_then(|v| v.checked_mul(k)),
        ];
        for p in products {
            let p = p.ok_or(CaseError::SizeOverflow)?;
            u32::try_from(p).map_err(|_| CaseError::SizeOverflow)?;
        }
        Ok(())
    }

    fn query_len(&self) -> Result<usize, CaseError> {
        self.n_queries
            .checked_mul(self.dim)
            .ok_or(CaseError::SizeOverflow)
    }

    fn doc_len(&self) -> Result<usize, CaseError> {
        self.n_docs
            .checked_mul(self.dim)
            .ok_or(CaseError::SizeOverflow)
    }

    pub(crate) fn score_len(&self) -> Result<usize, CaseError> {
        self.n_queries
            .checked_mul(self.n_docs)
            .ok_or(CaseError::SizeOverflow)
    }

    /// 全クエリの候補の数（クエリ × 256 スレッド × `k`）。
    pub(crate) fn candidate_len(&self, k: usize) -> Result<usize, CaseError> {
        (TOPK_THREADS as usize)
            .checked_mul(k)
            .and_then(|v| v.checked_mul(self.n_queries))
            .ok_or(CaseError::SizeOverflow)
    }

    /// 出力の行に使う `<文書の数>:<次元>:<クエリの数>`。
    fn label(&self) -> String {
        format!("{}:{}:{}", self.n_docs, self.dim, self.n_queries)
    }
}

fn check_k(k: usize) -> Result<(), CaseError> {
    if k == 0 || k > MAX_K {
        return Err(CaseError::InvalidK);
    }
    Ok(())
}

/// クエリ（Q×D）と文書（N×D）。いずれも行優先。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BatchInputs {
    pub(crate) queries: Vec<f32>,
    pub(crate) docs: Vec<f32>,
}

/// 同じ流れから、クエリ、続けて文書を作る。
pub(crate) fn generate_inputs(scale: Scale, seed: u64) -> Result<BatchInputs, CaseError> {
    let q_len = scale.query_len()?;
    let d_len = scale.doc_len()?;
    let mut rng = SplitMix64::new(seed);
    let queries: Vec<f32> = (0..q_len).map(|_| rng.next_signed_unit_f32()).collect();
    let docs: Vec<f32> = (0..d_len).map(|_| rng.next_signed_unit_f32()).collect();
    Ok(BatchInputs { queries, docs })
}

/// 得点（Q×N）の CPU の参照。各要素は `0.0` から始め、`d` の昇順に `mul_add` で積む。
pub(crate) fn reference_scores(scale: Scale, inputs: &BatchInputs) -> Result<Vec<f32>, CaseError> {
    scale.check(1)?;
    if inputs.queries.len() != scale.query_len()? || inputs.docs.len() != scale.doc_len()? {
        return Err(CaseError::LengthMismatch);
    }
    let mut out = Vec::with_capacity(scale.score_len()?);
    for q in inputs.queries.chunks_exact(scale.dim) {
        for doc in inputs.docs.chunks_exact(scale.dim) {
            let mut acc = 0.0f32;
            for (&a, &b) in q.iter().zip(doc) {
                acc = a.mul_add(b, acc);
            }
            out.push(acc);
        }
    }
    Ok(out)
}

/// 部分 Top-k が書いた候補を、クエリごとの上位 `k` 件にまとめる。
///
/// 有限でない値と番兵の番号は除く。値の大きい順（`f32::total_cmp`）、同じ値は番号の小さい順に並べる。
/// 2 つの列の長さが `n_queries × 256 × k` でなければ `Err`。
pub(crate) fn merge_candidates(
    vals: &[f32],
    idx: &[u32],
    n_queries: usize,
    k: usize,
) -> Result<Vec<Vec<TopKEntry>>, CaseError> {
    check_k(k)?;
    let stride = (TOPK_THREADS as usize)
        .checked_mul(k)
        .ok_or(CaseError::SizeOverflow)?;
    let total = stride
        .checked_mul(n_queries)
        .ok_or(CaseError::SizeOverflow)?;
    if vals.len() != total || idx.len() != total {
        return Err(CaseError::LengthMismatch);
    }
    let mut rows = Vec::with_capacity(n_queries);
    for (v_row, i_row) in vals.chunks_exact(stride).zip(idx.chunks_exact(stride)) {
        let mut entries: Vec<TopKEntry> = v_row
            .iter()
            .zip(i_row)
            .filter(|(v, i)| v.is_finite() && **i != SENTINEL_INDEX)
            .map(|(v, i)| TopKEntry::new(*i, *v))
            .collect();
        entries.sort_unstable_by(|a, b| {
            b.score()
                .total_cmp(&a.score())
                .then(a.slot().cmp(&b.slot()))
        });
        entries.truncate(k);
        rows.push(entries);
    }
    Ok(rows)
}

/// 1 回の起動の形。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    /// threadgroup あたりのスレッド数。
    pub(crate) threads: [u32; 3],
    /// threadgroup の数。
    pub(crate) groups: [u32; 3],
    /// 束縛と定数の slot の並び。
    pub(crate) layout: Vec<u32>,
    /// 定数の slot とネイティブエンディアンのバイト列。
    pub(crate) constants: Vec<(u32, Vec<u8>)>,
}

pub(crate) fn to_u32(x: usize) -> Result<u32, CaseError> {
    u32::try_from(x).map_err(|_| CaseError::SizeOverflow)
}

/// 得点の段の起動の形。定数は `{ n_docs, dim, n_queries }`。
pub(crate) fn scores_launch(scale: Scale) -> Result<Launch, CaseError> {
    scale.check(1)?;
    let n = to_u32(scale.n_docs)?;
    let d = to_u32(scale.dim)?;
    let q = to_u32(scale.n_queries)?;
    Ok(Launch {
        threads: [SCORE_TILE, SCORE_TILE, 1],
        groups: [n.div_ceil(SCORE_TILE), q.div_ceil(SCORE_TILE), 1],
        layout: vec![0, 1, 2, 3],
        constants: vec![(3, u32_ne_bytes(&[n, d, q]))],
    })
}

/// 部分 Top-k の段の起動の形。定数は `{ n_docs, k }`。
pub(crate) fn topk_launch(scale: Scale, k: usize) -> Result<Launch, CaseError> {
    scale.check(k)?;
    let n = to_u32(scale.n_docs)?;
    let q = to_u32(scale.n_queries)?;
    let k = to_u32(k)?;
    Ok(Launch {
        threads: [TOPK_THREADS, 1, 1],
        groups: [q, 1, 1],
        layout: vec![0, 1, 2, 3],
        constants: vec![(3, u32_ne_bytes(&[n, k]))],
    })
}

/// `u32` の列をネイティブエンディアンのバイト列にする。
pub(crate) fn u32_ne_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// 2 つの列の要素ごとの差の絶対値の最大。NaN を含めば無限大。長さが違えば `None`。
pub(crate) fn max_abs_diff(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() {
        return None;
    }
    let mut max = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        let d = (x - y).abs();
        if d.is_nan() {
            return Some(f32::INFINITY);
        }
        max = max.max(d);
    }
    Some(max)
}

/// 加算の第 2 項（`len` 要素）。固定の seed の擬似乱数で作る。
pub(crate) fn addend(len: usize) -> Result<Vec<f32>, CaseError> {
    let mut v = Vec::new();
    v.try_reserve_exact(len)
        .map_err(|_| CaseError::AllocationFailed)?;
    let mut rng = SplitMix64::new(ADDEND_SEED);
    for _ in 0..len {
        v.push(rng.next_signed_unit_f32());
    }
    Ok(v)
}

/// GEMM→加算→Relu の 3 段の出力。CPU の参照と device の出力の両方がこの形。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FlowOutputs {
    pub(crate) gemm: Vec<f32>,
    pub(crate) add: Vec<f32>,
    pub(crate) relu: Vec<f32>,
}

/// 3 段の CPU の参照。GEMM は共通の crate の `reference_gemm_f32`（`k` の昇順の `mul_add`）、加算は GEMM の出力と
/// `second` の和、Relu は `x > 0` ならその値で、それ以外（`-0.0` と NaN も）は `+0.0`。
pub(crate) fn flow_reference(
    a: &[f32],
    b: &[f32],
    m: usize,
    k: usize,
    n: usize,
    second: &[f32],
) -> Result<FlowOutputs, CaseError> {
    let gemm = reference_gemm_f32(a, b, m, k, n).map_err(|e| match e {
        ReferenceError::AllocationFailed => CaseError::AllocationFailed,
        ReferenceError::SizeOverflow => CaseError::SizeOverflow,
        _ => CaseError::LengthMismatch,
    })?;
    if second.len() != gemm.len() {
        return Err(CaseError::LengthMismatch);
    }
    let add: Vec<f32> = gemm.iter().zip(second).map(|(g, s)| g + s).collect();
    let relu = add.iter().map(|&x| if x > 0.0 { x } else { 0.0 }).collect();
    Ok(FlowOutputs { gemm, add, relu })
}

/// 1 段の出力を CPU の参照と `t-1` で比べ、`tag` の後に要素数・差の最大・判定の行を出す。長さが違えば `Mismatch`。
pub(crate) fn stage_verdict(tag: &str, want: &[f32], got: &[f32]) -> Verdict {
    let v = match compare_f32(want, got, T1) {
        Ok(cmp) => Verdict::from(&cmp),
        Err(_) => Verdict::Mismatch,
    };
    println!(
        "{tag} len={} max_abs_diff={:?} verdict={v:?}",
        got.len(),
        max_abs_diff(want, got)
    );
    v
}

/// 3 段の出力がどれも CPU の参照と一致したときだけ `Match`。段ごとに比べの行と出力の行を出す。
pub(crate) fn flow_verdict(shape: &str, want: &FlowOutputs, got: &FlowOutputs) -> Verdict {
    let mut all = Verdict::Match;
    for (stage, want, got) in [
        ("gemm", &want.gemm, &got.gemm),
        ("add", &want.add, &got.add),
        ("relu", &want.relu, &got.relu),
    ] {
        let tag = format!("flow=a shape={shape} stage={stage}");
        if stage_verdict(&tag, want, got) != Verdict::Match {
            all = Verdict::Mismatch;
        }
        println!("{}", output_line(&tag, got.iter().map(|x| x.to_bits())));
    }
    all
}

/// バッチの積和→部分 Top-k の出力（得点と、候補の値・番号）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BatchOutputs {
    pub(crate) scores: Vec<f32>,
    pub(crate) cand_vals: Vec<f32>,
    pub(crate) cand_idx: Vec<u32>,
}

/// 得点が CPU の参照 `want_scores` と `t-1` で一致し、候補の併合が全クエリで、出力の得点の全量からの Top-k と
/// `t-2` で一致したときだけ `Match`。出力の行 3 つと比べの行を出す。
pub(crate) fn batch_verdict(
    scale: Scale,
    k: usize,
    want_scores: &[f32],
    out: &BatchOutputs,
) -> Verdict {
    let tag = format!("flow=b scale={}", scale.label());
    let bits = |values: &[f32]| values.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    for (kind, words) in [
        ("scores", bits(&out.scores)),
        ("candidates_idx", out.cand_idx.clone()),
        ("candidates_score", bits(&out.cand_vals)),
    ] {
        println!(
            "{}",
            output_line(&format!("{tag} kind={kind}"), words.into_iter())
        );
    }
    let scores_verdict = match compare_f32(want_scores, &out.scores, T1) {
        Ok(cmp) => Verdict::from(&cmp),
        Err(_) => Verdict::Mismatch,
    };
    let merged = match merge_candidates(&out.cand_vals, &out.cand_idx, scale.n_queries, k) {
        Ok(m) => m,
        Err(e) => {
            println!("merge failed: {e}");
            return Verdict::Mismatch;
        }
    };
    let mut matched = 0usize;
    for (q, got) in merged.iter().enumerate() {
        let Some(row) = out.scores.get(q * scale.n_docs..(q + 1) * scale.n_docs) else {
            continue;
        };
        let Ok(want) = reference_topk_f32(row, k) else {
            continue;
        };
        if let Ok(cmp) = compare_topk(&want, got)
            && cmp.is_match()
        {
            matched += 1;
        }
    }
    let topk_ok = matched == scale.n_queries && merged.len() == scale.n_queries;
    let verdict = if scores_verdict == Verdict::Match && topk_ok {
        Verdict::Match
    } else {
        Verdict::Mismatch
    };
    println!(
        "{tag} k={k} scores_max_abs_diff={:?} topk_matched={matched}/{} verdict={verdict:?}",
        max_abs_diff(want_scores, &out.scores),
        scale.n_queries
    );
    verdict
}

/// 出力 1 つの行。`tag` の後に、要素数・バイト数・要素をリトルエンディアンで並べたバイト列の sha256。
pub(crate) fn output_line(tag: &str, words: impl Iterator<Item = u32>) -> String {
    let bytes: Vec<u8> = words.flat_map(u32::to_le_bytes).collect();
    let digest: String = sha256_bytes(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!(
        "output {tag} len={} bytes={} sha256={digest}",
        bytes.len() / 4,
        bytes.len()
    )
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    fn tiny() -> Scale {
        Scale {
            n_docs: 3,
            dim: 2,
            n_queries: 2,
        }
    }

    #[test]
    fn scores_reference_is_ascending_mul_add() {
        let scale = Scale {
            n_docs: 1,
            dim: 2,
            n_queries: 1,
        };
        let e = 2.0f32.powi(-13);
        let inputs = BatchInputs {
            queries: vec![1.0, 1.0 + e],
            docs: vec![-1.0, 1.0 - e],
        };
        let out = reference_scores(scale, &inputs).expect("scores");
        assert_eq!(out, vec![-(2.0f32.powi(-26))]);
        // 積を丸めてから足す素朴な式では 0 になる。
        let naive = std::hint::black_box(-1.0f32) + std::hint::black_box(1.0 + e) * (1.0 - e);
        assert_eq!(naive, 0.0);
        assert_ne!(out[0], naive);
    }

    #[test]
    fn scores_reference_lays_out_query_major() {
        let inputs = BatchInputs {
            queries: vec![1.0, 0.0, 0.0, 1.0],
            docs: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        };
        let out = reference_scores(tiny(), &inputs).expect("scores");
        assert_eq!(out, vec![1.0, 3.0, 5.0, 2.0, 4.0, 6.0]);
    }

    #[test]
    fn scores_reference_rejects_bad_lengths_and_empty_scale() {
        let inputs = BatchInputs {
            queries: vec![1.0; 3],
            docs: vec![1.0; 6],
        };
        assert_eq!(
            reference_scores(tiny(), &inputs),
            Err(CaseError::LengthMismatch)
        );
        let zero = Scale {
            n_docs: 0,
            ..tiny()
        };
        assert_eq!(reference_scores(zero, &inputs), Err(CaseError::EmptyScale));
    }

    #[test]
    fn inputs_are_deterministic_and_sized() {
        let a = generate_inputs(tiny(), INPUT_SEED).expect("a");
        let b = generate_inputs(tiny(), INPUT_SEED).expect("b");
        assert_eq!(a, b);
        assert_eq!(a.queries.len(), 4);
        assert_eq!(a.docs.len(), 6);
        // 1 本の流れの先頭からクエリ、続けて文書。
        let mut rng = SplitMix64::new(INPUT_SEED);
        for v in a.queries.iter().chain(&a.docs) {
            assert_eq!(v.to_bits(), rng.next_signed_unit_f32().to_bits());
        }
        let small = generate_inputs(SMALL, INPUT_SEED).expect("small");
        assert_eq!(
            (small.queries.len(), small.docs.len()),
            (64 * 128, 20_000 * 128)
        );
        let c = generate_inputs(tiny(), INPUT_SEED ^ 1).expect("c");
        assert_ne!(a, c);
        assert!(
            a.queries
                .iter()
                .chain(&a.docs)
                .all(|v| (-1.0..1.0).contains(v))
        );
    }

    /// 1 クエリ分の候補（256 × k 件）を作る。先頭の `head` 以外は番兵。
    fn padded(head: &[(f32, u32)], k: usize) -> (Vec<f32>, Vec<u32>) {
        let total = TOPK_THREADS as usize * k;
        let mut vals = vec![f32::NEG_INFINITY; total];
        let mut idx = vec![SENTINEL_INDEX; total];
        for (i, (v, s)) in head.iter().enumerate() {
            vals[i] = *v;
            idx[i] = *s;
        }
        (vals, idx)
    }

    fn pairs(row: &[TopKEntry]) -> Vec<(u32, f32)> {
        row.iter().map(|e| (e.slot(), e.score())).collect()
    }

    #[test]
    fn merge_orders_by_value_then_index() {
        let (vals, idx) = padded(&[(1.0, 7), (3.0, 9), (3.0, 2), (2.0, 4), (3.0, 5)], 3);
        let rows = merge_candidates(&vals, &idx, 1, 3).expect("merge");
        assert_eq!(pairs(&rows[0]), vec![(2, 3.0), (5, 3.0), (9, 3.0)]);
    }

    #[test]
    fn merge_ranks_signed_zeros_by_total_order() {
        let (vals, idx) = padded(&[(0.0, 7), (-0.0, 1), (0.0, 3)], 2);
        let rows = merge_candidates(&vals, &idx, 1, 2).expect("merge");
        assert_eq!(
            rows[0]
                .iter()
                .map(|e| (e.slot(), e.score_bits()))
                .collect::<Vec<_>>(),
            vec![(3, 0.0f32.to_bits()), (7, 0.0f32.to_bits())]
        );
    }

    #[test]
    fn merge_drops_non_finite_and_sentinels() {
        let (vals, idx) = padded(
            &[
                (f32::NAN, 1),
                (f32::INFINITY, 2),
                (f32::NEG_INFINITY, 3),
                (0.5, SENTINEL_INDEX),
                (-1.0, 8),
            ],
            2,
        );
        let rows = merge_candidates(&vals, &idx, 1, 2).expect("merge");
        assert_eq!(pairs(&rows[0]), vec![(8, -1.0)]);
    }

    #[test]
    fn merge_returns_fewer_than_k_when_candidates_run_out() {
        let (vals, idx) = padded(&[(4.0, 1), (5.0, 0)], 4);
        let rows = merge_candidates(&vals, &idx, 1, 4).expect("merge");
        assert_eq!(pairs(&rows[0]), vec![(0, 5.0), (1, 4.0)]);
    }

    #[test]
    fn merge_keeps_query_boundaries() {
        let k = 2;
        let (mut vals, mut idx) = padded(&[(1.0, 10)], k);
        let (v2, i2) = padded(&[(9.0, 20)], k);
        vals.extend(v2);
        idx.extend(i2);
        let rows = merge_candidates(&vals, &idx, 2, k).expect("merge");
        assert_eq!(rows.len(), 2);
        assert_eq!(pairs(&rows[0]), vec![(10, 1.0)]);
        assert_eq!(pairs(&rows[1]), vec![(20, 9.0)]);
    }

    #[test]
    fn merge_rejects_length_mismatch_and_bad_k() {
        let (vals, idx) = padded(&[], 2);
        assert_eq!(
            merge_candidates(&vals, &idx, 2, 2).err(),
            Some(CaseError::LengthMismatch)
        );
        assert_eq!(
            merge_candidates(&vals, &idx, 1, 1).err(),
            Some(CaseError::LengthMismatch)
        );
        assert_eq!(
            merge_candidates(&vals, &idx[1..], 1, 2).err(),
            Some(CaseError::LengthMismatch)
        );
        assert_eq!(
            merge_candidates(&vals, &idx, 1, 0).err(),
            Some(CaseError::InvalidK)
        );
        assert_eq!(
            merge_candidates(&vals, &idx, 1, MAX_K + 1).err(),
            Some(CaseError::InvalidK)
        );
    }

    fn words(bytes: &[u8]) -> Vec<u32> {
        let (words, rest) = bytes.as_chunks::<4>();
        assert!(rest.is_empty());
        words.iter().map(|w| u32::from_ne_bytes(*w)).collect()
    }

    #[test]
    fn scores_launch_follows_the_scale() {
        let small = scores_launch(SMALL).expect("small");
        assert_eq!(small.threads, [16, 16, 1]);
        assert_eq!(small.groups, [1250, 4, 1]);
        assert_eq!(small.layout, vec![0, 1, 2, 3]);
        assert_eq!(small.constants.len(), 1);
        assert_eq!(small.constants[0].0, 3);
        assert_eq!(small.constants[0].1.len(), 12);
        assert_eq!(words(&small.constants[0].1), vec![20_000, 128, 64]);

        let large = scores_launch(LARGE).expect("large");
        assert_eq!(large.groups, [6250, 4, 1]);
        assert_eq!(words(&large.constants[0].1), vec![100_000, 128, 64]);
    }

    #[test]
    fn scores_launch_rounds_groups_up() {
        let scale = Scale {
            n_docs: 17,
            dim: 3,
            n_queries: 33,
        };
        let l = scores_launch(scale).expect("launch");
        assert_eq!(l.groups, [2, 3, 1]);
    }

    #[test]
    fn topk_launch_uses_one_group_per_query() {
        let l = topk_launch(LARGE, TOP_K).expect("launch");
        assert_eq!(l.threads, [256, 1, 1]);
        assert_eq!(l.groups, [64, 1, 1]);
        assert_eq!(l.layout, vec![0, 1, 2, 3]);
        assert_eq!(l.constants.len(), 1);
        assert_eq!(l.constants[0].0, 3);
        assert_eq!(l.constants[0].1.len(), 8);
        assert_eq!(words(&l.constants[0].1), vec![100_000, 10]);
        let small = topk_launch(SMALL, TOP_K).expect("small");
        assert_eq!(words(&small.constants[0].1), vec![20_000, 10]);
    }

    #[test]
    fn launch_rejects_bad_k_and_overflowing_scales() {
        assert_eq!(topk_launch(SMALL, 0), Err(CaseError::InvalidK));
        assert_eq!(topk_launch(SMALL, MAX_K + 1), Err(CaseError::InvalidK));
        assert!(topk_launch(SMALL, MAX_K).is_ok());
        let huge = Scale {
            n_docs: usize::MAX,
            dim: 2,
            n_queries: 1,
        };
        assert_eq!(scores_launch(huge), Err(CaseError::SizeOverflow));
        let wide = Scale {
            n_docs: 1 << 30,
            dim: 8,
            n_queries: 1,
        };
        assert_eq!(scores_launch(wide), Err(CaseError::SizeOverflow));
        let empty = Scale {
            n_queries: 0,
            ..SMALL
        };
        assert_eq!(scores_launch(empty), Err(CaseError::EmptyScale));
    }

    #[test]
    fn max_abs_diff_reports_nan_and_length() {
        assert_eq!(max_abs_diff(&[1.0, 2.0], &[1.5, 2.0]), Some(0.5));
        assert_eq!(max_abs_diff(&[f32::NAN], &[0.0]), Some(f32::INFINITY));
        assert_eq!(max_abs_diff(&[1.0], &[1.0, 2.0]), None);
    }

    #[test]
    fn candidate_and_score_lengths_follow_the_scale() {
        let scale = tiny();
        assert_eq!(scale.score_len(), Ok(6));
        assert_eq!(scale.candidate_len(4), Ok(2 * 256 * 4));
        assert_eq!(SMALL.label(), "20000:128:64");
        assert_eq!(LARGE.label(), "100000:128:64");
    }

    #[test]
    fn addend_is_deterministic() {
        let a = addend(1517).expect("addend");
        assert_eq!(a.len(), 1517);
        assert_eq!(a, addend(1517).expect("again"));
        let mut rng = SplitMix64::new(ADDEND_SEED);
        for v in &a[..3] {
            assert_eq!(v.to_bits(), rng.next_signed_unit_f32().to_bits());
        }
        assert_eq!(addend(usize::MAX), Err(CaseError::AllocationFailed));
    }

    #[test]
    fn flow_reference_is_ascending_mul_add_then_add_then_relu() {
        let e = 2.0f32.powi(-13);
        let a = [1.0 + e, 1.0, -3.0, 0.5];
        let b = [1.0 + e, 2.0, -1.0, -4.0];
        let second = [-1.0, 0.0, 6.0, -1.0];
        let got = flow_reference(&a, &b, 2, 2, 2, &second).expect("reference");
        let ascending =
            |i: usize, j: usize| a[i * 2 + 1].mul_add(b[2 + j], a[i * 2].mul_add(b[j], 0.0));
        let want = [
            ascending(0, 0),
            ascending(0, 1),
            ascending(1, 0),
            ascending(1, 1),
        ];
        assert_eq!(
            got.gemm.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            want.map(f32::to_bits)
        );
        // 0 から昇順に積むと 2^-12 で、逆の順に積むと 2^-12 + 2^-26 になる。
        assert_eq!(got.gemm[0].to_bits(), 2.0f32.powi(-12).to_bits());
        assert_ne!(
            got.gemm[0].to_bits(),
            a[0].mul_add(b[0], a[1].mul_add(b[2], 0.0)).to_bits()
        );
        for (i, s) in second.iter().enumerate() {
            assert_eq!(got.add[i].to_bits(), (got.gemm[i] + s).to_bits());
        }
        assert!(got.add[2] > 0.0);
        assert_eq!(got.relu[2].to_bits(), got.add[2].to_bits());
        for i in [0, 1, 3] {
            assert!(got.add[i] < 0.0);
            assert_eq!(got.relu[i].to_bits(), 0.0f32.to_bits());
        }
        let nan = flow_reference(&[f32::NAN], &[1.0], 1, 1, 1, &[0.0]).expect("nan");
        assert_eq!(nan.relu[0].to_bits(), 0.0f32.to_bits());
        // 積が負の側で 0 に丸まると GEMM は `-0.0` で、加算も `-0.0`、Relu は `+0.0`。
        let zero = flow_reference(&[-1e-30], &[1e-30], 1, 1, 1, &[-0.0]).expect("zero");
        assert_eq!(zero.add[0].to_bits(), (-0.0f32).to_bits());
        assert_eq!(zero.relu[0].to_bits(), 0.0f32.to_bits());
        for (a, second) in [(&a[..], &second[..3]), (&a[..3], &second[..])] {
            assert_eq!(
                flow_reference(a, &b, 2, 2, 2, second),
                Err(CaseError::LengthMismatch)
            );
        }
    }

    #[test]
    fn flow_verdict_needs_every_stage_to_match() {
        let want = flow_reference(&[1.0, 2.0], &[3.0, 4.0], 1, 2, 1, &[-1.0]).expect("reference");
        assert_eq!(flow_verdict("tiny", &want, &want), Verdict::Match);
        for stage in 0..3 {
            let mut got = want.clone();
            [&mut got.gemm, &mut got.add, &mut got.relu][stage][0] += 1.0;
            assert_eq!(flow_verdict("tiny", &want, &got), Verdict::Mismatch);
        }
        let mut short = want.clone();
        short.relu.clear();
        assert_eq!(flow_verdict("tiny", &want, &short), Verdict::Mismatch);
    }

    #[test]
    fn batch_verdict_needs_the_scores_and_every_query_to_match() {
        let scale = tiny();
        let k = 2;
        let inputs = BatchInputs {
            queries: vec![1.0, 0.0, 0.0, 1.0],
            docs: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        };
        let want = reference_scores(scale, &inputs).expect("scores");
        let (mut cand_vals, mut cand_idx) = padded(&[(3.0, 1), (5.0, 2)], k);
        let (vals, idx) = padded(&[(6.0, 2), (4.0, 1)], k);
        cand_vals.extend(vals);
        cand_idx.extend(idx);
        let good = BatchOutputs {
            scores: want.clone(),
            cand_vals,
            cand_idx,
        };
        assert_eq!(batch_verdict(scale, k, &want, &good), Verdict::Match);
        // 得点だけが参照と違う（Top-k は出力の得点からのものと合う）。
        assert_eq!(
            batch_verdict(scale, k, &[0.0, 3.0, 5.0, 2.0, 4.0, 6.0], &good),
            Verdict::Mismatch
        );
        // 2 番目のクエリの候補の番号だけが違う。
        let mut wrong = good.clone();
        wrong.cand_idx[TOPK_THREADS as usize * k] = 0;
        assert_eq!(batch_verdict(scale, k, &want, &wrong), Verdict::Mismatch);
        let mut short = good.clone();
        short.cand_idx.pop();
        assert_eq!(batch_verdict(scale, k, &want, &short), Verdict::Mismatch);
        let mut fewer = good;
        fewer.scores.truncate(scale.n_docs);
        assert_eq!(
            batch_verdict(scale, k, &want[..scale.n_docs], &fewer),
            Verdict::Mismatch
        );
    }

    #[test]
    fn output_lines_hash_the_little_endian_words() {
        let words = [1.0f32, -0.0].map(f32::to_bits);
        assert_eq!(
            output_line("flow=a shape=odd37x41x53 stage=gemm", words.into_iter()),
            "output flow=a shape=odd37x41x53 stage=gemm len=2 bytes=8 sha256=0cd40d287b3669a987311a242f957a55c86c626a988a6f0136e0b627684c9fdb"
        );
    }

    /// 入力・参照・判定が、crate の中のほかの module・背後実装の種類・条件付きのコンパイルに触れない。
    #[test]
    fn the_cases_do_not_depend_on_a_backend() {
        let source = include_str!("dispatch_flow_cases.rs");
        let body = source.split("#[cfg(test)]").next().expect("body");
        assert!(body.contains("fn batch_verdict("));
        for word in ["crate::", "BackendKind", "cfg(", "cfg!", "cfg_attr"] {
            assert!(!body.contains(word), "{word}");
        }
    }

    #[test]
    fn error_messages_are_fixed_without_values() {
        for e in [
            CaseError::SizeOverflow,
            CaseError::EmptyScale,
            CaseError::LengthMismatch,
            CaseError::InvalidK,
            CaseError::AllocationFailed,
        ] {
            let s = e.to_string();
            assert!(!s.is_empty());
            assert!(!s.chars().any(|c| c.is_ascii_digit()), "{s}");
            assert!(!e.kind().chars().any(|c| c.is_ascii_digit() || c == ' '));
        }
    }
}
