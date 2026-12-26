//! パイプラインのキャッシュの封筒の並びと、照らしの順と断る理由を、別の crate から固定する公開テスト（TASK-506）。
//!
//! 期待するバイト列は、位置と長さをこの試験の側に書いて組み立て、封筒を付ける関数の結果と比べる。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason::{self, *};
use fandhe_silicon_core::pipeline_cache::{__backend_open, __backend_seal};

const DEVICE: [u8; 32] = *b"0123456789abcdefghijklmnopqrstuv";
const DATA: &[u8] = b"pipeline cache bytes";
const HEADER: usize = 88;

/// 欄ごとの値から封筒を組み立てる。値の正しさは見ない。
fn build(version: u32, number: u32, device: &[u8; 32], len: u64, sha: &[u8; 32]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"FSPCACHE");
    bytes.extend_from_slice(&version.to_le_bytes());
    bytes.extend_from_slice(&number.to_le_bytes());
    bytes.extend_from_slice(device);
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(sha);
    assert_eq!(bytes.len(), HEADER);
    bytes.extend_from_slice(DATA);
    bytes
}

fn sealed(backend: BackendKind) -> Vec<u8> {
    __backend_seal(backend, &DEVICE, DATA).expect("sealed")
}

fn rejected(backend: BackendKind, bytes: &[u8]) -> PipelineCacheRejectReason {
    match __backend_open(backend, &DEVICE, bytes) {
        Err(ContractError::PipelineCacheRejected { reason }) => reason,
        other => panic!("expected a rejection: {other:?}"),
    }
}

/// Metal の封筒の `at` の 1 バイトを変える。
fn flipped(at: usize) -> Vec<u8> {
    let mut bytes = sealed(BackendKind::Metal);
    bytes[at] ^= 0x80;
    bytes
}

#[test]
fn the_layout_matches_the_written_offsets() {
    let len = DATA.len() as u64;
    for (backend, number) in [(BackendKind::Metal, 1), (BackendKind::Vulkan, 2)] {
        let expected = build(1, number, &DEVICE, len, &sha256_bytes(DATA));
        assert_eq!(sealed(backend), expected, "{backend:?}");
        assert_eq!(
            __backend_open(backend, &DEVICE, &expected),
            Ok(DATA),
            "{backend:?}"
        );
    }
    let bytes = sealed(BackendKind::Metal);
    assert_eq!(bytes[8..16], [1, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(bytes[48..56], [20, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn backends_without_a_number_and_empty_data_are_not_sealed() {
    for backend in [BackendKind::Cuda, BackendKind::Dx12Compute, BackendKind::Gl] {
        assert_eq!(__backend_seal(backend, &DEVICE, DATA), None, "{backend:?}");
        for number in 0..=5 {
            let bytes = build(1, number, &DEVICE, 20, &sha256_bytes(DATA));
            assert_eq!(rejected(backend, &bytes), OtherBackend, "{backend:?}");
        }
    }
    assert_eq!(__backend_seal(BackendKind::Metal, &DEVICE, &[]), None);
}

#[test]
fn a_change_in_one_field_gives_the_reason_of_that_field() {
    let fields = [
        (0..8, NotAnEnvelope),
        (8..12, UnknownVersion),
        (12..16, OtherBackend),
        (16..48, OtherDevice),
        (48..56, LengthMismatch),
        (56..HEADER + DATA.len(), HashMismatch),
    ];
    for (range, reason) in fields {
        for at in range {
            assert_eq!(
                rejected(BackendKind::Metal, &flipped(at)),
                reason,
                "at {at}"
            );
        }
    }
    let vulkan = sealed(BackendKind::Vulkan);
    assert_eq!(rejected(BackendKind::Metal, &vulkan), OtherBackend);
    let metal = sealed(BackendKind::Metal);
    assert_eq!(rejected(BackendKind::Vulkan, &metal), OtherBackend);
}

#[test]
fn every_cut_is_rejected_without_a_panic() {
    let bytes = sealed(BackendKind::Metal);
    for end in 0..bytes.len() {
        let expected = if end < 8 {
            NotAnEnvelope
        } else {
            LengthMismatch
        };
        assert_eq!(
            rejected(BackendKind::Metal, &bytes[..end]),
            expected,
            "cut at {end}"
        );
    }
    let mut longer = bytes;
    longer.push(0);
    assert_eq!(rejected(BackendKind::Metal, &longer), LengthMismatch);
}

#[test]
fn the_first_failing_check_decides_the_reason() {
    let sha = sha256_bytes(DATA);
    let other = [0u8; 32];
    let len = DATA.len() as u64;
    let metal = |bytes: &[u8]| rejected(BackendKind::Metal, bytes);

    // 版が違えば、後ろの欄は見ない。
    assert_eq!(metal(&build(2, 2, &other, 0, &other)), UnknownVersion);
    assert_eq!(metal(&build(0, 1, &DEVICE, len, &sha)), UnknownVersion);
    // 種類が違えば、識別も長さも見ない。頭部が切れていても種類の違いを返す。
    let number = build(1, 2, &other, 0, &other);
    assert_eq!(metal(&number), OtherBackend);
    assert_eq!(metal(&number[..16]), OtherBackend);
    assert_eq!(metal(&number[..HEADER - 1]), OtherBackend);
    // 版が違えば、種類の欄が切れていても版の違いを返す。
    assert_eq!(
        metal(&build(2, 1, &DEVICE, len, &sha)[..12]),
        UnknownVersion
    );
    // 頭部が切れていれば、識別は見ない。
    assert_eq!(
        metal(&build(1, 1, &other, len, &sha)[..HEADER - 1]),
        LengthMismatch
    );
    // 識別が違えば、長さと SHA-256 は見ない。
    assert_eq!(metal(&build(1, 1, &other, 0, &other)), OtherDevice);
    // 長さが違えば、SHA-256 は見ない。
    assert_eq!(
        metal(&build(1, 1, &DEVICE, len + 1, &other)),
        LengthMismatch
    );
    assert_eq!(metal(&build(1, 1, &DEVICE, len, &other)), HashMismatch);
}

#[test]
fn zero_and_huge_lengths_are_rejected() {
    for len in [0, 19, 21, u64::from(u32::MAX) + 21, u64::MAX] {
        let bytes = build(1, 1, &DEVICE, len, &sha256_bytes(DATA));
        assert_eq!(rejected(BackendKind::Metal, &bytes), LengthMismatch);
    }
    // データが無い頭部だけの列は、長さの欄が 0 で SHA-256 が合っていても断る。
    let empty = build(1, 1, &DEVICE, 0, &sha256_bytes(&[]));
    assert_eq!(
        rejected(BackendKind::Metal, &empty[..HEADER]),
        LengthMismatch
    );
}
