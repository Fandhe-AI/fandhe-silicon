//! マルチサンプルの書き込みの参照 `parity::multisample_reference`（TASK-2232）の結合試験。
//!
//! 期待は、画素ごとに `#`（更新）と `.`（元のまま）の字の並びで置く。左端がサンプル 0。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::MultisampleState;
use fandhe_silicon_core::parity::multisample_reference::reference_multisample_write;

const COLOR: [u8; 4] = [200, 150, 100, 50];
const COUNTS: [u32; 6] = [1, 2, 4, 8, 16, 32];

fn state(count: u32, mask: u64) -> MultisampleState {
    let mut state = MultisampleState::new();
    state.count = count;
    state.mask = mask;
    state
}

/// サンプルごとに違う、`COLOR` と重ならない色の列。
fn initial(len: usize) -> Vec<[u8; 4]> {
    (0..len).map(|i| [i as u8, 1, 2, 3]).collect()
}

/// 1 回書いた結果を、画素ごとの字の並びにする。元の色でも `COLOR` でもないサンプルがあれば落ちる。
fn updated(count: u32, mask: u64, coverage: &[u64]) -> Vec<String> {
    let per_pixel = count as usize;
    let before = initial(coverage.len() * per_pixel);
    let mut after = before.clone();
    reference_multisample_write(&state(count, mask), coverage, COLOR, &mut after).unwrap();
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
