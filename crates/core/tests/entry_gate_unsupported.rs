//! 入口の無い操作が `admit_entry` で拒まれ、出力も下位の呼び出しも変わらないことを、
//! 公開のパスだけで確かめる（TASK-2740 のポインタ）。
//!
//! 5 つの領域を試験用の鍵と操作の名前で表し、小さな模擬の操作を表で回す。

use std::cell::Cell;
use std::sync::Arc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog, check_query_ex};
use fandhe_silicon_core::capability_table::{FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table};
use fandhe_silicon_core::entry_gate::{OperationEntry, ProbeOutcome, admit_entry};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};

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

#[test]
fn unsupported_entry_is_rejected_for_every_area_backend_and_reason() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            for (outcome, reason) in [
                (ProbeOutcome::NoApi, UnsupportedReason::NoApi),
                (ProbeOutcome::NotSupported, UnsupportedReason::NotSupported),
            ] {
                let caps = CapabilityTable::new().with(key, outcome.to_query());
                assert_eq!(
                    check_query_ex(&caps, key),
                    Ok(CapabilityQuery {
                        level: CapabilityLevel::Unsupported,
                        unsupported_reason: Some(reason),
                        evidence: None,
                    })
                );
                let mut mock = MockOp::new(&caps, backend);
                assert_eq!(
                    mock.run(&entry(op, key, CapabilityLevel::S2), &[]),
                    Err(ContractError::Unsupported { op, backend })
                );
                mock.assert_untouched(0);
            }
        }
    }
}

#[test]
fn key_without_a_row_is_rejected() {
    static EMPTY: [FeatureRow<CapabilityQuery>; 0] = [];
    for (op, key) in AREAS {
        let value = query_from_table(&EMPTY, key, |row| *row);
        assert_eq!(value, UNLISTED_FEATURE_QUERY);
        // 行を置かない表。どの鍵にも表が返した値を返す。
        let caps = CapabilityTable::new().with_default(value);
        assert_eq!(
            check_query_ex(&caps, key).map(|q| q.unsupported_reason),
            Ok(Some(UnsupportedReason::UnknownFeature))
        );
        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &[]),
                Err(ContractError::Unsupported { op, backend })
            );
            mock.assert_untouched(0);
        }
    }
}

#[test]
fn unsupported_requirement_is_insufficient_and_names_the_requirement() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let caps = CapabilityTable::new()
                .with(key, ProbeOutcome::Available.to_query())
                .with(REQUIREMENT, ProbeOutcome::NotSupported.to_query());
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &need_s2()),
                Err(ContractError::CapabilityInsufficient {
                    feature: REQUIREMENT,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::Unsupported,
                })
            );
            mock.assert_untouched(1);
        }
    }
}

#[test]
fn unsupported_entry_wins_over_an_unsupported_requirement() {
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let log = Arc::new(StepLog::new());
            let caps = CapabilityTable::new()
                .with(key, ProbeOutcome::NoApi.to_query())
                .with(REQUIREMENT, ProbeOutcome::NoApi.to_query())
                .with_log(log.clone());
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &need_s2()),
                Err(ContractError::Unsupported { op, backend })
            );
            mock.assert_untouched(0);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)]);
        }
    }
}

#[test]
fn available_entry_runs_the_lower_call_once() {
    for (op, key) in AREAS {
        for (value, required) in [
            (ProbeOutcome::Available.to_query(), CapabilityLevel::S2),
            (STATIC_S1, CapabilityLevel::S1),
        ] {
            let caps = CapabilityTable::new()
                .with(key, value)
                .with(REQUIREMENT, ProbeOutcome::Available.to_query());
            for backend in BACKENDS {
                for requirements in [&[][..], &need_s2()[..]] {
                    let mut mock = MockOp::new(&caps, backend);
                    assert_eq!(mock.run(&entry(op, key, required), requirements), Ok(()));
                    mock.assert_executed();
                }
            }
        }
    }
}

#[test]
fn entry_below_the_required_level_is_insufficient() {
    for (op, key) in AREAS {
        let caps = CapabilityTable::new().with(key, STATIC_S1);
        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend);
            assert_eq!(
                mock.run(&entry(op, key, CapabilityLevel::S2), &[]),
                Err(ContractError::CapabilityInsufficient {
                    feature: key,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::S1,
                })
            );
            mock.assert_untouched(1);
        }
    }
}
