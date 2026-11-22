//! function constant と数学モード `Safe`・関数の精度 `Precise` を付けた特殊化の MSL の作成と投入の device の要る試験と、その純粋な部品（TASK-486 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。このファイルの MSL の入口 1 つを `MslSpecializedWithOptions` で作る。
//! 作成は宣言を照らさない口（`create_pipeline`）と宣言を照らす口（`create_pipeline_checked`）の両方で行い、
//! 宣言を照らす口から作って `dispatch_checked` で 1 回投入すると、渡した定数の値が出力の 2 語に出ることを確かめる。
//! 定数の並び・出力の期待・宣言・バイト列の変換・出力の行の組み立ては、どの OS でも流れる純粋な部分である。
//! device の部分は macOS で `native-blocking-wait` を有効にしたビルドの `device` module にあり、`#[ignore]` 付きである。
//! 1 回の投入の完了は 60 秒まで、各試験の本体は 600 秒まで待つ。エラーは固定の英語の文言で、値・パスを含めない。

use std::fmt;

use fandhe_silicon_core::execution::{DType, FunctionConstant, FunctionConstantValue, OperandSpec};

/// 入口名。
const ENTRY: &str = "write_constants";

/// function constant を 2 つ宣言し、スレッド 0 が出力の 2 語に書く MSL。
const MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        constant uint k_value [[function_constant(0)]];\n\
        constant bool k_flag [[function_constant(1)]];\n\
        kernel void write_constants(device uint* out [[buffer(0)]],\n\
        uint gid [[thread_position_in_grid]]) {\n\
        if (gid != 0) { return; }\n\
        out[0] = k_value;\n\
        out[1] = k_flag ? 1u : 0u;\n\
        }\n";

/// 出力のバッファの slot。
const OUTPUT_SLOT: u32 = 0;
/// 出力の語数。
const OUTPUT_WORDS: usize = 2;
/// 宣言の alignment（u32 の幅）。
const ALIGNMENT: u32 = 4;
/// 宣言の shape。
const SHAPE: [u64; 1] = [2];
/// 宣言の stride。
const STRIDE: [i64; 1] = [1];
/// 作成の試験の定数の組。
const CREATE_CASE: (u32, bool) = (7, true);
/// 投入の試験の定数の組。
const DISPATCH_CASES: [(u32, bool); 2] = [(7, true), (9, false)];
/// 投入の前に出力のバッファへ書く値。どの期待の語とも違う。
const SENTINEL: [u32; 2] = [u32::MAX, u32::MAX];

/// 部品の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartError {
    /// バイト列の長さが 4 の倍数でない。
    InvalidBytes,
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBytes => f.write_str("byte length is not a multiple of four"),
        }
    }
}

/// 1 回の起動の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Launch {
    groups: [u32; 3],
    threads: [u32; 3],
}

/// 入口 1 つを 1 スレッドで流す起動の形。
fn launch() -> Launch {
    Launch {
        groups: [1, 1, 1],
        threads: [1, 1, 1],
    }
}

/// function constant の並び。番号 0 が `U32`、番号 1 が `Bool`。
fn constants(value: u32, flag: bool) -> [FunctionConstant; 2] {
    [
        FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(value),
        },
        FunctionConstant {
            index: 1,
            value: FunctionConstantValue::Bool(flag),
        },
    ]
}

/// 定数の組から期待する出力の 2 語。
fn expected_words(value: u32, flag: bool) -> [u32; 2] {
    [value, u32::from(flag)]
}

/// `BindingLayout` の slot の並び。
fn layout_slots() -> Vec<u32> {
    vec![OUTPUT_SLOT]
}

/// 宣言。出力のバッファの 1 件だけ。
fn declared() -> [OperandSpec<'static>; 1] {
    [OperandSpec {
        slot: OUTPUT_SLOT,
        dtype: DType::U32,
        shape: &SHAPE,
        stride: &STRIDE,
        alignment: ALIGNMENT,
    }]
}

/// u32 の並びを native endian のバイト列にする。
fn u32_ne_bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

/// native endian のバイト列を u32 の並びに戻す。
fn u32_from_ne_bytes(bytes: &[u8]) -> Result<Vec<u32>, PartError> {
    let (words, rest) = bytes.as_chunks::<4>();
    if !rest.is_empty() {
        return Err(PartError::InvalidBytes);
    }
    Ok(words.iter().map(|w| u32::from_ne_bytes(*w)).collect())
}

/// 定数の組と出力の語の出力の行。
fn words_line(value: u32, flag: bool, words: &[u32]) -> String {
    let joined: Vec<String> = words.iter().map(u32::to_string).collect();
    format!(
        "constants value={value} flag={flag} words={}",
        joined.join(",")
    )
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::execution::{
        BindingLayout, DType, FunctionConstantValue, validate_declared_operands,
    };

    use super::{
        ALIGNMENT, CREATE_CASE, DISPATCH_CASES, ENTRY, MSL, OUTPUT_WORDS, PartError, SENTINEL,
        constants, declared, expected_words, launch, layout_slots, u32_from_ne_bytes, u32_ne_bytes,
        words_line,
    };

    #[test]
    fn msl_declares_one_kernel_and_two_function_constants() {
        let kernel = format!("kernel void {ENTRY}(");
        assert_eq!(MSL.matches(kernel.as_str()).count(), 1);
        assert_eq!(MSL.matches("[[function_constant(0)]]").count(), 1);
        assert_eq!(MSL.matches("[[function_constant(1)]]").count(), 1);
    }

    #[test]
    fn constants_are_ordered_by_index() {
        for (value, flag) in [CREATE_CASE, DISPATCH_CASES[1]] {
            let c = constants(value, flag);
            assert_eq!(c.len(), 2);
            assert_eq!(c[0].index, 0);
            assert_eq!(c[1].index, 1);
            assert!(matches!(c[0].value, FunctionConstantValue::U32(v) if v == value));
            assert!(matches!(c[1].value, FunctionConstantValue::Bool(b) if b == flag));
        }
    }

    #[test]
    fn expected_words_follow_the_constants() {
        assert_eq!(expected_words(7, true), [7, 1]);
        assert_eq!(expected_words(9, false), [9, 0]);
    }

    #[test]
    fn declaration_passes_the_declared_operand_check() {
        let specs = declared();
        let layout = BindingLayout::new(layout_slots());
        assert!(validate_declared_operands(&specs, &layout).is_ok());
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].slot, 0);
        assert_eq!(specs[0].dtype, DType::U32);
        assert_eq!(specs[0].shape, &[2]);
        assert_eq!(specs[0].stride, &[1]);
        assert_eq!(specs[0].alignment, ALIGNMENT);
        assert_eq!(specs[0].alignment, 4);
        let elements: u64 = specs[0].shape.iter().product();
        assert_eq!(elements, OUTPUT_WORDS as u64);
    }

    #[test]
    fn sentinel_differs_from_every_expected_output() {
        for (value, flag) in DISPATCH_CASES {
            assert_ne!(SENTINEL, expected_words(value, flag));
        }
        let (value, flag) = CREATE_CASE;
        assert_ne!(SENTINEL, expected_words(value, flag));
    }

    #[test]
    fn bytes_round_trip_and_reject_a_partial_word() {
        let words = [1u32, u32::MAX, 0, 12345];
        assert_eq!(u32_from_ne_bytes(&u32_ne_bytes(&words)), Ok(words.to_vec()));
        assert_eq!(u32_from_ne_bytes(&[]), Ok(Vec::new()));
        assert_eq!(u32_from_ne_bytes(&[0; 7]), Err(PartError::InvalidBytes));
    }

    #[test]
    fn output_line_and_error_message_have_fixed_forms() {
        assert_eq!(
            words_line(7, true, &[7, 1]),
            "constants value=7 flag=true words=7,1"
        );
        assert_eq!(
            words_line(9, false, &[9, 0]),
            "constants value=9 flag=false words=9,0"
        );
        assert_eq!(
            PartError::InvalidBytes.to_string(),
            "byte length is not a multiple of four"
        );
    }

    #[test]
    fn launch_is_a_single_thread() {
        let l = launch();
        assert_eq!(l.groups, [1, 1, 1]);
        assert_eq!(l.threads, [1, 1, 1]);
    }
}

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::{CompletionState, ContractError};
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, FunctionConstant, MslFloatFunctions, MslMathMode, PipelineInput,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::test_frame::{
        Declaration, Label, MachineCombination, RunResult, RunSetting, Subject, Verdict,
        judge_and_export,
    };

    use super::{
        CREATE_CASE, DISPATCH_CASES, ENTRY, MSL, OUTPUT_WORDS, PartError, SENTINEL, constants,
        declared, expected_words, launch, layout_slots, u32_from_ne_bytes, u32_ne_bytes,
        words_line,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 各試験の上限。
    const LIMIT: Duration = Duration::from_secs(600);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(60);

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

    impl std::fmt::Display for RunError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "run failed: step={} kind={}", self.step, self.kind)
        }
    }

    fn err(step: &'static str, kind: &'static str) -> RunError {
        RunError { step, kind }
    }

    fn part(step: &'static str, e: PartError) -> RunError {
        let kind = match e {
            PartError::InvalidBytes => "invalid-bytes",
        };
        err(step, kind)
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
                "msl" => "artifact-rejected-msl",
                "compute-pipeline" => "artifact-rejected-pipeline",
                _ => "artifact-rejected",
            },
            ContractError::ValidationFailed(_) => "validation-failed",
            ContractError::Timeout => "timeout",
            ContractError::Unsupported { .. } => "unsupported",
            ContractError::CapabilityInsufficient { .. } => "capability-insufficient",
            ContractError::DeviceIdentityMismatch { .. } => "device-identity-mismatch",
            ContractError::UnsupportedExtensionDefault { .. } => "unsupported-extension-default",
            ContractError::BackendFailure { .. } => "backend-failure",
            ContractError::CapacityExceeded { .. } => "capacity-exceeded",
            _ => "other",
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

    /// 特殊化の入力。数学モードは `Safe`、関数の精度は `Precise`。
    fn input(function_constants: &[FunctionConstant]) -> PipelineInput<'_> {
        PipelineInput::MslSpecializedWithOptions {
            source: MSL,
            entry_point: ENTRY,
            function_constants,
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        }
    }

    /// 宣言を照らさない口と照らす口の両方で作り、それぞれの結果の種類を返す。
    fn create_through_both(
        device: &dyn Device,
        value: u32,
        flag: bool,
    ) -> Result<[Result<(), &'static str>; 2], RunError> {
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let layout = BindingLayout::new(layout_slots());
        let function_constants = constants(value, flag);
        let plain = compute
            .create_pipeline(input(&function_constants), &layout)
            .map(|_| ())
            .map_err(|e| error_kind(&e));
        let checked = compute
            .create_pipeline_checked(input(&function_constants), &layout, &declared())
            .map(|_| ())
            .map_err(|e| error_kind(&e));
        Ok([plain, checked])
    }

    /// 出力のバッファを確保して番兵を書き、宣言を照らす作成と投入を 1 回流して出力の 2 語を返す。
    /// 確保したバッファは成否に関わらず解放する。
    fn run_once(device: &dyn Device, value: u32, flag: bool) -> Result<Vec<u32>, RunError> {
        let bytes =
            u64::try_from(OUTPUT_WORDS * 4).map_err(|_| err("allocate", "size-overflow"))?;
        let buf = device
            .memory()
            .allocate(
                bytes,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .map_err(|e| err("allocate", error_kind(&e)))?;
        let result = dispatch_and_read(device, &buf, bytes, value, flag);
        device.memory().free(buf);
        result
    }

    fn dispatch_and_read(
        device: &dyn Device,
        buf: &BufferHandle,
        bytes: u64,
        value: u32,
        flag: bool,
    ) -> Result<Vec<u32>, RunError> {
        device
            .memory()
            .upload(buf, 0, &u32_ne_bytes(&SENTINEL))
            .map_err(|e| err("upload", error_kind(&e)))?;
        let compute = device
            .compute()
            .ok_or_else(|| err("compute", "no-compute"))?;
        let function_constants = constants(value, flag);
        let pipeline = compute
            .create_pipeline_checked(
                input(&function_constants),
                &BindingLayout::new(layout_slots()),
                &declared(),
            )
            .map_err(|e| err("pipeline", error_kind(&e)))?;

        let launch = launch();
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_checked(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, buf, 0)],
                &[],
                &declared(),
                launch.groups,
                launch.threads,
                &[],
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
        let read = device
            .memory()
            .download_blocking(buf, 0, bytes)
            .map_err(|e| err("download", error_kind(&e)))?;
        u32_from_ne_bytes(&read).map_err(|e| part("convert", e))
    }

    fn subject(test_id: &str) -> Subject {
        Subject::from_parts(test_id, &["ART-4"], &[]).expect("subject")
    }

    /// 試験の枠で判定して書き出し、OK でなければ失敗にする。
    fn judge(subject: &Subject, body: impl FnOnce() -> Verdict) {
        let declaration =
            Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).expect("declaration");
        let setting = RunSetting::from_env();
        let outcome = judge_and_export(subject, &declaration, &setting, |_| {
            RunResult::Verdict(body())
        })
        .expect("export failed");
        assert_eq!(outcome.label(), &Label::Ok);
    }

    /// 定数と `Safe`・`Precise` を付けた特殊化の入力が、宣言を照らさない口と照らす口の両方で作れる。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn specialized_safe_precise_is_created_through_both_entries() {
        // 項目 ID のポインタ: ART-4
        within(|| {
            judge(
                &subject("options_specialized_created_through_both_entries"),
                || {
                    let device = match open_device() {
                        Ok(d) => d,
                        Err(e) => {
                            println!("{e}");
                            return Verdict::Mismatch;
                        }
                    };
                    let (value, flag) = CREATE_CASE;
                    let results = match create_through_both(&*device, value, flag) {
                        Ok(r) => r,
                        Err(e) => {
                            println!("{e}");
                            return Verdict::Mismatch;
                        }
                    };
                    let mut all_ok = true;
                    for (entry, result) in ["create_pipeline", "create_pipeline_checked"]
                        .iter()
                        .zip(results)
                    {
                        match result {
                            Ok(()) => println!("{entry} result=ok"),
                            Err(kind) => {
                                all_ok = false;
                                println!("{entry} result={kind}");
                            }
                        }
                    }
                    if all_ok {
                        Verdict::Match
                    } else {
                        Verdict::Mismatch
                    }
                },
            );
        });
    }

    /// 2 つの定数の組で、宣言を照らす作成と投入を 1 回ずつ流し、出力の 2 語が定数の値になる。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn specialized_constants_reach_the_output_after_one_dispatch() {
        // 項目 ID のポインタ: ART-4
        within(|| {
            let mut got: Vec<Vec<u32>> = Vec::new();
            judge(
                &subject("options_specialized_constants_reach_output"),
                || {
                    let device = match open_device() {
                        Ok(d) => d,
                        Err(e) => {
                            println!("{e}");
                            return Verdict::Mismatch;
                        }
                    };
                    let mut verdict = Verdict::Match;
                    for (value, flag) in DISPATCH_CASES {
                        match run_once(&*device, value, flag) {
                            Ok(words) => {
                                println!("{}", words_line(value, flag, &words));
                                if words != expected_words(value, flag) {
                                    verdict = Verdict::Mismatch;
                                }
                                got.push(words);
                            }
                            Err(e) => {
                                println!("{e}");
                                verdict = Verdict::Mismatch;
                                got.push(Vec::new());
                            }
                        }
                    }
                    verdict
                },
            );
            let expected: Vec<Vec<u32>> = DISPATCH_CASES
                .iter()
                .map(|&(value, flag)| expected_words(value, flag).to_vec())
                .collect();
            assert_eq!(got, expected);
        });
    }
}
