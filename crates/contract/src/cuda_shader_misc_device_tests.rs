//! `volatile` を使う CUDA C のカーネルと CPU の参照・試験（TASK-1170 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。持つもの:
//!
//! - `volatile` のポインタで読み書きするカーネルのソース（ヘッダを読まない）・入口名
//! - 各要素を 2 倍にした列を返す CPU の参照
//!
//! device に触る試験はこのファイルの `device` module に置き、`#[ignore]` を付ける。
//! エラーは固定の英語の文言で、値を含めない。

/// 入口名。
const ENTRY: &str = "volatile_double";

/// `volatile` のポインタで入力を 2 回読み、出力へ 2 回書くカーネル。
///
/// 引数は入力と出力の `unsigned int*`。ブロックの添字が要素の添字で、出力は入力の 2 倍になる。
const SOURCE: &str = r#"extern "C" __global__ void volatile_double(const unsigned int* input, unsigned int* output) { unsigned int i = blockIdx.x; volatile const unsigned int* in_v = input; volatile unsigned int* out_v = output; unsigned int a = in_v[i]; unsigned int b = in_v[i]; out_v[i] = a; out_v[i] = a + b; }"#;

/// 要素数。
const LEN: usize = 64;

/// 決まった入力の列。最後の要素は桁あふれの折り返しを含める。
fn input_values() -> Vec<u32> {
    let mut v: Vec<u32> = (0..LEN as u32)
        .map(|i| i.wrapping_mul(2_654_435_761))
        .collect();
    v[LEN - 1] = u32::MAX;
    v
}

/// 期待。device の経路とは別に、CPU の計算だけから作る。
fn cpu_reference(input: &[u32]) -> Vec<u32> {
    input.iter().map(|v| v.wrapping_add(*v)).collect()
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn kernel_source_declares_one_entry_without_headers_and_uses_volatile() {
        assert_eq!(ENTRY, "volatile_double");
        let decl = format!("extern \"C\" __global__ void {ENTRY}(");
        assert_eq!(SOURCE.matches(decl.as_str()).count(), 1);
        assert_eq!(SOURCE.matches("extern \"C\"").count(), 1);
        assert_eq!(SOURCE.matches("#include").count(), 0);
        assert!(SOURCE.matches("volatile ").count() >= 2);
    }

    #[test]
    fn cpu_reference_doubles_each_word_with_wrapping() {
        assert_eq!(
            cpu_reference(&[3, u32::MAX, 0x8000_0000]),
            vec![6, 0xFFFF_FFFE, 0]
        );
        assert!(cpu_reference(&[]).is_empty());
    }

    #[test]
    fn input_values_have_len_words_and_end_with_u32_max() {
        let v = input_values();
        assert_eq!(v.len(), LEN);
        assert_eq!(v[LEN - 1], u32::MAX);
        assert_eq!(v[1], 2_654_435_761);
        assert_eq!(cpu_reference(&v).len(), LEN);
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
    use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
    use fandhe_silicon_core::feature_key::{
        FEATURE_MEMORY_DECORATION_VOLATILE, FEATURE_PRIMITIVE_INDEX, FEATURE_SHADER_BARYCENTRICS,
        FEATURE_SHADER_DRAW_INDEX, FEATURE_SHADER_EARLY_DEPTH_TEST, FEATURE_SHADER_PER_VERTEX,
    };
    use fandhe_silicon_core::memory::BufferUsage;

    use super::{ENTRY, LEN, SOURCE, cpu_reference, input_values};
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

    /// 描画系の 5 つの鍵。
    const RENDER_KEYS: [FeatureId; 5] = [
        FEATURE_SHADER_EARLY_DEPTH_TEST,
        FEATURE_SHADER_BARYCENTRICS,
        FEATURE_SHADER_PER_VERTEX,
        FEATURE_PRIMITIVE_INDEX,
        FEATURE_SHADER_DRAW_INDEX,
    ];

    /// 描画系の鍵の値。
    const PROVIDED_BY_VULKAN: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::ProvidedBySameGpu {
            backend: BackendKind::Vulkan,
        }),
        evidence: None,
    };

    /// compute capability 7.5 以上の `volatile` の鍵の値。
    const S1_BY_VENDOR_TABLE: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S1,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::StaticVendorTable),
    };

    /// compute capability 7.5 未満の `volatile` の鍵の値。
    const NOT_SUPPORTED_BY_RUNTIME_API: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };

    /// device の名前の末尾の `compute_capability=<major>.<minor>` を読む。
    fn compute_capability(device: &dyn Device) -> (i32, i32) {
        let name = device.diagnostics().adapter_name;
        let (_, tail) = name
            .rsplit_once("compute_capability=")
            .expect("compute capability in adapter_name");
        let (major, minor) = tail
            .trim_end_matches(')')
            .split_once('.')
            .expect("major.minor in adapter_name");
        (
            major.parse().expect("numeric major"),
            minor.parse().expect("numeric minor"),
        )
    }

    /// 問合せの値を 1 行で標準出力に出す。
    fn print_query(key: FeatureId, q: &CapabilityQuery) {
        println!(
            "query: feature={} level={:?} reason={:?} evidence={:?}",
            key.0, q.level, q.unsupported_reason, q.evidence
        );
    }

    /// 失敗の値を種類の語に写して panic する。値は出さない。
    fn ok<T>(step: &str, r: Result<T, ContractError>) -> T {
        r.unwrap_or_else(|e| panic!("{step} failed: {}", error_kind(&e)))
    }

    fn u32_bytes(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    fn bytes_u32(bytes: &[u8]) -> Vec<u32> {
        let (chunks, _) = bytes.as_chunks::<4>();
        chunks.iter().map(|c| u32::from_ne_bytes(*c)).collect()
    }

    fn pipeline(device: &dyn Device) -> PipelineHandle {
        let compute = device.compute().expect("compute");
        ok(
            "create_pipeline",
            compute.create_pipeline(
                PipelineInput::CudaC {
                    source: SOURCE,
                    entry_point: ENTRY,
                },
                &BindingLayout::new(vec![0, 1]),
            ),
        )
    }

    /// `volatile` のポインタで読み書きするカーネルの出力が、CPU の参照とビットで一致し、入力は変わらない。
    // COVF-76
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_kernel_with_volatile_accesses_matches_the_cpu_reference() {
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            let p = pipeline(device.as_ref());
            let memory = device.memory();
            let bytes = (LEN * 4) as u64;
            let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
            let input = ok("allocate", memory.allocate(bytes, usage));
            let output = ok("allocate", memory.allocate(bytes, usage));
            let values = input_values();
            ok("upload", memory.upload(&input, 0, &u32_bytes(&values)));

            let queue = device.queue();
            let mut enc = queue.create_encoder();
            ok(
                "dispatch",
                queue.dispatch(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &input, 0), Binding::new(1, &output, 0)],
                    [LEN as u32, 1, 1],
                ),
            );
            let token = ok("submit", queue.submit(enc, &[]));
            ok(
                "wait_blocking",
                queue.wait_blocking(token, Some(Duration::from_secs(10))),
            );

            let out = ok("download", memory.download_blocking(&output, 0, bytes));
            assert_eq!(bytes_u32(&out), cpu_reference(&values));
            let back = ok("download", memory.download_blocking(&input, 0, bytes));
            assert_eq!(bytes_u32(&back), values);
            memory.free(input);
            memory.free(output);
        });
    }

    /// 描画系の 5 つの鍵が、compute capability によらず `query_ex` で別の背後実装の提供、`query` で `Unsupported` を返す。値を 1 行ずつ出す。
    // COVF-77・COVF-153・COVF-154・COVF-155・COVF-156
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_five_render_keys_are_provided_by_vulkan_over_the_device() {
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            for key in RENDER_KEYS {
                let q = device.query_ex(key);
                assert_eq!(q, PROVIDED_BY_VULKAN, "{key:?}");
                assert_eq!(device.query(key), CapabilityLevel::Unsupported, "{key:?}");
                print_query(key, &q);
            }
        });
    }

    /// `volatile` の鍵が、compute capability 7.5 以上で `S1`・`StaticVendorTable`、未満で `Unsupported` を返す。値を 1 行出す。
    // COVF-76
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_volatile_value_is_s1_by_vendor_table_over_the_device() {
        within(|| {
            let device = open_device().unwrap_or_else(|e| panic!("{e}"));
            let (major, minor) = compute_capability(device.as_ref());
            let (expected, level) = if (major, minor) >= (7, 5) {
                (S1_BY_VENDOR_TABLE, CapabilityLevel::S1)
            } else {
                (NOT_SUPPORTED_BY_RUNTIME_API, CapabilityLevel::Unsupported)
            };
            let q = device.query_ex(FEATURE_MEMORY_DECORATION_VOLATILE);
            assert_eq!(q, expected, "compute_capability={major}.{minor}");
            assert_eq!(device.query(FEATURE_MEMORY_DECORATION_VOLATILE), level);
            println!("compute_capability={major}.{minor}");
            print_query(FEATURE_MEMORY_DECORATION_VOLATILE, &q);
        });
    }
}
