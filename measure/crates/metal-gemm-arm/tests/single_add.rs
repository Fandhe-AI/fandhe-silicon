//! 要素数 1 の加算の腕の、device の要らない部分の試験（TASK-2950 のポインタ）。値は合成のものだけ。

use fandhe_silicon_core::hash::sha256_bytes;
use std::time::Duration;

use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::single_add::LaunchTime;
use measure_metal_gemm_arm::single_add::{
    BINDING_OFFSETS, BUFFER_BYTES, MAX_LAUNCHES, check_binding_offsets, check_dispatch_dims,
    check_final_value, check_launch_counts, check_operands, gpu_ns_from_seconds, is_warmup_launch,
    launch_time,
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

/// 合成の入力が `verify_elementwise_source` に拒否されることだけを確かめる。
///
/// 照合先のハッシュの取り違え（別のカーネルの値を指していないか）はこの試験では検出しない。
/// 固定のソースの受理は、`tests/single_element_add_gpu_times.rs` の `#[ignore]` 付きの
/// `pinned_source_is_accepted_without_a_device` が確かめる。
#[test]
fn synthetic_inputs_are_rejected_by_the_elementwise_digest() {
    assert_eq!(
        verify_elementwise_source(b"synthetic"),
        Err(SourceError::DigestMismatch)
    );
    // 合成の入力の sha256 は固定の値と異なり、拒否される。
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
    // `u32::MAX` 超えは `usize` で表せる環境だけで試す。
    if let Some(over) = usize::try_from(u32::MAX)
        .ok()
        .and_then(|m| m.checked_add(1))
    {
        assert_eq!(
            check_dispatch_dims([over, 1, 1], one, usize::MAX),
            Err(ArmError::LengthMismatch)
        );
    }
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
    // 差が 2^-10 秒なら × 1e9 は厳密に 976562.5 で、0 から遠い側の 976563。
    assert_eq!(gpu_ns_from_seconds(1.0, 1.0 + 1.0 / 1024.0), Ok(976_563));
    // 差が 3 × 2^-10 秒なら 2929687.5 で、2929688。
    assert_eq!(gpu_ns_from_seconds(1.0, 1.0 + 3.0 / 1024.0), Ok(2_929_688));
}

#[test]
fn binding_offsets_must_be_below_lengths() {
    let lens = [BUFFER_BYTES; 3];
    assert_eq!(check_binding_offsets(BINDING_OFFSETS, lens), Ok(()));
    assert_eq!(
        check_binding_offsets([0, BUFFER_BYTES, 0], lens),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_binding_offsets([0, 0, BUFFER_BYTES + 1], lens),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_binding_offsets([BUFFER_BYTES - 1, 0, 0], lens),
        Ok(())
    );
}

#[test]
fn final_value_must_equal_the_launch_total() {
    assert_eq!(check_final_value(Some(1020.0), 1020), Ok(()));
    assert_eq!(
        check_final_value(Some(1019.0), 1020),
        Err(ArmError::OutputMismatch)
    );
    assert_eq!(check_final_value(None, 1), Err(ArmError::OutputMismatch));
    assert_eq!(
        check_final_value(Some(f32::NAN), 1),
        Err(ArmError::OutputMismatch)
    );
    assert_eq!(
        check_final_value(Some(MAX_LAUNCHES as f32), MAX_LAUNCHES),
        Ok(())
    );
    assert_eq!(
        check_final_value(Some(MAX_LAUNCHES as f32), MAX_LAUNCHES + 1),
        Err(ArmError::Overflow)
    );
}

#[test]
fn launches_split_into_warmup_then_measured() {
    // warmup 0 なら最初から計測。
    assert!(!is_warmup_launch(0, 0));
    assert!(is_warmup_launch(0, 1));
    assert!(is_warmup_launch(19, 20));
    assert!(!is_warmup_launch(20, 20));
    let warm = (0..1020).filter(|i| is_warmup_launch(*i, 20)).count();
    assert_eq!(warm, 20);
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

#[test]
fn launch_time_keeps_cpu_and_gpu_values_apart() {
    // CPU は 1500 ns、GPU は 2000 ns。入れ替わる・片方が 0 になる実装は落ちる。
    let time = launch_time(Duration::from_nanos(1500), 1.0, 1.0 + 2.0e-6).expect("ok");
    assert_eq!(time.cpu_ns, 1500);
    assert_eq!(time.gpu_ns, 2000);
    assert_eq!(
        launch_time(Duration::from_nanos(7), 1.0, 3.0),
        Ok(LaunchTime {
            cpu_ns: 7,
            gpu_ns: 2_000_000_000
        })
    );
}

#[test]
fn launch_time_rejects_overflow_and_bad_gpu_times() {
    assert_eq!(
        launch_time(Duration::MAX, 1.0, 2.0),
        Err(ArmError::Overflow)
    );
    assert_eq!(
        launch_time(Duration::from_nanos(1), 2.0, 1.0),
        Err(ArmError::InvalidGpuTime)
    );
    assert_eq!(
        launch_time(Duration::from_nanos(1), 0.0, 1.0),
        Err(ArmError::InvalidGpuTime)
    );
    assert_eq!(
        launch_time(Duration::from_nanos(1), f64::NAN, 1.0),
        Err(ArmError::InvalidGpuTime)
    );
}
