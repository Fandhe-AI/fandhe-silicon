//! 範囲外のアクセスの階の要求（`OutOfBoundsTierInputs::requirements`・`check`）の照らしと、
//! 要求を `ComputeOps::create_pipeline_with_requirements` へ渡す流れ、結果の保証の判定を、
//! 外の crate から公開のパスだけで確かめる統合テスト（TASK-1586）。
//!
//! 期待する鍵・階・値はリテラルで書き、実装の関数から作らない。結果の保証の判定は
//! このファイルの中の非公開の関数で、公開の型ではない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::capability_requirement::{
    Requirement, check_requirements, merge_requirements,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, ComputeOps, PipelineHandle, PipelineInput};
use fandhe_silicon_core::out_of_bounds_access::{
    BufferOutOfBoundsTier, ImageOutOfBoundsTier, OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO,
    OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO, OUT_OF_BOUNDS_ACCESS_PER_PIPELINE, OutOfBoundsTierInputs,
    OutOfBoundsTiers,
};

use CapabilityLevel::{S0, S1, S2, Unsupported};

const BZ: FeatureId = OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO;
const IZ: FeatureId = OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO;
const PP: FeatureId = OUT_OF_BOUNDS_ACCESS_PER_PIPELINE;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 鍵ごとの値を返す device。行の無い鍵は `Unsupported`。
struct DevCaps {
    rows: Vec<(FeatureId, CapabilityLevel)>,
}

impl Capabilities for DevCaps {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.rows
            .iter()
            .find(|(f, _)| *f == feature)
            .map_or(Unsupported, |(_, l)| *l)
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

fn caps(rows: &[(FeatureId, CapabilityLevel)]) -> DevCaps {
    DevCaps {
        rows: rows.to_vec(),
    }
}

/// 要求を能力に当ててから印を作り、作った回数を数える compute。
struct DevCompute {
    caps: DevCaps,
    created: Cell<u64>,
}

impl ComputeOps for DevCompute {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.created.set(self.created.get() + 1);
        Ok(PipelineHandle::__backend_new(1, 1))
    }

    fn create_pipeline_with_requirements(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        let merged = merge_requirements(&[], requirements)?;
        check_requirements(&self.caps, &merged)?;
        self.created.set(self.created.get() + 1);
        Ok(PipelineHandle::__backend_new_with_requirements(
            1, 1, merged,
        ))
    }
}

/// `create_pipeline` だけを実装する compute。必須の問合せは値の無い値を返す。
struct PlainCompute;

impl ComputeOps for PlainCompute {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        Ok(PipelineHandle::__backend_new(1, 1))
    }
}

fn input() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

const B0: OutOfBoundsTiers = OutOfBoundsTiers::BASELINE;

fn buf() -> OutOfBoundsTiers {
    OutOfBoundsTiers {
        buffer: BufferOutOfBoundsTier::ZeroOrDiscard,
        image: ImageOutOfBoundsTier::Baseline,
    }
}

fn img() -> OutOfBoundsTiers {
    OutOfBoundsTiers {
        buffer: BufferOutOfBoundsTier::Baseline,
        image: ImageOutOfBoundsTier::ZeroRead,
    }
}

fn both() -> OutOfBoundsTiers {
    OutOfBoundsTiers {
        buffer: BufferOutOfBoundsTier::ZeroOrDiscard,
        image: ImageOutOfBoundsTier::ZeroRead,
    }
}

/// 宣言と既定は規定で、下限だけを与える入力。
fn floors(pipeline: OutOfBoundsTiers, stage: OutOfBoundsTiers) -> OutOfBoundsTierInputs {
    OutOfBoundsTierInputs {
        device_default: B0,
        declared: B0,
        pipeline_floor: pipeline,
        stage_floor: stage,
    }
}

fn insufficient(feature: FeatureId, actual: CapabilityLevel) -> Result<(), ContractError> {
    Err(ContractError::CapabilityInsufficient {
        feature,
        required: S2,
        actual,
    })
}

// ERR-87
#[test]
fn check_passes_when_keys_are_s2() {
    let c = caps(&[(BZ, S2), (IZ, S2), (PP, S2)]);
    assert_eq!(floors(buf(), B0).check(&c), Ok(()));
    assert_eq!(floors(img(), B0).check(&c), Ok(()));
    assert_eq!(floors(both(), B0).check(&c), Ok(()));
}

// ERR-87
#[test]
fn check_reports_unsupported_tier_key() {
    let c = caps(&[(PP, S2)]);
    assert_eq!(floors(buf(), B0).check(&c), insufficient(BZ, Unsupported));
    assert_eq!(floors(img(), B0).check(&c), insufficient(IZ, Unsupported));
}

// ERR-87
#[test]
fn check_distinguishes_s0_from_unsupported() {
    let c = caps(&[(BZ, S0), (IZ, S0), (PP, S2)]);
    assert_eq!(floors(buf(), B0).check(&c), insufficient(BZ, S0));
    assert_eq!(floors(img(), B0).check(&c), insufficient(IZ, S0));
    assert_ne!(insufficient(BZ, S0), insufficient(BZ, Unsupported));
}

// ERR-87
#[test]
fn check_carries_the_queried_value_of_the_tier_key() {
    for actual in [S0, S1, Unsupported] {
        let c = caps(&[(BZ, actual), (IZ, actual), (PP, S2)]);
        assert_eq!(floors(buf(), B0).check(&c), insufficient(BZ, actual));
        assert_eq!(floors(img(), B0).check(&c), insufficient(IZ, actual));
    }
}

// ERR-87
#[test]
fn check_reports_per_pipeline_key_when_only_it_is_short() {
    for actual in [Unsupported, S0] {
        let c = caps(&[(BZ, S2), (IZ, S2), (PP, actual)]);
        assert_eq!(floors(buf(), B0).check(&c), insufficient(PP, actual));
        assert_eq!(floors(img(), B0).check(&c), insufficient(PP, actual));
    }
}

// ERR-87
#[test]
fn no_requirement_when_floors_do_not_exceed_what_is_held() {
    let none = caps(&[]);
    assert!(floors(B0, B0).requirements().is_empty());
    assert_eq!(floors(B0, B0).check(&none), Ok(()));
    let declared = OutOfBoundsTierInputs {
        device_default: B0,
        declared: both(),
        pipeline_floor: both(),
        stage_floor: buf(),
    };
    assert!(declared.requirements().is_empty());
    assert_eq!(declared.check(&none), Ok(()));
    let by_default = OutOfBoundsTierInputs {
        device_default: both(),
        declared: B0,
        pipeline_floor: img(),
        stage_floor: both(),
    };
    assert!(by_default.requirements().is_empty());
    assert_eq!(by_default.check(&none), Ok(()));
}

// ERR-87
#[test]
fn check_reports_the_first_shortage_in_order() {
    let i = floors(both(), B0);
    let mut rows = vec![(BZ, Unsupported), (IZ, Unsupported), (PP, Unsupported)];
    assert_eq!(i.check(&caps(&rows)), insufficient(BZ, Unsupported));
    rows[0].1 = S2;
    assert_eq!(i.check(&caps(&rows)), insufficient(IZ, Unsupported));
    rows[1].1 = S2;
    assert_eq!(i.check(&caps(&rows)), insufficient(PP, Unsupported));
    rows[2].1 = S2;
    assert_eq!(i.check(&caps(&rows)), Ok(()));
}

// ERR-87
#[test]
fn pipeline_and_stage_floors_are_checked_per_axis() {
    let c_img_short = caps(&[(BZ, S2), (PP, S2)]);
    let c_buf_short = caps(&[(IZ, S2), (PP, S2)]);
    for (p, s) in [(buf(), img()), (img(), buf())] {
        let i = floors(p, s);
        assert_eq!(i.check(&c_img_short), insufficient(IZ, Unsupported));
        assert_eq!(i.check(&c_buf_short), insufficient(BZ, Unsupported));
        assert_eq!(i.check(&caps(&[])), insufficient(BZ, Unsupported));
    }
}

// ERR-87
#[test]
fn requirements_pass_through_create_pipeline_with_requirements() {
    let compute = DevCompute {
        caps: caps(&[(BZ, S2), (IZ, S2), (PP, S2)]),
        created: Cell::new(0),
    };
    let reqs = floors(both(), B0).requirements();
    let p = compute
        .create_pipeline_with_requirements(input(), &layout(), &reqs)
        .expect("pipeline");
    let want = [
        Requirement {
            feature: BZ,
            required: S2,
        },
        Requirement {
            feature: IZ,
            required: S2,
        },
        Requirement {
            feature: PP,
            required: S2,
        },
    ];
    assert_eq!(p.__backend_requirements(), &want);
    assert_eq!(compute.created.get(), 1);
}

// ERR-87
#[test]
fn short_requirements_are_rejected_without_creating() {
    let c = caps(&[(BZ, S2), (IZ, S0), (PP, S2)]);
    let i = floors(both(), B0);
    let want = insufficient(IZ, S0).unwrap_err();
    assert_eq!(i.check(&c).unwrap_err(), want);
    let compute = DevCompute {
        caps: c,
        created: Cell::new(0),
    };
    let err = compute
        .create_pipeline_with_requirements(input(), &layout(), &i.requirements())
        .unwrap_err();
    assert_eq!(err, want);
    assert_eq!(compute.created.get(), 0);
}

// ERR-87
#[test]
fn empty_requirements_create_a_pipeline_without_capabilities() {
    let compute = DevCompute {
        caps: caps(&[]),
        created: Cell::new(0),
    };
    let reqs = floors(B0, B0).requirements();
    let p = compute
        .create_pipeline_with_requirements(input(), &layout(), &reqs)
        .expect("pipeline");
    assert!(p.__backend_requirements().is_empty());
    assert_eq!(compute.created.get(), 1);
}

// ERR-87
#[test]
fn default_body_does_not_silently_drop_non_empty_requirements() {
    let reqs = floors(buf(), B0).requirements();
    assert!(!reqs.is_empty());
    let err = PlainCompute
        .create_pipeline_with_requirements(input(), &layout(), &reqs)
        .unwrap_err();
    assert_eq!(
        err,
        ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_requirements"
        }
    );
}

/// 範囲外のアクセスの結果として観測した、バッファの状態。
#[derive(Clone, Copy)]
enum BufferOutcome {
    Zero,
    Discarded,
    Touched { offset: u64, len: u64 },
}

/// 0 か破棄だけが保証どおり。メモリに触れた結果は偽。
fn buffer_zero_holds(o: BufferOutcome) -> bool {
    matches!(o, BufferOutcome::Zero | BufferOutcome::Discarded)
}

/// 触れた範囲が `bound` に収まるなら真。触れない結果は真。
fn buffer_contained_holds(o: BufferOutcome, bound: core::ops::Range<u64>) -> bool {
    match o {
        BufferOutcome::Zero | BufferOutcome::Discarded => true,
        BufferOutcome::Touched { offset, len } => {
            offset >= bound.start && offset.checked_add(len).is_some_and(|e| e <= bound.end)
        }
    }
}

/// RGB が全部 0 で、A が 0 か 1 のときだけ真。
fn image_zero_holds(rgba: [f32; 4]) -> bool {
    rgba[..3].iter().all(|c| *c == 0.0) && (rgba[3] == 0.0 || rgba[3] == 1.0)
}

// ERR-87
#[test]
fn buffer_zero_guarantee_accepts_only_zero_or_discard() {
    assert!(buffer_zero_holds(BufferOutcome::Zero));
    assert!(buffer_zero_holds(BufferOutcome::Discarded));
    assert!(!buffer_zero_holds(BufferOutcome::Touched {
        offset: 0,
        len: 4
    }));
    assert!(!buffer_zero_holds(BufferOutcome::Touched {
        offset: 1024,
        len: 4
    }));
}

// ERR-87
#[test]
fn buffer_contained_guarantee_checks_the_bound() {
    let t = |offset, len| BufferOutcome::Touched { offset, len };
    assert!(buffer_contained_holds(t(0, 16), 0..64));
    assert!(buffer_contained_holds(t(48, 16), 0..64));
    assert!(!buffer_contained_holds(t(49, 16), 0..64));
    assert!(!buffer_contained_holds(t(8, 8), 16..64));
    assert!(!buffer_contained_holds(t(100, 4), 0..64));
    assert!(!buffer_contained_holds(t(u64::MAX, 2), 0..u64::MAX));
    assert!(buffer_contained_holds(BufferOutcome::Zero, 0..64));
    assert!(buffer_contained_holds(BufferOutcome::Discarded, 0..64));
}

// ERR-87
#[test]
fn image_zero_guarantee_checks_rgb_and_alpha() {
    assert!(image_zero_holds([0.0, 0.0, 0.0, 0.0]));
    assert!(image_zero_holds([0.0, 0.0, 0.0, 1.0]));
    assert!(!image_zero_holds([1.0, 0.0, 0.0, 0.0]));
    assert!(!image_zero_holds([0.0, 1.0, 0.0, 0.0]));
    assert!(!image_zero_holds([0.0, 0.0, 1.0, 0.0]));
    assert!(!image_zero_holds([0.0, 0.0, 0.0, 0.5]));
    assert!(!image_zero_holds([0.0, 0.0, 0.0, 2.0]));
    assert!(!image_zero_holds([0.0, 0.0, 0.0, f32::NAN]));
}

// ERR-87
#[test]
fn the_two_buffer_guarantees_are_distinct() {
    let inside = BufferOutcome::Touched { offset: 8, len: 8 };
    assert!(buffer_contained_holds(inside, 0..64));
    assert!(!buffer_zero_holds(inside));
}
