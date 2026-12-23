//! `BundledInstance::from_parts` を模擬の部品で確かめる（TASK-2967）。
//! ビルドの集合は引数で渡すので、feature と target の組に依らない。

use std::cell::RefCell;
use std::rc::Rc;

use super::*;

struct MockPart;

impl BackendPart for MockPart {}

/// 部品の作成が呼ばれた背後実装の列。
type Log = Rc<RefCell<Vec<BackendKind>>>;

/// 呼ばれたことを `log` に残し、`failure` があればその理由で失敗する作成の関数。
fn ctor(log: &Log, kind: BackendKind, failure: Option<&'static str>) -> Box<PartCtor> {
    let log = Rc::clone(log);
    Box::new(move |_| {
        log.borrow_mut().push(kind);
        match failure {
            Some(reason) => Err(reason.to_owned()),
            None => Ok(Arc::new(MockPart)),
        }
    })
}

fn three() -> BackendSet {
    BackendSet::METAL
        .union(BackendSet::VULKAN)
        .union(BackendSet::CUDA)
}

fn descriptor(backends: BackendSet) -> InstanceDescriptor {
    let mut descriptor = InstanceDescriptor::default();
    descriptor.backends = backends;
    descriptor
}

fn kinds(instance: &BundledInstance) -> Vec<BackendKind> {
    instance
        .shared
        .parts
        .iter()
        .map(|(kind, _)| *kind)
        .collect()
}

fn unavailable(kind: BackendKind, reason: &str) -> BackendError {
    BackendError::new(kind, ContractError::DeviceUnavailable(reason.to_owned()))
}

// DEV-218
#[test]
fn partial_failure_keeps_the_others_and_records_the_reason() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, Some("boom"));
    let cuda = ctor(&log, BackendKind::Cuda, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap();
    assert_eq!(kinds(&instance), [BackendKind::Metal, BackendKind::Cuda]);
    assert_eq!(
        instance.shared.errors,
        [unavailable(BackendKind::Vulkan, "boom")]
    );
}

// DEV-218
#[test]
fn total_failure_reports_every_reason_in_order() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, Some("m"));
    let vulkan = ctor(&log, BackendKind::Vulkan, Some("v"));
    let cuda = ctor(&log, BackendKind::Cuda, Some("c"));
    let error = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap_err();
    assert_eq!(
        error,
        ContractError::DeviceUnavailable(
            "no backend could be created (Metal: m; Vulkan: v; Cuda: c)".to_owned()
        )
    );
}

// DEV-218
#[test]
fn empty_intersection_is_rejected_without_building_parts() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let error = BundledInstance::from_parts(
        &descriptor(BackendSet::VULKAN),
        BackendSet::METAL,
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
        ],
    )
    .unwrap_err();
    assert_eq!(
        error,
        ContractError::InvalidCombination(
            "none of the requested backends [Vulkan] is included in this build".to_owned()
        )
    );
    assert!(log.borrow().is_empty());
}

// DEV-218
#[test]
fn backends_outside_the_descriptor_are_not_built() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let cuda = ctor(&log, BackendKind::Cuda, None);
    BundledInstance::from_parts(
        &descriptor(BackendSet::METAL.union(BackendSet::CUDA)),
        three(),
        &[
            (BackendKind::Metal, &*metal),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Cuda, &*cuda),
        ],
    )
    .unwrap();
    assert_eq!(*log.borrow(), [BackendKind::Metal, BackendKind::Cuda]);
}

// DEV-218
#[test]
fn backend_without_a_part_is_reported() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        BackendSet::METAL.union(BackendSet::VULKAN),
        &[(BackendKind::Metal, &*metal)],
    )
    .unwrap();
    assert_eq!(kinds(&instance), [BackendKind::Metal]);
    assert_eq!(
        instance.shared.errors,
        [unavailable(
            BackendKind::Vulkan,
            "adapter enumeration is not provided"
        )]
    );
}

// DEV-218
#[test]
fn parts_are_built_in_declaration_order() {
    let log = Log::default();
    let metal = ctor(&log, BackendKind::Metal, None);
    let vulkan = ctor(&log, BackendKind::Vulkan, None);
    let cuda = ctor(&log, BackendKind::Cuda, None);
    let instance = BundledInstance::from_parts(
        &descriptor(BackendSet::all()),
        three(),
        &[
            (BackendKind::Cuda, &*cuda),
            (BackendKind::Vulkan, &*vulkan),
            (BackendKind::Metal, &*metal),
        ],
    )
    .unwrap();
    let order = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
    assert_eq!(*log.borrow(), order);
    assert_eq!(kinds(&instance), order);
}
