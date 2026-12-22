//! passthrough の腕の device の前の検査・MSL の読み込み・function constant の組・結果の型の試験（TASK-1012 のポインタ）。
//!
//! device には触れない。環境変数は書き換えず、読み込みは `from_lookup` に closure で渡し、
//! 検証レイヤーの環境変数は子プロセスで切り替える。sha256 と MSL はすべて試験の中で作る合成の値。

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use baseline_wgpu_gemm_arm::device::ArmError;
use baseline_wgpu_gemm_arm::passthrough::{
    ConstantValue, ConstantsError, FunctionConstants, ItemDelivery, KERNEL_ENTRY_ENV,
    KERNEL_SHA256_ENV, KERNEL_SOURCE_ENV, MAX_SOURCE_BYTES, PASSTHROUGH_CONSTANT_COUNT,
    PassthroughArm, PassthroughItem, PassthroughMsl, PassthroughSourceError, PipelineFailure,
    PipelineOutcome, PipelineReport, check_passthrough_request,
};
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_gate::{DEBUG_LAYER_ENV, GateInputs, SHADER_VALIDATION_ENV};
use fandhe_silicon_core::parity::gemm_inputs::{GemmGateRow, GemmInputDtype, generate_f32};

const CHILD_MARK: &str = "CHECK_PASSTHROUGH_REQUEST_CHILD";
const ENTRY: &str = "synthetic_entry";
const BODY: &[u8] = b"// synthetic body 7f3a\n";

fn f32_inputs() -> GateInputs {
    GateInputs::F32(generate_f32(GemmGateRow::Odd37x41x53).expect("inputs"))
}

fn binary16_inputs() -> GateInputs {
    let GateInputs::F32(i) = f32_inputs() else {
        unreachable!()
    };
    GateInputs::Binary16(i.to_binary16().expect("binary16"))
}

fn is_err(
    expected: PassthroughArm,
    arm: PassthroughArm,
    dtype: GemmInputDtype,
    inputs: &GateInputs,
) -> Option<ArmError> {
    check_passthrough_request(expected, arm, dtype, inputs).err()
}

fn spawn_child(test: &str, validation: bool) -> bool {
    let mut cmd = Command::new(std::env::current_exe().expect("exe"));
    cmd.args(["--exact", test])
        .env(CHILD_MARK, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if validation {
        cmd.env(DEBUG_LAYER_ENV, "1")
            .env(SHADER_VALIDATION_ENV, "1");
    } else {
        cmd.env_remove(DEBUG_LAYER_ENV)
            .env_remove(SHADER_VALIDATION_ENV);
    }
    cmd.status().expect("spawn").success()
}

#[test]
fn arm_mismatch_is_refused_first() {
    for (expected, arm) in [
        (PassthroughArm::G4, PassthroughArm::G8),
        (PassthroughArm::G8, PassthroughArm::G4),
    ] {
        // dtype も食い違っていても腕が先に拒まれる。
        let err = is_err(expected, arm, GemmInputDtype::F32, &binary16_inputs());
        assert!(matches!(err, Some(ArmError::WrongArm)));
    }
}

#[test]
fn dtype_and_input_kind_must_agree() {
    for arm in [PassthroughArm::G4, PassthroughArm::G8] {
        let a = is_err(arm, arm, GemmInputDtype::F32, &binary16_inputs());
        let b = is_err(arm, arm, GemmInputDtype::F16Acc, &f32_inputs());
        assert!(matches!(a, Some(ArmError::InputMismatch)));
        assert!(matches!(b, Some(ArmError::InputMismatch)));
    }
}

#[test]
fn validation_layer_is_required() {
    if std::env::var_os(CHILD_MARK).is_some() {
        for arm in [PassthroughArm::G4, PassthroughArm::G8] {
            for (dtype, inputs) in [
                (GemmInputDtype::F32, f32_inputs()),
                (GemmInputDtype::F16Acc, binary16_inputs()),
            ] {
                let err = is_err(arm, arm, dtype, &inputs);
                assert!(matches!(err, Some(ArmError::ValidationLayerRequired)));
            }
        }
        return;
    }
    assert!(spawn_child("validation_layer_is_required", false));
}

#[test]
fn valid_request_with_the_validation_layer_passes() {
    if std::env::var_os(CHILD_MARK).is_some() {
        for arm in [PassthroughArm::G4, PassthroughArm::G8] {
            for (dtype, inputs) in [
                (GemmInputDtype::F32, f32_inputs()),
                (GemmInputDtype::F16Acc, binary16_inputs()),
            ] {
                assert!(check_passthrough_request(arm, arm, dtype, &inputs).is_ok());
            }
        }
        // 食い違いの順は検証レイヤーが有効でも保たれる。
        let err = is_err(
            PassthroughArm::G4,
            PassthroughArm::G8,
            GemmInputDtype::F32,
            &binary16_inputs(),
        );
        assert!(matches!(err, Some(ArmError::WrongArm)));
        let err = is_err(
            PassthroughArm::G4,
            PassthroughArm::G4,
            GemmInputDtype::F32,
            &binary16_inputs(),
        );
        assert!(matches!(err, Some(ArmError::InputMismatch)));
        return;
    }
    assert!(spawn_child(
        "valid_request_with_the_validation_layer_passes",
        true
    ));
}

/// 試験ごとの一時ディレクトリ。Drop で消す。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "gemm-arm-passthrough-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("scratch dir");
        Self(dir)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("write scratch file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 3 つの値を引く closure。`None` の値は無いものとして扱う。
fn lookup_of(
    path: Option<&Path>,
    digest: Option<&str>,
    entry: Option<&str>,
) -> impl Fn(&str) -> Option<OsString> {
    let path = path.map(|p| p.as_os_str().to_owned());
    let digest = digest.map(OsString::from);
    let entry = entry.map(OsString::from);
    move |name| match name {
        KERNEL_SOURCE_ENV => path.clone(),
        KERNEL_SHA256_ENV => digest.clone(),
        KERNEL_ENTRY_ENV => entry.clone(),
        _ => None,
    }
}

fn load_with(
    bytes: &[u8],
    digest: &str,
    entry: &str,
) -> Result<PassthroughMsl, PassthroughSourceError> {
    let scratch = Scratch::new();
    let path = scratch.write("kernel.metal", bytes);
    PassthroughMsl::from_lookup(lookup_of(Some(&path), Some(digest), Some(entry)))
}

fn load(bytes: &[u8]) -> Result<PassthroughMsl, PassthroughSourceError> {
    load_with(bytes, &hex(&sha256_bytes(bytes)), ENTRY)
}

#[test]
fn matching_source_digest_and_entry_are_accepted() {
    let msl = load(BODY).expect("accepted");
    assert_eq!(msl.text().as_bytes(), BODY);
    assert_eq!(msl.entry(), ENTRY);
    assert_eq!(msl.sha256(), sha256_bytes(BODY));
}

#[test]
fn each_missing_value_is_refused() {
    let scratch = Scratch::new();
    let path = scratch.write("kernel.metal", BODY);
    let digest = hex(&sha256_bytes(BODY));
    let cases = [
        lookup_of(None, Some(&digest), Some(ENTRY)),
        lookup_of(Some(&path), None, Some(ENTRY)),
        lookup_of(Some(&path), Some(&digest), None),
        lookup_of(None, None, None),
    ];
    for lookup in cases {
        assert_eq!(
            PassthroughMsl::from_lookup(lookup).err(),
            Some(PassthroughSourceError::Missing)
        );
    }
}

#[test]
fn malformed_digests_are_refused() {
    let good = hex(&sha256_bytes(BODY));
    let cases = [
        good[..63].to_owned(),
        format!("{good}0"),
        good.to_uppercase(),
        format!("g{}", &good[1..]),
    ];
    for digest in cases {
        assert_eq!(
            load_with(BODY, &digest, ENTRY).err(),
            Some(PassthroughSourceError::InvalidDigest)
        );
    }
}

#[test]
fn malformed_entry_names_are_refused() {
    let digest = hex(&sha256_bytes(BODY));
    let too_long = "a".repeat(65);
    for entry in ["", "1abc", "a-b", "a b", "a.b", too_long.as_str()] {
        assert_eq!(
            load_with(BODY, &digest, entry).err(),
            Some(PassthroughSourceError::InvalidEntry),
            "{entry}"
        );
    }
    let longest = "_".to_owned() + &"Z9".repeat(31) + "z";
    assert_eq!(longest.len(), 64);
    assert!(load_with(BODY, &digest, &longest).is_ok());
}

#[test]
fn unreadable_paths_are_refused() {
    let scratch = Scratch::new();
    let digest = hex(&sha256_bytes(BODY));
    let missing = scratch.0.join("absent.metal");
    let dir = scratch.0.join("a_dir");
    fs::create_dir_all(&dir).expect("dir");
    for path in [missing, dir] {
        let lookup = lookup_of(Some(&path), Some(&digest), Some(ENTRY));
        assert_eq!(
            PassthroughMsl::from_lookup(lookup).err(),
            Some(PassthroughSourceError::Unreadable)
        );
    }
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_refused() {
    let scratch = Scratch::new();
    let target = scratch.write("kernel.metal", BODY);
    let link = scratch.0.join("link.metal");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let digest = hex(&sha256_bytes(BODY));
    let lookup = lookup_of(Some(&link), Some(&digest), Some(ENTRY));
    assert_eq!(
        PassthroughMsl::from_lookup(lookup).err(),
        Some(PassthroughSourceError::Unreadable)
    );
}

#[test]
fn size_limit_is_enforced() {
    let at_limit = vec![b'a'; MAX_SOURCE_BYTES];
    assert!(load(&at_limit).is_ok());
    let over = vec![b'a'; MAX_SOURCE_BYTES + 1];
    assert_eq!(load(&over).err(), Some(PassthroughSourceError::TooLarge));
}

#[test]
fn digest_mismatch_is_refused() {
    let other = hex(&sha256_bytes(b"another body"));
    assert_eq!(
        load_with(BODY, &other, ENTRY).err(),
        Some(PassthroughSourceError::DigestMismatch)
    );
}

#[test]
fn invalid_utf8_is_refused() {
    assert_eq!(
        load(&[0xff, 0xfe, 0xfd]).err(),
        Some(PassthroughSourceError::NotUtf8)
    );
}

#[test]
fn debug_output_hides_the_text_and_entry() {
    let msl = load(BODY).expect("accepted");
    let shown = format!("{msl:?}");
    assert!(!shown.contains("synthetic"), "{shown}");
}

fn constants(count: u32) -> Vec<(u32, ConstantValue)> {
    (0..count)
        .map(|i| {
            let v = if i % 2 == 0 {
                ConstantValue::UInt(i * 10)
            } else {
                ConstantValue::Bool(i % 3 == 0)
            };
            (i, v)
        })
        .collect()
}

#[test]
fn constants_need_exactly_the_full_range() {
    assert_eq!(PASSTHROUGH_CONSTANT_COUNT, 18);
    assert!(FunctionConstants::new(&constants(18)).is_ok());
    for n in [0, 17, 19] {
        assert_eq!(
            FunctionConstants::new(&constants(n)).err(),
            Some(ConstantsError::Count)
        );
    }
    let mut dup = constants(18);
    dup[5].0 = 4;
    assert_eq!(
        FunctionConstants::new(&dup).err(),
        Some(ConstantsError::Index)
    );
    let mut out_of_range = constants(18);
    out_of_range[17].0 = 18;
    assert_eq!(
        FunctionConstants::new(&out_of_range).err(),
        Some(ConstantsError::Index)
    );
}

#[test]
fn override_pairs_name_by_decimal_index() {
    let set = FunctionConstants::new(&constants(18)).expect("set");
    assert_eq!(set.entries().len(), 18);
    let pairs = set.override_pairs();
    assert_eq!(pairs.len(), 18);
    assert_eq!(pairs[0], ("0".to_owned(), 0.0));
    assert_eq!(pairs[1], ("1".to_owned(), 0.0));
    assert_eq!(pairs[2], ("2".to_owned(), 20.0));
    assert_eq!(pairs[3], ("3".to_owned(), 1.0));
    assert_eq!(pairs[16], ("16".to_owned(), 160.0));
}

#[test]
fn report_starts_with_nothing_passed_and_tracks_items() {
    let report = PipelineReport::new(PassthroughArm::G4, PipelineOutcome::Created);
    assert_eq!(report.passed_items(), vec![]);
    assert_eq!(report.not_passed_items(), PassthroughItem::ALL.to_vec());
    let report = report
        .with_item(PassthroughItem::MathMode, ItemDelivery::Passed)
        .with_item(PassthroughItem::FunctionConstants, ItemDelivery::Passed);
    assert_eq!(report.item(PassthroughItem::MathMode), ItemDelivery::Passed);
    assert_eq!(
        report.passed_items(),
        vec![
            PassthroughItem::FunctionConstants,
            PassthroughItem::MathMode
        ]
    );
    assert_eq!(report.arm(), PassthroughArm::G4);
    assert_eq!(report.outcome(), PipelineOutcome::Created);
}

#[test]
fn report_display_is_fixed_and_carries_no_source() {
    let report = PipelineReport::new(PassthroughArm::G4, PipelineOutcome::Created)
        .with_item(PassthroughItem::FunctionConstants, ItemDelivery::Passed);
    assert_eq!(
        report.to_string(),
        concat!(
            "arm=g4 pipeline=created passed=function-constants ",
            "not-passed=threadgroup-memory,math-mode,function-precision"
        )
    );
    for (why, name) in [
        (PipelineFailure::ShaderModule, "shader-module"),
        (PipelineFailure::Pipeline, "pipeline"),
        (PipelineFailure::HalUnavailable, "hal-unavailable"),
    ] {
        let shown =
            PipelineReport::new(PassthroughArm::G8, PipelineOutcome::NotCreated(why)).to_string();
        assert!(shown.starts_with("arm=g8 pipeline=not-created("), "{shown}");
        assert!(shown.contains(name), "{shown}");
        assert!(shown.contains("passed=none"), "{shown}");
        assert!(!shown.contains(ENTRY), "{shown}");
    }
}

#[test]
fn error_texts_are_fixed_english() {
    let mut texts = vec![
        ArmError::PassthroughSource(PassthroughSourceError::Missing).to_string(),
        ConstantsError::Count.to_string(),
        ConstantsError::Index.to_string(),
    ];
    for e in [
        PassthroughSourceError::Missing,
        PassthroughSourceError::InvalidDigest,
        PassthroughSourceError::InvalidEntry,
        PassthroughSourceError::Unreadable,
        PassthroughSourceError::TooLarge,
        PassthroughSourceError::DigestMismatch,
        PassthroughSourceError::NotUtf8,
    ] {
        texts.push(e.to_string());
    }
    for text in texts {
        assert!(!text.is_empty() && text.is_ascii(), "{text}");
        assert!(!text.chars().any(|c| c.is_ascii_digit()), "{text}");
    }
}

#[test]
fn source_error_converts_into_arm_error() {
    let e: ArmError = PassthroughSourceError::TooLarge.into();
    assert!(matches!(
        e,
        ArmError::PassthroughSource(PassthroughSourceError::TooLarge)
    ));
}
