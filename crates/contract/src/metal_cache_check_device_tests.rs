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
