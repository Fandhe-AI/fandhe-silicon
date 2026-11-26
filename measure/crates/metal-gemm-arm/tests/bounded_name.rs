//! device の名前を上限つきで文字列にする `display_bounded` の境界の試験（TASK-2950・Issue #8400 のポインタ）。
//! device に触れず、どの OS でも流れる。

use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::single_add::{MAX_DEVICE_NAME_BYTES, display_bounded};

/// 4 バイトずつ書く表示。1 回の書き込みでなく、合計で上限を超える場合を試す。
struct Parts(usize);

impl std::fmt::Display for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (0..self.0).try_for_each(|_| f.write_str("abcd"))
    }
}

#[test]
fn a_name_of_exactly_the_limit_is_accepted_and_one_more_byte_is_refused() {
    assert_eq!(MAX_DEVICE_NAME_BYTES, 256);
    let exact = "n".repeat(256);
    assert_eq!(
        display_bounded(&exact, MAX_DEVICE_NAME_BYTES),
        Ok(exact.clone())
    );
    let over = "n".repeat(257);
    assert_eq!(
        display_bounded(&over, MAX_DEVICE_NAME_BYTES),
        Err(ArmError::AllocationFailed)
    );
    assert_eq!(
        display_bounded(&"", MAX_DEVICE_NAME_BYTES),
        Ok(String::new())
    );
}

/// 書き込みの失敗を捨てて `Ok(())` を返す表示（上限を超えた後の書き込みを黙って飛ばす）。
struct Swallowing(usize);

impl std::fmt::Display for Swallowing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for _ in 0..self.0 {
            let _ = f.write_str("abcd");
        }
        Ok(())
    }
}

#[test]
fn a_display_that_swallows_the_write_error_is_still_refused_over_the_limit() {
    assert_eq!(
        display_bounded(&Swallowing(64), 256).map(|s| s.len()),
        Ok(256)
    );
    assert_eq!(
        display_bounded(&Swallowing(65), 256),
        Err(ArmError::AllocationFailed)
    );
}

#[test]
fn a_name_written_in_pieces_is_refused_when_the_total_exceeds_the_limit() {
    assert_eq!(display_bounded(&Parts(64), 256).map(|s| s.len()), Ok(256));
    assert_eq!(
        display_bounded(&Parts(65), 256),
        Err(ArmError::AllocationFailed)
    );
}
