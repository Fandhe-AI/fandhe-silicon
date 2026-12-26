//! 範囲の表の、位置を指定して置く口と続いた空きの大きさを、外の crate から公開のパスだけで確かめる統合テスト（TASK-1817）。
//!
//! 全数の試験は、表を使わずに 1 バイトずつ空きを持つ表（`Model`）と比べる。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    PoolRange, PoolRangeTable, PoolStrategy, ReleasedRange, ZeroingRange,
};

const CAPACITY: u64 = 6;

/// 1 バイトずつの「空きか」。
type Model = [bool; CAPACITY as usize];

/// 範囲を進めた先の状態。値を持ち続けて、途中で落とさない。
enum Held {
    Live(PoolRange),
    Released(ReleasedRange),
    Zeroing(ZeroingRange),
    Free,
}

fn is_free(model: &Model, offset: u64, size: u64) -> bool {
    (offset..offset + size).all(|i| model.get(i as usize).copied().unwrap_or(false))
}

fn give_back(table: &mut PoolRangeTable, range: PoolRange) {
    let released = table.release(range).expect("release");
    let zeroing = table.reclaim(released).expect("reclaim");
    table.finish_zeroing(zeroing).expect("finish_zeroing");
}

fn long_lived(byte_len: u64) -> PoolRangeTable {
    PoolRangeTable::new(byte_len, PoolStrategy::LongLived).expect("table")
}

/// 1 つ目を 4 つの状態のどれかに進め、2 つ目を生きたまま置いた、全部の表を渡す。渡した数を返す。
fn for_each_layout(mut visit: impl FnMut(&mut PoolRangeTable, &Model)) -> usize {
    let places = || (0..CAPACITY).flat_map(|o| (1..=CAPACITY - o).map(move |s| (o, s)));
    let mut visited = 0;
    for (first, first_len) in places() {
        for state in 0..4 {
            for (second, second_len) in places() {
                let mut model: Model = [true; CAPACITY as usize];
                let mut table = long_lived(CAPACITY);
                let range = table.allocate_at(first, first_len, 1).expect("first");
                let held = match state {
                    0 => Held::Live(range),
                    1 => Held::Released(table.release(range).expect("release")),
                    2 => {
                        let released = table.release(range).expect("release");
                        Held::Zeroing(table.reclaim(released).expect("reclaim"))
                    }
                    _ => {
                        give_back(&mut table, range);
                        Held::Free
                    }
                };
                if !matches!(held, Held::Free) {
                    model[first as usize..(first + first_len) as usize].fill(false);
                }
                if !is_free(&model, second, second_len) {
                    continue;
                }
                let _second = table.allocate_at(second, second_len, 1).expect("second");
                model[second as usize..(second + second_len) as usize].fill(false);
                visit(&mut table, &model);
                visited += 1;
                match held {
                    Held::Live(r) => drop(table.release(r).expect("still live")),
                    Held::Released(r) => drop(table.reclaim(r).expect("still released")),
                    Held::Zeroing(r) => table.finish_zeroing(r).expect("still zeroing"),
                    Held::Free => {}
                }
            }
        }
    }
    visited
}

#[test]
fn every_placement_matches_the_byte_model() {
    let mut accepted = 0;
    let layouts = for_each_layout(|table, model| {
        for alignment in [1, 2, 4] {
            for offset in 0..=CAPACITY + 1 {
                for size in 0..=CAPACITY + 1 {
                    let expected =
                        size > 0 && offset % alignment == 0 && is_free(model, offset, size);
                    match table.allocate_at(offset, size, alignment) {
                        Ok(range) => {
                            assert!(expected, "{model:?} {offset} {size} {alignment}");
                            assert_eq!((range.offset(), range.size()), (offset, size));
                            accepted += 1;
                            give_back(table, range);
                        }
                        Err(ContractError::InvalidArgument(_)) => {
                            assert!(!expected, "{model:?} {offset} {size} {alignment}");
                        }
                        Err(other) => panic!("unexpected error: {other:?}"),
                    }
                }
            }
        }
    });
    // 1 つ目が残る 3 つの状態は、重ならない 2 つの範囲の並べ方が 70 × 2 ずつ。空きに戻した状態は 21 × 21。
    assert_eq!(layouts, 3 * 140 + 21 * 21);
    assert!(accepted > 0);
}

#[test]
fn the_largest_free_size_is_exactly_what_can_be_taken() {
    for_each_layout(|table, model| {
        for alignment in [1, 2, 4, 8] {
            let expected = (0..CAPACITY)
                .step_by(alignment as usize)
                .flat_map(|o| (1..=CAPACITY - o).map(move |s| (o, s)))
                .filter(|&(o, s)| is_free(model, o, s))
                .map(|(_, s)| s)
                .max()
                .unwrap_or(0);
            let size = table.largest_free(alignment).expect("largest_free");
            assert_eq!(size, expected, "{model:?} {alignment}");
            if size > 0 {
                let range = table.allocate(size, alignment).expect("exact size");
                give_back(table, range);
            }
            assert_eq!(
                table.allocate(size + 1, alignment).expect_err("too large"),
                ContractError::AllocationFailed {
                    requested_bytes: size + 1
                }
            );
        }
    });
}

#[test]
fn a_place_is_free_only_after_zeroing() {
    let mut table = long_lived(256);
    let range = table.allocate_at(64, 64, 64).expect("place");
    assert_eq!(table.largest_free(1), Ok(128));
    assert!(table.allocate_at(64, 64, 64).is_err());
    let released = table.release(range).expect("release");
    assert!(table.allocate_at(64, 64, 64).is_err());
    let zeroing = table.reclaim(released).expect("reclaim");
    assert!(table.allocate_at(64, 64, 64).is_err());
    assert_eq!(table.largest_free(1), Ok(128));
    table.finish_zeroing(zeroing).expect("finish_zeroing");
    assert_eq!(table.largest_free(1), Ok(256));
    let again = table.allocate_at(64, 64, 64).expect("place again");
    assert_eq!((again.offset(), again.size()), (64, 64));
}

#[test]
fn refusals_name_the_reason_in_order() {
    let mut table = long_lived(64);
    let _held = table.allocate_at(16, 16, 16).expect("place");
    for ((offset, size, alignment), expected) in [
        ((1, 0, 3), "allocation size must not be zero"),
        ((1, 100, 0), "alignment must be a nonzero power of two: 0"),
        ((1, 100, 3), "alignment must be a nonzero power of two: 3"),
        (
            (17, 100, 16),
            "offset 17 is not a multiple of the alignment 16",
        ),
        (
            (16, 49, 16),
            "range at offset 16 of size 49 does not fit in 64 bytes",
        ),
        (
            (16, 48, 16),
            "range at offset 16 of size 48 overlaps a range that is not free",
        ),
        (
            (0, 17, 16),
            "range at offset 0 of size 17 overlaps a range that is not free",
        ),
    ] {
        assert_eq!(
            table
                .allocate_at(offset, size, alignment)
                .expect_err("must fail"),
            ContractError::InvalidArgument(expected.to_string())
        );
    }
    assert_eq!(
        table.largest_free(0),
        Err(ContractError::InvalidArgument(
            "alignment must be a nonzero power of two: 0".to_string()
        ))
    );
    assert!(table.allocate_at(0, 16, 16).is_ok());
    assert!(table.allocate_at(32, 32, 16).is_ok());
    assert_eq!(table.largest_free(1), Ok(0));
}

#[test]
fn other_strategies_refuse_a_position() {
    for strategy in [
        PoolStrategy::Linear,
        PoolStrategy::Stack,
        PoolStrategy::Ring,
    ] {
        let mut table = PoolRangeTable::new(64, strategy).expect("table");
        assert_eq!(
            table.allocate_at(0, 16, 1).expect_err("must fail"),
            ContractError::InvalidArgument(
                "placing at an offset requires the long-lived strategy".to_string()
            )
        );
        assert_eq!(
            table.largest_free(1),
            Err(ContractError::InvalidArgument(
                "the largest free size requires the long-lived strategy".to_string()
            ))
        );
        // 引数が誤っていても、方針の照らしが先。
        for (size, alignment) in [(0, 1), (16, 0), (16, 3)] {
            assert_eq!(
                table
                    .allocate_at(0, size, alignment)
                    .expect_err("must fail"),
                ContractError::InvalidArgument(
                    "placing at an offset requires the long-lived strategy".to_string()
                )
            );
        }
        for alignment in [0, 3] {
            assert_eq!(
                table.largest_free(alignment),
                Err(ContractError::InvalidArgument(
                    "the largest free size requires the long-lived strategy".to_string()
                ))
            );
        }
        assert_eq!(table.allocate(64, 1).expect("whole table").offset(), 0);
    }
}

#[test]
fn sizes_near_the_end_of_u64_do_not_wrap() {
    let mut table = long_lived(u64::MAX);
    let last = 1 << 63;
    for (offset, size) in [(u64::MAX, 1), (last, last), (2, u64::MAX - 1)] {
        assert!(matches!(
            table.allocate_at(offset, size, 1),
            Err(ContractError::InvalidArgument(m)) if m.contains("does not fit")
        ));
    }
    // 範囲は表に収まるが、大きさと整列の和があふれる。
    assert!(matches!(
        table.allocate_at(0, u64::MAX, 2),
        Err(ContractError::InvalidArgument(m)) if m.contains("overflows")
    ));
    assert_eq!(table.largest_free(2), Ok(u64::MAX));
    let top = table.allocate_at(last, last - 1, 1).expect("top half");
    assert_eq!(table.largest_free(1), Ok(last));
    assert_eq!(table.largest_free(last), Ok(last));
    let _low = table.allocate_at(0, 1, 1).expect("low");
    assert_eq!(table.largest_free(last), Ok(0));
    assert_eq!(top.offset(), last);
}
