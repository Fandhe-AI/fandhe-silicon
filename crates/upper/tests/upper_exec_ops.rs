//! 上の層の下-2 の窓口 `UpperExec` を作る関数と既定の opt-in の統合テスト（TASK-2398）。
//!
//! 呼び出しを記録する試験用の device の上で、既定の値と契約の呼び出しの記録、CPU の経路の操作の出力を確かめる。

mod common;

use common::{Overrides, Recorder};
use fandhe_silicon_exec::{
    AtomicAddOperands, F16FmaOperands, OpId, OptIn, Outcome, Route, SubgroupSumF32Operands,
    SubgroupSumU32Operands,
};
use fandhe_silicon_upper::UpperDevice;

const COMBOS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

fn opt_in(g: bool, c: bool) -> OptIn {
    OptIn {
        allow_gpu_emulated: g,
        allow_cpu: c,
    }
}

// UPPER-43
#[test]
fn exec_denies_by_default() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    assert_eq!(
        exec.default_opt_in(),
        OptIn {
            allow_gpu_emulated: false,
            allow_cpu: false
        }
    );
    assert_eq!(exec.default_opt_in(), OptIn::default());
}

#[test]
fn exec_with_default_keeps_the_given_value() {
    let rec = Recorder::new(Overrides::default());
    let dev = UpperDevice::new(&rec);
    let execs: Vec<_> = COMBOS
        .iter()
        .map(|&(g, c)| dev.exec_with_default(opt_in(g, c)))
        .collect();
    for (exec, &(g, c)) in execs.iter().zip(COMBOS.iter()) {
        assert_eq!(exec.default_opt_in(), opt_in(g, c));
    }
}

#[test]
fn creating_exec_calls_no_contract_operation() {
    let rec = Recorder::new(Overrides::default());
    let dev = UpperDevice::new(&rec);
    let _ = dev.exec().default_opt_in();
    for &(g, c) in &COMBOS {
        let _ = dev.exec_with_default(opt_in(g, c)).default_opt_in();
    }
    assert!(rec.calls().is_empty());
}

fn assert_ran_on_cpu(
    outcome: Result<Outcome, fandhe_silicon_core::error::ContractError>,
    op: OpId,
) {
    match outcome {
        Ok(Outcome::Ran { report }) => {
            assert_eq!(report.op, op);
            assert_eq!(report.route, Some(Route::Cpu));
        }
        other => panic!("expected Ran, got {other:?}"),
    }
}

#[test]
fn cpu_route_operations_write_the_expected_values() {
    let rec = Recorder::new(Overrides::default());
    let exec = UpperDevice::new(&rec).exec();
    let only_cpu = Some(opt_in(false, true));

    let mut out = [0xFFFFu16; 2];
    let r = exec.f16_fma(
        only_cpu,
        2,
        F16FmaOperands::Host {
            a: &[0x3C00, 0x4000],
            b: &[0x4000, 0x4200],
            c: &[0x3C00, 0x3C00],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::F16Fma);
    assert_eq!(out, [0x4200, 0x4700]);

    let mut out = [u32::MAX];
    let r = exec.subgroup_sum_u32(
        only_cpu,
        3,
        SubgroupSumU32Operands::Host {
            x: &[1, 2, 4],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::SubgroupSumU32);
    assert_eq!(out, [7]);

    let mut out = [-1.0f32];
    let r = exec.subgroup_sum_f32(
        only_cpu,
        3,
        SubgroupSumF32Operands::Host {
            x: &[1.0, 2.5, 4.0],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::SubgroupSumF32);
    assert_eq!(out, [7.5]);

    let mut out = [-1.0f32; 2];
    let r = exec.atomic_add(
        only_cpu,
        5,
        2,
        AtomicAddOperands::Host {
            x: &[1.0, 2.0, 3.0, 4.0, 5.0],
            out: &mut out,
        },
    );
    assert_ran_on_cpu(r, OpId::AtomicAdd);
    assert_eq!(out, [9.0, 6.0]);
}
