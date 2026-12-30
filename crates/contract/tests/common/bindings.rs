//! 束縛の組と 2 つの配置を作る口を照らす手順。背後実装ごとの試験が device の作り方を渡して呼ぶ（TASK-152・TASK-2655 のポインタ）。
//!
//! crate の中の単体試験からも取り込むので、`core` と `fandhe_silicon_core` だけを使う。

#![forbid(unsafe_code)]

use core::num::NonZeroU64;

use fandhe_silicon_core::binding::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindingDeclaration, BindingOps,
    BindingResource, BindingType, BufferBinding, BufferBindingType, PipelineLayoutDescriptor,
    ShaderStageSet,
};
use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_BIND_GROUP, API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
    API_DEVICE_CREATE_PIPELINE_LAYOUT, CapabilityLevel,
};
use fandhe_silicon_core::device::{Device, DeviceOwnership};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

const LEN: u64 = 64;

fn ops(device: &dyn Device) -> &dyn BindingOps {
    device.bindings().expect("the device has the port")
}

fn allocate(device: &dyn Device) -> BufferHandle {
    match device.memory().allocate(LEN, BufferUsage::STORAGE) {
        Ok(h) => h,
        Err(e) => panic!("allocate failed: {e:?}"),
    }
}

fn declarations() -> [BindingDeclaration; 1] {
    [BindingDeclaration::new(
        0,
        ShaderStageSet::COMPUTE,
        BindingType::buffer(BufferBindingType::Storage { read_only: false }),
    )]
}

fn entries(buffer: &BufferHandle) -> [BindGroupEntry<'_>; 1] {
    let binding = BufferBinding::new(buffer, 0, NonZeroU64::new(LEN));
    [BindGroupEntry::new(0, BindingResource::Buffer(binding))]
}

/// `ownerships` のそれぞれの device で、2 つの配置と組を作り、3 つの鍵を照らす。
pub fn makes_a_layout_a_pipeline_layout_and_a_group(
    new_device: impl Fn(DeviceOwnership) -> Box<dyn Device>,
    ownerships: impl IntoIterator<Item = DeviceOwnership>,
) {
    for ownership in ownerships {
        let device = new_device(ownership);
        let ops = ops(&*device);
        let declarations = declarations();
        let mut desc = BindGroupLayoutDescriptor::new(&declarations);
        desc.label = Some("layout");
        let layout = ops.create_bind_group_layout(&desc).expect("layout");
        assert_eq!(layout.entries(), declarations);

        let layouts = [Some(&layout)];
        let mut desc = PipelineLayoutDescriptor::new(&layouts, 0);
        desc.label = Some("pipeline layout");
        let pipeline = ops.create_pipeline_layout(&desc).expect("pipeline layout");
        assert_eq!(pipeline.bind_group_layouts(), [Some(layout.clone())]);

        let buffer = allocate(&*device);
        let entries = entries(&buffer);
        let mut desc = BindGroupDescriptor::new(&layout, &entries);
        desc.label = Some("group");
        let group = ops.create_bind_group(&desc).expect("group");
        assert_eq!(group.layout(), &layout);
        assert_eq!(group.entries().len(), 1);
        drop(group);

        for key in [
            API_DEVICE_CREATE_BIND_GROUP,
            API_DEVICE_CREATE_BIND_GROUP_LAYOUT,
            API_DEVICE_CREATE_PIPELINE_LAYOUT,
        ] {
            let query = device.query_ex(key);
            assert_eq!(query.level, CapabilityLevel::S2);
            assert_eq!((query.unsupported_reason, query.evidence), (None, None));
            assert_eq!(device.query(key), CapabilityLevel::S2);
        }
    }
}

/// 別の device の配置と、解放済みのバッファを断ることを照らす。
pub fn refuses_a_freed_buffer_and_a_foreign_layout(
    new_device: impl Fn(DeviceOwnership) -> Box<dyn Device>,
) {
    let device = new_device(DeviceOwnership::ProductIndependent);
    let other = new_device(DeviceOwnership::ProductIndependent);
    let declarations = declarations();
    let desc = BindGroupLayoutDescriptor::new(&declarations);
    let layout = ops(&*device)
        .create_bind_group_layout(&desc)
        .expect("layout");
    let foreign = ops(&*other)
        .create_bind_group_layout(&desc)
        .expect("layout");

    let buffer = allocate(&*device);
    let copy = BufferHandle::__backend_new(
        buffer.__backend_generation(),
        buffer.__backend_id(),
        buffer.__backend_device_id(),
        buffer.size(),
        buffer.usage(),
    );
    let live = entries(&buffer);
    assert_eq!(
        ops(&*device)
            .create_bind_group(&BindGroupDescriptor::new(&foreign, &live))
            .err(),
        Some(ContractError::DeviceMismatch)
    );

    device.memory().free(buffer);
    let freed = entries(&copy);
    let result = ops(&*device).create_bind_group(&BindGroupDescriptor::new(&layout, &freed));
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}
