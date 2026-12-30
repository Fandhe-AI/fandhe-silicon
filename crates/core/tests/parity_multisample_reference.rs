//! 書き込み・alpha to coverage・解決の参照 `parity::multisample_reference`（TASK-2232）の結合試験。
//!
//! 期待は、画素ごとに `#`（更新）と `.`（元のまま）の字の並びで置く。左端がサンプル 0。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::MultisampleState;
use fandhe_silicon_core::parity::multisample_reference::{
    ResolvedRange, alpha_to_coverage_counts_hold, reference_alpha_to_coverage_mask,
    reference_multisample_resolve, reference_multisample_write,
};

const COLOR: [u8; 4] = [200, 150, 100, 50];
const COUNTS: [u32; 6] = [1, 2, 4, 8, 16, 32];

fn state(count: u32, mask: u64) -> MultisampleState {
    let mut state = MultisampleState::new();
    state.count = count;
    state.mask = mask;
    state
}

fn a2c_state(count: u32, mask: u64) -> MultisampleState {
    let mut state = state(count, mask);
    state.alpha_to_coverage_enabled = true;
    state
}

fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}

/// サンプルごとに違う、`COLOR` と重ならない色の列。
fn initial(len: usize) -> Vec<[u8; 4]> {
    (0..len).map(|i| [i as u8, 1, 2, 3]).collect()
}

/// 1 回書いた結果を、画素ごとの字の並びにする。元の色でも `COLOR` でもないサンプルがあれば落ちる。
fn updated(count: u32, mask: u64, coverage: &[u64]) -> Vec<String> {
    updated_with(&state(count, mask), coverage)
}

/// `updated` を状態を指定して行う。
fn updated_with(state: &MultisampleState, coverage: &[u64]) -> Vec<String> {
    let per_pixel = state.count as usize;
    let before = initial(coverage.len() * per_pixel);
    let mut after = before.clone();
    reference_multisample_write(state, coverage, COLOR, &mut after).unwrap();
    let marks: Vec<char> = before
        .iter()
        .zip(&after)
        .map(|(old, new)| match new {
            new if *new == COLOR => '#',
            new if new == old => '.',
            new => panic!("{new:?}"),
        })
        .collect();
    marks
        .chunks(per_pixel)
        .map(|pixel| pixel.iter().collect())
        .collect()
}

/// (count, mask, 2 画素の被覆, 期待)
const CASES: [(u32, u64, [u64; 2], [&str; 2]); 6] = [
    (1, 0b1, [0b1, 0b0], ["#", "."]),
    (2, 0b10, [0b11, 0b01], [".#", ".."]),
    (4, 0b0110, [0b0011, 0b1100], [".#..", "..#."]),
    (
        8,
        0b1111_0000,
        [0b0011_1100, 0b1000_0001],
        ["....##..", ".......#"],
    ),
    (
        16,
        0xaaaa,
        [0x00ff, 0xf000],
        [".#.#.#.#........", ".............#.#"],
    ),
    (
        32,
        0xffff_0000,
        [0x8001_8001, 0x0001_ffff],
        [
            "................#..............#",
            "................#...............",
        ],
    ),
];

// REND-134
#[test]
fn updates_the_samples_in_both_mask_and_coverage() {
    for (count, mask, coverage, expected) in CASES {
        assert_eq!(updated(count, mask, &coverage), expected, "count {count}");
    }
}

// REND-134
#[test]
fn bits_at_and_above_count_do_not_change_the_result() {
    for (count, mask, coverage, expected) in CASES {
        let high = u64::MAX << count;
        for (mask_high, coverage_high) in [(high, 0), (0, high), (high, high)] {
            let coverage = coverage.map(|bits| bits | coverage_high);
            assert_eq!(
                updated(count, mask | mask_high, &coverage),
                expected,
                "count {count} mask {mask_high:#x} coverage {coverage_high:#x}"
            );
        }
    }
}

// REND-134
#[test]
fn single_bits_update_only_when_they_name_the_same_sample() {
    for count in COUNTS {
        for m in 0..count {
            for c in 0..count {
                let expected: String = (0..count)
                    .map(|i| if i == m && i == c { '#' } else { '.' })
                    .collect();
                assert_eq!(
                    updated(count, 1 << m, &[1 << c]),
                    [expected],
                    "count {count} mask bit {m} coverage bit {c}"
                );
            }
        }
    }
}

// REND-134
#[test]
fn all_ones_update_every_sample_and_zero_coverage_updates_none() {
    for count in COUNTS {
        let len = count as usize;
        assert_eq!(
            updated(count, u64::MAX, &[u64::MAX, 0]),
            ["#".repeat(len), ".".repeat(len)],
            "count {count}"
        );
    }
}

// REND-134
#[test]
fn zero_mask_updates_none_or_is_rejected_when_count_is_one() {
    for count in &COUNTS[1..] {
        assert_eq!(
            updated(*count, 0, &[u64::MAX]),
            [".".repeat(*count as usize)],
            "count {count}"
        );
    }

    let mut samples = initial(1);
    let result = reference_multisample_write(&state(1, 0), &[1], COLOR, &mut samples);
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
    assert_eq!(samples, initial(1));
}

// REND-135
#[test]
fn alpha_to_coverage_mask_is_empty_at_zero_and_full_at_one() {
    for count in &COUNTS[1..] {
        let mask = |alpha| reference_alpha_to_coverage_mask(*count, alpha).unwrap();
        assert_eq!(mask(0.0), Some(0), "count {count}");
        assert_eq!(mask(-0.0), Some(0), "count {count}");
        assert_eq!(mask(1.0), Some(u64::MAX >> (64 - count)), "count {count}");
    }
}

// REND-135
#[test]
fn alpha_to_coverage_mask_is_combined_with_mask_and_coverage() {
    for (count, mask, coverage, expected) in CASES {
        if count < 2 {
            continue;
        }
        let none = ".".repeat(count as usize);
        for (alpha, expected) in [(1.0, expected), (0.0, [none.as_str(); 2])] {
            let a2c = reference_alpha_to_coverage_mask(count, alpha)
                .unwrap()
                .unwrap();
            let coverage = coverage.map(|bits| bits & a2c);
            assert_eq!(
                updated_with(&a2c_state(count, mask), &coverage),
                expected,
                "count {count} alpha {alpha}"
            );
        }
    }
}

const MIDDLE_ALPHAS: [f32; 3] = [f32::MIN_POSITIVE, 0.5, 1.0f32.next_down()];

// REND-135
#[test]
fn alpha_to_coverage_mask_is_not_fixed_between_the_ends() {
    for count in &COUNTS[1..] {
        for alpha in MIDDLE_ALPHAS {
            assert_eq!(
                reference_alpha_to_coverage_mask(*count, alpha).unwrap(),
                None,
                "count {count} alpha {alpha}"
            );
        }
    }
}

/// 2 画素に `mask` を被覆として書き、更新されたサンプルの数を返す。
fn written_count(count: u32, mask: u64) -> usize {
    updated_with(&a2c_state(count, u64::MAX), &[mask; 2])
        .iter()
        .map(|pixel| pixel.matches('#').count())
        .sum()
}

/// アルファ 0 と 1 の参照の mask。
fn end_masks(count: u32) -> (u64, u64) {
    let mask = |alpha| {
        reference_alpha_to_coverage_mask(count, alpha)
            .unwrap()
            .unwrap()
    };
    (mask(0.0), mask(1.0))
}

/// （アルファ, 更新数）の列を、(アルファ, 被覆に使う mask) の列から作る。
fn written_counts(count: u32, masks: [(f32, u64); 4]) -> Vec<(f32, usize)> {
    masks
        .map(|(alpha, mask)| (alpha, written_count(count, mask)))
        .to_vec()
}

// REND-135
#[test]
fn written_counts_hold_for_ends_and_partial_values_between() {
    for count in COUNTS.into_iter().skip(1) {
        let (zero, one) = end_masks(count);
        let few = 0b1;
        let many = one & !0b1;
        for (low, high) in [(few, many), (many, few)] {
            let updated =
                written_counts(count, [(0.0, zero), (0.25, low), (0.75, high), (1.0, one)]);
            assert_eq!(
                alpha_to_coverage_counts_hold(count, 2, &updated),
                Ok(true),
                "count {count} {updated:?}"
            );
        }
    }
}

// REND-135
#[test]
fn written_counts_do_not_hold_when_a_property_is_broken() {
    for count in COUNTS.into_iter().skip(1) {
        let (zero, one) = end_masks(count);
        let cases = [
            [(0.0, 0b1), (0.25, 0b1), (0.75, 0b1), (1.0, one)],
            [(0.0, zero), (0.25, 0b1), (0.75, 0b1), (1.0, one & !0b1)],
            [(0.0, zero), (0.25, zero), (0.75, one), (1.0, one)],
        ];
        for masks in cases {
            let updated = written_counts(count, masks);
            assert_eq!(
                alpha_to_coverage_counts_hold(count, 2, &updated),
                Ok(false),
                "count {count} {updated:?}"
            );
        }
    }
}

/// `base` で埋めた画素ごとに、`coverage` のサンプルへ `color` を書いて解決する。
fn resolved(count: u32, base: [u8; 4], color: [u8; 4], coverage: &[u64]) -> Vec<ResolvedRange> {
    let mut samples = vec![base; coverage.len() * count as usize];
    reference_multisample_write(&state(count, u64::MAX), coverage, color, &mut samples).unwrap();
    reference_multisample_resolve(count, &samples).unwrap()
}

#[test]
fn resolving_uniform_samples_returns_their_color() {
    for count in COUNTS {
        let expected = ResolvedRange {
            floor: COLOR,
            ceil: COLOR,
        };
        assert_eq!(
            resolved(count, [0; 4], COLOR, &[u64::MAX]),
            [expected],
            "count {count}"
        );
    }
}

#[test]
fn resolving_half_written_samples_brackets_the_middle() {
    let base = [0, 20, 2, 200];
    let color = [255, 10, 1, 200];
    let expected = ResolvedRange {
        floor: [127, 15, 1, 200],
        ceil: [128, 15, 2, 200],
    };
    for count in COUNTS.into_iter().skip(1) {
        // 下位の半分と、1 つおき
        for half in [(1u64 << (count / 2)) - 1, 0x5555_5555] {
            let result = resolved(count, base, color, &[half]);
            assert_eq!(result, [expected], "count {count} coverage {half:#x}");
            for i in 0..4 {
                let sum = u32::from(base[i]) + u32::from(color[i]);
                assert!(2 * u32::from(result[0].floor[i]) <= sum, "channel {i}");
                assert!(2 * u32::from(result[0].ceil[i]) >= sum, "channel {i}");
            }
        }
    }
}

#[test]
fn resolving_one_written_sample_returns_each_pixel_in_order() {
    // (count, 切り捨て, 切り上げ)
    let cases = [
        (2, 127, 128),
        (4, 63, 64),
        (8, 31, 32),
        (16, 15, 16),
        (32, 7, 8),
    ];
    for (count, floor, ceil) in cases {
        let one = ResolvedRange {
            floor: [floor; 4],
            ceil: [ceil; 4],
        };
        let none = ResolvedRange {
            floor: [0; 4],
            ceil: [0; 4],
        };
        assert_eq!(
            resolved(count, [0; 4], [255; 4], &[0b1, 0b0]),
            [one, none],
            "count {count}"
        );
    }
}

#[test]
fn alpha_to_coverage_mask_rejects_invalid_input() {
    for count in [0, 1, 3, 64] {
        assert_invalid(reference_alpha_to_coverage_mask(count, 0.5));
    }
    for alpha in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -0.1,
        1.0f32.next_up(),
    ] {
        assert_invalid(reference_alpha_to_coverage_mask(4, alpha));
    }
}

#[test]
fn counts_hold_rejects_invalid_input() {
    let valid: &[(f32, usize)] = &[(0.0, 0), (0.5, 4), (1.0, 8)];
    for (count, pixels) in [(1, 2), (3, 2), (4, 0), (4, 1), (4, usize::MAX)] {
        assert_invalid(alpha_to_coverage_counts_hold(count, pixels, valid));
    }
    let cases: [&[(f32, usize)]; 6] = [
        &[(0.5, 4), (1.0, 8)],
        &[(0.0, 0), (0.5, 4)],
        &[(0.0, 0), (1.0, 8)],
        &[(0.0, 0), (0.5, 4), (1.0, 8), (-0.1, 0)],
        &[(0.0, 0), (0.5, 4), (1.0, 8), (1.0f32.next_up(), 8)],
        &[(0.0, 0), (0.5, 4), (1.0, 8), (f32::NAN, 0)],
    ];
    for updated in cases {
        assert_invalid(alpha_to_coverage_counts_hold(4, 2, updated));
    }
}

#[test]
fn resolve_rejects_invalid_input() {
    for count in [0, 3, 64] {
        assert_invalid(reference_multisample_resolve(count, &[]));
    }
    assert_invalid(reference_multisample_resolve(4, &initial(6)));
}

#[test]
fn write_rejects_invalid_input_without_writing() {
    // (状態, samples の長さ)。被覆は 2 画素
    let cases = [
        (a2c_state(1, u64::MAX), 2),
        (state(4, u64::MAX), 7),
        (state(4, u64::MAX), 9),
    ];
    for (state, len) in cases {
        let mut samples = initial(len);
        assert_invalid(reference_multisample_write(
            &state,
            &[u64::MAX; 2],
            COLOR,
            &mut samples,
        ));
        assert_eq!(samples, initial(len), "{state:?} {len}");
    }
}
