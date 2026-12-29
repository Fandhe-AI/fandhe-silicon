//! 試験用の device の束縛の口と、記述子の名前を公開のパスで確かめる（TASK-152 のポインタ）。

use core::num::NonZeroU64;

use fandhe_silicon_core::binding::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutFlags,
    BindingDeclaration, BindingResource, BindingType, BufferBinding, BufferBindingType,
    PipelineLayoutDescriptor, ShaderStageSet,
};
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_BIND_GROUP, API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
    API_DEVICE_CREATE_PIPELINE_LAYOUT, BackendKind, FeatureId,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDevice;

fn device(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

fn declarations() -> [BindingDeclaration; 1] {
    [BindingDeclaration::new(
        2,
        ShaderStageSet::COMPUTE,
        BindingType::buffer(BufferBindingType::Storage { read_only: false }),
    )]
}

#[test]
fn bindings_is_none_for_cpu_only() {
    assert!(device(Profile::CpuOnly).bindings().is_none());
    assert!(device(Profile::ComputeOnly).bindings().is_some());
    assert!(device(Profile::Graphics).bindings().is_some());
}

#[test]
fn the_three_operations_return_what_was_described() {
    let device = device(Profile::ComputeOnly);
    let ops = device.bindings().expect("bindings");
    let declared = declarations();
    let layout = ops
        .create_bind_group_layout(
            &BindGroupLayoutDescriptor::new(&declared)
                .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING),
        )
        .expect("layout");
    assert_eq!(layout.__backend_device_id(), device.generation());
    assert_eq!(layout.entries(), declared);
    assert_eq!(layout.flags(), BindGroupLayoutFlags::NON_UNIFORM_INDEXING);

    let groups = [None, Some(&layout)];
    let pipeline_layout = ops
        .create_pipeline_layout(&PipelineLayoutDescriptor::new(&groups, 4))
        .expect("pipeline layout");
    assert_eq!(pipeline_layout.__backend_device_id(), device.generation());
    assert_eq!(
        pipeline_layout.bind_group_layouts(),
        [None, Some(layout.clone())]
    );
    assert_eq!(pipeline_layout.immediate_size(), 4);

    let buffer = BufferHandle::__backend_new(0, 1, device.generation(), 64, BufferUsage::STORAGE);
    let resource = BindingResource::Buffer(BufferBinding::new(&buffer, 16, NonZeroU64::new(8)));
    let entries = [BindGroupEntry::new(2, resource)];
    let group = ops
        .create_bind_group(&BindGroupDescriptor::new(&layout, &entries))
        .expect("group");
    assert_eq!(group.__backend_device_id(), device.generation());
    assert_eq!(group.layout(), &layout);
    assert_eq!(group.entries().len(), 1);
    assert_eq!(group.entries()[0].binding, 2);
    let BindingResource::Buffer(bound) = &group.entries()[0].resource else {
        panic!("a buffer binding");
    };
    assert_eq!(bound.buffer.__backend_id(), 1);
    assert_eq!((bound.offset, bound.size), (16, NonZeroU64::new(8)));
}

#[test]
fn the_descriptors_take_a_label() {
    let device = device(Profile::ComputeOnly);
    let ops = device.bindings().expect("bindings");

    let mut desc = BindGroupLayoutDescriptor::new(&[]);
    assert_eq!(desc.label, None);
    desc.label = Some("layout");
    let kept = desc.clone().with_flags(BindGroupLayoutFlags::NONE);
    assert_eq!(kept.label, Some("layout"));
    let layout = ops.create_bind_group_layout(&desc).expect("layout");

    let mut desc = PipelineLayoutDescriptor::new(&[], 0);
    assert_eq!(desc.label, None);
    desc.label = Some("pipeline layout");
    ops.create_pipeline_layout(&desc).expect("pipeline layout");

    let mut desc = BindGroupDescriptor::new(&layout, &[]);
    assert_eq!(desc.label, None);
    desc.label = Some("group");
    ops.create_bind_group(&desc).expect("group");
}

#[test]
fn a_label_does_not_change_a_layout() {
    let device = device(Profile::ComputeOnly);
    let ops = device.bindings().expect("bindings");
    let declared = declarations();
    let layout = |label| {
        let mut desc = BindGroupLayoutDescriptor::new(&declared);
        desc.label = label;
        ops.create_bind_group_layout(&desc).expect("layout")
    };
    assert_eq!(layout(Some("a")), layout(Some("b")));
    assert_eq!(layout(Some("a")), layout(None));
    let made = layout(None);
    let groups = [Some(&made)];
    let pipeline_layout = |label| {
        let mut desc = PipelineLayoutDescriptor::new(&groups, 0);
        desc.label = label;
        ops.create_pipeline_layout(&desc).expect("pipeline layout")
    };
    assert_eq!(pipeline_layout(Some("a")), pipeline_layout(Some("b")));
}

#[test]
fn bindings_is_callable_through_dyn_device() {
    let boxed: Box<dyn Device> = Box::new(device(Profile::ComputeOnly));
    let ops = boxed.bindings().expect("bindings");
    ops.create_bind_group_layout(&BindGroupLayoutDescriptor::new(&[]))
        .expect("layout");
}

#[test]
fn the_capability_keys_are_fixed() {
    assert_eq!(
        API_DEVICE_CREATE_BIND_GROUP,
        FeatureId("api:wgpu/src/api/device.rs:create_bind_group:232")
    );
    assert_eq!(
        API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
        FeatureId("api:wgpu/src/api/device.rs:create_bind_group_layout:239")
    );
    assert_eq!(
        API_DEVICE_CREATE_PIPELINE_LAYOUT,
        FeatureId("api:wgpu/src/api/device.rs:create_pipeline_layout:249")
    );
}
