//! 能力の問合せの取得の失敗（`S0`）が、確かめた非対応とも段階の不足とも別のエラーで
//! `admit_entry` に拒まれることを、公開のパスだけで確かめる（TASK-2740 のポインタ）。
//!
//! 5 つの領域を試験用の鍵と操作の名前で表し、小さな模擬の操作を表で回す。
//! 内側の表は `S2` で組み、差し込みが無ければ通る対照を各試験に置く。

use std::cell::Cell;
use std::sync::Arc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::capability_rule::{
    CapabilityTable, Step, StepLog, check_query, check_query_ex, query_after_acquire,
};
use fandhe_silicon_core::entry_gate::{OperationEntry, ProbeOutcome, admit_entry};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

const BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

/// 5 つの領域の操作の名前と入口の鍵。
const AREAS: [(&str, FeatureId); 5] = [
    ("matmul", FeatureId("feature:test-matmul")),
    ("matrix_kernel", FeatureId("feature:test-matrix-kernel")),
    ("nd_resource", FeatureId("feature:test-nd-resource")),
    (
        "inference_device",
        FeatureId("feature:test-inference-device"),
    ),
    ("complex_op", FeatureId("feature:test-complex-op")),
];

/// 名指しの要求の鍵。
const REQUIREMENT: FeatureId = FeatureId("feature:test-requirement");

/// 静的な表で使えると分かった値。
const STATIC_S1: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S1,
    unsupported_reason: None,
    evidence: Some(CapabilityEvidence::StaticVendorTable),
};

/// 操作の前から出力に入っているバイト列。
const BEFORE: [u8; 4] = [0xA5, 0x5A, 0xC3, 0x3C];
/// 通った操作が出力に書くバイト列。
const WRITTEN: [u8; 4] = [1, 2, 3, 4];

/// 模擬の操作。`admit_entry` を通った後だけ、下位の呼び出しを数えて出力を書く。
struct MockOp<'a> {
    caps: &'a dyn Capabilities,
    backend: BackendKind,
    output: Vec<u8>,
    lower_calls: u32,
    argument_checks: Cell<u32>,
}

impl<'a> MockOp<'a> {
    fn new(caps: &'a dyn Capabilities, backend: BackendKind) -> Self {
        Self {
            caps,
            backend,
            output: BEFORE.to_vec(),
            lower_calls: 0,
            argument_checks: Cell::new(0),
        }
    }

    fn run(
        &mut self,
        entry: &OperationEntry,
        requirements: &[Requirement],
    ) -> Result<(), ContractError> {
        admit_entry(None, self.caps, self.backend, entry, || {
            self.argument_checks.set(self.argument_checks.get() + 1);
            Ok(requirements.to_vec())
        })?;
        self.lower_calls += 1;
        self.output.copy_from_slice(&WRITTEN);
        Ok(())
    }

    /// 拒まれた操作が、出力も下位の呼び出しも変えていないことを見る。
    #[track_caller]
    fn assert_untouched(&self, argument_checks: u32) {
        assert_eq!(self.output, BEFORE);
        assert_eq!(self.lower_calls, 0);
        assert_eq!(self.argument_checks.get(), argument_checks);
    }

    /// 通った操作が、下位を 1 回呼んで出力を書いたことを見る。
    #[track_caller]
    fn assert_executed(&self) {
        assert_eq!(self.output, WRITTEN);
        assert_eq!(self.lower_calls, 1);
        assert_eq!(self.argument_checks.get(), 1);
    }
}

fn entry(op: &'static str, feature: FeatureId, required: CapabilityLevel) -> OperationEntry {
    OperationEntry {
        op,
        feature,
        required,
    }
}

fn need_s2() -> [Requirement; 1] {
    [Requirement {
        feature: REQUIREMENT,
        required: CapabilityLevel::S2,
    }]
}

/// 全部の鍵が `S2` で使える表。ログを渡すと機能の読み出しを数える。
fn available_table(log: &Arc<StepLog>) -> CapabilityTable {
    CapabilityTable::new()
        .with_default(ProbeOutcome::Available.to_query())
        .with_log(log.clone())
}

#[test]
fn query_failure_gives_s0_and_blocks_every_area() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            for required in [CapabilityLevel::S1, CapabilityLevel::S2] {
                let log = Arc::new(StepLog::new());
                let failing =
                    FaultInjecting::new(available_table(&log), FaultScript::CapabilityQueryFails);
                assert_eq!(failing.query(key), CapabilityLevel::S0);
                assert_eq!(
                    check_query_ex(&failing, key),
                    Ok(CapabilityQuery {
                        level: CapabilityLevel::S0,
                        unsupported_reason: None,
                        evidence: None,
                    })
                );
                let mut mock = MockOp::new(&failing, backend);
                assert_eq!(
                    mock.run(&entry(op, key, required), &need_s2()),
                    Err(ContractError::CapabilityInsufficient {
                        feature: key,
                        required,
                        actual: CapabilityLevel::S0,
                    })
                );
                mock.assert_untouched(1);
                assert_eq!(log.read_count(), 0);

                // 対照: 差し込まなければ同じ表と操作は通る。
                let log = Arc::new(StepLog::new());
                let plain = FaultInjecting::new(available_table(&log), FaultScript::PassThrough);
                let mut mock = MockOp::new(&plain, backend);
                assert_eq!(mock.run(&entry(op, key, required), &need_s2()), Ok(()));
                mock.assert_executed();
            }
        }
    }
}

#[test]
fn query_failure_differs_from_unsupported_and_from_a_level_shortage() {
    let (op, key) = AREAS[0];
    let backend = BackendKind::Metal;
    let e = entry(op, key, CapabilityLevel::S2);

    let unsupported = CapabilityTable::new()
        .with(key, ProbeOutcome::NoApi.to_query())
        .with(REQUIREMENT, ProbeOutcome::NotSupported.to_query());
    let mut a = MockOp::new(&unsupported, backend);
    let err_a = a.run(&e, &need_s2()).unwrap_err();
    assert_eq!(err_a, ContractError::Unsupported { op, backend });
    a.assert_untouched(0);

    let log = Arc::new(StepLog::new());
    let failing = FaultInjecting::new(available_table(&log), FaultScript::CapabilityQueryFails);
    let mut b = MockOp::new(&failing, backend);
    let err_b = b.run(&e, &need_s2()).unwrap_err();
    assert!(matches!(
        err_b,
        ContractError::CapabilityInsufficient {
            actual: CapabilityLevel::S0,
            ..
        }
    ));
    b.assert_untouched(1);

    let short = CapabilityTable::new().with(key, STATIC_S1);
    let mut c = MockOp::new(&short, backend);
    let err_c = c.run(&e, &need_s2()).unwrap_err();
    assert!(matches!(
        err_c,
        ContractError::CapabilityInsufficient {
            actual: CapabilityLevel::S1,
            ..
        }
    ));
    c.assert_untouched(1);

    assert_ne!(err_a, err_b);
    assert_ne!(err_b, err_c);
}

#[test]
fn overridden_requirement_s0_names_the_requirement() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let make = |script| {
                let log = Arc::new(StepLog::new());
                let inner = CapabilityTable::new()
                    .with(key, ProbeOutcome::Available.to_query())
                    .with(REQUIREMENT, ProbeOutcome::Available.to_query())
                    .with_log(log.clone());
                (FaultInjecting::new(inner, script), log)
            };
            let (caps, log) = make(FaultScript::CapabilityOverride {
                feature: REQUIREMENT,
                query: ProbeOutcome::Failed.to_query(),
            });
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &need_s2()),
                Err(ContractError::CapabilityInsufficient {
                    feature: REQUIREMENT,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::S0,
                })
            );
            mock.assert_untouched(1);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)]);

            // 対照: 差し替えなければ通る。
            let (caps, _) = make(FaultScript::PassThrough);
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &need_s2()),
                Ok(())
            );
            mock.assert_executed();
        }
    }
}

/// 取得した問合せの値を、その段階の行として持つ表。
fn table_of_level(key: FeatureId, level: CapabilityLevel) -> CapabilityTable {
    CapabilityTable::new().with(
        key,
        CapabilityQuery {
            level,
            unsupported_reason: None,
            evidence: None,
        },
    )
}

fn acquire_failure() -> ContractError {
    ContractError::DeviceUnavailable("test".into())
}

#[test]
fn enumerate_or_acquire_failure_blocks_the_operation() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let log = Arc::new(StepLog::new());
            let l = &log;
            let enumerate_failed = query_after_acquire::<CapabilityTable, _, _>(
                || Err(acquire_failure()),
                || {
                    l.push(Step::RequestDevice);
                    Ok(CapabilityTable::new())
                },
                key,
            );
            let acquire_failed = query_after_acquire::<CapabilityTable, _, _>(
                || Ok(()),
                || Err(acquire_failure()),
                key,
            );
            assert_eq!(log.steps(), Vec::<Step>::new());
            assert_eq!(log.read_count(), 0);

            for level in [enumerate_failed, acquire_failed] {
                assert_eq!(level, CapabilityLevel::S0);
                let caps = table_of_level(key, level);
                let mut mock = MockOp::new(&caps, backend);
                assert_eq!(
                    mock.run(&entry(op, key, CapabilityLevel::S2), &[]),
                    Err(ContractError::CapabilityInsufficient {
                        feature: key,
                        required: CapabilityLevel::S2,
                        actual: CapabilityLevel::S0,
                    })
                );
                mock.assert_untouched(1);
            }

            // 対照: 両方成功なら読んだ段階が返り、操作は通る。
            let acquired = query_after_acquire(
                || Ok(()),
                || Ok(available_table(&Arc::new(StepLog::new()))),
                key,
            );
            assert_eq!(acquired, CapabilityLevel::S2);
            let caps = table_of_level(key, acquired);
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(mock.run(&entry(op, key, CapabilityLevel::S2), &[]), Ok(()));
            mock.assert_executed();
        }
    }
}

#[test]
fn probe_outcomes_map_to_values_that_follow_the_query_rules() {
    let key = AREAS[0].1;
    assert_eq!(
        ProbeOutcome::Available.to_query(),
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    );
    for (outcome, reason) in [
        (ProbeOutcome::NoApi, UnsupportedReason::NoApi),
        (ProbeOutcome::NotSupported, UnsupportedReason::NotSupported),
    ] {
        assert_eq!(
            outcome.to_query(),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(reason),
                evidence: None,
            }
        );
    }
    let failed = ProbeOutcome::Failed.to_query();
    assert_eq!(
        failed,
        CapabilityQuery {
            level: CapabilityLevel::S0,
            unsupported_reason: None,
            evidence: None,
        }
    );
    assert_ne!(failed.level, CapabilityLevel::Unsupported);
    for outcome in [
        ProbeOutcome::Available,
        ProbeOutcome::NoApi,
        ProbeOutcome::NotSupported,
        ProbeOutcome::Failed,
    ] {
        assert_eq!(check_query(key, outcome.to_query()), Ok(()));
    }
}
