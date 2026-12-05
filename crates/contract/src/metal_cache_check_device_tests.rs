//! Metal の binary archive と metallib を、core の成果物キャッシュ（`CacheStore`・`Ledger`）に通して
//! 拒否の結果を確かめる試験の枠と、device に触らない部品（TASK-503 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。部品は、Relu の入力と期待のバイト列・壊す補助・
//! キーの 1 欄の書き換え・16 進・出力の行の組み立てで、どこでも流れる。エラーは固定の英語の文言で、値を含めない。

use fandhe_silicon_core::execution::CacheKey;
use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput, CaseOutput};

use crate::metal_options_parity_device_tests::f32_ne_bytes;

/// 書き換えるキーの欄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyField {
    CompilerVersion,
    Target,
    DriverVersion,
}

impl KeyField {
    /// 全ての欄。
    const ALL: [Self; 3] = [Self::CompilerVersion, Self::Target, Self::DriverVersion];

    /// 出力の行の `step` に使う欄の名前。
    fn name(self) -> &'static str {
        match self {
            Self::CompilerVersion => "compiler_version",
            Self::Target => "target",
            Self::DriverVersion => "driver_version",
        }
    }
}

/// 出力の行の経路。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Archive,
    Metallib,
}

impl Route {
    fn label(self) -> &'static str {
        match self {
            Self::Archive => "archive",
            Self::Metallib => "metallib",
        }
    }
}

/// 出力の行の段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Base,
    Broken,
    Rewritten(KeyField),
    OptionsFast,
}

impl Step {
    fn label(self) -> String {
        match self {
            Self::Base => "base".to_owned(),
            Self::Broken => "broken".to_owned(),
            Self::Rewritten(field) => format!("rewritten-{}", field.name()),
            Self::OptionsFast => "options-fast".to_owned(),
        }
    }
}

/// 出力の行の `load` の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    Hit,
    HashMismatch,
    KeyMismatch,
}

impl Load {
    fn label(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::HashMismatch => "hash-mismatch",
            Self::KeyMismatch => "key-mismatch",
        }
    }
}

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartError {
    /// ケースの入力が Relu の形でない、または参照が作れない。
    Case,
}

impl std::fmt::Display for PartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Case => f.write_str("the relu case input or reference is unavailable"),
        }
    }
}

/// Relu の入力（f32 の列）。
fn relu_input() -> Result<Vec<f32>, PartError> {
    match CaseId::E2.input() {
        Ok(CaseInput::Relu(values)) => Ok(values),
        _ => Err(PartError::Case),
    }
}

/// Relu の入力のネイティブのバイト列。
fn input_bytes() -> Result<Vec<u8>, PartError> {
    relu_input().map(|v| f32_ne_bytes(&v))
}

/// 期待の出力のネイティブのバイト列。
fn expected_bytes() -> Result<Vec<u8>, PartError> {
    match CaseId::E2.reference() {
        Ok(CaseOutput::F32(values)) => Ok(f32_ne_bytes(&values)),
        _ => Err(PartError::Case),
    }
}

/// 数バイトを変えたバイト列。長さを保ち、元と違う。空の入力は元と違う列が作れないので `None`。
fn break_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let len = bytes.len();
    if len == 0 {
        return None;
    }
    let mut positions = if len >= 4 {
        vec![len / 4, len / 2, len / 4 * 3]
    } else {
        vec![0]
    };
    positions.dedup();
    let mut out = bytes.to_vec();
    for p in positions {
        out[p] ^= 0xff;
    }
    Some(out)
}

/// `key` の 1 欄だけを書き換えたキー。
fn rewritten(key: &CacheKey, field: KeyField) -> CacheKey {
    let mut k = *key;
    match field {
        KeyField::CompilerVersion => k.compiler_version = key.compiler_version.wrapping_add(1),
        KeyField::Target => k.target = "metal-rewritten",
        KeyField::DriverVersion => {
            k.driver_version = Some(key.driver_version.unwrap_or(0).wrapping_add(1));
        }
    }
    k
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `load` の結果の行。
fn cache_line(
    route: Route,
    step: Step,
    load: Load,
    rejections: usize,
    rebuilds: usize,
    ledger: usize,
) -> String {
    format!(
        "cache route={} step={} load={} rejections={rejections} rebuilds={rebuilds} ledger={ledger}",
        route.label(),
        step.label(),
        load.label()
    )
}

/// 出力の行。要素ごとの 32 ビットのビット列（8 桁の 16 進をコンマでつなぐ）。
fn output_line(route: Route, bits: &[u32]) -> String {
    let joined: Vec<String> = bits.iter().map(|b| format!("{b:08x}")).collect();
    format!(
        "cache output route={} bits={}",
        route.label(),
        joined.join(",")
    )
}

/// `driver_version` の 2 つの値の行。値は 8 バイトの 16 進。
fn driver_line(route: Route, v0: u64, v1: u64) -> String {
    format!(
        "cache driver_version route={} v0={} v1={} differ={}",
        route.label(),
        hex(&v0.to_be_bytes()),
        hex(&v1.to_be_bytes()),
        v0 != v1
    )
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    fn sample_key() -> CacheKey {
        CacheKey {
            source_hash: 1,
            compiler_id: "metal",
            compiler_version: 2,
            target: "metal-msl",
            options_hash: 3,
            bounds_checked: false,
            specialization_hash: 4,
            driver_version: Some(5),
        }
    }

    #[test]
    fn breaking_keeps_the_length_and_changes_the_bytes() {
        let mut inputs: Vec<Vec<u8>> = (1..=16usize)
            .flat_map(|n| [vec![0u8; n], vec![0xffu8; n], (0..n as u8).collect()])
            .collect();
        inputs.push(vec![0u8; 4096]);
        inputs.push((0..=255u8).cycle().take(1000).collect());
        for bytes in &inputs {
            let broken = break_bytes(bytes).expect("non-empty input");
            assert_eq!(broken.len(), bytes.len());
            assert_ne!(&broken, bytes);
        }
        let broken = break_bytes(&[0u8; 8]).expect("non-empty input");
        assert!(broken.iter().any(|b| !b.is_ascii()));
        assert_eq!(break_bytes(&[]), None);
    }

    #[test]
    fn rewriting_one_field_changes_only_that_field_of_the_key() {
        let key = sample_key();
        for field in KeyField::ALL {
            let k = rewritten(&key, field);
            assert_ne!(k, key);
            let mut restored = k;
            match field {
                KeyField::CompilerVersion => restored.compiler_version = key.compiler_version,
                KeyField::Target => restored.target = key.target,
                KeyField::DriverVersion => restored.driver_version = key.driver_version,
            }
            assert_eq!(restored, key);
        }
        let mut wrap = key;
        wrap.compiler_version = u64::MAX;
        assert_eq!(
            rewritten(&wrap, KeyField::CompilerVersion).compiler_version,
            0
        );
        assert_ne!(rewritten(&key, KeyField::Target).target, "metal-msl");
        assert_ne!(rewritten(&key, KeyField::Target).target, "metal-metallib");
        let mut none = key;
        none.driver_version = None;
        assert_eq!(
            rewritten(&none, KeyField::DriverVersion).driver_version,
            Some(1)
        );
    }

    #[test]
    fn the_expected_bytes_are_the_reference_of_the_relu_case() {
        let Ok(CaseOutput::F32(reference)) = CaseId::E2.reference() else {
            panic!("the reference must be f32");
        };
        let input = relu_input().expect("relu input");
        assert_eq!(input.len(), reference.len());
        let expected = expected_bytes().expect("expected bytes");
        assert_eq!(expected.len(), reference.len() * 4);
        assert_eq!(input_bytes().expect("input bytes").len(), input.len() * 4);
        let (words, rest) = expected.as_chunks::<4>();
        assert!(rest.is_empty());
        for (chunk, value) in words.iter().zip(&reference) {
            assert_eq!(*chunk, value.to_ne_bytes());
        }
    }

    #[test]
    fn the_output_lines_have_fixed_wording() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
        let steps = [
            (Step::Base, "base"),
            (Step::Broken, "broken"),
            (
                Step::Rewritten(KeyField::CompilerVersion),
                "rewritten-compiler_version",
            ),
            (Step::Rewritten(KeyField::Target), "rewritten-target"),
            (
                Step::Rewritten(KeyField::DriverVersion),
                "rewritten-driver_version",
            ),
            (Step::OptionsFast, "options-fast"),
        ];
        let loads = [
            (Load::Hit, "hit"),
            (Load::HashMismatch, "hash-mismatch"),
            (Load::KeyMismatch, "key-mismatch"),
        ];
        let routes = [(Route::Archive, "archive"), (Route::Metallib, "metallib")];
        for (route, rname) in routes {
            for (step, sname) in steps {
                for (load, lname) in loads {
                    assert_eq!(
                        cache_line(route, step, load, 1, 2, 3),
                        format!(
                            "cache route={rname} step={sname} load={lname} rejections=1 rebuilds=2 ledger=3"
                        )
                    );
                }
            }
            assert_eq!(
                output_line(route, &[0, 0x3f80_0000, u32::MAX]),
                format!("cache output route={rname} bits=00000000,3f800000,ffffffff")
            );
            assert_eq!(
                driver_line(route, 1, 0x0102_0304_0506_0708),
                format!(
                    "cache driver_version route={rname} v0=0000000000000001 v1=0102030405060708 differ=true"
                )
            );
            assert_eq!(
                driver_line(route, 7, 7),
                format!(
                    "cache driver_version route={rname} v0=0000000000000007 v1=0000000000000007 differ=false"
                )
            );
        }
        assert_eq!(
            PartError::Case.to_string(),
            "the relu case input or reference is unavailable"
        );
    }
}
/// Relu の archive を成果物キャッシュに通す試験の部品と、その試験。
mod relu_route {
    use std::ffi::OsStr;

    use fandhe_silicon_core::execution::CacheKey;
    use fandhe_silicon_core::hash::sha256_u64;
    use fandhe_silicon_core::parity::case_inputs::CaseInput;

    use super::relu_input;
    use crate::metal_options_parity_device_tests::{Kernel, Plan, plan};

    /// 基準の組（`CaseId::E2` の入力）の宣言・定数・起動の形。
    fn relu_plan() -> Result<Plan, &'static str> {
        let input = relu_input().map_err(|_| "the relu case input is unavailable")?;
        plan(&CaseInput::Relu(input)).map_err(|_| "the relu plan cannot be built")
    }

    /// 基準のキーが、`Safe` の `MslWithOptions` の組み立てどおりかを照らす。値は文言に含めない。
    fn check_base_key(key: &CacheKey) -> Result<(), &'static str> {
        let kernel = Kernel::Relu;
        let tag = format!("entry={}", kernel.entry());
        if key.compiler_id != "metal" {
            return Err("compiler_id is not metal");
        }
        if key.target != "metal-msl" {
            return Err("target is not metal-msl");
        }
        if key.options_hash != sha256_u64(b"math_mode=Safe") {
            return Err("options_hash does not follow the safe math mode");
        }
        if key.source_hash != sha256_u64(kernel.source().as_bytes()) {
            return Err("source_hash does not follow the relu source");
        }
        if key.specialization_hash != sha256_u64(tag.as_bytes()) {
            return Err("specialization_hash does not follow the entry name");
        }
        if key.bounds_checked {
            return Err("bounds_checked is set");
        }
        if key.driver_version != Some(key.compiler_version) {
            return Err("driver_version does not follow compiler_version");
        }
        Ok(())
    }

    /// 親の環境の `MTL_SHADER_VALIDATION`（無ければ `None`）を検査する。あれば固定の文言で失敗（値は含めない）。
    fn require_no_shader_validation(value: Option<&OsStr>) -> Result<(), &'static str> {
        match value {
            None => Ok(()),
            Some(_) => Err("MTL_SHADER_VALIDATION must not be set for this test"),
        }
    }

    /// device に触って投入し、出力を読む部分と、それを使う device の要る試験。
    #[cfg(target_os = "macos")]
    mod device {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::mpsc;
        use std::time::Duration;

        use fandhe_silicon_core::artifact_cache::{
            CacheEntry, CacheStore, Ledger, LoadOutcome, RejectReason,
        };
        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::device::{
            Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
        };
        use fandhe_silicon_core::error::{CompletionState, ContractError};
        use fandhe_silicon_core::execution::{
            Binding, CacheKey, ConstantBinding, MslMathMode, PipelineInput, ThreadgroupMemory,
        };
        use fandhe_silicon_core::hash::sha256_bytes;
        use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

        use super::{check_base_key, relu_plan, require_no_shader_validation};
        use crate::backend_metal::MetalDeviceProvider;
        use crate::metal_cache_check_device_tests::{
            KeyField, Load, Route, Step, break_bytes, cache_line, expected_bytes, input_bytes,
            output_line, rewritten,
        };
        use crate::metal_options_parity_device_tests::Kernel;

        /// 試験の上限。
        const LIMIT: Duration = Duration::from_secs(600);
        /// 1 回の投入の完了を待つ上限。
        const WAIT: Duration = Duration::from_secs(60);

        static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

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
                ContractError::InvalidArgument(_) => "invalid-argument",
                ContractError::DeviceUnavailable(_) => "device-unavailable",
                ContractError::DeviceLost { .. } => "device-lost",
                ContractError::AllocationFailed { .. } => "allocation-failed",
                ContractError::ArtifactRejected { .. } => "artifact-rejected",
                ContractError::Timeout => "timeout",
                ContractError::Unsupported { .. } => "unsupported",
                ContractError::BackendFailure { .. } => "backend-failure",
                _ => "other",
            }
        }

        /// `load` の失敗。
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum LoadFailure {
            Rejected(RejectReason),
            Run(RunError),
        }

        /// 試験が持つ数え上げ。
        #[derive(Debug, Default)]
        struct Counts {
            /// `load` が拒否した回数。
            rejections: usize,
            /// archive を作り直した回数。
            rebuilds: usize,
            /// 背後実装へバイト列を渡した回数。
            handed: usize,
        }

        /// 試験ごとに新しく作る一時のディレクトリ。`Drop` で中身ごと消す。
        struct ScratchDir {
            path: PathBuf,
        }

        impl ScratchDir {
            fn new() -> Self {
                let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir().join(format!(
                    "metal-cache-check-tests-{}-{}",
                    std::process::id(),
                    n
                ));
                std::fs::create_dir(&path).expect("create scratch dir");
                Self { path }
            }

            fn file(&self, name: &str) -> PathBuf {
                self.path.join(name)
            }
        }

        impl Drop for ScratchDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }

        /// Metal の device を 1 つ作る（ComputeOnly・ProductIndependent）。
        fn open_device() -> Result<Box<dyn Device>, RunError> {
            MetalDeviceProvider::request(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            })
            .map_err(|e| err("request", error_kind(&e)))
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

        /// `archive` から作ったパイプラインで Relu を 1 回流し、出力のバイト列を返す。
        fn run_archive(device: &dyn Device, archive: &Path) -> Result<Vec<u8>, RunError> {
            let mut held: Vec<BufferHandle> = Vec::new();
            let result = run_body(device, archive, &mut held);
            for buf in held {
                device.memory().free(buf);
            }
            result
        }

        fn run_body(
            device: &dyn Device,
            archive: &Path,
            held: &mut Vec<BufferHandle>,
        ) -> Result<Vec<u8>, RunError> {
            let plan = relu_plan().map_err(|_| err("shape", "case"))?;
            let specs = plan.specs();
            let hooks = device
                .artifact_hooks()
                .ok_or_else(|| err("hooks", "no-hooks"))?;
            let pipeline = hooks
                .create_pipeline_checked_from_archive_path(
                    Kernel::Relu.source(),
                    Kernel::Relu.entry(),
                    MslMathMode::Safe,
                    archive,
                    true,
                    &specs,
                )
                .map_err(|e| err("pipeline", error_kind(&e)))?;

            let input = input_bytes().map_err(|_| err("shape", "case"))?;
            let inp = alloc(device, input.len(), held)?;
            device
                .memory()
                .upload(&held[inp], 0, &input)
                .map_err(|e| err("upload", error_kind(&e)))?;
            let out = alloc(device, input.len(), held)?;

            let bindings = [
                Binding::new(0, &held[inp], 0),
                Binding::new(1, &held[out], 0),
            ];
            let consts = [ConstantBinding::new(plan.const_slot, &plan.const_bytes)];
            let tg: Vec<ThreadgroupMemory> = Vec::new();
            let queue = device.queue();
            let mut encoder = queue.create_encoder();
            queue
                .dispatch_checked(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    &specs,
                    plan.launch.groups,
                    plan.launch.threads,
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
            let len = u64::try_from(input.len()).map_err(|_| err("download", "size-overflow"))?;
            device
                .memory()
                .download_blocking(&held[out], 0, len)
                .map_err(|e| err("download", error_kind(&e)))
        }

        /// archive を作って、そのバイト列を返す。
        fn build_archive(
            device: &dyn Device,
            dir: &ScratchDir,
            name: &str,
        ) -> Result<Vec<u8>, RunError> {
            let hooks = device
                .artifact_hooks()
                .ok_or_else(|| err("hooks", "no-hooks"))?;
            hooks
                .compile_and_write_binary_archive(
                    Kernel::Relu.source(),
                    Kernel::Relu.entry(),
                    MslMathMode::Safe,
                    &dir.file(name),
                )
                .map_err(|e| err("archive", error_kind(&e)))
        }

        /// `key` を読み込み、`Hit` なら台帳に通して実行する。`Rejected` では背後実装を呼ばない。
        fn load_and_run(
            device: &dyn Device,
            store: &CacheStore,
            ledger: &mut Ledger,
            key: &CacheKey,
            step: Step,
            counts: &mut Counts,
            dir: &ScratchDir,
        ) -> Result<Vec<u8>, LoadFailure> {
            match store.load(key) {
                LoadOutcome::Hit(entry) => {
                    ledger.record(entry.bytes());
                    counts.handed += 1;
                    println!(
                        "{}",
                        cache_line(
                            Route::Archive,
                            step,
                            Load::Hit,
                            counts.rejections,
                            counts.rebuilds,
                            ledger.len()
                        )
                    );
                    let path = dir.file(&format!("entry-{}.archive", counts.handed));
                    std::fs::write(&path, entry.bytes())
                        .map_err(|_| LoadFailure::Run(err("write", "io")))?;
                    run_archive(device, &path).map_err(LoadFailure::Run)
                }
                LoadOutcome::Rejected(reason) => {
                    counts.rejections += 1;
                    let load = match reason {
                        RejectReason::HashMismatch => Load::HashMismatch,
                        _ => Load::KeyMismatch,
                    };
                    println!(
                        "{}",
                        cache_line(
                            Route::Archive,
                            step,
                            load,
                            counts.rejections,
                            counts.rebuilds,
                            ledger.len()
                        )
                    );
                    Err(LoadFailure::Rejected(reason))
                }
                _ => Err(LoadFailure::Run(err("load", "unknown-outcome"))),
            }
        }

        /// 出力のバイト列を行にして出し、期待と同じことを確かめる。
        fn assert_same_as_reference(output: &[u8]) {
            let expected = expected_bytes().expect("expected bytes");
            let (words, rest) = output.as_chunks::<4>();
            assert!(
                rest.is_empty(),
                "output length is not a whole number of words"
            );
            let bits: Vec<u32> = words.iter().map(|w| u32::from_ne_bytes(*w)).collect();
            println!("{}", output_line(Route::Archive, &bits));
            assert_eq!(output, expected.as_slice());
        }

        fn body() {
            let device = open_device().expect("open device");
            let device: &dyn Device = &*device;
            let dir = ScratchDir::new();
            let key = device
                .compute()
                .expect("compute")
                .pipeline_cache_key(
                    &PipelineInput::MslWithOptions {
                        source: Kernel::Relu.source(),
                        entry_point: Kernel::Relu.entry(),
                        math_mode: MslMathMode::Safe,
                    },
                    false,
                )
                .expect("cache key");
            check_base_key(&key).expect("base key");

            let mut store = CacheStore::new();
            let mut ledger = Ledger::new();
            let mut counts = Counts::default();

            let original = build_archive(device, &dir, "base.archive").expect("base archive");
            let entry = CacheEntry::new(key, original.clone());
            let original_sha = *entry.sha256();
            store.insert(entry);
            let out = load_and_run(
                device,
                &store,
                &mut ledger,
                &key,
                Step::Base,
                &mut counts,
                &dir,
            )
            .expect("baseline run");
            assert_same_as_reference(&out);
            assert_eq!(ledger.len(), 1);
            assert_eq!(counts.handed, 1);

            let broken = break_bytes(&original).expect("non-empty archive");
            let broken_sha = sha256_bytes(&broken);
            assert_ne!(broken_sha, original_sha);
            store.insert(CacheEntry::from_parts(key, broken, original_sha));
            let rejected = load_and_run(
                device,
                &store,
                &mut ledger,
                &key,
                Step::Broken,
                &mut counts,
                &dir,
            );
            assert_eq!(
                rejected,
                Err(LoadFailure::Rejected(RejectReason::HashMismatch))
            );
            assert_eq!(counts.rejections, 1);
            assert_eq!(counts.handed, 1);
            assert_eq!(ledger.len(), 1);

            let rebuilt = build_archive(device, &dir, "rebuilt.archive").expect("rebuilt archive");
            counts.rebuilds += 1;
            store.insert(CacheEntry::new(key, rebuilt));
            let out = load_and_run(
                device,
                &store,
                &mut ledger,
                &key,
                Step::Broken,
                &mut counts,
                &dir,
            )
            .expect("rebuilt run");
            assert_same_as_reference(&out);

            assert_eq!(ledger.len(), 2);
            assert_eq!(counts.handed, 2);
            assert_eq!(counts.rejections, 1);
            assert_eq!(counts.rebuilds, 1);
            assert!(!ledger.contains(&broken_sha));
            assert!(ledger.contains(&original_sha));
        }

        // 破損したエントリの拒否と、作り直したエントリの実行。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_broken_archive_entry_is_rejected_and_the_rebuilt_one_runs_the_same() {
            if let Err(message) =
                require_no_shader_validation(std::env::var_os("MTL_SHADER_VALIDATION").as_deref())
            {
                panic!("{message}");
            }
            within(body);
        }

        fn rewritten_key_body() {
            let device = open_device().expect("open device");
            let device: &dyn Device = &*device;
            let dir = ScratchDir::new();
            let key = device
                .compute()
                .expect("compute")
                .pipeline_cache_key(
                    &PipelineInput::MslWithOptions {
                        source: Kernel::Relu.source(),
                        entry_point: Kernel::Relu.entry(),
                        math_mode: MslMathMode::Safe,
                    },
                    false,
                )
                .expect("cache key");
            check_base_key(&key).expect("base key");
            let base = build_archive(device, &dir, "base.archive").expect("base archive");

            for field in KeyField::ALL {
                let mut store = CacheStore::new();
                let mut ledger = Ledger::new();
                let mut counts = Counts::default();
                let step = Step::Rewritten(field);

                store.insert(CacheEntry::new(rewritten(&key, field), base.clone()));
                let rejected =
                    load_and_run(device, &store, &mut ledger, &key, step, &mut counts, &dir);
                assert_eq!(
                    rejected,
                    Err(LoadFailure::Rejected(RejectReason::KeyMismatch))
                );
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.handed, 0);
                assert_eq!(ledger.len(), 0);

                let name = format!("rebuilt-{}.archive", field.name());
                let rebuilt = build_archive(device, &dir, &name).expect("rebuilt archive");
                counts.rebuilds += 1;
                store.insert(CacheEntry::new(key, rebuilt));
                let out = load_and_run(device, &store, &mut ledger, &key, step, &mut counts, &dir)
                    .expect("rebuilt run");
                assert_same_as_reference(&out);
                assert_eq!(ledger.len(), 1);
                assert_eq!(counts.handed, 1);
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.rebuilds, 1);
            }
        }

        // キーの 1 欄を書き換えたエントリの拒否と、作り直したエントリの実行。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_rewritten_key_field_is_rejected_and_the_rebuilt_one_runs_the_same() {
            if let Err(message) =
                require_no_shader_validation(std::env::var_os("MTL_SHADER_VALIDATION").as_deref())
            {
                panic!("{message}");
            }
            within(rewritten_key_body);
        }

        /// 数学モードを指定して archive を作り、そのバイト列を返す。
        fn build_archive_in_mode(
            device: &dyn Device,
            dir: &ScratchDir,
            name: &str,
            math_mode: MslMathMode,
        ) -> Result<Vec<u8>, RunError> {
            let hooks = device
                .artifact_hooks()
                .ok_or_else(|| err("hooks", "no-hooks"))?;
            hooks
                .compile_and_write_binary_archive(
                    Kernel::Relu.source(),
                    Kernel::Relu.entry(),
                    math_mode,
                    &dir.file(name),
                )
                .map_err(|e| err("archive", error_kind(&e)))
        }

        /// `key` を読み込んで行を出し、`Hit` のキーとバイト列を返す。背後実装へは渡さず、実行しない。
        fn load_only(
            store: &CacheStore,
            ledger: &Ledger,
            key: &CacheKey,
            step: Step,
            counts: &mut Counts,
        ) -> Result<(CacheKey, Vec<u8>), LoadFailure> {
            match store.load(key) {
                LoadOutcome::Hit(entry) => {
                    println!(
                        "{}",
                        cache_line(
                            Route::Archive,
                            step,
                            Load::Hit,
                            counts.rejections,
                            counts.rebuilds,
                            ledger.len()
                        )
                    );
                    Ok((*entry.key(), entry.bytes().to_vec()))
                }
                LoadOutcome::Rejected(reason) => {
                    counts.rejections += 1;
                    let load = match reason {
                        RejectReason::HashMismatch => Load::HashMismatch,
                        _ => Load::KeyMismatch,
                    };
                    println!(
                        "{}",
                        cache_line(
                            Route::Archive,
                            step,
                            load,
                            counts.rejections,
                            counts.rebuilds,
                            ledger.len()
                        )
                    );
                    Err(LoadFailure::Rejected(reason))
                }
                _ => Err(LoadFailure::Run(err("load", "unknown-outcome"))),
            }
        }

        fn math_mode_body() {
            let device = open_device().expect("open device");
            let device: &dyn Device = &*device;
            let dir = ScratchDir::new();
            let key_in = |math_mode| {
                device
                    .compute()
                    .expect("compute")
                    .pipeline_cache_key(
                        &PipelineInput::MslWithOptions {
                            source: Kernel::Relu.source(),
                            entry_point: Kernel::Relu.entry(),
                            math_mode,
                        },
                        false,
                    )
                    .expect("cache key")
            };
            let safe_key = key_in(MslMathMode::Safe);
            let fast_key = key_in(MslMathMode::Fast);
            check_base_key(&safe_key).expect("base key");
            assert_ne!(safe_key.options_hash, fast_key.options_hash);
            assert_eq!(fast_key.options_hash, super::sha256_u64(b"math_mode=Fast"));
            assert_eq!(
                CacheKey {
                    options_hash: safe_key.options_hash,
                    ..fast_key
                },
                safe_key
            );

            let mut store = CacheStore::new();
            let ledger = Ledger::new();
            let mut counts = Counts::default();

            let safe = build_archive_in_mode(device, &dir, "safe.archive", MslMathMode::Safe)
                .expect("safe archive");
            store.insert(CacheEntry::new(safe_key, safe.clone()));
            let rejected = load_only(&store, &ledger, &fast_key, Step::OptionsFast, &mut counts);
            assert_eq!(
                rejected,
                Err(LoadFailure::Rejected(RejectReason::KeyMismatch))
            );
            assert_eq!(counts.rejections, 1);
            assert_eq!(counts.handed, 0);
            assert_eq!(ledger.len(), 0);

            let fast = build_archive_in_mode(device, &dir, "fast.archive", MslMathMode::Fast)
                .expect("fast archive");
            counts.rebuilds += 1;
            store.insert(CacheEntry::new(fast_key, fast.clone()));

            let got = load_only(&store, &ledger, &fast_key, Step::OptionsFast, &mut counts);
            assert_eq!(got, Ok((fast_key, fast)));
            let got = load_only(&store, &ledger, &safe_key, Step::OptionsFast, &mut counts);
            assert_eq!(got, Ok((safe_key, safe)));

            assert_eq!(counts.rejections, 1);
            assert_eq!(counts.rebuilds, 1);
            assert_eq!(counts.handed, 0);
            assert_eq!(ledger.len(), 0);
        }

        // 数学モードを変えたキーの拒否と、モードごとの archive の取り違えの無さ。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_math_mode_change_changes_only_the_options_hash_and_selects_its_own_archive() {
            if let Err(message) =
                require_no_shader_validation(std::env::var_os("MTL_SHADER_VALIDATION").as_deref())
            {
                panic!("{message}");
            }
            within(math_mode_body);
        }

        /// metallib の経路の試験。成果物は `xcrun` で作り、キーは試験の側で組み立てる。
        mod metallib_route {
            use std::process::Command;

            use fandhe_silicon_core::hash::sha256_u64;

            use super::*;
            use crate::metal_cache_check_device_tests::metallib_parts::{
                METAL_VERSION_ARGS, METALLIB_LINK_ARGS, MIN_OS_REBUILD, MetallibMath,
                metal_compile_args, metallib_key, without_dir,
            };
            use crate::metal_cache_check_device_tests::{driver_line, hex};

            /// コンパイラの版の問合せの標準出力。
            fn metal_version_stdout() -> Vec<u8> {
                let out = Command::new("/usr/bin/xcrun")
                    .args(METAL_VERSION_ARGS)
                    .output()
                    .expect("run xcrun metal --version");
                assert!(out.status.success(), "xcrun metal --version failed");
                out.stdout
            }

            /// 標準エラーからパスを除いて、成功を確かめる。
            fn expect_success(out: &std::process::Output, what: &str, dir: &ScratchDir) {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let dir_text = dir.path.to_string_lossy();
                assert!(
                    out.status.success(),
                    "{what} failed: {}",
                    without_dir(&stderr, &dir_text)
                );
            }

            /// Relu のソースから metallib を作り、バイト列を返す。
            fn build_metallib(
                dir: &ScratchDir,
                name: &str,
                math: MetallibMath,
                min_os: Option<&str>,
            ) -> Vec<u8> {
                let metal = dir.file(&format!("{name}.metal"));
                let air = dir.file(&format!("{name}.air"));
                let lib = dir.file(&format!("{name}.metallib"));
                std::fs::write(&metal, Kernel::Relu.source()).expect("write metal source");
                let compiled = Command::new("/usr/bin/xcrun")
                    .args(metal_compile_args(math, min_os))
                    .arg(&air)
                    .arg(&metal)
                    .output()
                    .expect("run xcrun metal");
                expect_success(&compiled, "metal", dir);
                let linked = Command::new("/usr/bin/xcrun")
                    .args(METALLIB_LINK_ARGS)
                    .arg(&lib)
                    .arg(&air)
                    .output()
                    .expect("run xcrun metallib");
                expect_success(&linked, "metallib", dir);
                std::fs::remove_file(&metal).expect("remove metal source");
                std::fs::remove_file(&air).expect("remove air");
                std::fs::read(&lib).expect("read metallib")
            }

            fn key_of(version: &[u8], math: MetallibMath, bytes: &[u8]) -> CacheKey {
                metallib_key(
                    Kernel::Relu.source(),
                    Kernel::Relu.entry(),
                    version,
                    math,
                    bytes,
                )
            }

            /// `metallib` のファイルから作ったパイプラインで Relu を 1 回流し、出力のバイト列を返す。
            fn run_metallib(device: &dyn Device, metallib: &Path) -> Result<Vec<u8>, RunError> {
                let mut held: Vec<BufferHandle> = Vec::new();
                let result = run_metallib_body(device, metallib, &mut held);
                for buf in held {
                    device.memory().free(buf);
                }
                result
            }

            fn run_metallib_body(
                device: &dyn Device,
                metallib: &Path,
                held: &mut Vec<BufferHandle>,
            ) -> Result<Vec<u8>, RunError> {
                let plan = relu_plan().map_err(|_| err("shape", "case"))?;
                let specs = plan.specs();
                let hooks = device
                    .artifact_hooks()
                    .ok_or_else(|| err("hooks", "no-hooks"))?;
                let pipeline = hooks
                    .create_pipeline_checked_from_metallib(metallib, Kernel::Relu.entry(), &specs)
                    .map_err(|e| err("pipeline", error_kind(&e)))?;

                let input = input_bytes().map_err(|_| err("shape", "case"))?;
                let inp = alloc(device, input.len(), held)?;
                device
                    .memory()
                    .upload(&held[inp], 0, &input)
                    .map_err(|e| err("upload", error_kind(&e)))?;
                let out = alloc(device, input.len(), held)?;

                let bindings = [
                    Binding::new(0, &held[inp], 0),
                    Binding::new(1, &held[out], 0),
                ];
                let consts = [ConstantBinding::new(plan.const_slot, &plan.const_bytes)];
                let tg: Vec<ThreadgroupMemory> = Vec::new();
                let queue = device.queue();
                let mut encoder = queue.create_encoder();
                queue
                    .dispatch_checked(
                        &mut encoder,
                        &pipeline,
                        &bindings,
                        &consts,
                        &specs,
                        plan.launch.groups,
                        plan.launch.threads,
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
                let len =
                    u64::try_from(input.len()).map_err(|_| err("download", "size-overflow"))?;
                device
                    .memory()
                    .download_blocking(&held[out], 0, len)
                    .map_err(|e| err("download", error_kind(&e)))
            }

            /// 拒否の行を出して数える。
            fn reject(
                reason: RejectReason,
                step: Step,
                counts: &mut Counts,
                ledger: &Ledger,
            ) -> LoadFailure {
                counts.rejections += 1;
                let load = match reason {
                    RejectReason::HashMismatch => Load::HashMismatch,
                    _ => Load::KeyMismatch,
                };
                println!(
                    "{}",
                    cache_line(
                        Route::Metallib,
                        step,
                        load,
                        counts.rejections,
                        counts.rebuilds,
                        ledger.len()
                    )
                );
                LoadFailure::Rejected(reason)
            }

            /// `key` を読み込み、`Hit` なら台帳に通し、エントリのバイト列を新しいファイルに書いて実行する。
            fn load_and_run_metallib(
                device: &dyn Device,
                store: &CacheStore,
                ledger: &mut Ledger,
                key: &CacheKey,
                step: Step,
                counts: &mut Counts,
                dir: &ScratchDir,
            ) -> Result<Vec<u8>, LoadFailure> {
                match store.load(key) {
                    LoadOutcome::Hit(entry) => {
                        ledger.record(entry.bytes());
                        counts.handed += 1;
                        println!(
                            "{}",
                            cache_line(
                                Route::Metallib,
                                step,
                                Load::Hit,
                                counts.rejections,
                                counts.rebuilds,
                                ledger.len()
                            )
                        );
                        let path = dir.file(&format!("entry-{}.metallib", counts.handed));
                        std::fs::write(&path, entry.bytes())
                            .map_err(|_| LoadFailure::Run(err("write", "io")))?;
                        run_metallib(device, &path).map_err(LoadFailure::Run)
                    }
                    LoadOutcome::Rejected(reason) => Err(reject(reason, step, counts, ledger)),
                    _ => Err(LoadFailure::Run(err("load", "unknown-outcome"))),
                }
            }

            /// `key` を読み込んで行を出し、`Hit` のキーとバイト列を返す。実行しない。
            fn load_only_metallib(
                store: &CacheStore,
                ledger: &Ledger,
                key: &CacheKey,
                step: Step,
                counts: &mut Counts,
            ) -> Result<(CacheKey, Vec<u8>), LoadFailure> {
                match store.load(key) {
                    LoadOutcome::Hit(entry) => {
                        println!(
                            "{}",
                            cache_line(
                                Route::Metallib,
                                step,
                                Load::Hit,
                                counts.rejections,
                                counts.rebuilds,
                                ledger.len()
                            )
                        );
                        Ok((*entry.key(), entry.bytes().to_vec()))
                    }
                    LoadOutcome::Rejected(reason) => Err(reject(reason, step, counts, ledger)),
                    _ => Err(LoadFailure::Run(err("load", "unknown-outcome"))),
                }
            }

            /// 出力を行にして出し、期待と同じことを確かめる。
            fn assert_metallib_output(output: &[u8]) {
                let expected = expected_bytes().expect("expected bytes");
                let (words, rest) = output.as_chunks::<4>();
                assert!(
                    rest.is_empty(),
                    "output length is not a whole number of words"
                );
                let bits: Vec<u32> = words.iter().map(|w| u32::from_ne_bytes(*w)).collect();
                println!("{}", output_line(Route::Metallib, &bits));
                assert_eq!(output, expected.as_slice());
            }

            fn broken_body() {
                let device = open_device().expect("open device");
                let device: &dyn Device = &*device;
                let dir = ScratchDir::new();
                let version = metal_version_stdout();
                let base = build_metallib(&dir, "base", MetallibMath::Safe, None);
                let key = key_of(&version, MetallibMath::Safe, &base);

                let mut store = CacheStore::new();
                let mut ledger = Ledger::new();
                let mut counts = Counts::default();

                let entry = CacheEntry::new(key, base.clone());
                let original_sha = *entry.sha256();
                store.insert(entry);
                let out = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key,
                    Step::Base,
                    &mut counts,
                    &dir,
                )
                .expect("baseline run");
                assert_metallib_output(&out);
                assert_eq!(ledger.len(), 1);
                assert_eq!(counts.handed, 1);

                let broken = break_bytes(&base).expect("non-empty metallib");
                let broken_sha = sha256_bytes(&broken);
                assert_ne!(broken_sha, original_sha);
                store.insert(CacheEntry::from_parts(key, broken, original_sha));
                let rejected = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key,
                    Step::Broken,
                    &mut counts,
                    &dir,
                );
                assert_eq!(
                    rejected,
                    Err(LoadFailure::Rejected(RejectReason::HashMismatch))
                );
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.handed, 1);
                assert_eq!(ledger.len(), 1);

                let rebuilt = build_metallib(&dir, "rebuilt", MetallibMath::Safe, None);
                counts.rebuilds += 1;
                store.insert(CacheEntry::new(key, rebuilt));
                let out = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key,
                    Step::Broken,
                    &mut counts,
                    &dir,
                )
                .expect("rebuilt run");
                assert_metallib_output(&out);

                assert_eq!(ledger.len(), 2);
                assert_eq!(counts.handed, 2);
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.rebuilds, 1);
                assert!(!ledger.contains(&broken_sha));
                assert!(ledger.contains(&original_sha));
            }

            // 破損した metallib のエントリの拒否と、作り直したエントリの実行。
            #[test]
            #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
            fn a_broken_metallib_entry_is_rejected_and_the_rebuilt_one_runs_the_same() {
                if let Err(message) = require_no_shader_validation(
                    std::env::var_os("MTL_SHADER_VALIDATION").as_deref(),
                ) {
                    panic!("{message}");
                }
                within(broken_body);
            }

            fn rewritten_body() {
                let device = open_device().expect("open device");
                let device: &dyn Device = &*device;
                let dir = ScratchDir::new();
                let version = metal_version_stdout();
                let base = build_metallib(&dir, "base", MetallibMath::Safe, None);
                let key = key_of(&version, MetallibMath::Safe, &base);

                for field in KeyField::ALL {
                    let mut store = CacheStore::new();
                    let mut ledger = Ledger::new();
                    let mut counts = Counts::default();
                    let step = Step::Rewritten(field);

                    store.insert(CacheEntry::new(rewritten(&key, field), base.clone()));
                    let rejected = load_and_run_metallib(
                        device,
                        &store,
                        &mut ledger,
                        &key,
                        step,
                        &mut counts,
                        &dir,
                    );
                    assert_eq!(
                        rejected,
                        Err(LoadFailure::Rejected(RejectReason::KeyMismatch))
                    );
                    assert_eq!(counts.rejections, 1);
                    assert_eq!(counts.handed, 0);
                    assert_eq!(ledger.len(), 0);

                    let name = format!("rebuilt-{}", field.name());
                    let rebuilt = build_metallib(&dir, &name, MetallibMath::Safe, None);
                    counts.rebuilds += 1;
                    store.insert(CacheEntry::new(key, rebuilt));
                    let out = load_and_run_metallib(
                        device,
                        &store,
                        &mut ledger,
                        &key,
                        step,
                        &mut counts,
                        &dir,
                    )
                    .expect("rebuilt run");
                    assert_metallib_output(&out);
                    assert_eq!(ledger.len(), 1);
                    assert_eq!(counts.handed, 1);
                    assert_eq!(counts.rejections, 1);
                    assert_eq!(counts.rebuilds, 1);
                }
            }

            // キーの 1 欄を書き換えた metallib のエントリの拒否と、作り直したエントリの実行。
            #[test]
            #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
            fn a_rewritten_metallib_key_field_is_rejected_and_the_rebuilt_one_runs_the_same() {
                if let Err(message) = require_no_shader_validation(
                    std::env::var_os("MTL_SHADER_VALIDATION").as_deref(),
                ) {
                    panic!("{message}");
                }
                within(rewritten_body);
            }

            fn math_body() {
                let dir = ScratchDir::new();
                let version = metal_version_stdout();
                let safe = build_metallib(&dir, "safe", MetallibMath::Safe, None);
                let safe_key = key_of(&version, MetallibMath::Safe, &safe);
                let plain_key = CacheKey {
                    options_hash: sha256_u64(MetallibMath::Default.material()),
                    ..safe_key
                };
                assert_eq!(plain_key, key_of(&version, MetallibMath::Default, &safe));
                assert_ne!(safe_key.options_hash, plain_key.options_hash);

                let mut store = CacheStore::new();
                let ledger = Ledger::new();
                let mut counts = Counts::default();

                store.insert(CacheEntry::new(safe_key, safe.clone()));
                let rejected =
                    load_only_metallib(&store, &ledger, &plain_key, Step::OptionsFast, &mut counts);
                assert_eq!(
                    rejected,
                    Err(LoadFailure::Rejected(RejectReason::KeyMismatch))
                );
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.handed, 0);
                assert_eq!(ledger.len(), 0);

                let plain = build_metallib(&dir, "plain", MetallibMath::Default, None);
                counts.rebuilds += 1;
                store.insert(CacheEntry::new(plain_key, plain.clone()));

                let got =
                    load_only_metallib(&store, &ledger, &plain_key, Step::OptionsFast, &mut counts);
                assert_eq!(got, Ok((plain_key, plain)));
                let got =
                    load_only_metallib(&store, &ledger, &safe_key, Step::OptionsFast, &mut counts);
                assert_eq!(got, Ok((safe_key, safe)));

                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.rebuilds, 1);
                assert_eq!(counts.handed, 0);
                assert_eq!(ledger.len(), 0);
            }

            // 数学モードを変えたキーの拒否と、モードごとの metallib の取り違えの無さ。
            #[test]
            #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
            fn a_metallib_math_mode_change_selects_its_own_metallib() {
                if let Err(message) = require_no_shader_validation(
                    std::env::var_os("MTL_SHADER_VALIDATION").as_deref(),
                ) {
                    panic!("{message}");
                }
                within(math_body);
            }

            fn min_os_body() {
                let device = open_device().expect("open device");
                let device: &dyn Device = &*device;
                let dir = ScratchDir::new();
                let version = metal_version_stdout();
                let bytes0 = build_metallib(&dir, "base", MetallibMath::Safe, None);
                let key0 = key_of(&version, MetallibMath::Safe, &bytes0);
                let v0 = key0.driver_version.expect("driver_version");

                let mut store = CacheStore::new();
                let mut ledger = Ledger::new();
                let mut counts = Counts::default();

                store.insert(CacheEntry::new(key0, bytes0.clone()));
                let out = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key0,
                    Step::Base,
                    &mut counts,
                    &dir,
                )
                .expect("baseline run");
                assert_metallib_output(&out);
                assert_eq!(ledger.len(), 1);

                let bytes1 =
                    build_metallib(&dir, "min-os", MetallibMath::Safe, Some(MIN_OS_REBUILD));
                let key1 = key_of(&version, MetallibMath::Safe, &bytes1);
                let v1 = key1.driver_version.expect("driver_version");
                println!("{}", driver_line(Route::Metallib, v0, v1));
                assert!(
                    bytes0 != bytes1,
                    "the two metallibs have the same bytes: sha256 {} {}",
                    hex(&sha256_bytes(&bytes0)),
                    hex(&sha256_bytes(&bytes1))
                );
                assert!(v0 != v1, "the two driver_version values are the same");
                assert_eq!(
                    key1,
                    CacheKey {
                        driver_version: Some(v1),
                        ..key0
                    }
                );

                let rejected = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key1,
                    Step::Rewritten(KeyField::DriverVersion),
                    &mut counts,
                    &dir,
                );
                assert_eq!(
                    rejected,
                    Err(LoadFailure::Rejected(RejectReason::KeyMismatch))
                );
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.handed, 1);
                assert_eq!(ledger.len(), 1);

                let rebuilt = build_metallib(
                    &dir,
                    "min-os-again",
                    MetallibMath::Safe,
                    Some(MIN_OS_REBUILD),
                );
                counts.rebuilds += 1;
                store.insert(CacheEntry::new(key1, rebuilt));
                let out = load_and_run_metallib(
                    device,
                    &store,
                    &mut ledger,
                    &key1,
                    Step::Rewritten(KeyField::DriverVersion),
                    &mut counts,
                    &dir,
                )
                .expect("rebuilt run");
                assert_metallib_output(&out);
                assert_eq!(ledger.len(), 2);
                assert_eq!(counts.handed, 2);
                assert_eq!(counts.rejections, 1);
                assert_eq!(counts.rebuilds, 1);
            }

            // 最小 OS の版を変えた metallib の driver_version の違いと、そのキーの拒否・作り直しの実行。
            #[test]
            #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
            fn a_min_os_rebuilt_metallib_has_another_driver_version_and_is_rejected() {
                if let Err(message) = require_no_shader_validation(
                    std::env::var_os("MTL_SHADER_VALIDATION").as_deref(),
                ) {
                    panic!("{message}");
                }
                within(min_os_body);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use fandhe_silicon_core::execution::DType;

        fn base_key() -> CacheKey {
            let kernel = Kernel::Relu;
            CacheKey {
                source_hash: sha256_u64(kernel.source().as_bytes()),
                compiler_id: "metal",
                compiler_version: 7,
                target: "metal-msl",
                options_hash: sha256_u64(b"math_mode=Safe"),
                bounds_checked: false,
                specialization_hash: sha256_u64(b"entry=relu_f32"),
                driver_version: Some(7),
            }
        }

        #[test]
        fn the_relu_kernel_has_the_expected_entry() {
            assert_eq!(Kernel::Relu.entry(), "relu_f32");
            assert!(Kernel::Relu.source().contains("relu_f32"));
        }

        #[test]
        fn the_relu_plan_declares_two_buffers_and_one_constant() {
            let p = relu_plan().expect("plan");
            let len = relu_input().expect("input").len() as u64;
            assert_eq!(p.layout(), vec![0, 1, 2]);
            let specs = p.specs();
            assert_eq!(specs.len(), 3);
            for spec in &specs {
                assert_eq!(spec.alignment, 4);
                assert_eq!(spec.stride, &[1]);
            }
            assert_eq!((specs[0].dtype, specs[0].shape), (DType::F32, &[len][..]));
            assert_eq!((specs[1].dtype, specs[1].shape), (DType::F32, &[len][..]));
            assert_eq!((specs[2].dtype, specs[2].shape), (DType::U32, &[1u64][..]));
            assert_eq!(p.const_slot, 2);
            assert_eq!(
                p.const_bytes,
                u32::try_from(len).expect("len").to_ne_bytes()
            );
            let groups = u32::try_from(len.div_ceil(64)).expect("groups");
            assert_eq!(p.launch.groups, [groups, 1, 1]);
            assert_eq!(p.launch.threads, [64, 1, 1]);
        }

        #[test]
        fn the_base_key_check_accepts_the_assembled_key_and_rejects_each_changed_field() {
            assert_eq!(check_base_key(&base_key()), Ok(()));
            let changes: [fn(&mut CacheKey); 7] = [
                |k| k.compiler_id = "other",
                |k| k.target = "metal-metallib",
                |k| k.options_hash = sha256_u64(b"math_mode=Fast"),
                |k| k.source_hash ^= 1,
                |k| k.specialization_hash ^= 1,
                |k| k.bounds_checked = true,
                |k| k.driver_version = Some(8),
            ];
            for change in changes {
                let mut key = base_key();
                change(&mut key);
                assert!(check_base_key(&key).is_err());
            }
        }

        #[test]
        fn the_shader_validation_check_rejects_a_set_variable_with_fixed_wording() {
            assert_eq!(require_no_shader_validation(None), Ok(()));
            for value in ["", "1", "secret-value"] {
                let result = require_no_shader_validation(Some(OsStr::new(value)));
                assert_eq!(
                    result,
                    Err("MTL_SHADER_VALIDATION must not be set for this test")
                );
            }
        }
    }
}

/// 数学モードを含めない `options_hash` の組み立てと、実際の組み立ての対照（TASK-503 のポインタ）。device に触らない。
#[cfg(test)]
mod math_mode_dropped_control {
    use fandhe_silicon_core::artifact_cache::{
        CacheEntry, CacheStore, LoadOutcome, RejectReason, verify_entry,
    };
    use fandhe_silicon_core::execution::{CacheKey, MslMathMode, PipelineInput};
    use fandhe_silicon_core::hash::sha256_u64;

    use crate::backend_metal::metal_cache_key;
    use crate::metal_options_parity_device_tests::Kernel;

    fn relu_input_with(math_mode: MslMathMode) -> PipelineInput<'static> {
        PipelineInput::MslWithOptions {
            source: Kernel::Relu.source(),
            entry_point: Kernel::Relu.entry(),
            math_mode,
        }
    }

    /// 数学モードを読まない組み立て。
    fn options_hash_without_math_mode(input: &PipelineInput<'_>) -> Option<u64> {
        match input {
            PipelineInput::MslWithOptions { .. } => Some(sha256_u64(b"msl-with-options")),
            _ => None,
        }
    }

    /// 実際の組み立て。`metal_cache_key` の `options_hash` を返す。
    fn options_hash_with_math_mode(input: &PipelineInput<'_>) -> Option<u64> {
        metal_cache_key(input, false, 7).map(|key| key.options_hash)
    }

    fn key_with(options_hash: u64) -> CacheKey {
        CacheKey {
            source_hash: sha256_u64(Kernel::Relu.source().as_bytes()),
            compiler_id: "metal",
            compiler_version: 7,
            target: "metal-msl",
            options_hash,
            bounds_checked: false,
            specialization_hash: sha256_u64(b"entry=relu_f32"),
            driver_version: Some(7),
        }
    }

    #[test]
    fn the_options_hash_without_the_math_mode_is_the_same_for_safe_and_fast() {
        let safe = relu_input_with(MslMathMode::Safe);
        let fast = relu_input_with(MslMathMode::Fast);
        let dropped_safe = options_hash_without_math_mode(&safe);
        assert!(dropped_safe.is_some());
        assert_eq!(dropped_safe, options_hash_without_math_mode(&fast));

        let real_safe = options_hash_with_math_mode(&safe);
        let real_fast = options_hash_with_math_mode(&fast);
        assert_eq!(real_safe, Some(sha256_u64(b"math_mode=Safe")));
        assert_eq!(real_fast, Some(sha256_u64(b"math_mode=Fast")));
        assert_ne!(real_safe, real_fast);
        assert_ne!(real_safe, dropped_safe);
        assert_ne!(real_fast, dropped_safe);

        let msl = PipelineInput::Msl {
            source: Kernel::Relu.source(),
            entry_point: Kernel::Relu.entry(),
        };
        assert_eq!(options_hash_without_math_mode(&msl), None);
        // `Msl` の `options_hash` は数学モードを持たない既定の材料で、`MslWithOptions` の 2 値と違う。
        assert_ne!(options_hash_with_math_mode(&msl), real_safe);
        assert_ne!(options_hash_with_math_mode(&msl), real_fast);
    }

    #[test]
    fn dropping_the_math_mode_lets_a_fast_entry_through_a_safe_request_and_the_real_key_rejects_it()
    {
        let safe = relu_input_with(MslMathMode::Safe);
        let fast = relu_input_with(MslMathMode::Fast);
        let safe_bytes = vec![1u8, 2, 3];
        let fast_bytes = vec![4u8, 5, 6];
        assert_ne!(safe_bytes, fast_bytes);

        // 数学モードを落とした組み立て: キーが等しく、取り違えて通る。
        let dropped_safe = key_with(options_hash_without_math_mode(&safe).unwrap());
        let dropped_fast = key_with(options_hash_without_math_mode(&fast).unwrap());
        assert_eq!(dropped_safe, dropped_fast);
        let entry = CacheEntry::new(dropped_fast, fast_bytes.clone());
        assert_eq!(verify_entry(&entry, &dropped_safe), Ok(()));
        let mut store = CacheStore::new();
        store.insert(entry);
        match store.load(&dropped_safe) {
            LoadOutcome::Hit(hit) => assert_eq!(hit.bytes(), fast_bytes.as_slice()),
            LoadOutcome::Rejected(_) => panic!("the dropped key must let the entry through"),
            _ => panic!("unexpected outcome"),
        }

        // 実際の組み立て: キーが違い、拒否する。
        let safe_key = key_with(options_hash_with_math_mode(&safe).unwrap());
        let fast_key = key_with(options_hash_with_math_mode(&fast).unwrap());
        assert_ne!(safe_key, fast_key);
        let fast_entry = CacheEntry::new(fast_key, fast_bytes.clone());
        assert_eq!(
            verify_entry(&fast_entry, &safe_key),
            Err(RejectReason::KeyMismatch)
        );
        let mut store = CacheStore::new();
        store.insert(fast_entry);
        assert!(matches!(
            store.load(&safe_key),
            LoadOutcome::Rejected(RejectReason::KeyMismatch)
        ));
        store.insert(CacheEntry::new(safe_key, safe_bytes.clone()));
        match store.load(&safe_key) {
            LoadOutcome::Hit(hit) => assert_eq!(hit.bytes(), safe_bytes.as_slice()),
            _ => panic!("safe entry must hit"),
        }
        match store.load(&fast_key) {
            LoadOutcome::Hit(hit) => assert_eq!(hit.bytes(), fast_bytes.as_slice()),
            _ => panic!("fast entry must hit"),
        }
    }
}

/// metallib の経路の、device とツールチェーンに触らない部品（TASK-503 のポインタ）。Linux でも流れる。
#[cfg(test)]
mod metallib_parts {
    use fandhe_silicon_core::execution::CacheKey;
    use fandhe_silicon_core::hash::sha256_u64;

    /// metallib を作るときの数学モード。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum MetallibMath {
        /// `-fmetal-math-mode=safe` を付ける。
        Safe,
        /// 数学モードのフラグを付けない。
        Default,
    }

    impl MetallibMath {
        /// `options_hash` の材料。
        pub(super) fn material(self) -> &'static [u8] {
            match self {
                Self::Safe => b"fmetal-math-mode=safe",
                Self::Default => b"default",
            }
        }
    }

    /// 最小 OS の版を変えて作り直すときの版。
    pub(super) const MIN_OS_REBUILD: &str = "14.0";

    /// metallib の link の引数。この後に出力先と `.air` を足す。
    pub(super) const METALLIB_LINK_ARGS: [&str; 4] = ["-sdk", "macosx", "metallib", "-o"];

    /// コンパイラの版の問合せの引数。
    pub(super) const METAL_VERSION_ARGS: [&str; 4] = ["-sdk", "macosx", "metal", "--version"];

    /// `.metal` から `.air` を作る引数。この後に `.air` と `.metal` を足す。
    pub(super) fn metal_compile_args(math: MetallibMath, min_os: Option<&str>) -> Vec<String> {
        let mut args: Vec<String> = ["-sdk", "macosx", "metal", "-c"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        if math == MetallibMath::Safe {
            args.push("-fmetal-math-mode=safe".to_owned());
        }
        if let Some(version) = min_os {
            args.push(format!("-mmacosx-version-min={version}"));
        }
        args.push("-o".to_owned());
        args
    }

    /// metallib の経路のキー。`driver_version` は metallib のバイト列の SHA-256 から作る。
    pub(super) fn metallib_key(
        source: &str,
        entry: &str,
        version_stdout: &[u8],
        math: MetallibMath,
        metallib: &[u8],
    ) -> CacheKey {
        CacheKey {
            source_hash: sha256_u64(source.as_bytes()),
            compiler_id: "metallib",
            compiler_version: sha256_u64(version_stdout),
            target: "metal-metallib",
            options_hash: sha256_u64(math.material()),
            bounds_checked: false,
            specialization_hash: sha256_u64(format!("entry={entry}").as_bytes()),
            driver_version: Some(sha256_u64(metallib)),
        }
    }

    /// 失敗の文言から一時ディレクトリのパスを除く。
    pub(super) fn without_dir(text: &str, dir: &str) -> String {
        if dir.is_empty() {
            return text.to_owned();
        }
        text.replace(dir, "<scratch>")
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::metal_cache_check_device_tests::{KeyField, rewritten};
        use crate::metal_options_parity_device_tests::Kernel;

        #[test]
        fn the_metallib_key_follows_the_toolchain_output_and_the_bytes() {
            let (source, entry) = (Kernel::Relu.source(), Kernel::Relu.entry());
            let safe = metallib_key(source, entry, b"v", MetallibMath::Safe, b"abc");
            assert_eq!(safe.source_hash, sha256_u64(source.as_bytes()));
            assert_eq!(safe.compiler_id, "metallib");
            assert_eq!(safe.compiler_version, sha256_u64(b"v"));
            assert_eq!(safe.target, "metal-metallib");
            assert_eq!(safe.options_hash, sha256_u64(b"fmetal-math-mode=safe"));
            assert!(!safe.bounds_checked);
            assert_eq!(
                safe.specialization_hash,
                sha256_u64(format!("entry={entry}").as_bytes())
            );
            assert_eq!(safe.driver_version, Some(sha256_u64(b"abc")));

            let plain = metallib_key(source, entry, b"v", MetallibMath::Default, b"abc");
            assert_eq!(plain.options_hash, sha256_u64(b"default"));
            assert_eq!(
                plain,
                CacheKey {
                    options_hash: plain.options_hash,
                    ..safe
                }
            );
            assert_ne!(plain.options_hash, safe.options_hash);

            let other = metallib_key(source, entry, b"v", MetallibMath::Safe, b"abd");
            assert_eq!(
                other,
                CacheKey {
                    driver_version: other.driver_version,
                    ..safe
                }
            );
            assert_ne!(other.driver_version, safe.driver_version);
            assert_ne!(rewritten(&safe, KeyField::Target).target, "metal-metallib");
        }

        #[test]
        fn the_compile_arguments_follow_the_math_mode_and_the_minimum_os_version() {
            assert_eq!(
                metal_compile_args(MetallibMath::Safe, None),
                [
                    "-sdk",
                    "macosx",
                    "metal",
                    "-c",
                    "-fmetal-math-mode=safe",
                    "-o"
                ]
            );
            let plain = metal_compile_args(MetallibMath::Default, None);
            assert_eq!(plain, ["-sdk", "macosx", "metal", "-c", "-o"]);
            let aged = metal_compile_args(MetallibMath::Safe, Some(MIN_OS_REBUILD));
            let flag = format!("-mmacosx-version-min={MIN_OS_REBUILD}");
            assert_eq!(aged.iter().filter(|a| **a == flag).count(), 1);
            assert_eq!(aged.len(), 7);
            assert_eq!(aged.last().map(String::as_str), Some("-o"));
            assert_eq!(METALLIB_LINK_ARGS, ["-sdk", "macosx", "metallib", "-o"]);
            assert_eq!(METAL_VERSION_ARGS, ["-sdk", "macosx", "metal", "--version"]);
        }

        #[test]
        fn the_scratch_path_is_removed_from_the_message() {
            let dir = "/tmp/x-1";
            assert_eq!(
                without_dir("bad /tmp/x-1/a.metal and /tmp/x-1/b.air", dir),
                "bad <scratch>/a.metal and <scratch>/b.air"
            );
            assert_eq!(without_dir("no path", dir), "no path");
            assert_eq!(without_dir("keep", ""), "keep");
        }
    }
}
