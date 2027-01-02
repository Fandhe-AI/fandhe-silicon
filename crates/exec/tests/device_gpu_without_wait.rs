//! feature `native-blocking-wait` の無いビルドで、経路が `Route::Native`・`Route::GpuEmulated` に決まった
//! host の列の形の 4 つの操作が、入口の名前の `Unsupported` を返すことを確かめる（TASK-933）。

#![cfg(not(feature = "native-blocking-wait"))]

mod common;

use common::Scripted;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, CapabilityQuery};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_exec::{
    AtomicAddOperands, Exec, F16FmaOperands, OptIn, SubgroupSumF32Operands, SubgroupSumU32Operands,
};

fn unsupported<T>(op: &'static str) -> Result<T, ContractError> {
    Err(ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    })
}

#[test]
fn gpu_routes_are_unsupported_without_blocking_wait() {
    // `S2` は `Native`、`S0` は `GpuEmulated` に決まる。CPU を許す印でもやり直さない。
    for level in [CapabilityLevel::S2, CapabilityLevel::S0] {
        let dev = Scripted::answering(CapabilityQuery {
            level,
            unsupported_reason: None,
            evidence: None,
        });
        let exec = Exec::new(
            &dev,
            OptIn {
                allow_gpu_emulated: true,
                allow_cpu: true,
            },
        );

        let mut out = [7_u16; 2];
        let r = exec.f16_fma(
            None,
            2,
            F16FmaOperands::Host {
                a: &[1, 2],
                b: &[3, 4],
                c: &[5, 6],
                out: &mut out,
            },
        );
        assert_eq!(r.map(|_| ()), unsupported("f16_fma"));
        assert_eq!(out, [7; 2]);

        let mut out = [7_u32; 1];
        let r = exec.subgroup_sum_u32(
            None,
            2,
            SubgroupSumU32Operands::Host {
                x: &[1, 2],
                out: &mut out,
            },
        );
        assert_eq!(r.map(|_| ()), unsupported("subgroup_sum_u32"));
        assert_eq!(out, [7; 1]);

        let mut out = [7.0_f32; 1];
        let r = exec.subgroup_sum_f32(
            None,
            2,
            SubgroupSumF32Operands::Host {
                x: &[1.0, 2.0],
                out: &mut out,
            },
        );
        assert_eq!(r.map(|_| ()), unsupported("subgroup_sum_f32"));
        assert_eq!(out, [7.0; 1]);

        let mut out = [7.0_f32; 1];
        let r = exec.atomic_add(
            None,
            2,
            1,
            AtomicAddOperands::Host {
                x: &[1.0, 2.0],
                out: &mut out,
            },
        );
        assert_eq!(r.map(|_| ()), unsupported("atomic_add"));
        assert_eq!(out, [7.0; 1]);
        assert_eq!(dev.memory_calls(), 0);
        assert_eq!(dev.queue_calls(), 0);
    }
}
