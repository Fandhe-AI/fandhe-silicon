//! マルチサンプルの書き込み・alpha to coverage の mask・解決の CPU の参照（TASK-2232）。試験から呼ばれる。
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
/// - alpha to coverage の mask は計算しない。有効のときは、呼び出し側が
///   [`reference_alpha_to_coverage_mask`] などの mask を `coverage` に AND して渡す。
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

/// `count` を状態の値の規則で照らし、`usize` にして返す。
fn checked_count(count: u32, alpha_to_coverage: bool) -> Result<usize, ContractError> {
    let mut state = MultisampleState::new();
    state.count = count;
    state.alpha_to_coverage_enabled = alpha_to_coverage;
    check_multisample_state(&state)?;
    Ok(count as usize)
}

/// アルファが 0 から 1 の値であることを照らす。NaN も断る。
fn check_alpha(alpha: f32) -> Result<(), ContractError> {
    if !(0.0..=1.0).contains(&alpha) {
        return Err(ContractError::InvalidArgument(format!(
            "multisample alpha must be in 0.0..=1.0: {alpha:?}"
        )));
    }
    Ok(())
}

/// alpha to coverage の mask を返す。
///
/// `alpha` が 0 なら `Some(0)`、1 なら下位 `count` ビットが 1 の値、ほかは `None`。
///
/// ```
/// use fandhe_silicon_core::parity::multisample_reference::reference_alpha_to_coverage_mask;
///
/// assert_eq!(reference_alpha_to_coverage_mask(4, 1.0).unwrap(), Some(0b1111));
/// assert_eq!(reference_alpha_to_coverage_mask(4, 0.5).unwrap(), None);
/// ```
///
/// # Errors
///
/// 次のときは [`ContractError::InvalidArgument`]。
///
/// - `count` が 1、または [`check_multisample_state`] を通らない
/// - `alpha` が 0 から 1 の外、または NaN
pub fn reference_alpha_to_coverage_mask(
    count: u32,
    alpha: f32,
) -> Result<Option<u64>, ContractError> {
    checked_count(count, true)?;
    check_alpha(alpha)?;
    Ok(if alpha == 0.0 {
        Some(0)
    } else if alpha == 1.0 {
        Some((1u64 << count) - 1)
    } else {
        None
    })
}

/// alpha to coverage の更新サンプル数の列が、両端と中間の性質を満たすかを返す。
///
/// - 前提: `mask` が全ビット 1 で、`pixels` 個の画素の全サンプルが図形に覆われた描画の数。
///   `updated` は（アルファ, 全画素で足した更新サンプル数）の列で、順は問わない。
/// - 戻り値: アルファ 0 の数が 0、アルファ 1 の数が `pixels * count`、中間の数がどれも
///   `pixels * count` 以下で、中間の少なくとも 1 つが 0 でも `pixels * count` でもないとき `true`。
///
/// ```
/// use fandhe_silicon_core::parity::multisample_reference::alpha_to_coverage_counts_hold;
///
/// let updated = [(0.0, 0), (0.5, 4), (1.0, 8)];
/// assert!(alpha_to_coverage_counts_hold(4, 2, &updated).unwrap());
/// ```
///
/// # Errors
///
/// 次のときは [`ContractError::InvalidArgument`]。
///
/// - `count` が 1、または [`check_multisample_state`] を通らない
/// - `pixels` が 2 未満、または `pixels * count` が `usize` を超える
/// - アルファが 0 から 1 の外、または NaN
/// - `updated` にアルファ 0・1・中間のどれかが無い
pub fn alpha_to_coverage_counts_hold(
    count: u32,
    pixels: usize,
    updated: &[(f32, usize)],
) -> Result<bool, ContractError> {
    let samples = checked_count(count, true)?;
    let total = match pixels.checked_mul(samples) {
        Some(total) if pixels >= 2 => total,
        _ => {
            return Err(ContractError::InvalidArgument(format!(
                "multisample pixels must be at least 2 and pixels * count must fit in usize: pixels {pixels}, count {count}"
            )));
        }
    };
    let (mut zero, mut one, mut middle) = (false, false, false);
    for &(alpha, _) in updated {
        check_alpha(alpha)?;
        zero |= alpha == 0.0;
        one |= alpha == 1.0;
        middle |= alpha > 0.0 && alpha < 1.0;
    }
    if !(zero && one && middle) {
        return Err(ContractError::InvalidArgument(format!(
            "multisample updated must contain alpha 0, 1 and a value between them: zero {zero}, one {one}, between {middle}"
        )));
    }

    let mut partial = false;
    let within = updated.iter().all(|&(alpha, n)| {
        if alpha == 0.0 {
            n == 0
        } else if alpha == 1.0 {
            n == total
        } else {
            partial |= n > 0 && n < total;
            n <= total
        }
    });
    Ok(within && partial)
}

/// 1 画素の解決の値の範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedRange {
    /// チャンネルごとのサンプルの平均の切り捨て。
    pub floor: [u8; CHANNELS_PER_PIXEL],
    /// チャンネルごとのサンプルの平均の切り上げ。
    pub ceil: [u8; CHANNELS_PER_PIXEL],
}

/// サンプルの列を画素ごとに解決し、チャンネルごとの平均の範囲を返す。
///
/// - 前提: `samples` は画素の順、その中でサンプルの順。
/// - 値はそのまま平均し、色空間の変換はしない。空の `samples` は空の列を返す。
///
/// ```
/// use fandhe_silicon_core::parity::multisample_reference::reference_multisample_resolve;
///
/// let resolved = reference_multisample_resolve(2, &[[0; 4], [255; 4]]).unwrap();
/// assert_eq!((resolved[0].floor, resolved[0].ceil), ([127; 4], [128; 4]));
/// ```
///
/// # Errors
///
/// 次のときは [`ContractError::InvalidArgument`]。
///
/// - `count` が [`check_multisample_state`] を通らない
/// - `samples` の長さが `count` の倍数でない
pub fn reference_multisample_resolve(
    count: u32,
    samples: &[[u8; CHANNELS_PER_PIXEL]],
) -> Result<Vec<ResolvedRange>, ContractError> {
    let per_pixel = checked_count(count, false)?;
    if !samples.len().is_multiple_of(per_pixel) {
        return Err(ContractError::InvalidArgument(format!(
            "multisample samples length must be a multiple of count: count {count}, got {}",
            samples.len()
        )));
    }

    let resolved = samples.chunks_exact(per_pixel).map(|pixel| {
        let mut sums = [0u32; CHANNELS_PER_PIXEL];
        for sample in pixel {
            for (sum, &value) in sums.iter_mut().zip(sample) {
                *sum += u32::from(value);
            }
        }
        // 平均は 255 以下なので `u8` に収まる
        ResolvedRange {
            floor: sums.map(|sum| (sum / count) as u8),
            ceil: sums.map(|sum| sum.div_ceil(count) as u8),
        }
    });
    Ok(resolved.collect())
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

    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{result:?}"
        );
    }

    /// (count, 下位 `count` ビットが 1 の値)
    const FULL_MASKS: [(u32, u64); 5] = [
        (2, 0b11),
        (4, 0xf),
        (8, 0xff),
        (16, 0xffff),
        (32, 0xffff_ffff),
    ];

    #[test]
    fn alpha_to_coverage_mask_is_fixed_at_both_ends_only() {
        for (count, full) in FULL_MASKS {
            let mask = |alpha| reference_alpha_to_coverage_mask(count, alpha).unwrap();
            assert_eq!(mask(0.0), Some(0), "count {count}");
            assert_eq!(mask(-0.0), Some(0), "count {count}");
            assert_eq!(mask(1.0), Some(full), "count {count}");
            for alpha in [f32::MIN_POSITIVE, 0.5, 1.0f32.next_down()] {
                assert_eq!(mask(alpha), None, "count {count} alpha {alpha}");
            }
        }
    }

    #[test]
    fn alpha_to_coverage_mask_rejects_invalid_input() {
        for count in [0, 1, 3, 64] {
            assert_invalid(reference_alpha_to_coverage_mask(count, 0.5));
        }
        for alpha in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
            assert_invalid(reference_alpha_to_coverage_mask(4, alpha));
        }
    }

    #[test]
    fn alpha_to_coverage_mask_combines_with_mask_and_coverage_on_write() {
        for (alpha, expected) in [
            (0.0, distinct(4)),
            (1.0, vec![[0; 4], COLOR, [2; 4], [3; 4]]),
        ] {
            let mask = reference_alpha_to_coverage_mask(4, alpha).unwrap().unwrap();
            let mut samples = distinct(4);
            write(&state(4, 0b0110, true), &[0b0011 & mask], &mut samples);
            assert_eq!(samples, expected, "alpha {alpha}");
        }
    }

    #[test]
    fn counts_hold_for_ends_and_a_partial_value_between() {
        let cases: [&[(f32, usize)]; 4] = [
            &[(0.0, 0), (0.25, 3), (0.75, 5), (1.0, 8)],
            &[(0.0, 0), (0.25, 0), (0.5, 1), (0.75, 8), (1.0, 8)],
            &[(1.0, 8), (0.5, 4), (0.0, 0)],
            &[(0.0, 0), (0.25, 7), (0.75, 1), (1.0, 8)],
        ];
        for updated in cases {
            assert_eq!(
                alpha_to_coverage_counts_hold(4, 2, updated),
                Ok(true),
                "{updated:?}"
            );
        }
    }

    #[test]
    fn counts_do_not_hold_when_a_property_is_broken() {
        let cases: [&[(f32, usize)]; 4] = [
            &[(0.0, 1), (0.5, 4), (1.0, 8)],
            &[(0.0, 0), (0.5, 4), (1.0, 7)],
            &[(0.0, 0), (0.25, 4), (0.5, 9), (1.0, 8)],
            &[(0.0, 0), (0.25, 0), (0.75, 8), (1.0, 8)],
        ];
        for updated in cases {
            assert_eq!(
                alpha_to_coverage_counts_hold(4, 2, updated),
                Ok(false),
                "{updated:?}"
            );
        }
    }

    #[test]
    fn counts_reject_invalid_input() {
        let valid: &[(f32, usize)] = &[(0.0, 0), (0.5, 4), (1.0, 8)];
        for (count, pixels) in [(4, 0), (4, 1), (1, 2), (3, 2), (4, usize::MAX)] {
            assert_invalid(alpha_to_coverage_counts_hold(count, pixels, valid));
        }
        let cases: [&[(f32, usize)]; 7] = [
            &[],
            &[(0.5, 4), (1.0, 8)],
            &[(0.0, 0), (0.5, 4)],
            &[(0.0, 0), (1.0, 8)],
            &[(0.0, 0), (0.5, 4), (1.0, 8), (-0.1, 0)],
            &[(0.0, 0), (0.5, 4), (1.0, 8), (1.1, 8)],
            // 性質に合わない数より後ろの NaN も入力の誤り
            &[(0.0, 1), (0.5, 4), (1.0, 8), (f32::NAN, 0)],
        ];
        for updated in cases {
            assert_invalid(alpha_to_coverage_counts_hold(4, 2, updated));
        }
    }

    #[test]
    fn resolving_a_uniform_pixel_returns_its_color() {
        for count in [1u8, 2, 4, 8, 16, 32] {
            for value in [0, 7, 255] {
                let samples = vec![[value; 4]; usize::from(count)];
                let resolved = reference_multisample_resolve(count.into(), &samples).unwrap();
                let expected = ResolvedRange {
                    floor: [value; 4],
                    ceil: [value; 4],
                };
                assert_eq!(resolved, [expected], "count {count} value {value}");
            }
        }
    }

    #[test]
    fn resolves_each_channel_and_pixel_independently() {
        let samples = [
            [0, 10, 255, 1],
            [255, 20, 255, 2],
            [4, 4, 4, 4],
            [8, 8, 8, 8],
        ];
        let resolved = reference_multisample_resolve(2, &samples).unwrap();
        assert_eq!(
            resolved,
            [
                ResolvedRange {
                    floor: [127, 15, 255, 1],
                    ceil: [128, 15, 255, 2],
                },
                ResolvedRange {
                    floor: [6; 4],
                    ceil: [6; 4],
                },
            ]
        );
    }

    #[test]
    fn resolve_checks_count_and_length() {
        assert_eq!(reference_multisample_resolve(4, &[]), Ok(Vec::new()));
        for count in [0, 3, 64] {
            assert_invalid(reference_multisample_resolve(count, &[]));
        }
        assert_invalid(reference_multisample_resolve(4, &distinct(6)));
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
