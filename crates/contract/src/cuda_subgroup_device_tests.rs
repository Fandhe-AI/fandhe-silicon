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

#[cfg(test)]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::capability::{
        CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
    };
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineInput};
    use fandhe_silicon_core::feature_key::{
        FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER, FEATURE_SUBGROUP_VERTEX,
    };
    use fandhe_silicon_core::memory::BufferUsage;

    use super::{
        BARRIER_ENTRY, BARRIER_SOURCE, GROUPS, OPS_ENTRY, OPS_SOURCE, THREADS,
        cpu_barrier_reference, cpu_ops_reference,
    };
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::dispatch_flow::{self, RunError, error_kind};

    /// device の部分（device の作成から最後の解放まで）の上限。
    const LIMIT: Duration = Duration::from_secs(60);

    /// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    fn within(body: impl FnOnce() + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            body();
            let _ = sender.send(());
        });
        match receiver.recv_timeout(LIMIT) {
            Ok(()) => {
                let _ = handle.join();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {LIMIT:?}")
            }
        }
    }

    fn open_device() -> Result<Box<dyn Device>, RunError> {
        dispatch_flow::open_device::<CudaDeviceProvider>(BackendKind::Cuda)
    }

    /// 失敗の値を種類の語に写して panic する。値は出さない。
    fn ok<T>(step: &str, r: Result<T, ContractError>) -> T {
        r.unwrap_or_else(|e| panic!("{step} failed: {}", error_kind(&e)))
    }

    fn bytes_u32(bytes: &[u8]) -> Vec<u32> {
        let (chunks, _) = bytes.as_chunks::<4>();
        chunks.iter().map(|c| u32::from_ne_bytes(*c)).collect()
    }

    /// `source` の `entry` を 1 block・32 スレッドで走らせ、`words` 語の出力を返す。
    fn run(entry: &'static str, source: &'static str, words: usize) -> Vec<u32> {
        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let compute = device.compute().expect("compute");
        let p = ok(
            "create_pipeline",
            compute.create_pipeline(
                PipelineInput::CudaC {
                    source,
                    entry_point: entry,
                },
                &BindingLayout::new(vec![0]),
            ),
        );
        let memory = device.memory();
        let bytes = (words * 4) as u64;
        let out = ok(
            "allocate",
            memory.allocate(
                bytes,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            ),
        );
        let queue = device.queue();
        let mut enc = queue.create_encoder();
        ok(
            "dispatch_ex",
            queue.dispatch_ex(
                &mut enc,
                &p,
                &[Binding::new(0, &out, 0)],
                &[],
                GROUPS,
                THREADS,
                &[],
            ),
        );
        let token = ok("submit", queue.submit(enc, &[]));
        ok(
            "wait_blocking",
            queue.wait_blocking(token, Some(Duration::from_secs(10))),
        );
        let read = ok("download", memory.download_blocking(&out, 0, bytes));
        memory.free(out);
        bytes_u32(&read)
    }

    /// shuffle・shuffle down・ballot のカーネルの出力が CPU の参照とビットで一致する。
    #[test]
    #[ignore = "requires a CUDA device with compute capability 7.5 or later"]
    fn subgroup_operations_match_the_cpu_reference() {
        within(|| {
            assert_eq!(run(OPS_ENTRY, OPS_SOURCE, 96), cpu_ops_reference());
        });
    }

    /// shared memory と `__syncwarp` で隣のレーンの値を受け取るカーネルの出力が CPU の参照とビットで一致する。
    #[test]
    #[ignore = "requires a CUDA device with compute capability 7.5 or later"]
    fn a_syncwarp_exchange_matches_the_cpu_reference() {
        within(|| {
            assert_eq!(
                run(BARRIER_ENTRY, BARRIER_SOURCE, 32),
                cpu_barrier_reference()
            );
        });
    }

    /// 実行時の API の問合せで決まる `S2` の値。
    const RUNTIME_S2: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };

    /// 試しのコンパイルが通って決まる `S3` の値。
    const PROBED_S3: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S3,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::ProbeCompile),
    };

    /// compute capability が足りない device の値。
    const RUNTIME_UNSUPPORTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };

    /// `adapter_name` の末尾の ` (cuda compute_capability=<major>.<minor>)` から値を読む。
    fn compute_capability(device: &dyn Device) -> (i32, i32) {
        let name = device.diagnostics().adapter_name;
        let tail = name
            .rsplit_once("compute_capability=")
            .map(|(_, t)| t.trim_end_matches(')'))
            .expect("compute capability in adapter_name");
        let (major, minor) = tail.split_once('.').expect("major.minor");
        (major.parse().expect("major"), minor.parse().expect("minor"))
    }

    fn print_query(key: FeatureId, q: &CapabilityQuery) {
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }

    /// `FEATURE_SUBGROUP_VERTEX` は 7.5 以上で実行時の API による `S2`、未満で非対応になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_subgroup_vertex_value_is_s2_by_runtime_api_over_the_device() {
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            let cc = compute_capability(device.as_ref());
            let q = device.query_ex(FEATURE_SUBGROUP_VERTEX);
            print_query(FEATURE_SUBGROUP_VERTEX, &q);
            let expected = if cc >= (7, 5) {
                RUNTIME_S2
            } else {
                RUNTIME_UNSUPPORTED
            };
            assert_eq!(q, expected);
            assert_eq!(device.query(FEATURE_SUBGROUP_VERTEX), expected.level);
        });
    }

    /// `FEATURE_SUBGROUP`・`FEATURE_SUBGROUP_BARRIER` は 7.5 以上で `S2` か試しの `S3`、未満で非対応になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_subgroup_and_barrier_values_are_s2_or_the_probed_s3_over_the_device() {
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            let cc = compute_capability(device.as_ref());
            for key in [FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER] {
                let q = device.query_ex(key);
                print_query(key, &q);
                if cc >= (7, 5) {
                    assert!(q == RUNTIME_S2 || q == PROBED_S3, "{}: {q:?}", key.0);
                } else {
                    assert_eq!(q, RUNTIME_UNSUPPORTED, "{}", key.0);
                }
                assert_eq!(device.query(key), q.level, "{}", key.0);
            }
        });
    }
}
