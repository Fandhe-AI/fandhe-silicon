//! 経路が `Route::Native`・`Route::GpuEmulated` に決まった host の列の形の 4 つの操作の試験（TASK-933）。
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 偽のカーネルの口を持つ `common::memory_probe::MemoryProbe` を使い、GPU を要らない。

#![cfg(feature = "native-blocking-wait")]

mod common;

use common::memory_probe::{KernelScript, MemCall, MemoryProbe};
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::native_kernel::{NativeKernelOp, NativeKernelRequest, NativeKernelRoute};
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OpId, OptIn, Outcome, Route, SubgroupSumF32Operands,
    SubgroupSumU32Operands,
};

const OPS: [OpId; 4] = [
    OpId::F16Fma,
    OpId::SubgroupSumU32,
    OpId::SubgroupSumF32,
    OpId::AtomicAdd,
];
const ROUTES: [Route; 2] = [Route::Native, Route::GpuEmulated];

const fn level(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

/// `route` に決まる能力の値と印を持つ device と `Exec` の印。CPU も許し、やり直しが起きないことを見る。
fn probe_for(route: Route) -> (MemoryProbe, OptIn) {
    let probe = MemoryProbe::new();
    let query = match route {
        Route::Native => level(CapabilityLevel::S2),
        _ => level(CapabilityLevel::S0),
    };
    probe.set_query(query);
    let opt = OptIn {
        allow_gpu_emulated: true,
        allow_cpu: true,
    };
    (probe, opt)
}

fn marker_of(route: Route) -> u32 {
    match route {
        Route::Native => 0x4E,
        _ => 0x47,
    }
}

fn name(op: OpId) -> &'static str {
    match op {
        OpId::F16Fma => "f16_fma",
        OpId::SubgroupSumU32 => "subgroup_sum_u32",
        OpId::SubgroupSumF32 => "subgroup_sum_f32",
        _ => "atomic_add",
    }
}

/// host の形の 1 回の呼び出しの列。出力は呼ぶ前に番兵の値で埋める。
#[derive(Clone, Debug, PartialEq)]
enum Out {
    F16(Vec<u16>),
    U32(Vec<u32>),
    F32(Vec<f32>),
}

/// `op` を host の形で呼び、戻りの値と出力の列を返す。`n` は要素数、`m` は atomic の加算の出力の数。
fn call(exec: &Exec<'_>, op: OpId, n: usize, m: usize) -> (Result<Outcome, ContractError>, Out) {
    let blocks = n.div_ceil(256);
    match op {
        OpId::F16Fma => {
            let a: Vec<u16> = (0..n).map(|i| 0x0102 + i as u16).collect();
            let b: Vec<u16> = (0..n).map(|i| 0x0304 + i as u16).collect();
            let c: Vec<u16> = (0..n).map(|i| 0x0506 + i as u16).collect();
            let mut out = vec![0xBEEF_u16; n];
            let r = exec.f16_fma(
                None,
                n as u64,
                F16FmaOperands::Host {
                    a: &a,
                    b: &b,
                    c: &c,
                    out: &mut out,
                },
            );
            (r, Out::F16(out))
        }
        OpId::SubgroupSumU32 => {
            let x = vec![0x0102_0304_u32; n];
            let mut out = vec![7_u32; blocks];
            let r = exec.subgroup_sum_u32(
                None,
                n as u64,
                SubgroupSumU32Operands::Host {
                    x: &x,
                    out: &mut out,
                },
            );
            (r, Out::U32(out))
        }
        OpId::SubgroupSumF32 => {
            let x = vec![1.0_f32; n];
            let mut out = vec![7.0_f32; blocks];
            let r = exec.subgroup_sum_f32(
                None,
                n as u64,
                SubgroupSumF32Operands::Host {
                    x: &x,
                    out: &mut out,
                },
            );
            (r, Out::F32(out))
        }
        _ => {
            let x = vec![1.0_f32; n];
            let mut out = vec![7.0_f32; m];
            let r = exec.atomic_add(
                None,
                n as u64,
                m as u64,
                AtomicAddOperands::Host {
                    x: &x,
                    out: &mut out,
                },
            );
            (r, Out::F32(out))
        }
    }
}

/// `call` の番兵のままの出力。
fn untouched(op: OpId, n: usize, m: usize) -> Out {
    let blocks = n.div_ceil(256);
    match op {
        OpId::F16Fma => Out::F16(vec![0xBEEF; n]),
        OpId::SubgroupSumU32 => Out::U32(vec![7; blocks]),
        OpId::SubgroupSumF32 => Out::F32(vec![7.0; blocks]),
        _ => Out::F32(vec![7.0; m]),
    }
}

/// f32 の 2 操作の非正規化数の判定を先に済ませて覚えさせ、その呼び出しの記録を捨てる。
///
/// 偽の口が何も書かない間は、判定の出力は全部 0 になり、経路は変わらない。
fn hold_judgment(probe: &MemoryProbe, exec: &Exec<'_>, op: OpId, route: Route) {
    probe.set_kernels(KernelScript::default());
    assert_eq!(exec.query_route(op, None).unwrap().route, Some(route));
    probe.take_runs();
}

/// 記録した呼び出しを、名前と長さの字にする。転送の位置は全部 0。
fn shape(calls: &[MemCall]) -> Vec<String> {
    calls
        .iter()
        .map(|c| match c {
            MemCall::Upload {
                offset, byte_len, ..
            } => {
                assert_eq!(*offset, 0);
                format!("upload {byte_len}")
            }
            MemCall::Download {
                offset, byte_len, ..
            } => {
                assert_eq!(*offset, 0);
                format!("download {byte_len}")
            }
            MemCall::Other(op) => (*op).to_string(),
        })
        .collect()
}

/// 操作、n、m、偽の口が書く出力、期待の出力、期待の呼び出しの列。
type RunCase = (OpId, usize, usize, Vec<u8>, Out, Vec<&'static str>);

/// n、偽の口が書く出力（余りは 0 でない値）、期待の出力、期待の a の buffer の中身。
type OddCase = (usize, Vec<u8>, Vec<u16>, Vec<u8>);

#[test]
fn four_operations_run_once_on_both_routes() {
    let cases: [RunCase; 4] = [
        (
            OpId::F16Fma,
            2,
            0,
            vec![0x01, 0x3C, 0x02, 0x40],
            Out::F16(vec![0x3C01, 0x4002]),
            vec![
                "allocate",
                "allocate",
                "allocate",
                "allocate",
                "allocate",
                "upload 4",
                "upload 4",
                "upload 4",
                "upload 4",
                "upload 4",
                "run",
                "download 4",
                "download 4",
                "free",
                "free",
                "free",
                "free",
                "free",
            ],
        ),
        (
            OpId::SubgroupSumU32,
            2,
            0,
            vec![1, 2, 3, 4],
            Out::U32(vec![0x0403_0201]),
            vec![
                "allocate",
                "allocate",
                "allocate",
                "upload 8",
                "upload 4",
                "upload 4",
                "run",
                "download 4",
                "download 4",
                "free",
                "free",
                "free",
            ],
        ),
        (
            OpId::SubgroupSumF32,
            2,
            0,
            vec![0, 0, 0xC0, 0x3F],
            Out::F32(vec![1.5]),
            vec![
                "allocate",
                "allocate",
                "allocate",
                "upload 8",
                "upload 4",
                "upload 4",
                "run",
                "download 4",
                "download 4",
                "free",
                "free",
                "free",
            ],
        ),
        (
            OpId::AtomicAdd,
            3,
            2,
            vec![0, 0, 0xC0, 0x3F, 0, 0, 0x20, 0x40],
            Out::F32(vec![1.5, 2.5]),
            vec![
                "allocate",
                "allocate",
                "allocate",
                "upload 12",
                "upload 8",
                "upload 4",
                "run",
                "download 4",
                "download 8",
                "free",
                "free",
                "free",
            ],
        ),
    ];
    for route in ROUTES {
        for (op, n, m, output, expected, calls) in &cases {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            hold_judgment(&probe, &exec, *op, route);
            probe.set_kernels(KernelScript {
                output: output.clone(),
                marker: Some(marker_of(route)),
            });
            let ((r, out), recorded) = probe.record(|| call(&exec, *op, *n, *m));
            match r {
                Ok(Outcome::Ran { report }) => assert_eq!(report.route, Some(route)),
                other => panic!("{op:?} {route:?}: {other:?}"),
            }
            assert_eq!(&out, expected, "{op:?} {route:?}");
            assert_eq!(&shape(&recorded), calls, "{op:?} {route:?}");
            assert_eq!(probe.take_runs().len(), 1);
            assert_eq!(probe.live(), 0);
            assert_eq!(probe.queue_calls(), 0);
        }
    }
}

#[test]
fn kernels_receive_the_request_and_little_endian_inputs() {
    for (route, kernel_route) in [
        (Route::Native, NativeKernelRoute::Native),
        (Route::GpuEmulated, NativeKernelRoute::GpuEmulated),
    ] {
        let (probe, opt) = probe_for(route);
        let exec = Exec::new(&probe, opt);
        probe.set_kernels(KernelScript {
            output: Vec::new(),
            marker: Some(marker_of(route)),
        });
        assert!(call(&exec, OpId::F16Fma, 2, 0).0.is_ok());
        let runs = probe.take_runs();
        assert_eq!(
            runs[0].request,
            NativeKernelRequest {
                op: NativeKernelOp::F16Fma,
                route: kernel_route,
                n: 2,
                m: None,
            }
        );
        assert_eq!(
            runs[0].inputs,
            vec![
                vec![0x02, 0x01, 0x03, 0x01],
                vec![0x04, 0x03, 0x05, 0x03],
                vec![0x06, 0x05, 0x07, 0x05],
            ]
        );
        assert_eq!(runs[0].output, vec![0; 4]);
        assert_eq!(runs[0].marker, vec![0; 4]);
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        assert_eq!(runs[0].usages, vec![usage; 5]);
    }
}

#[test]
fn odd_f16_lengths_are_padded_to_the_transfer_unit() {
    let cases: [OddCase; 2] = [
        (
            1,
            vec![0x01, 0x3C, 0xAA, 0xAA],
            vec![0x3C01],
            vec![0x02, 0x01, 0, 0],
        ),
        (
            3,
            vec![0x01, 0x3C, 0x02, 0x40, 0x03, 0x42, 0xAA, 0xAA],
            vec![0x3C01, 0x4002, 0x4203],
            vec![0x02, 0x01, 0x03, 0x01, 0x04, 0x01, 0, 0],
        ),
    ];
    for route in ROUTES {
        for (n, output, expected, a) in &cases {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            probe.set_kernels(KernelScript {
                output: output.clone(),
                marker: Some(marker_of(route)),
            });
            let (r, out) = call(&exec, OpId::F16Fma, *n, 0);
            assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
            assert_eq!(out, Out::F16(expected.clone()));
            let runs = probe.take_runs();
            assert_eq!(runs[0].request.n, *n as u64);
            assert_eq!(&runs[0].inputs[0], a);
            assert_eq!(runs[0].output.len(), output.len());
            assert_eq!(probe.live(), 0);
        }
    }
}

#[test]
fn block_boundaries_and_output_counts() {
    for route in ROUTES {
        for (n, blocks) in [(1, 1), (255, 1), (256, 1), (257, 2)] {
            for op in [OpId::SubgroupSumU32, OpId::SubgroupSumF32] {
                let (probe, opt) = probe_for(route);
                let exec = Exec::new(&probe, opt);
                hold_judgment(&probe, &exec, op, route);
                let (output, expected) = match op {
                    OpId::SubgroupSumU32 => (
                        5_u32.to_le_bytes().repeat(blocks),
                        Out::U32(vec![5; blocks]),
                    ),
                    _ => (
                        2.0_f32.to_le_bytes().repeat(blocks),
                        Out::F32(vec![2.0; blocks]),
                    ),
                };
                probe.set_kernels(KernelScript {
                    output,
                    marker: Some(marker_of(route)),
                });
                let (r, out) = call(&exec, op, n, 0);
                assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
                assert_eq!(out, expected, "{op:?} n={n}");
                let runs = probe.take_runs();
                assert_eq!(runs[0].inputs[0].len(), n * 4);
                assert_eq!(runs[0].output.len(), blocks * 4);
            }
        }
        for m in [1, 64, 4096] {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            hold_judgment(&probe, &exec, OpId::AtomicAdd, route);
            probe.set_kernels(KernelScript {
                output: 2.0_f32.to_le_bytes().repeat(m),
                marker: Some(marker_of(route)),
            });
            let (r, out) = call(&exec, OpId::AtomicAdd, 3, m);
            assert!(matches!(r, Ok(Outcome::Ran { .. })), "{r:?}");
            assert_eq!(out, Out::F32(vec![2.0; m]));
            let runs = probe.take_runs();
            assert_eq!(runs[0].request.m, Some(m as u64));
            assert_eq!(runs[0].output.len(), m * 4);
        }
    }
}

#[test]
fn every_failing_call_frees_buffers_and_keeps_the_output() {
    let injected = ContractError::BackendFailure {
        op: "injected",
        backend: BackendKind::Vulkan,
        detail: "injected".to_string(),
    };
    for route in ROUTES {
        for op in OPS {
            let (n, m) = (3, 2);
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            hold_judgment(&probe, &exec, op, route);
            probe.set_kernels(KernelScript {
                output: Vec::new(),
                marker: Some(marker_of(route)),
            });
            let ((r, _), calls) = probe.record(|| call(&exec, op, n, m));
            assert!(r.is_ok(), "{r:?}");
            for (k, failed) in calls.iter().enumerate() {
                probe.fail_at(k, injected.clone());
                let ((r, out), _) = probe.record(|| call(&exec, op, n, m));
                if *failed == MemCall::Other("free") {
                    assert!(r.is_ok(), "{op:?} call {k}: {r:?}");
                } else {
                    assert_eq!(r, Err(injected.clone()), "{op:?} call {k}");
                    assert_eq!(out, untouched(op, n, m), "{op:?} call {k}");
                }
                assert_eq!(probe.live(), 0, "{op:?} call {k}");
            }
        }
    }
}

#[test]
fn run_error_is_returned_without_another_route() {
    let refused = ContractError::Unsupported {
        op: "submit",
        backend: BackendKind::Vulkan,
    };
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            hold_judgment(&probe, &exec, op, route);
            let ((r, _), calls) = probe.record(|| call(&exec, op, 3, 2));
            assert!(r.is_err(), "the fake kernel writes no marker");
            let run = calls
                .iter()
                .position(|c| *c == MemCall::Other("run"))
                .unwrap();
            probe.fail_at(run, refused.clone());
            let ((r, out), _) = probe.record(|| call(&exec, op, 3, 2));
            assert_eq!(r, Err(refused.clone()));
            assert_eq!(out, untouched(op, 3, 2));
            assert_eq!(probe.live(), 0);
        }
    }
}

#[test]
fn a_missing_or_wrong_marker_is_a_backend_failure() {
    for route in ROUTES {
        let other = match route {
            Route::Native => 0x47,
            _ => 0x4E,
        };
        for op in OPS {
            for marker in [None, Some(other)] {
                let (probe, opt) = probe_for(route);
                let exec = Exec::new(&probe, opt);
                hold_judgment(&probe, &exec, op, route);
                probe.set_kernels(KernelScript {
                    output: vec![1; 4],
                    marker,
                });
                let (r, out) = call(&exec, op, 2, 1);
                match r {
                    Err(ContractError::BackendFailure { op: got, .. }) => {
                        assert_eq!(got, name(op));
                    }
                    unexpected => panic!("{op:?} {route:?}: {unexpected:?}"),
                }
                assert_eq!(out, untouched(op, 2, 1), "{op:?} {route:?}");
                assert_eq!(probe.live(), 0);
            }
        }
    }
}

#[test]
fn a_short_readback_is_a_backend_failure() {
    for route in ROUTES {
        let (probe, opt) = probe_for(route);
        let exec = Exec::new(&probe, opt);
        probe.set_kernels(KernelScript {
            output: Vec::new(),
            marker: Some(marker_of(route)),
        });
        // 印の 4 バイトはそのままで、8 バイトの出力の読み戻しだけが短くなる。
        probe.set_readback_len(4);
        let ((r, out), _) = probe.record(|| call(&exec, OpId::F16Fma, 3, 0));
        assert!(matches!(
            r,
            Err(ContractError::BackendFailure {
                op: "download_blocking",
                ..
            })
        ));
        assert_eq!(out, untouched(OpId::F16Fma, 3, 0));
        assert_eq!(probe.live(), 0);
    }
}

#[test]
fn a_device_without_native_kernels_is_not_touched() {
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            // 判定を求める f32 の 2 操作は、判定の所で同じ値になる。CPU を許す印でもやり直さない。
            let ((r, out), calls) = probe.record(|| call(&exec, op, 3, 2));
            assert_eq!(
                r,
                Err(ContractError::Unsupported {
                    op: name(op),
                    backend: BackendKind::Vulkan,
                })
            );
            assert_eq!(out, untouched(op, 3, 2));
            assert!(calls.is_empty(), "{op:?}: {calls:?}");
        }
    }
}

#[test]
fn a_rounded_length_over_the_limit_returns_the_allocation_error() {
    for route in ROUTES {
        // n = 3 の f16 は 6 バイトで入口の検査を通るが、確保は 4 の倍数の 8 バイトになる。
        let (mut probe, opt) = probe_for(route);
        probe.set_max_buffer_bytes(6);
        let exec = Exec::new(&probe, opt);
        probe.set_kernels(KernelScript {
            output: Vec::new(),
            marker: Some(marker_of(route)),
        });
        let ((r, out), calls) = probe.record(|| call(&exec, OpId::F16Fma, 3, 0));
        match r {
            Err(ContractError::InvalidArgument(msg)) => {
                assert_eq!(msg, "allocation size (8) exceeds max_buffer_bytes (6)");
            }
            unexpected => panic!("{route:?}: {unexpected:?}"),
        }
        assert_eq!(shape(&calls), vec!["allocate"]);
        assert_eq!(out, untouched(OpId::F16Fma, 3, 0));
        assert_eq!(probe.live(), 0);
    }
}
