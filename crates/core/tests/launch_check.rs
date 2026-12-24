//! compute の起動の前の照らしを、外の crate から公開のパスだけで確かめる統合テスト（TASK-2040）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    ConstantBinding, IndirectDispatchDecision, IndirectDispatchSkip, ThreadgroupLimits,
    ThreadgroupMemory, indirect_dispatch_decision, validate_constant_alignment,
    validate_threadgroup, validate_threadgroup_declaration,
};

const LIMITS: ThreadgroupLimits = ThreadgroupLimits {
    max_threads: [8, 6, 4],
    max_total_threads: 48,
    max_memory_bytes: 100,
};

fn memory(bytes: &[u32]) -> Vec<ThreadgroupMemory> {
    bytes
        .iter()
        .map(|&b| ThreadgroupMemory::new(0, b))
        .collect()
}

#[track_caller]
fn assert_refused(result: Result<(), ContractError>, expected: &str) {
    assert_eq!(
        result,
        Err(ContractError::InvalidArgument(expected.to_string()))
    );
}

// COMP-111
#[test]
fn every_constant_length_is_a_multiple_of_four() {
    let bytes = [0_u8; 64];
    for len in 0..=bytes.len() {
        let result = validate_constant_alignment(&[ConstantBinding::new(7, &bytes[..len])]);
        assert_eq!(result.is_ok(), [0, 4, 8, 12].contains(&(len % 16)), "{len}");
    }
    let consts = |lens: &[usize]| {
        let consts: Vec<_> = (3..)
            .zip(lens)
            .map(|(slot, &len)| ConstantBinding::new(slot, &bytes[..len]))
            .collect();
        validate_constant_alignment(&consts)
    };
    assert_eq!(consts(&[]), Ok(()));
    assert_eq!(consts(&[4, 16, 0]), Ok(()));
    // 合計は 8。最初の 1 件を返す。
    assert_refused(
        consts(&[4, 3, 1]),
        "constant slot 4 has 3 bytes, which is not a multiple of 4",
    );
}

// COMP-112
#[test]
fn threads_stay_within_every_limit() {
    let check = |threads| validate_threadgroup(threads, &[], 0, &LIMITS);
    assert_eq!(check([8, 6, 1]), Ok(()));
    assert_eq!(check([2, 6, 4]), Ok(()));
    for threads in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
        assert_refused(
            check(threads),
            &format!("threads_per_threadgroup {threads:?} contains zero"),
        );
    }
    for threads in [[9, 1, 1], [1, 7, 1], [1, 1, 5]] {
        assert_refused(
            check(threads),
            &format!("threads_per_threadgroup {threads:?} exceeds the limit [8, 6, 4]"),
        );
    }
    assert_refused(
        check([6, 6, 2]),
        "threads_per_threadgroup [6, 6, 2] has 72 threads, over the limit 48",
    );
    let open = ThreadgroupLimits {
        max_threads: [u32::MAX; 3],
        max_total_threads: u64::MAX,
        max_memory_bytes: 0,
    };
    assert_refused(
        validate_threadgroup([u32::MAX; 3], &[], 0, &open),
        "threads_per_threadgroup [4294967295, 4294967295, 4294967295] overflows the total thread count",
    );
    assert_eq!(
        validate_threadgroup([u32::MAX, 1, 1], &[], 0, &open),
        Ok(())
    );
}

// COMP-112
#[test]
fn threadgroup_memory_counts_the_static_part() {
    let check = |bytes: &[u32], fixed| validate_threadgroup([1; 3], &memory(bytes), fixed, &LIMITS);
    assert_eq!(check(&[60, 40], 0), Ok(()));
    assert_eq!(check(&[60, 30], 10), Ok(()));
    assert_eq!(check(&[], 100), Ok(()));
    let over = "threadgroup memory needs 101 bytes, over the limit 100";
    assert_refused(check(&[60, 41], 0), over);
    assert_refused(check(&[60, 40], 1), over);
    assert_refused(check(&[], 101), over);
    assert_refused(check(&[1], u64::MAX), "threadgroup memory total overflows");
}

// COMP-112
#[test]
fn launch_rules_are_checked_in_order() {
    let over = memory(&[101]);
    let check = |threads| validate_threadgroup(threads, &over, 0, &LIMITS);
    for (threads, expected) in [
        ([0, 7, 4], "threads_per_threadgroup [0, 7, 4] contains zero"),
        (
            [8, 7, 4],
            "threads_per_threadgroup [8, 7, 4] exceeds the limit [8, 6, 4]",
        ),
        (
            [8, 6, 2],
            "threads_per_threadgroup [8, 6, 2] has 96 threads, over the limit 48",
        ),
        (
            [8, 6, 1],
            "threadgroup memory needs 101 bytes, over the limit 100",
        ),
    ] {
        assert_refused(check(threads), expected);
    }
}

// COMP-112
#[test]
fn a_declaration_must_match_exactly() {
    let check = |threads, bytes: &[u32], declared| {
        validate_threadgroup_declaration(threads, &memory(bytes), [4, 2, 1], declared)
    };
    assert_eq!(check([4, 2, 1], &[], 0), Ok(()));
    assert_eq!(check([4, 2, 1], &[16, 0, 8], 24), Ok(()));
    for threads in [[3, 2, 1], [5, 2, 1], [4, 1, 1], [4, 2, 2], [2, 4, 1]] {
        assert_refused(
            check(threads, &[], 1),
            &format!("threads_per_threadgroup {threads:?} differs from the shader's [4, 2, 1]"),
        );
    }
    for declared in [0, 23, 25] {
        assert_refused(
            check([4, 2, 1], &[16, 8], declared),
            &format!("threadgroup memory of 24 bytes differs from the shader's {declared} bytes"),
        );
    }
}

/// 0・1・上限の前後の全部の組で、判定を別に書いた計算と比べる。
// COMP-109
#[test]
fn indirect_groups_run_only_within_the_limit() {
    use IndirectDispatchDecision::{Run, Skip};
    let max = [u32::MAX - 1, 5, 3];
    let mut counts = [0; 3];
    for x in [0, 1, u32::MAX - 1, u32::MAX] {
        for y in [0, 1, 4, 5, 6, u32::MAX] {
            for z in [0, 1, 2, 3, 4, u32::MAX] {
                let expected = if x == 0 || y == 0 || z == 0 {
                    counts[0] += 1;
                    Skip(IndirectDispatchSkip::ZeroGroups)
                } else if x == u32::MAX || y >= 6 || z >= 4 {
                    counts[1] += 1;
                    Skip(IndirectDispatchSkip::ExceedsLimit {
                        axes: [x == u32::MAX, y >= 6, z >= 4],
                    })
                } else {
                    counts[2] += 1;
                    Run([x, y, z])
                };
                assert_eq!(indirect_dispatch_decision([x, y, z], max), expected);
            }
        }
    }
    assert_eq!(counts, [69, 57, 18]);
}
