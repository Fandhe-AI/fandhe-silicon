//! device の形の列（buffer）を渡した入口が、経路の無い呼び出しで buffer の中身を変えないことの試験（TASK-919）。
//! `f16_fma`・`atomic_add`・`subgroup_sum_u32`・`subgroup_sum_f32` を扱う。経路が `Route::Cpu` のとき
//! 出力の buffer にだけ書くことも照らす（TASK-260。細かい照らしは `device_cpu_f16_fma.rs`・`device_cpu_sums.rs`）。
//!
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。

mod common;

use common::Scripted;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OptIn, Outcome, Route, SubgroupSumF32Operands,
    SubgroupSumU32Operands,
};

const LEN: u64 = 16;

fn alloc(dev: &Scripted, fill: u8) -> BufferHandle {
    let mem = dev.memory();
    let h = mem.allocate(LEN, BufferUsage::STORAGE).unwrap();
    mem.upload(&h, 0, &[fill; LEN as usize]).unwrap();
    h
}

fn read(dev: &Scripted, h: &BufferHandle) -> Vec<u8> {
    dev.memory().download_blocking(h, 0, LEN).unwrap()
}

#[test]
fn unavailable_leaves_device_buffers_unchanged() {
    let dev = Scripted::bare();
    let exec = Exec::deny_by_default(&dev);

    let mut bufs: Vec<BufferHandle> = (1..=6).map(|i| alloc(&dev, i)).collect();
    let mut it = bufs.iter_mut();
    let (a, b, c, out) = (
        it.next().unwrap(),
        it.next().unwrap(),
        it.next().unwrap(),
        it.next().unwrap(),
    );
    let r = exec.f16_fma(None, 8, F16FmaOperands::Device { a, b, c, out });
    assert!(matches!(r, Ok(Outcome::Unavailable { .. })));
    let (x, out) = (it.next().unwrap(), it.next().unwrap());
    let r = exec.atomic_add(None, 4, 1, AtomicAddOperands::Device { x, out });
    assert!(matches!(r, Ok(Outcome::Unavailable { .. })));

    for (i, h) in bufs.iter().enumerate() {
        assert_eq!(read(&dev, h), vec![i as u8 + 1; LEN as usize], "buffer {i}");
    }
    for h in bufs {
        dev.memory().free(h);
    }
}

/// 経路が `Route::Cpu` に決まる印（`allow_cpu` だけを立てる）。
const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};

#[test]
fn cpu_route_f16_fma_with_device_operands_writes_only_the_output() {
    // 組 0: `Exec::new` に印を渡す。組 1: `Exec::deny_by_default` に呼び出しごとの上書きで渡す。
    for mode in 0..2 {
        let dev = Scripted::bare();
        let (exec, over) = if mode == 0 {
            (Exec::new(&dev, CPU_ONLY), None)
        } else {
            (Exec::deny_by_default(&dev), Some(CPU_ONLY))
        };
        let mut bufs: Vec<BufferHandle> = (1..=4).map(|i| alloc(&dev, i)).collect();
        let (memory_before, queue_before) = (dev.memory_calls(), dev.queue_calls());
        let mut it = bufs.iter_mut();
        let (a, b, c, out) = (
            it.next().unwrap(),
            it.next().unwrap(),
            it.next().unwrap(),
            it.next().unwrap(),
        );
        let r = exec.f16_fma(over, 8, F16FmaOperands::Device { a, b, c, out });
        let Ok(Outcome::Ran { report }) = r else {
            panic!("mode {mode}: {r:?}");
        };
        assert_eq!(report.route, Some(Route::Cpu), "mode {mode}");
        assert_eq!(dev.query_ex_calls(), 1, "mode {mode}");
        assert_eq!(dev.memory_calls(), memory_before + 1, "mode {mode}");
        assert_eq!(dev.queue_calls(), queue_before, "mode {mode}");
        // 要素は 0x0101 × 0x0202 + 0x0303。積は 0x0303 の最下位の桁の半分より小さいので、出力は加数と同じになる。
        for (h, fill) in bufs.iter().zip([1u8, 2, 3, 3]) {
            assert_eq!(read(&dev, h), vec![fill; LEN as usize], "mode {mode}");
        }
        for h in bufs {
            dev.memory().free(h);
        }
    }
}

/// 長さ `len` バイトの buffer を `fill` で埋めて作る。
fn alloc_sized(dev: &Scripted, len: u64, fill: u8) -> BufferHandle {
    let mem = dev.memory();
    let h = mem.allocate(len, BufferUsage::STORAGE).unwrap();
    mem.upload(&h, 0, &vec![fill; len as usize]).unwrap();
    h
}

/// 組 0: `Exec::new` に印を渡す。組 1: `Exec::deny_by_default` に呼び出しごとの上書きで渡す。
fn cpu_exec(dev: &Scripted, mode: u32) -> (Exec<'_>, Option<OptIn>) {
    if mode == 0 {
        (Exec::new(dev, CPU_ONLY), None)
    } else {
        (Exec::deny_by_default(dev), Some(CPU_ONLY))
    }
}

/// 1 回の呼び出しが `Route::Cpu` で計算し、数えと `x`・`out` の中身が期待どおりかを照らして buffer を解放する。
/// `before` は呼ぶ前の `memory`・`queue` の数え、`x_fill` は `x` の全バイトの値。
fn check_ran(
    dev: &Scripted,
    tag: &str,
    r: Result<Outcome, ContractError>,
    before: (u32, u32),
    [x, out]: [BufferHandle; 2],
    x_fill: u8,
    expected: &[u8],
) {
    let Ok(Outcome::Ran { report }) = r else {
        panic!("{tag}: {r:?}");
    };
    assert_eq!(report.route, Some(Route::Cpu), "{tag}");
    assert_eq!(dev.query_ex_calls(), 1, "{tag}");
    assert_eq!(dev.memory_calls(), before.0 + 1, "{tag}");
    assert_eq!(dev.queue_calls(), before.1, "{tag}");
    let mem = dev.memory();
    let read = |h: &BufferHandle| mem.download_blocking(h, 0, h.size()).unwrap();
    assert!(read(&x).iter().all(|b| *b == x_fill), "{tag}: x");
    assert_eq!(read(&out), expected, "{tag}: out");
    mem.free(x);
    mem.free(out);
}

/// f32 の列をリトルエンディアンのバイト列にする。
fn le(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn cpu_route_subgroup_sums_with_device_operands_write_only_the_output() {
    // 2 ブロックになる要素数。出力は 256 要素ごとに 1 つ。
    let n: u64 = 257;
    let out_len = n.div_ceil(256) as usize;
    for mode in 0..2 {
        let dev = Scripted::bare();
        let (exec, over) = cpu_exec(&dev, mode);
        let mut bufs = [
            alloc_sized(&dev, n * 4, 1),
            alloc_sized(&dev, out_len as u64 * 4, 2),
        ];
        let before = (dev.memory_calls(), dev.queue_calls());
        let [x, out] = &mut bufs;
        let r = exec.subgroup_sum_u32(over, n, SubgroupSumU32Operands::Device { x, out });
        // 要素は 0x0101_0101。256 個の和は 2^32 を法として 0x0101_0100、残りの 1 個はその値。
        let expected = [0, 1, 1, 1, 1, 1, 1, 1];
        let tag = format!("subgroup_sum_u32 mode {mode}");
        check_ran(&dev, &tag, r, before, bufs, 1, &expected);

        let dev = Scripted::bare();
        let (exec, over) = cpu_exec(&dev, mode);
        let mut bufs = [
            alloc_sized(&dev, n * 4, 1),
            alloc_sized(&dev, out_len as u64 * 4, 2),
        ];
        let before = (dev.memory_calls(), dev.queue_calls());
        let [x, out] = &mut bufs;
        let r = exec.subgroup_sum_f32(over, n, SubgroupSumF32Operands::Device { x, out });
        // 期待は、同じ値の列を host の形で計算した出力。
        let host_dev = Scripted::bare();
        let host_x = vec![f32::from_le_bytes([1; 4]); n as usize];
        let mut host_out = vec![0.0f32; out_len];
        let host = Exec::new(&host_dev, CPU_ONLY).subgroup_sum_f32(
            None,
            n,
            SubgroupSumF32Operands::Host {
                x: &host_x,
                out: &mut host_out,
            },
        );
        assert!(matches!(host, Ok(Outcome::Ran { .. })), "{host:?}");
        let tag = format!("subgroup_sum_f32 mode {mode}");
        check_ran(&dev, &tag, r, before, bufs, 1, &le(&host_out));
    }
}

#[test]
fn cpu_route_atomic_add_with_device_operands_writes_only_the_output() {
    let (n, m): (u64, u64) = (257, 64);
    for mode in 0..2 {
        let dev = Scripted::bare();
        let (exec, over) = cpu_exec(&dev, mode);
        let mut bufs = [alloc_sized(&dev, n * 4, 1), alloc_sized(&dev, m * 4, 2)];
        let before = (dev.memory_calls(), dev.queue_calls());
        let [x, out] = &mut bufs;
        let r = exec.atomic_add(over, n, m, AtomicAddOperands::Device { x, out });
        // 期待は、同じ値の列を host の形で計算した出力。
        let host_dev = Scripted::bare();
        let host_x = vec![f32::from_le_bytes([1; 4]); n as usize];
        let mut host_out = vec![0.0f32; m as usize];
        let host = Exec::new(&host_dev, CPU_ONLY).atomic_add(
            None,
            n,
            m,
            AtomicAddOperands::Host {
                x: &host_x,
                out: &mut host_out,
            },
        );
        assert!(matches!(host, Ok(Outcome::Ran { .. })), "{host:?}");
        // 257 = 64 × 4 + 1 なので、先頭の要素だけ 5 回、ほかは 4 回足す。
        assert!(host_out[0] > host_out[1] && host_out[1..].iter().all(|v| *v == host_out[1]));
        let tag = format!("atomic_add mode {mode}");
        check_ran(&dev, &tag, r, before, bufs, 1, &le(&host_out));
    }
}
