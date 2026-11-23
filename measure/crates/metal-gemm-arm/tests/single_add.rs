//! 要素数 1 の加算の腕の、device の要らない部分の試験（TASK-2950 のポインタ）。値は合成のものだけ。

use fandhe_silicon_core::hash::sha256_bytes;
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::single_add::{
    BUFFER_BYTES, MAX_LAUNCHES, check_dispatch_dims, check_launch_counts, check_operands,
    gpu_ns_from_seconds,
};
use measure_metal_gemm_arm::source::{
    ELEMENTWISE_ADD_ENTRY, ELEMENTWISE_SOURCE_PATH, ELEMENTWISE_SOURCE_SHA256, SourceError,
    parse_sha256_hex, verify_elementwise_source,
};

#[test]
fn pinned_values_have_the_expected_shape() {
    let expected =
        parse_sha256_hex("3e2056a2849fca0b4ecde463d18a0109253a9ee9a1dba01c87edd0e863558bad")
            .expect("hex");
    assert_eq!(ELEMENTWISE_SOURCE_SHA256, expected);
    assert_eq!(ELEMENTWISE_ADD_ENTRY, "ew_add_f32");
    assert!(ELEMENTWISE_SOURCE_PATH.ends_with("/elementwise.metal"));
}

#[test]
fn elementwise_source_is_checked_against_its_own_digest() {
    assert_eq!(
        verify_elementwise_source(b"synthetic"),
        Err(SourceError::DigestMismatch)
    );
    // 別の入力の sha256 では通らない（照らす対象が取り違えられていないこと）。
    let bytes = b"kernel void k() {}\n";
    assert_ne!(sha256_bytes(bytes), ELEMENTWISE_SOURCE_SHA256);
    assert_eq!(
        verify_elementwise_source(bytes),
        Err(SourceError::DigestMismatch)
    );
}

#[test]
fn launch_counts_are_checked() {
    assert_eq!(check_launch_counts(20, 1000), Ok(1020));
    assert_eq!(check_launch_counts(0, 1), Ok(1));
    assert_eq!(check_launch_counts(20, 0), Err(ArmError::LengthMismatch));
    assert_eq!(check_launch_counts(0, MAX_LAUNCHES), Ok(MAX_LAUNCHES));
    assert_eq!(
        check_launch_counts(1, MAX_LAUNCHES),
        Err(ArmError::Overflow)
    );
    assert_eq!(check_launch_counts(usize::MAX, 1), Err(ArmError::Overflow));
}

#[test]
fn dispatch_dims_reject_zero_and_oversize() {
    let one = [1, 1, 1];
    assert_eq!(check_dispatch_dims(one, one, 1024), Ok(()));
    assert_eq!(check_dispatch_dims(one, one, 1), Ok(()));
    assert_eq!(
        check_dispatch_dims([0, 1, 1], one, 1024),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_dispatch_dims(one, [1, 0, 1], 1024),
        Err(ArmError::LengthMismatch)
    );
    let over = usize::try_from(u32::MAX).expect("64-bit") + 1;
    assert_eq!(
        check_dispatch_dims([over, 1, 1], one, usize::MAX),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_dispatch_dims(one, [2, 1, 1], 1),
        Err(ArmError::ThreadsExceeded)
    );
}

#[test]
fn operands_pass_only_with_enough_capacity() {
    let ok = [BUFFER_BYTES; 3];
    assert_eq!(check_operands(ok, BUFFER_BYTES), Ok(()));
    assert_eq!(check_operands([16, 16, 16], 1 << 20), Ok(()));
    // 容量が 1 要素分に足りない束縛は拒否する。
    assert_eq!(
        check_operands([BUFFER_BYTES, BUFFER_BYTES, BUFFER_BYTES - 1], 1 << 20),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_operands([0, BUFFER_BYTES, BUFFER_BYTES], 1 << 20),
        Err(ArmError::LengthMismatch)
    );
    // 上限が 1 要素分に満たないときも拒否する。
    assert_eq!(
        check_operands(ok, BUFFER_BYTES - 1),
        Err(ArmError::LengthMismatch)
    );
}

#[test]
fn gpu_seconds_become_rounded_integer_ns() {
    assert_eq!(gpu_ns_from_seconds(1.0, 1.0), Ok(0));
    assert_eq!(gpu_ns_from_seconds(1.0, 3.0), Ok(2_000_000_000));
    assert_eq!(gpu_ns_from_seconds(1.0, 1.000_001), Ok(1000));
    // 差がちょうど 2.5 ns のときは 0 から遠い側の 3。
    assert_eq!(gpu_ns_from_seconds(2.5e-9, 5e-9), Ok(3));
}

#[test]
fn new_errors_display_fixed_english() {
    assert_eq!(
        ArmError::OutputMismatch.to_string(),
        "output differs from the value implied by the launch count"
    );
    assert_eq!(
        ArmError::InvalidGpuTime.to_string(),
        "GPU timestamps are not usable"
    );
}

#[test]
fn unusable_gpu_times_are_rejected() {
    let bad = Err(ArmError::InvalidGpuTime);
    assert_eq!(gpu_ns_from_seconds(0.0, 1.0), bad);
    assert_eq!(gpu_ns_from_seconds(-1.0, 1.0), bad);
    assert_eq!(gpu_ns_from_seconds(2.0, 1.0), bad);
    assert_eq!(gpu_ns_from_seconds(f64::NAN, 1.0), bad);
    assert_eq!(gpu_ns_from_seconds(1.0, f64::NAN), bad);
    assert_eq!(gpu_ns_from_seconds(1.0, f64::INFINITY), bad);
    assert_eq!(gpu_ns_from_seconds(1.0, 1.0e11), bad);
}
