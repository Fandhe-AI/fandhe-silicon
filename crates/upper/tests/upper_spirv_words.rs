//! `util` が再公開する SPIR-V の語の列の操作を、上の層の道で呼んで確かめる（TASK-2401 のポインタ）。
//!
//! 操作とマクロは `fandhe_silicon_upper::util` の道だけで呼ぶ。core の名前は、失敗の型と、
//! 返る型が core の型そのものであることを照らす所にだけ書く。device は要らない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_upper::util::{SpirvModule, spirv_words_const, spirv_words_from_bytes};

const MAGIC: u32 = 0x0723_0203;

/// ホストの語順の 2 語（magic number と、語の順の入れ替えが見える値）。
const HOST: [u8; 8] = two_words(MAGIC, 0x0102_0304);
/// 同じ 2 語を逆の語順で書いた入力。
const SWAPPED: [u8; 8] = two_words(MAGIC.swap_bytes(), 0x0102_0304u32.swap_bytes());

const fn two_words(first: u32, second: u32) -> [u8; 8] {
    let a = first.to_ne_bytes();
    let b = second.to_ne_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
}

fn rejected(reason: &str) -> ContractError {
    ContractError::ArtifactRejected {
        kind: "spir-v",
        reason: reason.to_string(),
    }
}

/// 関数と型の両方が `bytes` を同じ失敗で拒むことを確かめる。
fn assert_rejected(bytes: &[u8], reason: &str) {
    assert_eq!(spirv_words_from_bytes(bytes), Err(rejected(reason)));
    assert_eq!(
        SpirvModule::from_bytes(bytes).map(SpirvModule::into_words),
        Err(rejected(reason))
    );
}

#[test]
fn both_byte_orders_give_the_same_words() {
    let expected = vec![MAGIC, 0x0102_0304];
    for bytes in [HOST, SWAPPED] {
        assert_eq!(spirv_words_from_bytes(&bytes), Ok(expected.clone()));
        let module = SpirvModule::from_bytes(&bytes).unwrap();
        assert_eq!(module.words(), expected.as_slice());
    }
}

#[test]
fn empty_input_is_rejected() {
    assert_rejected(&[], "input is empty (0 bytes)");
}

#[test]
fn wrong_first_word_is_rejected() {
    assert_rejected(
        &0x1234_5678u32.to_ne_bytes(),
        "first word is not the SPIR-V magic number (4 bytes)",
    );
}

#[test]
fn length_not_a_multiple_of_four_is_rejected() {
    assert_rejected(&HOST[..7], "byte length is not a multiple of 4 (7 bytes)");
}

#[test]
fn const_macro_gives_the_runtime_words() {
    const HOST_WORDS: [u32; 2] = spirv_words_const!(&HOST);
    const SWAPPED_WORDS: [u32; 2] = spirv_words_const!(&SWAPPED);
    assert_eq!(HOST_WORDS, [MAGIC, 0x0102_0304]);
    assert_eq!(spirv_words_from_bytes(&HOST), Ok(HOST_WORDS.to_vec()));
    assert_eq!(SWAPPED_WORDS, HOST_WORDS);
    assert_eq!(spirv_words_from_bytes(&SWAPPED), Ok(SWAPPED_WORDS.to_vec()));
}

#[test]
fn module_and_pipeline_input_are_the_core_types() {
    // 型の注釈がコンパイルの時点の確かめ。上の層が別の型を定義すると通らない。
    let module: fandhe_silicon_core::spirv::SpirvModule = SpirvModule::from_bytes(&HOST).unwrap();
    let input: fandhe_silicon_core::execution::PipelineInput<'_> = module.pipeline_input("main");
    match input {
        fandhe_silicon_core::execution::PipelineInput::SpirV { words, entry_point } => {
            assert_eq!(words, module.words());
            assert_eq!(entry_point, "main");
        }
        _ => panic!("expected SpirV"),
    }
}
