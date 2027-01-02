//! buffer から読み戻したバイト列を照らす関数（TASK-260 のポインタ）。
//!
//! device の要る試験（`tests/metal_buffers.rs`）が呼ぶ。device に触らないので、どの OS でも試験できる。

/// 書いた後の buffer を照らす。先頭が `written` と同じで、残りが全部 `fill` のままなら `Ok`。
///
/// `actual` が `written` より短ければ `Err`。`Err` は最初に違った位置を持つ。
pub fn check_written(actual: &[u8], written: &[u8], fill: u8) -> Result<(), String> {
    let Some((head, tail)) = actual.split_at_checked(written.len()) else {
        return Err(format!(
            "buffer has {} bytes, shorter than the {} written bytes",
            actual.len(),
            written.len()
        ));
    };
    check_unchanged(head, written)?;
    match tail.iter().position(|b| *b != fill) {
        Some(i) => Err(format!(
            "byte {} outside the written range changed",
            written.len() + i
        )),
        None => Ok(()),
    }
}

/// `actual` が `expected` と長さも中身も同じなら `Ok`。`Err` は長さか、最初に違った位置を持つ。
pub fn check_unchanged(actual: &[u8], expected: &[u8]) -> Result<(), String> {
    if actual.len() != expected.len() {
        return Err(format!(
            "length {} differs from {}",
            actual.len(),
            expected.len()
        ));
    }
    match actual.iter().zip(expected).position(|(a, e)| a != e) {
        Some(i) => Err(format!("byte {i} differs")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WRITTEN: [u8; 4] = [1, 2, 3, 4];

    fn actual() -> Vec<u8> {
        vec![1, 2, 3, 4, 0xA5, 0xA5]
    }

    #[test]
    fn written_bytes_and_untouched_rest_pass() {
        assert_eq!(check_written(&actual(), &WRITTEN, 0xA5), Ok(()));
        assert_eq!(check_unchanged(&WRITTEN, &WRITTEN), Ok(()));
    }

    #[test]
    fn any_single_byte_difference_fails() {
        for i in 0..actual().len() {
            let mut changed = actual();
            changed[i] ^= 1;
            assert!(check_written(&changed, &WRITTEN, 0xA5).is_err(), "{i}");
            assert!(check_unchanged(&changed, &actual()).is_err(), "{i}");
        }
    }

    #[test]
    fn other_lengths_fail() {
        assert!(check_written(&WRITTEN[..3], &WRITTEN, 0xA5).is_err());
        assert!(check_unchanged(&WRITTEN[..3], &WRITTEN).is_err());
        assert!(check_unchanged(&actual(), &WRITTEN).is_err());
    }
}
