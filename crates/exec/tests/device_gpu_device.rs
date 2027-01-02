//! 経路が `Route::Native`・`Route::GpuEmulated` に決まった device の buffer の形の 4 つの操作の試験（TASK-933）。
//! feature `native-blocking-wait` のビルドにだけ在る（`Cargo.toml` の `[[test]]`）。
//! 偽のカーネルの口を持つ `common::memory_probe::MemoryProbe` を使い、GPU を要らない。

#![cfg(feature = "native-blocking-wait")]

mod common;

use common::memory_probe::{KernelScript, MemCall, MemoryProbe};
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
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

/// `route` に決まる能力の値を持つ device と `Exec` の印。CPU も許し、やり直しが起きないことを見る。
fn probe_for(route: Route) -> (MemoryProbe, OptIn) {
    let probe = MemoryProbe::new();
    probe.set_query(CapabilityQuery {
        level: match route {
            Route::Native => CapabilityLevel::S2,
            _ => CapabilityLevel::S0,
        },
        unsupported_reason: None,
        evidence: None,
    });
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

/// 入力の buffer の数。
fn inputs_of(op: OpId) -> usize {
    match op {
        OpId::F16Fma => 3,
        _ => 1,
    }
}

/// 16 バイトの buffer を入力の数と出力の分だけ作る。入力は 1・2・3、出力は 9 で埋める。
fn buffers(probe: &MemoryProbe, op: OpId) -> Vec<BufferHandle> {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let mut all: Vec<BufferHandle> = (1..=inputs_of(op))
        .map(|i| probe.buffer(usage, &[i as u8; 16]))
        .collect();
    all.push(probe.buffer(usage, &[9; 16]));
    all
}

/// `op` を device の形で呼ぶ。`bufs` は入力の並びの後に出力。n は 3、atomic の加算の m は 2。
fn call(exec: &Exec<'_>, op: OpId, bufs: &mut [BufferHandle]) -> Result<Outcome, ContractError> {
    match (op, bufs) {
        (OpId::F16Fma, [a, b, c, out]) => {
            exec.f16_fma(None, 3, F16FmaOperands::Device { a, b, c, out })
        }
        (OpId::SubgroupSumU32, [x, out]) => {
            exec.subgroup_sum_u32(None, 3, SubgroupSumU32Operands::Device { x, out })
        }
        (OpId::SubgroupSumF32, [x, out]) => {
            exec.subgroup_sum_f32(None, 3, SubgroupSumF32Operands::Device { x, out })
        }
        (OpId::AtomicAdd, [x, out]) => {
            exec.atomic_add(None, 3, 2, AtomicAddOperands::Device { x, out })
        }
        _ => panic!("buffer count does not match {op:?}"),
    }
}

/// f32 の 2 操作の非正規化数の判定を先に済ませて覚えさせる。偽の口が何も書かない間は経路が変わらない。
fn hold_judgment(probe: &MemoryProbe, exec: &Exec<'_>, op: OpId, route: Route) {
    probe.set_kernels(KernelScript::default());
    if matches!(op, OpId::SubgroupSumF32 | OpId::AtomicAdd) {
        assert_eq!(exec.query_route(op, None).unwrap().route, Some(route));
    }
    probe.take_runs();
}

#[test]
fn four_operations_run_on_the_given_buffers() {
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            let mut bufs = buffers(&probe, op);
            hold_judgment(&probe, &exec, op, route);
            probe.set_kernels(KernelScript {
                output: vec![5; 8],
                marker: Some(marker_of(route)),
            });
            let (r, calls) = probe.record(|| call(&exec, op, &mut bufs));
            match r {
                Ok(Outcome::Ran { report }) => assert_eq!(report.route, Some(route)),
                other => panic!("{op:?} {route:?}: {other:?}"),
            }
            // 確保・書き込み・読み戻し・解放は印の 1 つだけで、全部同じ buffer。
            let [
                MemCall::Other("allocate"),
                MemCall::Upload {
                    buffer: zeroed,
                    offset: 0,
                    byte_len: 4,
                },
                MemCall::Other("run"),
                MemCall::Download {
                    buffer: read,
                    offset: 0,
                    byte_len: 4,
                },
                MemCall::Other("free"),
            ] = calls.as_slice()
            else {
                panic!("{op:?} {route:?}: {calls:?}");
            };
            assert_eq!(zeroed, read);
            assert!(bufs.iter().all(|b| b.__backend_id() != *zeroed));
            let runs = probe.take_runs();
            assert_eq!(runs.len(), 1);
            let expected_inputs: Vec<Vec<u8>> =
                (1..=inputs_of(op)).map(|i| vec![i as u8; 16]).collect();
            assert_eq!(runs[0].inputs, expected_inputs);
            assert_eq!(runs[0].marker, vec![0; 4]);
            let mut written = vec![9; 16];
            written[..8].fill(5);
            assert_eq!(probe.contents(&bufs[inputs_of(op)]), written);
            assert_eq!(probe.live(), 0);
            assert_eq!(probe.queue_calls(), 0);
        }
    }
}

#[test]
fn rejections_of_the_lower_layer_are_returned() {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            hold_judgment(&probe, &exec, op, route);
            probe.set_kernels(KernelScript {
                output: vec![5; 8],
                marker: Some(marker_of(route)),
            });
            let out_at = inputs_of(op);
            let refused = |bufs: &mut Vec<BufferHandle>| {
                let r = call(&exec, op, bufs);
                assert!(probe.take_runs().is_empty());
                assert_eq!(probe.live(), 0);
                r
            };

            // 別の device の buffer。
            let other = MemoryProbe::new();
            let mut bufs = buffers(&probe, op);
            bufs[0] = other.buffer(usage, &[1; 16]);
            assert_eq!(
                refused(&mut bufs).map(|_| ()),
                Err(ContractError::DeviceMismatch),
                "{op:?}"
            );

            // 出力と入力が同じ buffer（背後実装向けの口で同じ buffer を指す値を 2 つ作る）。
            let mut bufs = buffers(&probe, op);
            let first = &bufs[0];
            bufs[out_at] = BufferHandle::__backend_new(
                first.__backend_generation(),
                first.__backend_id(),
                first.__backend_device_id(),
                first.size(),
                first.usage(),
            );
            match refused(&mut bufs) {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert_eq!(msg, "output buffer is also an input buffer");
                }
                unexpected => panic!("{op:?}: {unexpected:?}"),
            }

            // 短い入力と短い出力。
            for (at, message) in [
                (0, "input buffer is smaller than the input"),
                (out_at, "output buffer is smaller than the output"),
            ] {
                let mut bufs = buffers(&probe, op);
                bufs[at] = probe.buffer(usage, &[1; 2]);
                match refused(&mut bufs) {
                    Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, message),
                    unexpected => panic!("{op:?}: {unexpected:?}"),
                }
            }
        }
    }
}

#[test]
fn odd_f16_length_is_passed_as_is() {
    for route in ROUTES {
        let (probe, opt) = probe_for(route);
        let exec = Exec::new(&probe, opt);
        let mut bufs = buffers(&probe, OpId::F16Fma);
        probe.set_kernels(KernelScript {
            output: Vec::new(),
            marker: Some(marker_of(route)),
        });
        assert!(call(&exec, OpId::F16Fma, &mut bufs).is_ok());
        assert_eq!(probe.take_runs()[0].request.n, 3);
    }
}

#[test]
fn every_failing_call_frees_the_marker() {
    let injected = ContractError::BackendFailure {
        op: "injected",
        backend: BackendKind::Vulkan,
        detail: "injected".to_string(),
    };
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            let mut bufs = buffers(&probe, op);
            hold_judgment(&probe, &exec, op, route);
            probe.set_kernels(KernelScript {
                output: Vec::new(),
                marker: Some(marker_of(route)),
            });
            let (r, calls) = probe.record(|| call(&exec, op, &mut bufs));
            assert!(r.is_ok(), "{r:?}");
            for (k, failed) in calls.iter().enumerate() {
                probe.fail_at(k, injected.clone());
                let (r, _) = probe.record(|| call(&exec, op, &mut bufs));
                if *failed == MemCall::Other("free") {
                    assert!(r.is_ok(), "{op:?} call {k}: {r:?}");
                } else {
                    assert_eq!(r, Err(injected.clone()), "{op:?} call {k}");
                }
                assert_eq!(probe.live(), 0, "{op:?} call {k}");
            }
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
                let mut bufs = buffers(&probe, op);
                hold_judgment(&probe, &exec, op, route);
                probe.set_kernels(KernelScript {
                    output: Vec::new(),
                    marker,
                });
                match call(&exec, op, &mut bufs) {
                    Err(ContractError::BackendFailure { op: got, .. }) => {
                        assert_eq!(got, name(op));
                    }
                    unexpected => panic!("{op:?} {route:?}: {unexpected:?}"),
                }
                assert_eq!(probe.live(), 0);
            }
        }
    }
}

#[test]
fn a_device_without_native_kernels_is_not_touched() {
    for route in ROUTES {
        for op in OPS {
            let (probe, opt) = probe_for(route);
            let exec = Exec::new(&probe, opt);
            let mut bufs = buffers(&probe, op);
            let (r, calls) = probe.record(|| call(&exec, op, &mut bufs));
            assert_eq!(
                r,
                Err(ContractError::Unsupported {
                    op: name(op),
                    backend: BackendKind::Vulkan,
                })
            );
            assert!(calls.is_empty(), "{op:?}: {calls:?}");
        }
    }
}
