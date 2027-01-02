//! 試験用の device を下-2 の値と上の層の device に渡し、上の層の buffer を下-2 の device の形に渡す統合テスト（TASK-260）。
//!
//! feature `native-blocking-wait` の下でだけ組む。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_SHADER_F16, FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, SubgroupSumF32Operands,
    SubgroupSumU32Operands, UnavailableReason,
};
use fandhe_silicon_upper::{Buffer, SubmitId, UpperDevice};

const LEN: u64 = 16;
/// f16_fma が 4 つ、残りの 3 つの入口が 2 つずつ使う buffer の数。
const BUFFERS: usize = 10;

fn stub() -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
}

fn alloc(d: &dyn Device, fill: u8) -> Buffer {
    let mem = d.memory();
    let h = mem.allocate(LEN, BufferUsage::STORAGE).unwrap();
    mem.upload(&h, 0, &[fill; LEN as usize]).unwrap();
    Buffer::from_handle(h)
}

fn alloc_all(d: &dyn Device) -> Vec<Buffer> {
    (0..BUFFERS).map(|i| alloc(d, i as u8 + 1)).collect()
}

fn read(d: &dyn Device, b: &Buffer) -> Vec<u8> {
    d.memory().download_blocking(b.handle(), 0, LEN).unwrap()
}

fn free_all(d: &dyn Device, bufs: Vec<Buffer>) {
    for b in bufs {
        d.memory().free(b.into_handle());
    }
}

/// 4 つの入口を device の形で順に呼ぶ。どの入口の入力も、16 バイトの buffer にちょうど収まる要素数。
fn call_all(
    exec: &Exec<'_>,
    opt_in: Option<OptIn>,
    bufs: &mut [Buffer],
) -> [Result<Outcome, ContractError>; 4] {
    let mut it = bufs.iter_mut().map(Buffer::handle_mut);
    let mut next = || it.next().unwrap();
    let f16 = exec.f16_fma(
        opt_in,
        8,
        F16FmaOperands::Device {
            a: next(),
            b: next(),
            c: next(),
            out: next(),
        },
    );
    let su32 = exec.subgroup_sum_u32(
        opt_in,
        4,
        SubgroupSumU32Operands::Device {
            x: next(),
            out: next(),
        },
    );
    let sf32 = exec.subgroup_sum_f32(
        opt_in,
        4,
        SubgroupSumF32Operands::Device {
            x: next(),
            out: next(),
        },
    );
    let add = exec.atomic_add(
        opt_in,
        4,
        1,
        AtomicAddOperands::Device {
            x: next(),
            out: next(),
        },
    );
    [f16, su32, sf32, add]
}

#[test]
fn upper_buffers_pass_to_exec_device_operands() {
    // BUILD-60
    let dev = stub();
    let d: &dyn Device = &dev;
    let exec = Exec::deny_by_default(d);
    let _upper = UpperDevice::new(d);
    let mut bufs = alloc_all(d);

    // 下-2 に渡す `handle_mut()` が、同じ buffer の `handle()` と同じ実体を指すことを番地で照らす。
    let owned: Vec<*const BufferHandle> = bufs.iter().map(|b| b.handle() as *const _).collect();
    let lent: Vec<*const BufferHandle> = bufs
        .iter_mut()
        .map(|b| &*b.handle_mut() as *const _)
        .collect();
    assert_eq!(owned, lent);

    let results = call_all(&exec, None, &mut bufs);
    let ops = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
    ];
    for (r, op) in results.into_iter().zip(ops) {
        match r {
            Ok(Outcome::Unavailable { report }) => {
                assert_eq!(report.route, None);
                assert_eq!(report.op, op);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
    for (i, b) in bufs.iter().enumerate() {
        assert_eq!(read(d, b), vec![i as u8 + 1; LEN as usize], "buffer {i}");
    }
    free_all(d, bufs);
}

/// 呼び出しごとの上書き。
fn over(allow_gpu_emulated: bool, allow_cpu: bool) -> Option<OptIn> {
    Some(OptIn {
        allow_gpu_emulated,
        allow_cpu,
    })
}

#[test]
fn override_call_returns_contract_error_type() {
    let dev = stub();
    let d: &dyn Device = &dev;
    let exec = Exec::deny_by_default(d);
    let mut bufs = alloc_all(d);

    // `Route::GpuEmulated` に届く印では、4 つの入口とも本体が device の口に届く。`StubDevice` の口は要求を
    // 記録するだけで印を書かないので、入口の名前の `BackendFailure` を契約の型で返す。
    let results = call_all(&exec, over(true, false), &mut bufs);
    let names = [
        "f16_fma",
        "subgroup_sum_u32",
        "subgroup_sum_f32",
        "atomic_add",
    ];
    for (r, name) in results.into_iter().zip(names) {
        let r: Result<Outcome, ContractError> = r;
        assert!(
            matches!(r, Err(ContractError::BackendFailure { op, .. }) if op == name),
            "{name}: {r:?}"
        );
    }
    // f32 の 2 操作は、非正規化数の判定の要求（n = 768）の後に本体の要求が届く。
    let request = |op, n, m| NativeKernelRequest {
        op,
        route: NativeKernelRoute::GpuEmulated,
        n,
        m,
    };
    assert_eq!(
        dev.native_kernel_requests(),
        vec![
            request(NativeKernelOp::F16Fma, 8, None),
            request(NativeKernelOp::SubgroupSumU32, 4, None),
            request(NativeKernelOp::SubgroupSumF32, 768, None),
            request(NativeKernelOp::SubgroupSumF32, 4, None),
            request(NativeKernelOp::AtomicAdd, 768, Some(3)),
            request(NativeKernelOp::AtomicAdd, 4, Some(1)),
        ]
    );
    for (i, b) in bufs.iter().enumerate() {
        assert_eq!(b.handle().size(), LEN);
        assert_eq!(b.handle().usage(), BufferUsage::STORAGE);
        assert_eq!(read(d, b), vec![i as u8 + 1; LEN as usize], "buffer {i}");
    }
    free_all(d, bufs);
}

#[test]
fn override_call_without_native_kernels_stays_unsupported() {
    // `CpuOnly` の `StubDevice` は `native_kernels()` を持たない。
    let dev = StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::CpuOnly,
        ownership: DeviceOwnership::Shared,
    });
    let d: &dyn Device = &dev;
    assert!(d.native_kernels().is_none());
    let exec = Exec::deny_by_default(d);
    let mut bufs = alloc_all(d);

    let results = call_all(&exec, over(true, false), &mut bufs);
    let names = [
        "f16_fma",
        "subgroup_sum_u32",
        "subgroup_sum_f32",
        "atomic_add",
    ];
    for (r, name) in results.into_iter().zip(names) {
        assert!(
            matches!(r, Err(ContractError::Unsupported { op, .. }) if op == name),
            "{name}: {r:?}"
        );
    }
    assert!(dev.native_kernel_requests().is_empty());
    for (i, b) in bufs.iter().enumerate() {
        assert_eq!(b.handle().size(), LEN);
        assert_eq!(b.handle().usage(), BufferUsage::STORAGE);
        assert_eq!(read(d, b), vec![i as u8 + 1; LEN as usize], "buffer {i}");
    }
    free_all(d, bufs);
}

/// 上の層の buffer の `fill` を 4 個の f32 と読んで、`atomic_add`（m = 1）の host の形で足した値。
fn host_sum_of_four(exec: &Exec<'_>, fill: u8) -> f32 {
    let mut out = [0.0f32];
    let x = [f32::from_le_bytes([fill; 4]); 4];
    let operands = AtomicAddOperands::Host {
        x: &x,
        out: &mut out,
    };
    let r = exec.atomic_add(over(false, true), 4, 1, operands);
    assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
    out[0]
}

#[test]
fn cpu_route_writes_results_into_upper_buffers() {
    // BUILD-60
    let dev = stub();
    let d: &dyn Device = &dev;
    let exec = Exec::deny_by_default(d);
    let mut bufs = alloc_all(d);
    let opt_in = over(false, true);

    let results = call_all(&exec, opt_in, &mut bufs);
    let ops = [
        OpId::F16Fma,
        OpId::SubgroupSumU32,
        OpId::SubgroupSumF32,
        OpId::AtomicAdd,
    ];
    for (r, op) in results.into_iter().zip(ops) {
        match r {
            Ok(Outcome::Ran { report }) => {
                assert_eq!(report.route, Some(Route::Cpu), "{op:?}");
                assert_eq!(report, exec.query_route(op, opt_in).unwrap());
            }
            other => panic!("{op:?}: {other:?}"),
        }
    }
    // 書き換わるのは 4 つの出力だけ。`f16_fma` は全体、ほかの 3 つは先頭の 1 要素（4 バイト）。
    let mut expected: Vec<Vec<u8>> = (1..=BUFFERS).map(|i| vec![i as u8; LEN as usize]).collect();
    // 積が加数の最下位の桁の半分より小さいので、加数（3 つ目）と同じになる。
    expected[3].fill(3);
    // 0x0505_0505 の 4 個の和は 0x1414_1414。
    expected[5][..4].fill(0x14);
    expected[7][..4].copy_from_slice(&host_sum_of_four(&exec, 7).to_le_bytes());
    expected[9][..4].copy_from_slice(&host_sum_of_four(&exec, 9).to_le_bytes());
    for (i, (b, want)) in bufs.iter().zip(&expected).enumerate() {
        assert_eq!(b.handle().size(), LEN);
        assert_eq!(b.handle().usage(), BufferUsage::STORAGE);
        assert_eq!(read(d, b), *want, "buffer {i}");
    }
    free_all(d, bufs);
}

#[test]
fn exec_report_level_matches_device_query() {
    let dev = stub();
    let d: &dyn Device = &dev;
    let exec = Exec::deny_by_default(d);

    let pairs = [
        (OpId::F16Fma, FEATURE_SHADER_F16),
        (OpId::SubgroupSumU32, FEATURE_SUBGROUP),
        (OpId::SubgroupSumF32, FEATURE_SUBGROUP),
        (OpId::AtomicAdd, FEATURE_SHADER_FLOAT32_ATOMIC),
    ];
    for (op, key) in pairs {
        let q = d.query_ex(key);
        let report = exec.query_route(op, None).unwrap();
        assert_eq!(report.observed_level, Some(q.level), "{op:?}");
        assert_eq!(
            report.native_reason,
            Some(UnavailableReason::CapabilityUnsupported(
                q.unsupported_reason
            )),
            "{op:?}"
        );
    }

    let mut bufs = alloc_all(d);
    let mut it = bufs.iter_mut().map(Buffer::handle_mut);
    let r = exec.f16_fma(
        None,
        8,
        F16FmaOperands::Device {
            a: it.next().unwrap(),
            b: it.next().unwrap(),
            c: it.next().unwrap(),
            out: it.next().unwrap(),
        },
    );
    match r {
        Ok(Outcome::Unavailable { report }) => {
            assert_eq!(report, exec.query_route(OpId::F16Fma, None).unwrap());
        }
        other => panic!("unexpected: {other:?}"),
    }
    free_all(d, bufs);
}

#[test]
fn upper_submit_and_wait_on_the_same_device() {
    let dev = stub();
    let d: &dyn Device = &dev;
    let exec = Exec::deny_by_default(d);
    let upper = UpperDevice::new(d);
    let mut bufs = alloc_all(d);

    let _ = call_all(&exec, None, &mut bufs);
    let queue = upper.queue();
    let s: Result<SubmitId, ContractError> = queue.submit(queue.create_command_encoder().finish());
    let id = s.unwrap();
    let w: Result<(), ContractError> = queue.wait_blocking(id, None);
    assert_eq!(w, Ok(()));
    assert!(exec.query_route(OpId::F16Fma, None).is_ok());
    free_all(d, bufs);
}
