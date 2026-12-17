//! 下-2 の公開のパスから小さな行列積の 2 つの入口を、上限を差し替えた試験用の device（`common::Scripted`）で呼び、
//! 長さの拒否が `InvalidArgument` で返り、能力の問合せ・確保・投入の数えが 0 のこと、出力の列が番兵のままのこと、
//! ちょうど上限の長さが能力の問合せに届くことを確かめる（TASK-2171）。
//! 置き場の説明は docs/exec-small-matmul.md。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::route_evidence::{SENTINEL_BYTE, is_untouched};
use fandhe_silicon_exec::{
    Exec, OpId, OptIn, Outcome, SmallMatmulF16Operands, SmallMatmulF32Operands,
};

const fn opt(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

const NONE: OptIn = opt(false, false);
const G_ONLY: OptIn = opt(true, false);
const C_ONLY: OptIn = opt(false, true);
const BOTH: OptIn = opt(true, true);

/// 呼び出しごとの上書き（`None` は既定のまま）。
const OVERRIDES: [Option<OptIn>; 5] = [None, Some(NONE), Some(G_ONLY), Some(C_ONLY), Some(BOTH)];
/// `Exec::new` に渡す既定の印。
const DEFAULTS: [OptIn; 4] = [NONE, G_ONLY, C_ONLY, BOTH];
/// device の答えの通り数。
const DEVICES: usize = 3;
/// 差し替える上限。
const LIMIT: u64 = 64;
/// 2 つの入口。
const OPS: [OpId; 2] = [OpId::SmallMatmulF32, OpId::SmallMatmulF16];
const P32: u64 = 1 << 32;

fn q(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

/// 答えの添字と上限から新しい試験用の device を作る（数えを混ぜないため呼び出しごとに作る）。
fn make_device(i: usize, limit: u64) -> Scripted {
    match i {
        0 => Scripted::answering(q(CapabilityLevel::S2)),
        1 => Scripted::answering(q(CapabilityLevel::Unsupported)),
        _ => Scripted::answering(q(CapabilityLevel::S0)),
    }
    .with_max_buffer_bytes(limit)
}

/// 入口を 1 回呼び、結果と、出力の列 c が番兵のままかを返す。`lens` は a・b・c の host の列の長さ。
fn call(
    exec: &Exec<'_>,
    op: OpId,
    over: Option<OptIn>,
    (m, k, n): (u64, u64, u64),
    lens: [usize; 3],
) -> (Result<Outcome, ContractError>, bool) {
    let sf = f32::from_bits(u32::from_ne_bytes([SENTINEL_BYTE; 4]));
    let mut c = vec![sf; lens[2]];
    let result = match op {
        OpId::SmallMatmulF32 => {
            let a = vec![1.0f32; lens[0]];
            let b = vec![1.0f32; lens[1]];
            exec.small_matmul_f32(
                over,
                m,
                k,
                n,
                SmallMatmulF32Operands::Host {
                    a: &a,
                    b: &b,
                    c: &mut c,
                },
            )
        }
        OpId::SmallMatmulF16 => {
            let a = vec![1u16; lens[0]];
            let b = vec![1u16; lens[1]];
            exec.small_matmul_f16(
                over,
                m,
                k,
                n,
                SmallMatmulF16Operands::Host {
                    a: &a,
                    b: &b,
                    c: &mut c,
                },
            )
        }
        _ => unreachable!(),
    };
    let bytes: Vec<u8> = c.iter().flat_map(|v| v.to_bits().to_ne_bytes()).collect();
    (result, is_untouched(&bytes))
}

/// 全組（上書き × 既定の印 × device の答え）に `f` を流す。
fn for_each_combo(mut f: impl FnMut(Option<OptIn>, OptIn, usize)) {
    for over in OVERRIDES {
        for d in DEFAULTS {
            for dev_i in 0..DEVICES {
                f(over, d, dev_i);
            }
        }
    }
}

/// 次元に合う host の列の長さ（m×k・k×n・m×n）。
fn dim_lens(m: u64, k: u64, n: u64) -> [usize; 3] {
    let u = |v: u64| usize::try_from(v).unwrap();
    [u(m * k), u(k * n), u(m * n)]
}

/// 全組で、`shape` を `lens` の列とともに `op` へ渡すと拒否されることを確かめる。
fn assert_rejected_everywhere(op: OpId, limit: u64, shape: (u64, u64, u64), lens: [usize; 3]) {
    for_each_combo(|over, d, dev_i| {
        let dev = make_device(dev_i, limit);
        let exec = Exec::new(&dev, d);
        let (r, untouched) = call(&exec, op, over, shape, lens);
        let tag = format!("{op:?} {shape:?} {lens:?} {over:?} {d:?} {dev_i}");
        // 引数の不正の種類だけを照らし、文言は照らさない。
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{tag}: {r:?}"
        );
        assert_eq!(dev.query_ex_calls(), 0, "{tag}");
        assert_eq!(dev.memory_calls(), 0, "{tag}");
        assert_eq!(dev.queue_calls(), 0, "{tag}");
        assert!(untouched, "{tag}");
    });
}

// FB-82
#[test]
fn zero_dimension_is_rejected() {
    for op in OPS {
        // m・k・n の空でない部分集合を 0 にした 7 組。
        for mask in 1u8..8 {
            let pick = |bit: u8| if mask & bit != 0 { 0 } else { 4 };
            let (m, k, n) = (pick(1), pick(2), pick(4));
            assert_rejected_everywhere(op, LIMIT, (m, k, n), dim_lens(m, k, n));
            // c が空だと番兵の照合が空振りになるので、長さ 16 の列でも流す。
            assert_rejected_everywhere(op, LIMIT, (m, k, n), [16; 3]);
        }
        assert_rejected_everywhere(op, u64::MAX, (0, u64::MAX, 1), [16; 3]);
    }
}

#[test]
fn element_count_overflow_is_rejected() {
    for op in OPS {
        for shape in [(P32, P32, 1), (1, P32, P32), (P32, 1, P32)] {
            assert_rejected_everywhere(op, u64::MAX, shape, [16; 3]);
        }
    }
}

#[test]
fn byte_length_overflow_is_rejected() {
    let cases = [
        (OpId::SmallMatmulF32, (1, 1 << 62, 1)),
        (OpId::SmallMatmulF32, (1 << 62, 1, 1)),
        (OpId::SmallMatmulF16, (1, 1 << 63, 1)),
        (OpId::SmallMatmulF16, (1 << 62, 1, 1)),
    ];
    for (op, shape) in cases {
        assert_rejected_everywhere(op, u64::MAX, shape, [16; 3]);
    }
}

#[test]
fn over_max_buffer_bytes_is_rejected() {
    // 次元どおりの長さにして、後ろの host の長さの検査では拒否されないようにする。
    let cases = [
        (OpId::SmallMatmulF32, (4, 5, 3)),
        (OpId::SmallMatmulF32, (3, 5, 4)),
        (OpId::SmallMatmulF32, (5, 3, 4)),
        (OpId::SmallMatmulF16, (5, 7, 3)),
        (OpId::SmallMatmulF16, (3, 7, 5)),
        (OpId::SmallMatmulF16, (5, 3, 4)),
    ];
    for (op, (m, k, n)) in cases {
        assert_rejected_everywhere(op, LIMIT, (m, k, n), dim_lens(m, k, n));
    }
}

#[test]
fn exact_limit_reaches_the_capability_query() {
    let cases = [
        (OpId::SmallMatmulF32, (4, 4, 4)),
        (OpId::SmallMatmulF16, (4, 8, 4)),
    ];
    for (op, (m, k, n)) in cases {
        for_each_combo(|over, d, dev_i| {
            // 効く印が両方とも不許可の組だけが `Ok(Unavailable)` になる。
            if over.unwrap_or(d) != NONE {
                return;
            }
            let dev = make_device(dev_i, LIMIT);
            let exec = Exec::new(&dev, d);
            let (r, untouched) = call(&exec, op, over, (m, k, n), dim_lens(m, k, n));
            let tag = format!("{op:?} {over:?} {d:?} {dev_i}");
            assert!(matches!(r, Ok(Outcome::Unavailable { .. })), "{tag}: {r:?}");
            assert_eq!(dev.query_ex_calls(), 1, "{tag}");
            assert_eq!(dev.memory_calls(), 0, "{tag}");
            assert_eq!(dev.queue_calls(), 0, "{tag}");
            assert!(untouched, "{tag}");
        });
    }
}

#[test]
fn host_length_mismatch_is_rejected() {
    let (m, k, n) = (2, 3, 4);
    let good = dim_lens(m, k, n);
    for op in OPS {
        for i in 0..3 {
            for delta in [-1i32, 1] {
                let mut lens = good;
                lens[i] = lens[i].checked_add_signed(delta as isize).unwrap();
                assert_rejected_everywhere(op, 1 << 20, (m, k, n), lens);
            }
        }
    }
}
