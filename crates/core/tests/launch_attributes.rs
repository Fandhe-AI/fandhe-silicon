//! 起動の属性の組・断りの規則・値の検査と、属性を受けない実装の返しの公開テスト（TASK-2066 のポインタ）。
//!
//! 外の crate から公開のパスだけで引く。device には触れない。

#[macro_use]
#[path = "common/residency_submit_stub.rs"]
mod residency_submit_stub;

use std::cell::{Cell, RefCell};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::compute_extension::{
    COOPERATIVE_LAUNCH, ComputeExtensionValues, DEPENDENT_LAUNCH, DYNAMIC_SHARED_MEMORY_OPT_IN,
    LaunchAttributeKind, LaunchAttributeKinds, PipelineExtensionValues, SUBGROUP_SIZE_CONTROL,
    WORKGROUP_CLUSTER,
};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CommandEncoder, CommandQueue, ComputeOps, ConstantBinding,
    ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::launch_attributes::{
    LaunchAttributes, check_cluster_size, check_cooperative_groups, check_group_memory_opt_in,
    check_launch_attribute_kinds, check_subgroup_size_control, launch_attribute_feature,
};

const OP: &str = "dispatch_with_attributes";

/// 全部の種類と、要る能力の鍵。期待は実装の関数から作らずに書く。
const KINDS: [(LaunchAttributeKind, Option<FeatureId>); 9] = [
    (
        LaunchAttributeKind::CooperativeLaunch,
        Some(COOPERATIVE_LAUNCH),
    ),
    (LaunchAttributeKind::ClusterSize, Some(WORKGROUP_CLUSTER)),
    (
        LaunchAttributeKind::ClusterPlacementPreference,
        Some(WORKGROUP_CLUSTER),
    ),
    (LaunchAttributeKind::DependentLaunch, Some(DEPENDENT_LAUNCH)),
    (LaunchAttributeKind::NoEffect, None),
    (LaunchAttributeKind::AccessRange, None),
    (LaunchAttributeKind::SyncPolicy, None),
    (LaunchAttributeKind::SyncPartition, None),
    (LaunchAttributeKind::CacheResidency, None),
];

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
    CapabilityLevel::Unsupported,
];

fn usable(level: CapabilityLevel) -> bool {
    !matches!(level, CapabilityLevel::S0 | CapabilityLevel::Unsupported)
}

/// どの鍵にも同じ段階を返し、問われた鍵を控える。
struct Level {
    level: CapabilityLevel,
    asked: RefCell<Vec<FeatureId>>,
}

impl Level {
    fn new(level: CapabilityLevel) -> Self {
        Self {
            level,
            asked: RefCell::new(Vec::new()),
        }
    }
}

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0; 3],
    max_texture_size: 0,
};

impl Capabilities for Level {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.asked.borrow_mut().push(feature);
        self.level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

fn set(kinds: &[LaunchAttributeKind]) -> LaunchAttributeKinds {
    kinds
        .iter()
        .copied()
        .fold(LaunchAttributeKinds::empty(), LaunchAttributeKinds::with)
}

fn all_kinds() -> LaunchAttributeKinds {
    set(&KINDS.map(|(kind, _)| kind))
}

fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: OP,
        backend: BackendKind::Cuda,
    }
}

fn check(
    caps: &Level,
    requested: LaunchAttributeKinds,
    accepted: LaunchAttributeKinds,
) -> Result<(), ContractError> {
    check_launch_attribute_kinds(caps, OP, BackendKind::Cuda, requested, accepted)
}

fn is_invalid(result: Result<(), ContractError>) -> bool {
    matches!(result, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn a_set_lists_exactly_the_given_attributes() {
    let none = LaunchAttributes::new();
    let cluster = none.with_cluster_size([2, 3, 4]);
    let cooperative = none.with_cooperative();
    assert_eq!(none.kinds(), set(&[]));
    assert_eq!(cluster.kinds(), set(&[LaunchAttributeKind::ClusterSize]));
    assert_eq!(
        cooperative.kinds(),
        set(&[LaunchAttributeKind::CooperativeLaunch])
    );
    assert_eq!(
        cluster.with_cooperative().kinds(),
        set(&[
            LaunchAttributeKind::ClusterSize,
            LaunchAttributeKind::CooperativeLaunch
        ])
    );
    assert_eq!(cluster.cluster_size(), Some([2, 3, 4]));
    assert_eq!((none.cluster_size(), none.is_cooperative()), (None, false));
    // 値は検査しない。0 も持つ。
    assert_eq!(
        none.with_cluster_size([0, 0, 0]).cluster_size(),
        Some([0; 3])
    );
}

#[test]
fn iteration_visits_every_kind_once_in_declaration_order() {
    let expected: Vec<_> = KINDS.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(all_kinds().iter().collect::<Vec<_>>(), expected);
    assert_eq!(LaunchAttributeKinds::empty().iter().count(), 0);
    for kind in expected {
        assert_eq!(set(&[kind]).iter().collect::<Vec<_>>(), [kind]);
    }
}

#[test]
fn each_kind_names_its_feature() {
    for (kind, feature) in KINDS {
        assert_eq!(launch_attribute_feature(kind), feature, "{kind:?}");
    }
}

/// 9 種 × 段階 8 通り × 受ける集合に有る・無いの全部。
#[test]
fn a_kind_is_refused_by_its_feature_first_and_then_by_the_accepted_set() {
    for (kind, feature) in KINDS {
        for level in LEVELS {
            for accepted in [set(&[]), all_kinds()] {
                let caps = Level::new(level);
                let expected = match feature {
                    Some(feature) if !usable(level) => Err(ContractError::CapabilityInsufficient {
                        feature,
                        required: CapabilityLevel::S1,
                        actual: level,
                    }),
                    _ if accepted.is_empty() => Err(unsupported()),
                    _ => Ok(()),
                };
                assert_eq!(
                    check(&caps, set(&[kind]), accepted),
                    expected,
                    "{kind:?} {level:?}"
                );
                assert_eq!(*caps.asked.borrow(), Vec::from_iter(feature), "{kind:?}");
            }
        }
    }
}

#[test]
fn the_first_refused_kind_decides_and_an_empty_request_asks_nothing() {
    let caps = Level::new(CapabilityLevel::S2);
    assert_eq!(check(&caps, set(&[]), set(&[])), Ok(()));
    assert!(caps.asked.borrow().is_empty());

    let both = set(&[
        LaunchAttributeKind::ClusterSize,
        LaunchAttributeKind::CooperativeLaunch,
    ]);
    let caps = Level::new(CapabilityLevel::Unsupported);
    assert!(matches!(
        check(&caps, both, both),
        Err(ContractError::CapabilityInsufficient {
            feature: COOPERATIVE_LAUNCH,
            ..
        })
    ));
    // 受けない種類は、通る種類の後にあっても断る。
    let caps = Level::new(CapabilityLevel::S1);
    let first = set(&[LaunchAttributeKind::CooperativeLaunch]);
    assert_eq!(check(&caps, both, first), Err(unsupported()));
    assert_eq!(check(&caps, both, both), Ok(()));
}

#[test]
fn a_cluster_must_be_nonzero_divide_every_axis_and_fit_the_limit() {
    for ok in [
        ([8, 2, 1], [8, 1, 1], 8),
        ([8, 2, 1], [4, 2, 1], 8),
        ([3, 5, 7], [1, 1, 1], 1),
        ([6, 6, 6], [2, 2, 2], 8),
    ] {
        assert_eq!(check_cluster_size(ok.0, ok.1, ok.2), Ok(()), "{ok:?}");
    }
    for axis in 0..3 {
        let mut zero = [1; 3];
        zero[axis] = 0;
        assert!(is_invalid(check_cluster_size([4; 3], zero, 8)), "{axis}");
        let mut odd = [1; 3];
        odd[axis] = 3;
        assert!(is_invalid(check_cluster_size([4; 3], odd, 8)), "{axis}");
    }
    assert!(is_invalid(check_cluster_size([9, 1, 1], [9, 1, 1], 8)));
    assert!(is_invalid(check_cluster_size([4, 4, 1], [4, 4, 1], 8)));
    // 3 軸の積が u64 に入らない組も、折り返さずに断る。
    let big = [1 << 22, 1 << 21, 1 << 21];
    assert!(is_invalid(check_cluster_size(big, big, u32::MAX)));
    assert!(is_invalid(check_cluster_size([1; 3], [1; 3], 0)));
}

#[test]
fn a_cooperative_launch_must_fit_the_resident_limit() {
    assert_eq!(check_cooperative_groups([4, 2, 1], 8), Ok(()));
    assert_eq!(check_cooperative_groups([1, u32::MAX, 1], u32::MAX), Ok(()));
    for (dims, limit) in [
        ([9, 1, 1], 8),
        ([3, 3, 1], 8),
        ([1, 1, 1], 0),
        ([1 << 22, 1 << 21, 1 << 21], u32::MAX),
    ] {
        assert!(
            is_invalid(check_cooperative_groups(dims, limit)),
            "{dims:?}"
        );
    }
}

#[test]
fn the_group_memory_declaration_follows_its_feature() {
    for level in LEVELS {
        let caps = Level::new(level);
        let expected = if usable(level) {
            Ok(())
        } else {
            Err(ContractError::CapabilityInsufficient {
                feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
                required: CapabilityLevel::S1,
                actual: level,
            })
        };
        assert_eq!(check_group_memory_opt_in(&caps), expected, "{level:?}");
    }
}

#[test]
fn the_subgroup_size_request_follows_its_feature() {
    for level in LEVELS {
        let caps = Level::new(level);
        let expected = if usable(level) {
            Ok(())
        } else {
            Err(ContractError::CapabilityInsufficient {
                feature: SUBGROUP_SIZE_CONTROL,
                required: CapabilityLevel::S1,
                actual: level,
            })
        };
        assert_eq!(check_subgroup_size_control(&caps), expected, "{level:?}");
        assert_eq!(*caps.asked.borrow(), [SUBGROUP_SIZE_CONTROL]);
    }
}

/// 必須の口だけを持ち、`dispatch_ex` が受けた値を控える実装。
#[derive(Default)]
struct Plain {
    calls: Cell<u32>,
    seen: RefCell<Vec<u32>>,
}

impl CommandQueue for Plain {
    fn create_encoder(&self) -> CommandEncoder {
        CommandEncoder::__backend_new(1, None)
    }

    fn submit(
        &self,
        _: CommandEncoder,
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        unreachable!()
    }

    fn submit_many(
        &self,
        _: Vec<CommandEncoder>,
        _: &[SubmitToken],
        _: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        unreachable!()
    }

    residency_submit_stub!();

    fn poll(&self, _: SubmitToken) -> CompletionState {
        unreachable!()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_complete(&self, _: SubmitToken, _: Box<dyn FnOnce(CompletionState) + Send>) {}

    #[cfg(target_arch = "wasm32")]
    fn on_complete(&self, _: SubmitToken, _: Box<dyn FnOnce(CompletionState)>) {}

    #[cfg(feature = "native-blocking-wait")]
    fn wait_blocking(
        &self,
        _: SubmitToken,
        _: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        unreachable!()
    }

    fn dispatch_ex(
        &self,
        _: &mut CommandEncoder,
        _: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dims: [u32; 3],
        threads: [u32; 3],
        memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.calls.set(self.calls.get() + 1);
        self.seen.borrow_mut().extend(
            dims.into_iter()
                .chain(threads)
                .chain(memory.iter().map(|m| m.bytes))
                .chain([bindings.len() as u32, consts.len() as u32]),
        );
        Err(ContractError::DeviceMismatch)
    }

    fn max_buffer_bytes(&self) -> u64 {
        0
    }
}

impl ComputeOps for Plain {
    fn create_pipeline(
        &self,
        _: PipelineInput<'_>,
        _: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.calls.set(self.calls.get() + 1);
        Ok(PipelineHandle::__backend_new(1, 1))
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _: &PipelineHandle,
        _: [u32; 3],
        _: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Ok(PipelineExtensionValues::new())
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

    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        Err(ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }
}

/// 既定の本体は、空の組だけを `dispatch_ex` へ引数を変えずに渡し、結果をそのまま返す。
#[test]
fn the_default_body_forwards_an_empty_set_and_refuses_any_attribute() {
    let queue = Plain::default();
    let run = |attributes: &LaunchAttributes| {
        queue.dispatch_with_attributes(
            &mut queue.create_encoder(),
            &PipelineHandle::__backend_new(1, 1),
            &[],
            &[ConstantBinding::new(0, &[1, 2, 3, 4])],
            [2, 3, 5],
            [7, 11, 13],
            &[ThreadgroupMemory::new(0, 17)],
            attributes,
        )
    };
    let none = LaunchAttributes::new();
    assert_eq!(run(&none), Err(ContractError::DeviceMismatch));
    assert_eq!(*queue.seen.borrow(), [2, 3, 5, 7, 11, 13, 17, 0, 1]);
    for attributes in [none.with_cluster_size([1, 1, 1]), none.with_cooperative()] {
        assert_eq!(
            run(&attributes),
            Err(ContractError::UnsupportedExtensionDefault { op: OP })
        );
    }
    assert_eq!(queue.calls.get(), 1);
}

#[test]
fn the_default_body_refuses_a_group_memory_declaration() {
    let ops = Plain::default();
    let input = PipelineInput::Msl {
        source: "",
        entry_point: "main",
    };
    let made =
        ops.create_pipeline_with_group_memory(input, &BindingLayout::new(vec![]), &[], 1 << 16);
    assert_eq!(
        made.err(),
        Some(ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_group_memory"
        })
    );
    assert_eq!(ops.calls.get(), 0);
}

/// 幅の値に依らず断り、`create_pipeline` を呼ばない。
#[test]
fn the_default_body_refuses_a_subgroup_size() {
    let ops = Plain::default();
    for size in [0, 1, 32, u32::MAX] {
        let input = PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let layout = BindingLayout::new(vec![]);
        assert_eq!(
            ops.create_pipeline_with_subgroup_size(input, &layout, &[], size)
                .err(),
            Some(ContractError::UnsupportedExtensionDefault {
                op: "create_pipeline_with_subgroup_size"
            })
        );
    }
    assert_eq!(ops.calls.get(), 0);
}
