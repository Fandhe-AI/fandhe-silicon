//! 上の層で作ってコピー・投入・待ちを通した buffer を、同じ Metal の device の下-2 の操作に渡して値を照らす（TASK-261）。
//! device に触るので `#[ignore]`。macOS 以外では 0 件。置き場と流し方の説明は docs/upper-exec-same-device.md。
//!
//! Metal の device は `f16_fma`・`subgroup_sum_u32` の経路が `Native` に決まるので、CPU の経路で値を作る側は
//! `Exec::force_unsupported` で `Native` を外した下-2 の窓口を直接呼ぶ。上の層の窓口（`UpperExec`）は経路を外せないので、
//! 断られて buffer が変わらないことを照らす。製品の投入の条件は変えないので、dispatch を含む投入は断られる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, DType, OperandSpec, PipelineInput};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_exec::{
    Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, RouteReport, SubgroupSumU32Operands,
};
use fandhe_silicon_upper::{BindGroup, BindGroupEntry, Buffer, ComputePipeline, UpperDevice};
use measure_exec_metal_buffers::{check_unchanged, check_written};
use std::time::Duration;

const CPU_ONLY: OptIn = OptIn {
    allow_gpu_emulated: false,
    allow_cpu: true,
};
/// 操作の要素数。256 要素のブロックが 2 つになる長さ。
const N: usize = 257;
/// 写し先と出力に先に入れておくバイト。
const SENTINEL: u8 = 0xA5;
/// 出力の buffer の、書く範囲の後ろに足すバイト数の下限。
const MARGIN: usize = 16;
/// 投入の待ちの上限。
const WAIT: Duration = Duration::from_secs(60);

/// dispatch の試験のカーネル。走れば束縛の先頭が変わる。
const KERNEL: &str = "#include <metal_stdlib>
using namespace metal;
kernel void one_u32(device uint* a [[buffer(0)]]) { a[0] = 1u; }
";
const DECLARED: &[OperandSpec<'static>] = &[OperandSpec {
    slot: 0,
    dtype: DType::U32,
    shape: &[4],
    stride: &[1],
    alignment: 4,
}];

fn device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("metal device: {e:?}"),
    }
}

/// 上の層で `bytes` を入れた buffer を作る。
fn buffer(upper: &UpperDevice<'_>, bytes: &[u8]) -> Buffer {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let buf = upper
        .create_buffer(bytes.len() as u64, usage)
        .expect("create_buffer");
    upper.queue().write_buffer(&buf, 0, bytes).expect("write");
    buf
}

fn read(upper: &UpperDevice<'_>, buf: &Buffer) -> Vec<u8> {
    buf.read_blocking(upper, 0, buf.handle().size())
        .expect("read")
}

/// `columns` を元の buffer に入れ、上の層の記録先でコピーして投入し、待ってから写し先を返す。
///
/// コピーは 4 バイトの倍数を求めるので、各列は後ろを 0 で埋めて 4 の倍数にする。
fn copy_through_upper(upper: &UpperDevice<'_>, columns: &[Vec<u8>]) -> Vec<Buffer> {
    let padded: Vec<Vec<u8>> = columns
        .iter()
        .map(|c| {
            let mut c = c.clone();
            c.resize(c.len().next_multiple_of(4), 0);
            c
        })
        .collect();
    let sources: Vec<Buffer> = padded.iter().map(|c| buffer(upper, c)).collect();
    let copies: Vec<Buffer> = padded
        .iter()
        .map(|c| buffer(upper, &vec![SENTINEL; c.len()]))
        .collect();
    let queue = upper.queue();
    let mut encoder = queue.create_command_encoder();
    for (src, dst) in sources.iter().zip(&copies) {
        encoder
            .copy_buffer_to_buffer(src, 0, dst, 0, src.handle().size())
            .expect("copy");
    }
    let id = queue.submit(encoder.finish()).expect("submit");
    queue.wait_blocking(id, Some(WAIT)).expect("wait");
    for (dst, expected) in copies.iter().zip(&padded) {
        check_unchanged(&read(upper, dst), expected).expect("copied bytes");
    }
    for src in sources {
        src.destroy(upper);
    }
    copies
}

/// `out_bytes` を書く出力の buffer を、`SENTINEL` で埋めて作る。
fn output(upper: &UpperDevice<'_>, out_bytes: usize) -> (Buffer, Vec<u8>) {
    let before = vec![SENTINEL; (out_bytes + MARGIN).next_multiple_of(4)];
    (buffer(upper, &before), before)
}

fn assert_cpu_report(report: RouteReport, host: RouteReport) {
    assert_eq!(report.route, Some(Route::Cpu));
    assert_eq!(report, host);
}

/// `UpperExec` の呼び出しが Metal の投入の `Unsupported` で、全部の buffer が呼ぶ前のままであることを照らす。
fn assert_refused(
    upper: &UpperDevice<'_>,
    tag: &str,
    result: Result<Outcome, ContractError>,
    buffers: &[(&Buffer, Vec<u8>)],
) {
    match result {
        Err(ContractError::Unsupported {
            op: "submit",
            backend: BackendKind::Metal,
        }) => {}
        other => panic!("{tag}: {other:?}"),
    }
    for (i, (buf, before)) in buffers.iter().enumerate() {
        check_unchanged(&read(upper, buf), before)
            .unwrap_or_else(|e| panic!("{tag}: buffer {i}: {e}"));
    }
}

/// 上の層のコピーの結果を `subgroup_sum_u32` に渡し、host の形と照らす。渡した入力の buffer を返す。
fn sum_u32_flow(upper: &UpperDevice<'_>, exec: &Exec<'_>) -> Buffer {
    let x: Vec<u32> = (0..N as u32).map(|i| i * 7 + 1).collect();
    let bytes: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut input = copy_through_upper(upper, std::slice::from_ref(&bytes))
        .pop()
        .expect("one copy");
    let mut expected = vec![0u32; N.div_ceil(256)];
    let host = exec.subgroup_sum_u32(
        None,
        N as u64,
        SubgroupSumU32Operands::Host {
            x: &x,
            out: &mut expected,
        },
    );
    let Ok(Outcome::Ran { report: host }) = host else {
        panic!("host subgroup_sum_u32: {host:?}");
    };
    let expected_bytes: Vec<u8> = expected.iter().flat_map(|v| v.to_le_bytes()).collect();
    let (mut out, _) = output(upper, expected_bytes.len());

    let r = exec.subgroup_sum_u32(
        None,
        N as u64,
        SubgroupSumU32Operands::Device {
            x: input.handle_mut(),
            out: out.handle_mut(),
        },
    );
    let Ok(Outcome::Ran { report }) = r else {
        panic!("device subgroup_sum_u32: {r:?}");
    };
    assert_cpu_report(report, host);
    check_written(&read(upper, &out), &expected_bytes, SENTINEL).expect("output");
    check_unchanged(&read(upper, &input), &bytes).expect("input");
    println!(
        "subgroup_sum_u32: route {:?}, out {expected:?}",
        report.route
    );
    out.destroy(upper);
    input
}

/// 上の層のコピーの結果を `f16_fma` に渡し、host の形と照らす。渡した入力の 3 つの buffer を返す。
fn f16_fma_flow(upper: &UpperDevice<'_>, exec: &Exec<'_>) -> Vec<Buffer> {
    // binary16 のビット列。a は 1.0 の近く、b は 2.0、c は 0.5 の近くの値。
    let a: Vec<u16> = (0..N as u16).map(|i| 0x3C00 + i % 64).collect();
    let b: Vec<u16> = vec![0x4000; N];
    let c: Vec<u16> = (0..N as u16).map(|i| 0x3800 + i % 32).collect();
    let columns: Vec<Vec<u8>> = [&a, &b, &c]
        .map(|col| col.iter().flat_map(|v| v.to_le_bytes()).collect())
        .to_vec();
    let mut inputs = copy_through_upper(upper, &columns);
    let mut expected = vec![0u16; N];
    let host = exec.f16_fma(
        None,
        N as u64,
        F16FmaOperands::Host {
            a: &a,
            b: &b,
            c: &c,
            out: &mut expected,
        },
    );
    let Ok(Outcome::Ran { report: host }) = host else {
        panic!("host f16_fma: {host:?}");
    };
    let expected_bytes: Vec<u8> = expected.iter().flat_map(|v| v.to_le_bytes()).collect();
    let (mut out, _) = output(upper, expected_bytes.len());

    let [da, db, dc] = inputs.as_mut_slice() else {
        panic!("three copies");
    };
    let r = exec.f16_fma(
        None,
        N as u64,
        F16FmaOperands::Device {
            a: da.handle_mut(),
            b: db.handle_mut(),
            c: dc.handle_mut(),
            out: out.handle_mut(),
        },
    );
    let Ok(Outcome::Ran { report }) = r else {
        panic!("device f16_fma: {r:?}");
    };
    assert_cpu_report(report, host);
    check_written(&read(upper, &out), &expected_bytes, SENTINEL).expect("output");
    for (buf, column) in inputs.iter().zip(&columns) {
        check_written(&read(upper, buf), column, 0).expect("input");
    }
    println!(
        "f16_fma: route {:?}, first out {:#06x}, last out {:#06x}",
        report.route,
        expected[0],
        expected[N - 1]
    );
    out.destroy(upper);
    inputs
}

fn cpu_exec<'d>(device: &'d dyn Device, op: OpId) -> Exec<'d> {
    Exec::new(device, CPU_ONLY).force_unsupported(op)
}

/// 2 つの操作の流れを 1 回ずつ通す。
fn both_flows(device: &dyn Device, upper: &UpperDevice<'_>) {
    sum_u32_flow(upper, &cpu_exec(device, OpId::SubgroupSumU32)).destroy(upper);
    for buf in f16_fma_flow(upper, &cpu_exec(device, OpId::F16Fma)) {
        buf.destroy(upper);
    }
}

#[test]
#[ignore = "requires a Metal device"]
fn the_upper_flow_feeds_the_exec_operation_on_one_device() {
    let device = device();
    let d = device.as_ref();
    let upper = UpperDevice::new(d);
    let upper_exec = upper.exec_with_default(CPU_ONLY);

    let mut x = sum_u32_flow(&upper, &cpu_exec(d, OpId::SubgroupSumU32));
    let x_before = read(&upper, &x);
    let (mut out, out_before) = output(&upper, N.div_ceil(256) * 4);
    let r = upper_exec.subgroup_sum_u32(
        None,
        N as u64,
        SubgroupSumU32Operands::Device {
            x: x.handle_mut(),
            out: out.handle_mut(),
        },
    );
    assert_refused(
        &upper,
        "subgroup_sum_u32",
        r,
        &[(&x, x_before), (&out, out_before)],
    );
    x.destroy(&upper);
    out.destroy(&upper);

    let mut inputs = f16_fma_flow(&upper, &cpu_exec(d, OpId::F16Fma));
    let before: Vec<Vec<u8>> = inputs.iter().map(|b| read(&upper, b)).collect();
    let (mut out, out_before) = output(&upper, N * 2);
    let [a, b, c] = inputs.as_mut_slice() else {
        panic!("three copies");
    };
    let r = upper_exec.f16_fma(
        None,
        N as u64,
        F16FmaOperands::Device {
            a: a.handle_mut(),
            b: b.handle_mut(),
            c: c.handle_mut(),
            out: out.handle_mut(),
        },
    );
    let mut watched: Vec<(&Buffer, Vec<u8>)> = inputs.iter().zip(before).collect();
    watched.push((&out, out_before));
    assert_refused(&upper, "f16_fma", r, &watched);
    for buf in inputs {
        buf.destroy(&upper);
    }
    out.destroy(&upper);

    both_flows(d, &upper);
}

#[test]
#[ignore = "requires a Metal device"]
fn a_recorded_dispatch_is_refused_at_submit_and_leaves_the_device_usable() {
    let device = device();
    let d = device.as_ref();
    let upper = UpperDevice::new(d);
    let compute = d.compute().expect("compute");
    let pipeline = ComputePipeline::create_checked(
        compute,
        PipelineInput::Msl {
            source: KERNEL,
            entry_point: "one_u32",
        },
        &BindingLayout::new(vec![0]),
        DECLARED,
        [1, 1, 1],
        Vec::new(),
    )
    .unwrap_or_else(|e| panic!("create pipeline: {e:?}"));
    let before = [SENTINEL; 16];
    let bound = buffer(&upper, &before);

    let queue = upper.queue();
    let entries = [BindGroupEntry {
        slot: 0,
        buffer: &bound,
        offset: 0,
    }];
    let group = BindGroup::new(&entries, &[]);
    let mut pass = queue
        .create_command_encoder()
        .begin_compute_pass()
        .set_pipeline(&pipeline)
        .set_bind_group(&group);
    assert_eq!(pass.dispatch_workgroups([1, 1, 1]), Ok(()));
    let submitted = queue.submit(pass.end().finish()).map(|_| ());
    assert!(
        matches!(
            submitted,
            Err(ContractError::Unsupported {
                op: "submit",
                backend: BackendKind::Metal,
            })
        ),
        "{submitted:?}"
    );
    println!("dispatch submit: {submitted:?}");
    check_unchanged(&read(&upper, &bound), &before).expect("bound buffer");

    both_flows(d, &upper);
    bound.destroy(&upper);
}
