//! device の形の列（buffer）を渡した小さな行列積の 2 つの入口で、長さの拒否と経路の報告が
//! 確保・読み出しの数えと投入を増やさず、buffer の中身を変えないことの試験（TASK-2171）。
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 置き場の説明は docs/exec-small-matmul.md。

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_exec::{
    Exec, OpId, OptIn, Outcome, SmallMatmulF16Operands, SmallMatmulF32Operands,
};

/// (2, 3, 4) の f32 が収まるバイト数。
const LEN: u64 = 48;
const OPS: [OpId; 2] = [OpId::SmallMatmulF32, OpId::SmallMatmulF16];

fn alloc(dev: &Scripted, fill: u8) -> BufferHandle {
    let mem = dev.memory();
    let h = mem.allocate(LEN, BufferUsage::STORAGE).unwrap();
    mem.upload(&h, 0, &[fill; LEN as usize]).unwrap();
    h
}

fn read(dev: &Scripted, h: &BufferHandle) -> Vec<u8> {
    dev.memory().download_blocking(h, 0, LEN).unwrap()
}

/// 入口を device の形の buffer で 1 回呼ぶ。
fn call(
    exec: &Exec<'_>,
    op: OpId,
    over: Option<OptIn>,
    (m, k, n): (u64, u64, u64),
    bufs: &mut [BufferHandle],
) -> Result<Outcome, ContractError> {
    let mut it = bufs.iter_mut();
    let (a, b, c) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
    match op {
        OpId::SmallMatmulF32 => {
            exec.small_matmul_f32(over, m, k, n, SmallMatmulF32Operands::Device { a, b, c })
        }
        OpId::SmallMatmulF16 => {
            exec.small_matmul_f16(over, m, k, n, SmallMatmulF16Operands::Device { a, b, c })
        }
        _ => unreachable!(),
    }
}

fn op_name(op: OpId) -> &'static str {
    match op {
        OpId::SmallMatmulF32 => "small_matmul_f32",
        _ => "small_matmul_f16",
    }
}

/// 要素数は収まり、バイト数があふれる k。
fn wide_k(op: OpId) -> u64 {
    if op == OpId::SmallMatmulF32 {
        1 << 62
    } else {
        1 << 63
    }
}

/// 上限 64 のバイト数を a が超える形。
fn over_limit(op: OpId) -> (u64, u64, u64) {
    if op == OpId::SmallMatmulF32 {
        (4, 5, 3)
    } else {
        (5, 7, 3)
    }
}

fn answer() -> CapabilityQuery {
    CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: None,
    }
}

/// buffer の中身が埋めた値のままで、確保・読み出しの数えが前後で等しいことを照らし、buffer を解放する。
fn finish(dev: &Scripted, bufs: Vec<BufferHandle>, before: u32, after: u32, tag: &str) {
    assert_eq!(before, after, "{tag}");
    assert_eq!(dev.queue_calls(), 0, "{tag}");
    for (i, h) in bufs.iter().enumerate() {
        assert_eq!(read(dev, h), vec![i as u8 + 1; LEN as usize], "{tag} {i}");
    }
    for h in bufs {
        dev.memory().free(h);
    }
}

#[test]
fn device_form_rejects_shapes_without_touching_buffers() {
    let shapes = |op: OpId| {
        [
            ((0, 3, 4), 64),
            ((2, 0, 4), 64),
            ((2, 3, 0), 64),
            ((1 << 32, 1 << 32, 1), u64::MAX),
            ((1, wide_k(op), 1), u64::MAX),
            (over_limit(op), 64),
        ]
    };
    for op in OPS {
        for (shape, limit) in shapes(op) {
            let dev = Scripted::answering(answer()).with_max_buffer_bytes(limit);
            let exec = Exec::deny_by_default(&dev);
            let mut bufs: Vec<BufferHandle> = (1..=3).map(|i| alloc(&dev, i)).collect();
            let before = dev.memory_calls();
            let r = call(&exec, op, None, shape, &mut bufs);
            let after = dev.memory_calls();
            let tag = format!("{op:?} {shape:?} {limit}");
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "{tag}: {r:?}"
            );
            assert_eq!(dev.query_ex_calls(), 0, "{tag}");
            finish(&dev, bufs, before, after, &tag);
        }
    }
}

#[test]
fn device_form_reports_route_without_touching_buffers() {
    let none = OptIn {
        allow_gpu_emulated: false,
        allow_cpu: false,
    };
    for op in OPS {
        for (allow_gpu_emulated, allow_cpu) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let opt_in = OptIn {
                allow_gpu_emulated,
                allow_cpu,
            };
            let dev = Scripted::answering(answer()).with_max_buffer_bytes(64);
            let exec = Exec::deny_by_default(&dev);
            let mut bufs: Vec<BufferHandle> = (1..=3).map(|i| alloc(&dev, i)).collect();
            let before = dev.memory_calls();
            let r = call(&exec, op, Some(opt_in), (2, 3, 4), &mut bufs);
            let after = dev.memory_calls();
            let tag = format!("{op:?} {opt_in:?}");
            if opt_in == none {
                match r {
                    Ok(Outcome::Unavailable { report }) => assert_eq!(report.route, None, "{tag}"),
                    other => panic!("{tag}: {other:?}"),
                }
            } else {
                match r {
                    Err(ContractError::Unsupported { op: name, backend }) => {
                        assert_eq!(name, op_name(op), "{tag}");
                        assert_eq!(backend, dev.backend(), "{tag}");
                    }
                    other => panic!("{tag}: {other:?}"),
                }
            }
            assert_eq!(dev.query_ex_calls(), 1, "{tag}");
            finish(&dev, bufs, before, after, &tag);
        }
    }
}
