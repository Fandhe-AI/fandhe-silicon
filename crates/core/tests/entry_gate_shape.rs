//! 形の不一致・大きさの不足・あふれが `admit_entry` で `InvalidArgument` として拒まれ、
//! 出力も下位の呼び出しも変わらないことを、公開のパスだけで確かめる（TASK-2740 のポインタ）。
//!
//! 5 つの領域を試験用の鍵と操作の名前で表し、小さな模擬の操作を表で回す。
//! どの「拒む」行にも、その原因だけを直すと通る対照を置く。

use std::cell::Cell;
use std::sync::Arc;

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::complex::Complex32;
use fandhe_silicon_core::entry_gate::{OperationEntry, ProbeOutcome, admit_entry};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::shape_check::{
    StridedRegion, validate_extents_match, validate_inner_dimension, validate_strided_region,
};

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

/// 模擬の device の識別子。
const DEVICE_ID: u64 = 1;

/// 操作の前から出力に入っているバイト。
const BEFORE_BYTE: u8 = 0xA5;
/// 通った操作が出力に書くバイト。
const WRITTEN_BYTE: u8 = 0x5A;

/// 模擬の操作。`admit_entry` を通った後だけ、下位の呼び出しを数えて出力を書く。
struct MockOp<'a> {
    caps: &'a dyn Capabilities,
    backend: BackendKind,
    output: Vec<u8>,
    lower_calls: u32,
    argument_checks: Cell<u32>,
}

impl<'a> MockOp<'a> {
    fn new(caps: &'a dyn Capabilities, backend: BackendKind, output_len: usize) -> Self {
        Self {
            caps,
            backend,
            output: vec![BEFORE_BYTE; output_len],
            lower_calls: 0,
            argument_checks: Cell::new(0),
        }
    }

    /// `check` は引数と形の照らし。通れば要求 1 件を返す。
    fn run(
        &mut self,
        lost: Option<u64>,
        entry: &OperationEntry,
        check: impl FnOnce() -> Result<(), ContractError>,
    ) -> Result<(), ContractError> {
        admit_entry(lost, self.caps, self.backend, entry, || {
            self.argument_checks.set(self.argument_checks.get() + 1);
            check()?;
            Ok(need_s2().to_vec())
        })?;
        self.lower_calls += 1;
        self.output.fill(WRITTEN_BYTE);
        Ok(())
    }

    /// 拒まれた操作が、出力も下位の呼び出しも変えていないことを見る。
    #[track_caller]
    fn assert_untouched(&self, argument_checks: u32) {
        assert!(self.output.iter().all(|&b| b == BEFORE_BYTE));
        assert_eq!(self.lower_calls, 0);
        assert_eq!(self.argument_checks.get(), argument_checks);
    }

    /// 通った操作が、下位を 1 回呼んで出力を書いたことを見る。
    #[track_caller]
    fn assert_executed(&self) {
        assert!(self.output.iter().all(|&b| b == WRITTEN_BYTE));
        assert_eq!(self.lower_calls, 1);
        assert_eq!(self.argument_checks.get(), 1);
    }
}

fn entry(op: &'static str, feature: FeatureId) -> OperationEntry {
    OperationEntry {
        op,
        feature,
        required: CapabilityLevel::S2,
    }
}

fn need_s2() -> [Requirement; 1] {
    [Requirement {
        feature: REQUIREMENT,
        required: CapabilityLevel::S2,
    }]
}

/// 全部の鍵が `S2` で使える表。
fn available_table() -> CapabilityTable {
    CapabilityTable::new().with_default(ProbeOutcome::Available.to_query())
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

/// 指定のない `batch_count` は 1、間隔は 0、`element_bytes` は 1。
fn region(offset_bytes: u64, rows: u64, columns: u64, row_stride: u64) -> StridedRegion {
    StridedRegion {
        offset_bytes,
        rows,
        columns,
        row_stride,
        batch_count: 1,
        batch_stride: 0,
        element_bytes: 1,
    }
}

#[test]
fn inner_dimension_mismatch_is_rejected() {
    let caps = available_table();
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend, 8);
            let rejected = mock.run(None, &entry(op, key), || validate_inner_dimension(3, 4));
            assert!(is_invalid(&rejected), "{rejected:?}");
            mock.assert_untouched(1);

            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &entry(op, key), || validate_inner_dimension(4, 4)),
                Ok(())
            );
            mock.assert_executed();
        }
    }
}

#[test]
fn output_one_byte_short_is_rejected() {
    let complex = Complex32::BYTE_SIZE as u64;
    // (領域, 手で計算した必要なバイト数)
    let cases = [
        (
            StridedRegion {
                offset_bytes: 0,
                rows: 2,
                columns: 3,
                row_stride: 3,
                batch_count: 1,
                batch_stride: 0,
                element_bytes: 4,
            },
            24u64,
        ),
        (
            StridedRegion {
                offset_bytes: 16,
                rows: 3,
                columns: 4,
                row_stride: 8,
                batch_count: 2,
                batch_stride: 32,
                element_bytes: 4,
            },
            224,
        ),
        (
            StridedRegion {
                offset_bytes: 0,
                rows: 2,
                columns: 2,
                row_stride: 2,
                batch_count: 1,
                batch_stride: 0,
                element_bytes: complex,
            },
            32,
        ),
        (
            StridedRegion {
                offset_bytes: 8,
                rows: 2,
                columns: 3,
                row_stride: 5,
                batch_count: 3,
                batch_stride: 12,
                element_bytes: complex,
            },
            264,
        ),
    ];
    let caps = available_table();
    let (op, key) = AREAS[0];
    for (region, needed) in cases {
        assert_eq!(region.end_bytes(), Ok(needed));
        let exact = needed as usize;

        let short = vec![0u8; exact - 1];
        assert!(is_invalid(&validate_strided_region(
            region,
            short.len() as u64
        )));
        let full = vec![0u8; exact];
        assert_eq!(validate_strided_region(region, full.len() as u64), Ok(()));

        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend, exact - 1);
            let rejected = mock.run(None, &entry(op, key), || {
                validate_strided_region(region, exact as u64 - 1)
            });
            assert!(is_invalid(&rejected), "{rejected:?}");
            mock.assert_untouched(1);

            let mut mock = MockOp::new(&caps, backend, exact);
            assert_eq!(
                mock.run(None, &entry(op, key), || validate_strided_region(
                    region,
                    exact as u64
                )),
                Ok(())
            );
            mock.assert_executed();
        }
    }
}

#[test]
fn extents_mismatch_is_rejected() {
    let expected = [2u64, 3, 4];
    let wrong: [&[u64]; 5] = [&[9, 3, 4], &[2, 9, 4], &[2, 3, 9], &[2, 3], &[2, 3, 4, 1]];
    let caps = available_table();
    for (op, key) in AREAS {
        for backend in BACKENDS {
            for actual in wrong {
                let mut mock = MockOp::new(&caps, backend, 8);
                let rejected = mock.run(None, &entry(op, key), || {
                    validate_extents_match(&expected, actual)
                });
                assert!(is_invalid(&rejected), "{actual:?}: {rejected:?}");
                mock.assert_untouched(1);
            }
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &entry(op, key), || validate_extents_match(
                    &expected,
                    &[2, 3, 4]
                )),
                Ok(())
            );
            mock.assert_executed();
        }
    }
}

#[test]
fn overflow_and_zero_element_size_are_rejected() {
    let max = u64::MAX;
    let rejected_regions = [
        // 積: バッチ・行・列の各項
        StridedRegion {
            batch_count: 3,
            batch_stride: max,
            ..region(0, 1, 1, 0)
        },
        region(0, 3, 1, max),
        StridedRegion {
            element_bytes: 2,
            ..region(0, 1, max, 0)
        },
        // 和: バッチの分と行の分、列を足す
        StridedRegion {
            batch_count: 2,
            batch_stride: max,
            ..region(0, 2, 1, 1)
        },
        region(0, 2, 1, max),
        // offset
        region(max, 1, 1, 0),
        // 要素の大きさ 0
        StridedRegion {
            element_bytes: 0,
            ..region(0, 2, 3, 3)
        },
        StridedRegion {
            element_bytes: 0,
            ..region(0, 0, 3, 3)
        },
    ];
    let caps = available_table();
    let (op, key) = AREAS[0];
    for region in rejected_regions {
        assert!(is_invalid(&region.end_bytes()), "{region:?}");
        // 確保長の超過では拒まれない条件で渡す。
        assert!(
            is_invalid(&validate_strided_region(region, max)),
            "{region:?}"
        );
        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend, 8);
            let rejected = mock.run(None, &entry(op, key), || {
                validate_strided_region(region, max)
            });
            assert!(is_invalid(&rejected), "{region:?}: {rejected:?}");
            mock.assert_untouched(1);
        }
    }

    // 対照: 終端がちょうど u64::MAX の範囲と、要素の大きさ 1 の範囲は通る。
    let at_limit = region(max - 1, 1, 1, 0);
    assert_eq!(at_limit.end_bytes(), Ok(max));
    assert_eq!(validate_strided_region(at_limit, max), Ok(()));
    let one_byte = StridedRegion {
        element_bytes: 1,
        ..region(0, 2, 3, 3)
    };
    assert_eq!(validate_strided_region(one_byte, max), Ok(()));
    let mut mock = MockOp::new(&caps, BackendKind::Metal, 8);
    assert_eq!(
        mock.run(None, &entry(op, key), || validate_strided_region(
            one_byte, max
        )),
        Ok(())
    );
    mock.assert_executed();
}

#[test]
fn zero_count_region_ends_at_its_offset() {
    let max = u64::MAX;
    let offset = 40u64;
    let zero_regions = [
        StridedRegion {
            rows: 0,
            columns: 3,
            row_stride: max,
            batch_count: 2,
            batch_stride: max,
            element_bytes: 4,
            offset_bytes: offset,
        },
        StridedRegion {
            rows: 2,
            columns: 0,
            row_stride: max,
            batch_count: 2,
            batch_stride: max,
            element_bytes: 4,
            offset_bytes: offset,
        },
        StridedRegion {
            rows: 2,
            columns: 3,
            row_stride: max,
            batch_count: 0,
            batch_stride: max,
            element_bytes: 4,
            offset_bytes: offset,
        },
    ];
    let caps = available_table();
    let (op, key) = AREAS[0];
    for region in zero_regions {
        assert_eq!(region.end_bytes(), Ok(offset), "{region:?}");
        assert_eq!(validate_strided_region(region, offset), Ok(()));
        assert!(is_invalid(&validate_strided_region(region, offset - 1)));
        for backend in BACKENDS {
            let mut mock = MockOp::new(&caps, backend, 8);
            let rejected = mock.run(None, &entry(op, key), || {
                validate_strided_region(region, offset - 1)
            });
            assert!(is_invalid(&rejected), "{region:?}: {rejected:?}");
            mock.assert_untouched(1);

            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &entry(op, key), || validate_strided_region(
                    region, offset
                )),
                Ok(())
            );
            mock.assert_executed();
        }
    }
}

#[test]
fn errors_follow_the_fixed_order() {
    let bad_shape = || validate_inner_dimension(3, 4);
    let good_shape = || validate_inner_dimension(4, 4);
    for (op, key) in AREAS {
        for backend in BACKENDS {
            let table = |entry_value: CapabilityQuery| {
                let log = Arc::new(StepLog::new());
                let caps = CapabilityTable::new()
                    .with(key, entry_value)
                    .with(REQUIREMENT, ProbeOutcome::Available.to_query())
                    .with_log(log.clone());
                (caps, log)
            };
            let e = entry(op, key);

            // ロスト + 入口 Unsupported + 形の誤り
            let (caps, log) = table(ProbeOutcome::NoApi.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(Some(7), &e, bad_shape),
                Err(ContractError::DeviceLost { generation: 7 })
            );
            mock.assert_untouched(0);
            assert_eq!(log.steps(), vec![]);

            // ロストを外す
            let (caps, log) = table(ProbeOutcome::NoApi.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &e, bad_shape),
                Err(ContractError::Unsupported { op, backend })
            );
            mock.assert_untouched(0);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)]);

            // 入口を S0 に替える
            let (caps, log) = table(ProbeOutcome::Failed.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            let rejected = mock.run(None, &e, bad_shape);
            assert!(is_invalid(&rejected), "{rejected:?}");
            mock.assert_untouched(1);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)]);

            // 形を直す
            let (caps, log) = table(ProbeOutcome::Failed.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &e, good_shape),
                Err(ContractError::CapabilityInsufficient {
                    feature: key,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::S0,
                })
            );
            mock.assert_untouched(1);
            assert_eq!(log.steps(), vec![Step::ReadFeature(key)]);

            // 入口を S2 にする
            let (caps, log) = table(ProbeOutcome::Available.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(mock.run(None, &e, good_shape), Ok(()));
            mock.assert_executed();
            assert_eq!(
                log.steps(),
                vec![Step::ReadFeature(key), Step::ReadFeature(REQUIREMENT)]
            );

            // 別の device のハンドルは、入口 S0 でも能力より先に拒まれる。
            let foreign = BufferHandle::__backend_new(0, 1, DEVICE_ID + 1, 8, BufferUsage::STORAGE);
            let own = BufferHandle::__backend_new(0, 1, DEVICE_ID, 8, BufferUsage::STORAGE);
            let device_check = |handle: &BufferHandle| {
                if handle.__backend_device_id() == DEVICE_ID {
                    Ok(())
                } else {
                    Err(ContractError::DeviceMismatch)
                }
            };
            let (caps, _) = table(ProbeOutcome::Failed.to_query());
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &e, || device_check(&foreign)),
                Err(ContractError::DeviceMismatch)
            );
            mock.assert_untouched(1);

            // ハンドルだけを直すと、能力の不足になる。
            let mut mock = MockOp::new(&caps, backend, 8);
            assert_eq!(
                mock.run(None, &e, || device_check(&own)),
                Err(ContractError::CapabilityInsufficient {
                    feature: key,
                    required: CapabilityLevel::S2,
                    actual: CapabilityLevel::S0,
                })
            );
            mock.assert_untouched(1);
        }
    }
}
