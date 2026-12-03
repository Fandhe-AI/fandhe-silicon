//! CUDA の `CudaC` のカーネルから NVRTC で作った PTX を、core の成果物キャッシュ（`CacheStore`・`Ledger`）に入れて
//! 読み出し、`Ptx` のパイプラインで投入する device の要る試験と、その純粋な部品（TASK-539 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。試験が `CacheStore` と `Ledger` を持ち、`load_and_run` が
//! `load` の `Hit` のエントリのバイト列を `Ledger::record` に通してから `PipelineInput::Ptx` で `create_pipeline` に
//! 渡す。`Rejected` では `create_pipeline` を呼ばない。試験は、エントリのバイト列の破損・キーの 1 欄の書き換え・
//! NVRTC のオプションの追加のそれぞれで `load` の結果と台帳の件数を調べ、作り直した PTX の投入の出力を比べる。
//! カーネル・入力・期待・壊す補助・キーの書き換え・出力の行の組み立てはどこでも流れる純粋な部分で、
//! device の部分は `device` module にあり、`#[ignore]` 付き。エラーは固定の英語の文言で、値を含めない。

use fandhe_silicon_core::execution::CacheKey;
use fandhe_silicon_core::hash::{sha256_bytes, sha256_u64};
use fandhe_silicon_core::ptx_search::{InstructionPattern, OpcodeRule, search};

/// カーネルの入口名。
const ENTRY: &str = "mul_add_main";

/// block のスレッド数。
const THREADS: u32 = 64;

/// 基準のオプション。NVRTC には列のまま渡す。
const BASE_OPTIONS: [&str; 1] = ["--gpu-architecture=compute_121"];

/// 基準のオプションの末尾に `--fmad=false` を足した列。NVRTC には列のまま渡す。
const CHANGED_OPTIONS: [&str; 2] = ["--gpu-architecture=compute_121", "--fmad=false"];

/// `out[i] = a[i] * b[i] + c[i]`（`i < n`）。引数は slot 0〜3 のバッファと、slot 4 の要素数 `n`。
const SOURCE: &str = r#"
extern "C" __global__ void mul_add_main(const float* a, const float* b, const float* c, float* out, unsigned int n) {
    unsigned int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n) {
        out[i] = a[i] * b[i] + c[i];
    }
}
"#;

/// PTX の中の、根が `fma` か `mad` で部分に `f32` を持つ命令を 1 つのパターンとして数える。
const FUSED_PATTERN: InstructionPattern = InstructionPattern {
    id: "fused",
    rules: &[
        OpcodeRule {
            root: Some("fma"),
            all_parts: &["f32"],
            any_parts: &[],
        },
        OpcodeRule {
            root: Some("mad"),
            all_parts: &["f32"],
            any_parts: &[],
        },
    ],
};

/// 書き換えるキーの欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyField {
    CompilerVersion,
    Target,
    DriverVersion,
    OptionsHash,
}

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartError {
    /// PTX のテキストを検索できない。
    Search,
}

/// 入力の 3 本の列。先頭の要素は、積を丸めるかどうかで結果が分かれる値。
fn inputs() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let head = f32::from_bits(0x3f80_0800);
    let a = vec![head, 1.5, -2.25, 3.0, 0.1, 1000.0, -7.5, 0.333];
    let b = vec![head, 2.0, 4.0, -0.5, 10.0, 0.001, 0.25, 3.0];
    let c = vec![
        f32::from_bits(0xbf80_1000),
        0.5,
        1.0,
        0.0,
        -1.0,
        2.0,
        1.0,
        -0.125,
    ];
    (a, b, c)
}

/// 期待のビット列。`fused` が真なら積と和を 1 回の丸めでまとめた値、偽なら積を丸めてから足した値。
fn expected_bits(fused: bool) -> Vec<u32> {
    let (a, b, c) = inputs();
    a.iter()
        .zip(&b)
        .zip(&c)
        .map(|((&a, &b), &c)| {
            if fused {
                a.mul_add(b, c).to_bits()
            } else {
                (a * b + c).to_bits()
            }
        })
        .collect()
}

/// 数バイトを変えたバイト列。長さと ASCII であることは保つ。長さが 4 未満なら先頭の 1 バイトだけを変える。
fn break_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let len = out.len();
    let positions = if len >= 4 {
        vec![len / 4, len / 2, len / 4 * 3]
    } else {
        vec![0]
    };
    for p in positions {
        if let Some(b) = out.get_mut(p) {
            *b = if *b == b'x' { b'y' } else { b'x' };
        }
    }
    out
}

/// `key` の 1 欄だけを書き換えたキー。`OptionsHash` は `CHANGED_OPTIONS` を改行でつないだ字句のハッシュ。
fn rewritten(key: &CacheKey, field: KeyField) -> CacheKey {
    let mut k = *key;
    match field {
        KeyField::CompilerVersion => k.compiler_version ^= 1,
        KeyField::Target => k.target = "cuda-ptx-rewritten",
        KeyField::DriverVersion => k.driver_version = Some(key.driver_version.unwrap_or(0) ^ 1),
        KeyField::OptionsHash => k.options_hash = sha256_u64(CHANGED_OPTIONS.join("\n").as_bytes()),
    }
    k
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// PTX のテキストの、まとめた積和の命令の数。
fn fused_count(ptx: &str) -> Result<u64, PartError> {
    search(ptx, &[FUSED_PATTERN])
        .ok()
        .and_then(|report| report.total("fused"))
        .ok_or(PartError::Search)
}

/// PTX の行。オプションの列（空白でつなぐ）、PTX のテキストの sha256、まとめた積和の命令の数。
fn ptx_line(options: &[&str], ptx: &str, fused: u64) -> String {
    format!(
        "ptx options={} sha256={} fused={fused}",
        options.join(" "),
        hex(&sha256_bytes(ptx.as_bytes()))
    )
}

/// 出力の行。オプションの列（空白でつなぐ）と、出力の要素ごとの 32 ビットのビット列（8 桁の 16 進をコンマでつなぐ）。
fn output_line(options: &[&str], bits: &[u32]) -> String {
    let words: Vec<String> = bits.iter().map(|b| format!("{b:08x}")).collect();
    format!(
        "output options={} bits={}",
        options.join(" "),
        words.join(",")
    )
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::execution::CacheKey;

    use super::{
        CHANGED_OPTIONS, KeyField, SOURCE, break_bytes, expected_bits, rewritten, sha256_u64,
    };

    /// 試験用のキー。
    fn key() -> CacheKey {
        CacheKey {
            source_hash: 1,
            compiler_id: "nvrtc",
            compiler_version: 2,
            target: "cuda-ptx",
            options_hash: 3,
            bounds_checked: false,
            specialization_hash: 4,
            driver_version: Some(5),
        }
    }

    #[test]
    fn breaking_keeps_the_length_and_ascii_and_changes_the_bytes() {
        let original = b"// generated by a compiler\n.version 9.0\n.target sm_121\n".to_vec();
        let broken = break_bytes(&original);
        assert_eq!(broken.len(), original.len());
        assert!(broken.is_ascii());
        assert_ne!(broken, original);
        let short = break_bytes(b"ab");
        assert_eq!(short.len(), 2);
        assert_ne!(short.as_slice(), b"ab");
    }

    #[test]
    fn rewriting_one_field_changes_only_that_field_of_the_key() {
        let base = key();
        for field in [
            KeyField::CompilerVersion,
            KeyField::Target,
            KeyField::DriverVersion,
            KeyField::OptionsHash,
        ] {
            let changed = rewritten(&base, field);
            assert_ne!(changed, base);
            let restored = match field {
                KeyField::CompilerVersion => CacheKey {
                    compiler_version: base.compiler_version,
                    ..changed
                },
                KeyField::Target => CacheKey {
                    target: base.target,
                    ..changed
                },
                KeyField::DriverVersion => CacheKey {
                    driver_version: base.driver_version,
                    ..changed
                },
                KeyField::OptionsHash => CacheKey {
                    options_hash: base.options_hash,
                    ..changed
                },
            };
            assert_eq!(restored, base);
        }
        assert_eq!(
            rewritten(&base, KeyField::OptionsHash).options_hash,
            sha256_u64(CHANGED_OPTIONS.join("\n").as_bytes())
        );
    }

    #[test]
    fn the_head_element_separates_the_fused_and_the_rounded_products() {
        let fused = expected_bits(true);
        let rounded = expected_bits(false);
        assert_eq!(fused.len(), rounded.len());
        assert!(fused.len() >= 4);
        assert_eq!(fused[0], 0x3380_0000);
        assert_eq!(rounded[0], 0x0000_0000);
    }

    #[test]
    fn the_kernel_source_has_no_explicit_fused_operation() {
        assert!(!SOURCE.contains("fma"));
        assert!(!SOURCE.contains("pragma"));
        assert_eq!(
            SOURCE
                .matches("extern \"C\" __global__ void mul_add_main(")
                .count(),
            1
        );
    }
}

/// device に投入して待ち、出力を読む部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use cudarc::nvrtc::{CompileOptions, compile_ptx_with_opts};
    use fandhe_silicon_core::artifact_cache::{
        CacheEntry, CacheStore, Ledger, LoadOutcome, RejectReason,
    };
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, CacheKey, ConstantBinding, PipelineInput, ThreadgroupMemory,
    };
    use fandhe_silicon_core::hash::{sha256_bytes, sha256_u64};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    use super::{
        BASE_OPTIONS, CHANGED_OPTIONS, ENTRY, KeyField, SOURCE, THREADS, break_bytes,
        expected_bits, fused_count, inputs, output_line, ptx_line, rewritten,
    };
    use crate::backend_cuda::CudaDeviceProvider;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(30);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(10);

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

    /// 失敗した手順と、契約のエラーを写した固定の種類の文字列。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct RunError {
        step: &'static str,
        kind: &'static str,
    }

    fn err(step: &'static str, kind: &'static str) -> RunError {
        RunError { step, kind }
    }

    /// 契約のエラーを、値を含まない固定の種類の文字列に写す。
    fn error_kind(e: &ContractError) -> &'static str {
        match e {
            ContractError::InvalidCombination(_) => "invalid-combination",
            ContractError::DeviceUnavailable(_) => "device-unavailable",
            ContractError::DeviceLost { .. } => "device-lost",
            ContractError::DeviceMismatch => "device-mismatch",
            ContractError::InvalidArgument(_) => "invalid-argument",
            ContractError::AllocationFailed { .. } => "allocation-failed",
            ContractError::ArtifactRejected { kind, .. } => match *kind {
                "module" => "artifact-rejected-module",
                "function" => "artifact-rejected-function",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
        }
    }

    /// `SOURCE` を `options` の列のまま NVRTC に渡して PTX のテキストにする。device の NVRTC の呼び出し口を通らない。
    fn nvrtc_ptx(options: &[&str]) -> String {
        let options = CompileOptions {
            options: options.iter().map(|o| (*o).to_string()).collect(),
            ..CompileOptions::default()
        };
        compile_ptx_with_opts(SOURCE, options)
            .expect("NVRTC")
            .to_src()
    }

    /// CUDA の device を 1 つ作る（ComputeOnly・ProductIndependent）。
    fn open_device() -> Box<dyn Device> {
        CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("device request")
    }

    /// device の `CudaC` のキー。
    fn device_key(device: &dyn Device) -> CacheKey {
        device
            .compute()
            .expect("compute")
            .pipeline_cache_key(
                &PipelineInput::CudaC {
                    source: SOURCE,
                    entry_point: ENTRY,
                },
                false,
            )
            .expect("cache key")
    }

    /// 基準のキーが、基準のオプションと NVRTC の版から組み立てた値であることを照らす。
    fn assert_base_key(key: &CacheKey) {
        assert_eq!(
            key.options_hash,
            sha256_u64(BASE_OPTIONS.join("\n").as_bytes())
        );
        assert_eq!(key.compiler_version, sha256_u64(b"nvrtc 13.0"));
    }

    fn usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 確保する。確保したバッファは `held` に積み、添字を返す。
    fn alloc(
        device: &dyn Device,
        bytes: usize,
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes = u64::try_from(bytes).map_err(|_| err("allocate", "size-overflow"))?;
        let buf = device
            .memory()
            .allocate(bytes, usage())
            .map_err(|e| err("allocate", error_kind(&e)))?;
        held.push(buf);
        Ok(held.len() - 1)
    }

    /// 確保して、`data` を書き込む。
    fn alloc_with(
        device: &dyn Device,
        data: &[f32],
        held: &mut Vec<BufferHandle>,
    ) -> Result<usize, RunError> {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let id = alloc(device, bytes.len(), held)?;
        device
            .memory()
            .upload(&held[id], 0, &bytes)
            .map_err(|e| err("upload", error_kind(&e)))?;
        Ok(id)
    }

    /// 確保したバッファの上で `ptx` を `Ptx` で渡して作ったパイプラインを 1 回投入し、出力のビット列を返す。
    /// 確保したバッファは成否に関わらず解放する。
    fn run_ptx(device: &dyn Device, ptx: &str) -> Result<Vec<u32>, RunError> {
        let mut held: Vec<BufferHandle> = Vec::new();
        let result = run_body(device, ptx, &mut held);
        for buf in held {
            device.memory().free(buf);
        }
        result
    }

    fn run_body(
        device: &dyn Device,
        ptx: &str,
        held: &mut Vec<BufferHandle>,
    ) -> Result<Vec<u32>, RunError> {
        let (a, b, c) = inputs();
        let len = a.len();
        let n = u32::try_from(len).map_err(|_| err("shape", "size-overflow"))?;
        let out_bytes = len
            .checked_mul(4)
            .ok_or_else(|| err("shape", "size-overflow"))?;
        let ia = alloc_with(device, &a, held)?;
        let ib = alloc_with(device, &b, held)?;
        let ic = alloc_with(device, &c, held)?;
        let io = alloc(device, out_bytes, held)?;

        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let pipeline = compute
            .create_pipeline(
                PipelineInput::Ptx {
                    source: ptx,
                    entry_point: ENTRY,
                },
                &BindingLayout::new(vec![0, 1, 2, 3, 4]),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))?;
        let bindings = [
            Binding::new(0, &held[ia], 0),
            Binding::new(1, &held[ib], 0),
            Binding::new(2, &held[ic], 0),
            Binding::new(3, &held[io], 0),
        ];
        let n_bytes = n.to_ne_bytes();
        let consts = [ConstantBinding::new(4, &n_bytes)];
        let tg: Vec<ThreadgroupMemory> = Vec::new();
        let groups = n.div_ceil(THREADS);

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                [groups, 1, 1],
                [THREADS, 1, 1],
                &tg,
            )
            .map_err(|e| err("dispatch", error_kind(&e)))?;
        let token = queue
            .submit(encoder, &[])
            .map_err(|e| err("submit", error_kind(&e)))?;
        queue
            .wait_blocking(token, Some(WAIT))
            .map_err(|e| err("wait", error_kind(&e)))?;
        if queue.poll(token) != CompletionState::Complete {
            return Err(err("poll", "not-complete"));
        }
        let out_len = u64::try_from(out_bytes).map_err(|_| err("download", "size-overflow"))?;
        let bytes = device
            .memory()
            .download_blocking(&held[io], 0, out_len)
            .map_err(|e| err("download", error_kind(&e)))?;
        let (words, rest) = bytes.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(err("convert", "invalid-bytes"));
        }
        Ok(words.iter().map(|w| u32::from_ne_bytes(*w)).collect())
    }

    /// 入れ物から `key` を読み込み、`Hit` のエントリのバイト列だけを台帳に記録して投入し、出力のビット列を返す。
    /// `Rejected` のときは背後実装へ渡さない。
    fn load_and_run(
        device: &dyn Device,
        store: &CacheStore,
        ledger: &mut Ledger,
        key: &CacheKey,
    ) -> Result<Vec<u32>, RunError> {
        match store.load(key) {
            LoadOutcome::Hit(entry) => {
                ledger.record(entry.bytes());
                let ptx = std::str::from_utf8(entry.bytes()).map_err(|_| err("ptx", "not-utf8"))?;
                run_ptx(device, ptx)
            }
            _ => Err(err("load", "rejected")),
        }
    }

    /// 入れ物の `load(key)` が `Hit` なら、そのバイト列の複製を返す。
    fn hit_bytes(store: &CacheStore, key: &CacheKey) -> Vec<u8> {
        match store.load(key) {
            LoadOutcome::Hit(entry) => entry.bytes().to_vec(),
            _ => panic!("the entry was not returned"),
        }
    }

    /// PTX の行を標準出力へ出す。
    fn print_ptx(options: &[&str], ptx: &str) {
        let fused = fused_count(ptx).expect("ptx search");
        println!("{}", ptx_line(options, ptx, fused));
    }

    // ART-44
    /// 同じキー・元の SHA-256 のまま数バイトを変えたエントリは `HashMismatch` で拒否して台帳に残さず、
    /// 作り直した PTX は元とバイトで同じで、入れ直して投入した出力は基準とビットで同一。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_broken_ptx_entry_is_rejected_and_the_rebuilt_one_runs_the_same() {
        within(|| {
            let device = open_device();
            let key = device_key(&*device);
            assert_base_key(&key);

            let a0 = nvrtc_ptx(&BASE_OPTIONS);
            print_ptx(&BASE_OPTIONS, &a0);
            let original = CacheEntry::new(key, a0.clone().into_bytes());
            let original_sha = *original.sha256();
            let mut store = CacheStore::new();
            store.insert(original);
            let mut ledger = Ledger::new();
            let baseline = load_and_run(&*device, &store, &mut ledger, &key).expect("baseline run");
            println!("{}", output_line(&BASE_OPTIONS, &baseline));
            assert_eq!(ledger.len(), 1);

            let broken_bytes = break_bytes(a0.as_bytes());
            assert_ne!(sha256_bytes(&broken_bytes), original_sha);
            let broken_sha = sha256_bytes(&broken_bytes);
            store.insert(CacheEntry::from_parts(key, broken_bytes, original_sha));
            assert_eq!(
                store.load(&key),
                LoadOutcome::Rejected(RejectReason::HashMismatch)
            );
            assert_eq!(ledger.len(), 1);

            let rebuilt = nvrtc_ptx(&BASE_OPTIONS);
            assert_eq!(rebuilt.as_bytes(), a0.as_bytes());
            store.insert(CacheEntry::new(key, rebuilt.into_bytes()));
            let rerun = load_and_run(&*device, &store, &mut ledger, &key).expect("rebuilt run");
            println!("{}", output_line(&BASE_OPTIONS, &rerun));
            assert_eq!(rerun, baseline);
            assert_eq!(ledger.len(), 2);
            assert!(!ledger.contains(&broken_sha));
            assert!(ledger.contains(&original_sha));
        });
    }

    // ART-47
    /// `compiler_version`・`target`・`driver_version` のどれかを書き換えたキーのエントリだけを持つ入れ物は
    /// `KeyMismatch` で拒否して台帳に残さず、作り直した PTX は元とバイトで同じで、投入した出力は基準とビットで同一。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn a_rewritten_key_field_is_rejected_and_the_rebuilt_one_runs_the_same() {
        within(|| {
            let device = open_device();
            let key = device_key(&*device);
            assert_base_key(&key);

            let a0 = nvrtc_ptx(&BASE_OPTIONS);
            print_ptx(&BASE_OPTIONS, &a0);
            let a0_sha = sha256_bytes(a0.as_bytes());
            let mut base_store = CacheStore::new();
            base_store.insert(CacheEntry::new(key, a0.clone().into_bytes()));
            let mut ledger = Ledger::new();
            let baseline =
                load_and_run(&*device, &base_store, &mut ledger, &key).expect("baseline run");
            println!("{}", output_line(&BASE_OPTIONS, &baseline));
            assert_eq!(ledger.len(), 1);

            let mut expected_len = 1;
            for field in [
                KeyField::CompilerVersion,
                KeyField::Target,
                KeyField::DriverVersion,
            ] {
                let changed = rewritten(&key, field);
                assert_ne!(changed, key);
                let mut store = CacheStore::new();
                store.insert(CacheEntry::new(changed, a0.clone().into_bytes()));
                assert_eq!(
                    store.load(&key),
                    LoadOutcome::Rejected(RejectReason::KeyMismatch)
                );
                assert_eq!(ledger.len(), expected_len);

                let rebuilt = nvrtc_ptx(&BASE_OPTIONS);
                assert_eq!(sha256_bytes(rebuilt.as_bytes()), a0_sha);
                assert_eq!(ledger.len(), expected_len);
                store.insert(CacheEntry::new(key, rebuilt.into_bytes()));
                let rerun = load_and_run(&*device, &store, &mut ledger, &key).expect("rebuilt run");
                println!("{}", output_line(&BASE_OPTIONS, &rerun));
                assert_eq!(rerun, baseline);
                expected_len += 1;
                assert_eq!(ledger.len(), expected_len);
            }
        });
    }

    // ART-50
    /// オプションを 1 つ足したキーは `options_hash` だけが違い、基準のエントリだけの入れ物は `KeyMismatch` で拒否する。
    /// 足したオプションで作った PTX は基準と違い、入れた後は 2 つのキーがそれぞれのバイト列を返し、
    /// 基準はまとめた積和の期待、足したほうは積を丸めた期待とビットで同一の出力になる。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn an_added_option_changes_only_the_options_hash_and_selects_its_own_ptx() {
        within(|| {
            let device = open_device();
            let key = device_key(&*device);
            assert_base_key(&key);
            let changed_key = rewritten(&key, KeyField::OptionsHash);
            assert_ne!(changed_key.options_hash, key.options_hash);
            assert_eq!(
                CacheKey {
                    options_hash: key.options_hash,
                    ..changed_key
                },
                key
            );

            let a0 = nvrtc_ptx(&BASE_OPTIONS);
            print_ptx(&BASE_OPTIONS, &a0);
            let mut store = CacheStore::new();
            store.insert(CacheEntry::new(key, a0.clone().into_bytes()));
            let mut ledger = Ledger::new();
            assert_eq!(
                store.load(&changed_key),
                LoadOutcome::Rejected(RejectReason::KeyMismatch)
            );
            assert_eq!(ledger.len(), 0);

            let a1 = nvrtc_ptx(&CHANGED_OPTIONS);
            print_ptx(&CHANGED_OPTIONS, &a1);
            assert_eq!(ledger.len(), 0);
            assert_ne!(sha256_bytes(a1.as_bytes()), sha256_bytes(a0.as_bytes()));
            store.insert(CacheEntry::new(changed_key, a1.clone().into_bytes()));
            assert_eq!(hit_bytes(&store, &changed_key), a1.as_bytes());
            assert_eq!(hit_bytes(&store, &key), a0.as_bytes());

            let fused = load_and_run(&*device, &store, &mut ledger, &key).expect("base run");
            println!("{}", output_line(&BASE_OPTIONS, &fused));
            let rounded =
                load_and_run(&*device, &store, &mut ledger, &changed_key).expect("changed run");
            println!("{}", output_line(&CHANGED_OPTIONS, &rounded));
            assert_eq!(fused, expected_bits(true));
            assert_eq!(rounded, expected_bits(false));
            assert_eq!(ledger.len(), 2);
        });
    }
}
