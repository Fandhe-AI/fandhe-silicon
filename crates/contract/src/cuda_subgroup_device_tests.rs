//! warp 組み込み関数を使う CUDA C のカーネルと CPU の参照・試験（TASK-1135 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。持つもの:
//!
//! - 2 つのカーネルのソース（ヘッダを読まない）・入口名・起動の形
//! - 32 レーンぶんの期待の列を返す CPU の参照
//!
//! device に触る試験はこのファイルの `device` module に置き、どれも `#[ignore]` を付ける。
//! エラーは固定の英語の文言で、値を含めない。

/// 1 つの warp のレーンの数。
const WARP: u32 = 32;

/// `dispatch_ex` の `dispatch_dims` に渡す block の数（1 block）。
const GROUPS: [u32; 3] = [1, 1, 1];

/// `dispatch_ex` の `threads_per_threadgroup` に渡す block 内のスレッド数（1 warp）。
const THREADS: [u32; 3] = [WARP, 1, 1];

/// shuffle・shuffle down・ballot を使うカーネルの入口名。
const OPS_ENTRY: &str = "subgroup_ops";

/// shuffle・shuffle down・ballot を使うカーネル。
///
/// 引数は出力の `unsigned int*` 1 つ。レーン `t` が `out[3t..3t+3]` に、
/// 元のレーンが `(t + 5) & 31` の shuffle・1 つ下の shuffle down・偶数のレーンの ballot を書く。
const OPS_SOURCE: &str = r#"
extern "C" __global__ void subgroup_ops(unsigned int* out) {
    unsigned int t = threadIdx.x;
    unsigned int v = t * 7u + 3u;
    out[3u * t] = __shfl_sync(0xffffffffu, v, (t + 5u) & 31u);
    out[3u * t + 1u] = __shfl_down_sync(0xffffffffu, v, 1);
    out[3u * t + 2u] = __ballot_sync(0xffffffffu, (t & 1u) == 0u);
}
"#;

/// shared memory と warp の barrier で隣のレーンの値を受け取るカーネルの入口名。
const BARRIER_ENTRY: &str = "subgroup_barrier_exchange";

/// shared memory と warp の barrier で隣のレーンの値を受け取るカーネル。
///
/// 引数は出力の `unsigned int*` 1 つ。レーン `t` が `out[t]` に、レーン `(t + 1) & 31` が書いた値を書く。
const BARRIER_SOURCE: &str = r#"
extern "C" __global__ void subgroup_barrier_exchange(unsigned int* out) {
    __shared__ unsigned int s[32];
    unsigned int t = threadIdx.x;
    s[t] = t * 3u + 1u;
    __syncwarp();
    out[t] = s[(t + 1u) & 31u];
}
"#;

/// レーン `l` が持つ値（`OPS_SOURCE` の `v`）。
fn lane_value(l: u32) -> u32 {
    l * 7 + 3
}

/// `OPS_SOURCE` の期待の列（96 語）を返す。レーンごとに shuffle・shuffle down・ballot の順。
fn cpu_ops_reference() -> Vec<u32> {
    let ballot = (0..WARP)
        .filter(|l| l % 2 == 0)
        .fold(0u32, |mask, l| mask | (1u32 << l));
    let mut out = Vec::with_capacity(3 * WARP as usize);
    for t in 0..WARP {
        out.push(lane_value((t + 5) & (WARP - 1)));
        // shuffle down は範囲の外のレーンでは自分の値を返す。
        out.push(if t + 1 < WARP {
            lane_value(t + 1)
        } else {
            lane_value(t)
        });
        out.push(ballot);
    }
    out
}

/// `BARRIER_SOURCE` の期待の列（32 語）を返す。
fn cpu_barrier_reference() -> Vec<u32> {
    (0..WARP).map(|t| ((t + 1) & (WARP - 1)) * 3 + 1).collect()
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn kernel_sources_declare_their_entries_without_headers() {
        let cases = [(OPS_ENTRY, OPS_SOURCE), (BARRIER_ENTRY, BARRIER_SOURCE)];
        for (entry, source) in cases {
            let decl = format!("extern \"C\" __global__ void {entry}(");
            assert_eq!(source.matches(&decl).count(), 1, "{entry}");
            assert_eq!(source.matches("extern \"C\"").count(), 1, "{entry}");
            assert_eq!(source.matches("#include").count(), 0, "{entry}");
            assert_eq!(source.matches("__reduce_sync").count(), 0, "{entry}");
            assert_eq!(source.matches("__match_sync").count(), 0, "{entry}");
        }
        assert_eq!(
            [OPS_ENTRY, BARRIER_ENTRY],
            ["subgroup_ops", "subgroup_barrier_exchange"]
        );
        for needle in ["__shfl_sync(", "__shfl_down_sync(", "__ballot_sync("] {
            assert_eq!(OPS_SOURCE.matches(needle).count(), 1, "{needle}");
        }
        for needle in ["__shared__", "__syncwarp()"] {
            assert_eq!(BARRIER_SOURCE.matches(needle).count(), 1, "{needle}");
        }
    }

    #[test]
    fn references_have_one_word_per_output_and_the_launch_is_one_warp() {
        assert_eq!(cpu_ops_reference().len(), 96);
        assert_eq!(cpu_barrier_reference().len(), 32);
        assert_eq!(GROUPS, [1, 1, 1]);
        assert_eq!(THREADS, [32, 1, 1]);
        let threads: u32 = THREADS.iter().product::<u32>() * GROUPS.iter().product::<u32>();
        assert_eq!(threads as usize * 3, cpu_ops_reference().len());
        assert_eq!(threads as usize, cpu_barrier_reference().len());
    }

    #[test]
    fn references_hold_hand_counted_words() {
        let ops = cpu_ops_reference();
        assert_eq!(ops[0..3], [38, 10, 0x5555_5555]);
        assert_eq!(ops[90..92], [24, 220]);
        assert_eq!(ops[93..96], [31, 220, 0x5555_5555]);
        let barrier = cpu_barrier_reference();
        assert_eq!(barrier[0], 4);
        assert_eq!(barrier[31], 1);
    }

    #[test]
    fn references_are_built_without_the_device_path() {
        let ops = cpu_ops_reference();
        assert_eq!(ops, cpu_ops_reference());
        assert_eq!(cpu_barrier_reference(), cpu_barrier_reference());
        assert!(ops.chunks(3).all(|lane| lane[2] == ops[2]));
        let mut firsts: Vec<u32> = ops.chunks(3).map(|lane| lane[0]).collect();
        let mut expected: Vec<u32> = (0..WARP).map(lane_value).collect();
        firsts.sort_unstable();
        expected.sort_unstable();
        assert_eq!(firsts, expected);
    }
}
