//! マルチサンプルの書き込みの結果を計算する CPU の参照（TASK-2232）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! サンプルの位置は持たず、画素ごとの被覆をビットの列として受ける。

use crate::error::ContractError;
use crate::graphics::{MultisampleState, check_multisample_state};
use crate::parity::pixel::CHANNELS_PER_PIXEL;

/// `state.mask` と `coverage` の両方のビットが 1 のサンプルに `color` を書く。
///
/// - 前提: `coverage` は画素ごとに 1 つで、ビット i がサンプル i。`samples` は画素の順、その中でサンプルの順。
/// - `count` 以上のビットは見ない。選ばれないサンプルは元の値のまま。
/// - alpha to coverage の mask は計算しない。有効のときは、呼び出し側が `coverage` に AND して渡す。
///
/// ```
/// use fandhe_silicon_core::graphics::MultisampleState;
/// use fandhe_silicon_core::parity::multisample_reference::reference_multisample_write;
///
/// let mut state = MultisampleState::new();
/// state.count = 4;
/// state.mask = 0b0110;
/// let mut samples = [[0u8; 4]; 4];
/// reference_multisample_write(&state, &[0b0011], [9; 4], &mut samples).unwrap();
/// assert_eq!(samples, [[0; 4], [9; 4], [0; 4], [0; 4]]);
/// ```
///
/// # Errors
///
/// 次のときは [`ContractError::InvalidArgument`] で、`samples` は変わらない。
///
/// - `state` が [`check_multisample_state`] を通らない
/// - `samples` の長さが `coverage.len()` × `state.count` でない
pub fn reference_multisample_write(
    state: &MultisampleState,
    coverage: &[u64],
    color: [u8; CHANNELS_PER_PIXEL],
    samples: &mut [[u8; CHANNELS_PER_PIXEL]],
) -> Result<(), ContractError> {
    check_multisample_state(state)?;
    let count = state.count as usize;
    if coverage.len().checked_mul(count) != Some(samples.len()) {
        return Err(ContractError::InvalidArgument(format!(
            "multisample samples length must be pixels * count: pixels {}, count {count}, got {}",
            coverage.len(),
            samples.len()
        )));
    }

    for (pixel, bits) in samples.chunks_exact_mut(count).zip(coverage) {
        let written = state.mask & bits;
        for (i, sample) in pixel.iter_mut().enumerate() {
            if (written >> i) & 1 == 1 {
                *sample = color;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOR: [u8; 4] = [200, 201, 202, 203];

    fn state(count: u32, mask: u64, a2c: bool) -> MultisampleState {
        let mut s = MultisampleState::new();
        s.count = count;
        s.mask = mask;
        s.alpha_to_coverage_enabled = a2c;
        s
    }

    /// サンプルごとに違う色の列。
    fn distinct(len: u8) -> Vec<[u8; 4]> {
        (0..len).map(|i| [i, i, i, i]).collect()
    }

    fn write(s: &MultisampleState, coverage: &[u64], samples: &mut [[u8; 4]]) {
        reference_multisample_write(s, coverage, COLOR, samples).unwrap();
    }

    #[test]
    fn writes_samples_selected_by_both_mask_and_coverage() {
        let mut samples = distinct(8);
        write(&state(4, 0b0110, false), &[0b0011, 0b1100], &mut samples);
        let mut expected = distinct(8);
        expected[1] = COLOR;
        expected[6] = COLOR;
        assert_eq!(samples, expected);
    }

    #[test]
    fn bits_at_and_above_count_are_ignored() {
        let cases = [
            (2u32, !0b11u64),
            (4, !0xf),
            (8, !0xff),
            (16, !0xffff),
            (32, !0xffff_ffff),
        ];
        for (count, high) in cases {
            let len = 2 * count as u8;
            for (mask, bits) in [(high, u64::MAX), (u64::MAX, high)] {
                let mut samples = distinct(len);
                write(&state(count, mask, false), &[bits, bits], &mut samples);
                assert_eq!(samples, distinct(len), "count {count}");
            }
            // 1 画素目の上位のビットは、隣の画素に及ばない
            let mut samples = distinct(len);
            write(&state(count, u64::MAX, false), &[high, 0], &mut samples);
            assert_eq!(samples, distinct(len), "count {count}");
        }
    }

    #[test]
    fn zero_mask_updates_nothing() {
        for count in [2u32, 4, 8, 16, 32] {
            let mut samples = distinct(count as u8);
            write(&state(count, 0, false), &[u64::MAX], &mut samples);
            assert_eq!(samples, distinct(count as u8), "count {count}");
        }
    }

    #[test]
    fn count_one_writes_covered_pixels() {
        let mut samples = distinct(3);
        write(&state(1, u64::MAX, false), &[1, 0, 1], &mut samples);
        assert_eq!(samples, [COLOR, [1; 4], COLOR]);
    }

    #[test]
    fn later_write_changes_only_its_samples() {
        let s = state(4, u64::MAX, false);
        let mut samples = distinct(4);
        write(&s, &[0b0011], &mut samples);
        reference_multisample_write(&s, &[0b0110], [7; 4], &mut samples).unwrap();
        assert_eq!(samples, [COLOR, [7; 4], [7; 4], [3; 4]]);
    }

    #[test]
    fn alpha_to_coverage_state_is_accepted_without_extra_mask() {
        let mut samples = distinct(4);
        write(&state(4, 0b0101, true), &[0b0111], &mut samples);
        assert_eq!(samples, [COLOR, [1; 4], COLOR, [3; 4]]);
    }

    #[test]
    fn invalid_input_is_rejected_without_writing() {
        // (状態, 画素の数, samples の長さ)
        let cases = [
            (state(0, u64::MAX, false), 1usize, 0u8),
            (state(3, u64::MAX, false), 1, 3),
            (state(64, u64::MAX, false), 1, 64),
            (state(1, u64::MAX, true), 1, 1),
            (state(1, 0b10, false), 1, 1),
            (state(4, u64::MAX, false), 2, 7),
            (state(4, u64::MAX, false), 2, 9),
        ];
        for (s, pixels, len) in cases {
            let mut samples = distinct(len);
            let coverage = vec![u64::MAX; pixels];
            let result = reference_multisample_write(&s, &coverage, COLOR, &mut samples);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{s:?} {len}: {result:?}"
            );
            assert_eq!(samples, distinct(len), "{s:?} {len}");
        }
    }
}
