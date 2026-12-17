//! 上の層の下-2 の窓口 `UpperExec` を作る関数と既定の opt-in の統合テスト（TASK-2398）。
//!
//! 呼び出しを記録する試験用の device の上で、既定の値と契約の呼び出しの記録を確かめる。

mod common;

use common::{Overrides, Recorder};
use fandhe_silicon_exec::OptIn;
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
