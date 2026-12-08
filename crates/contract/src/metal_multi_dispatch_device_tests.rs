//! 同じカーネルを同じ記録先に N 回記録して 1 回で投入する試験の純粋な部品（TASK-637 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。足し算 1 本のカーネルの MSL・入力・
//! CPU の参照・判定・期待する記録の列を持つ。比べは `dispatch_flow_cases` の `stage_verdict` を使う。
//! エラーは固定の英語の文言で、値を含めない。

#[cfg(not(target_arch = "wasm32"))]
use crate::dispatch_call_probe::ExpectedDispatch;
use crate::dispatch_flow_cases::{CaseError, Launch, stage_verdict, u32_ne_bytes};
use fandhe_silicon_core::test_frame::Verdict;

/// カーネルの入口名。
const ADD_ENTRY: &str = "add_one_f32";

/// 要素数。
const LEN: usize = 64;

/// 回数の上限。最大の要素 `LEN - 1 + N` が f32 の整数として厳密に表せる範囲。
const MAX_COUNT: u32 = (1 << 24) - LEN as u32;

/// 足し算 1 本のカーネル（Metal Shading Language）。束縛 slot 0 の列の各要素に 1 を足す。
/// 定数 slot 1 は要素数で、添字が要素数以上なら何もしない。
const MSL_SOURCE: &str = r#"
#include <metal_stdlib>
using namespace metal;

kernel void add_one_f32(
    device float* x [[buffer(0)]],
    constant uint& n [[buffer(1)]],
    uint i [[thread_position_in_grid]])
{
    if (i >= n) {
        return;
    }
    x[i] += 1.0f;
}
"#;

/// 起動の形。threadgroup 1 つ・スレッド `LEN`、束縛 slot 0 と定数 slot 1。
fn repeat_launch() -> Launch {
    Launch {
        threads: [LEN as u32, 1, 1],
        groups: [1, 1, 1],
        layout: vec![0, 1],
        constants: vec![(1, u32_ne_bytes(&[LEN as u32]))],
    }
}

/// 初期の列。`x[i] = i`。
fn initial() -> Vec<f32> {
    (0..LEN).map(|i| i as f32).collect()
}

/// 回数の検査。0 と上限を超える回数は断る。
fn check_count(count: u32) -> Result<(), CaseError> {
    match count {
        0 => Err(CaseError::EmptyScale),
        c if c > MAX_COUNT => Err(CaseError::SizeOverflow),
        _ => Ok(()),
    }
}

/// `count` 回の後の CPU の参照。`x[i] = i + count`。
fn reference(count: u32) -> Result<Vec<f32>, CaseError> {
    check_count(count)?;
    Ok((0..LEN).map(|i| i as f32 + count as f32).collect())
}

/// 出力を参照と比べる。参照が作れなければ `Mismatch`。
fn repeat_verdict(count: u32, got: &[f32]) -> Verdict {
    match reference(count) {
        Ok(want) => stage_verdict("repeat", &want, got),
        Err(_) => Verdict::Mismatch,
    }
}

/// 同じバッファを束縛して使い回す数。確保は 1 件なので `count - 1`。
fn shared_buffers(count: u32) -> Result<u32, CaseError> {
    check_count(count)?;
    Ok(count - 1)
}

/// `count` 回の `dispatch_ex` が渡す束縛の数と定数。
#[cfg(not(target_arch = "wasm32"))]
fn expected_dispatches(count: u32) -> Result<Vec<ExpectedDispatch>, CaseError> {
    check_count(count)?;
    let one = ExpectedDispatch {
        bindings: 1,
        constants: repeat_launch().constants,
    };
    Ok((0..count).map(|_| one.clone()).collect())
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn reference_adds_the_count_to_every_element() {
        for n in [1u32, 8] {
            let want = reference(n).expect("reference");
            assert_eq!(want.len(), LEN);
            for (i, v) in want.iter().enumerate() {
                assert_eq!(*v, (i as u32 + n) as f32);
            }
        }
        assert_eq!(initial()[LEN - 1], 63.0);
    }

    #[test]
    fn count_check_rejects_zero_and_oversized() {
        assert_eq!(check_count(0), Err(CaseError::EmptyScale));
        assert_eq!(check_count(MAX_COUNT), Ok(()));
        assert_eq!(check_count(MAX_COUNT + 1), Err(CaseError::SizeOverflow));
        assert_eq!(check_count(u32::MAX), Err(CaseError::SizeOverflow));
        let top = reference(MAX_COUNT).expect("reference");
        assert_eq!(top[LEN - 1], (LEN as u32 - 1 + MAX_COUNT) as f32);
        assert_eq!(top[LEN - 1] as u32, LEN as u32 - 1 + MAX_COUNT);
    }

    #[test]
    fn verdict_matches_only_the_reference() {
        let want = reference(8).expect("reference");
        assert_eq!(repeat_verdict(8, &want), Verdict::Match);
        let mut off = want.clone();
        off[3] += 1.0;
        assert_eq!(repeat_verdict(8, &off), Verdict::Mismatch);
        assert_eq!(repeat_verdict(8, &want[1..]), Verdict::Mismatch);
        assert_eq!(repeat_verdict(0, &want), Verdict::Mismatch);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn expected_dispatches_pass_one_binding_and_one_constant_each() {
        let d = expected_dispatches(8).expect("dispatches");
        assert_eq!(d.len(), 8);
        for one in &d {
            assert_eq!(
                *one,
                ExpectedDispatch {
                    bindings: 1,
                    constants: vec![(1, u32_ne_bytes(&[64]))],
                }
            );
        }
        assert_eq!(expected_dispatches(0), Err(CaseError::EmptyScale));
    }

    #[test]
    fn one_buffer_is_shared_by_every_dispatch() {
        assert_eq!(shared_buffers(1), Ok(0));
        assert_eq!(shared_buffers(8), Ok(7));
        assert_eq!(shared_buffers(0), Err(CaseError::EmptyScale));
    }

    #[test]
    fn launch_is_one_threadgroup_over_the_elements() {
        let l = repeat_launch();
        assert_eq!(l.layout, [0, 1]);
        assert_eq!(l.threads, [64, 1, 1]);
        assert_eq!(l.groups, [1, 1, 1]);
    }

    #[test]
    fn msl_source_defines_one_entry() {
        assert_eq!(MSL_SOURCE.matches("kernel void ").count(), 1);
        assert!(MSL_SOURCE.contains(&format!("kernel void {ADD_ENTRY}(")));
    }
}
