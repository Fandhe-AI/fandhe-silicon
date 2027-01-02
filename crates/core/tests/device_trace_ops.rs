//! 記録を付けた包みが、操作ごとに 1 行を書くことを実際のファイルで確かめる（TASK-1422 のポインタ）。
//!
//! 中の device は、全 method を自分で持つ試験用の `Counted`。機材には触れない。

mod scoped_device;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use fandhe_silicon_core::binding::{
    BindGroupDescriptor, BindGroupLayoutDescriptor, PipelineLayoutDescriptor,
};
use fandhe_silicon_core::capture::CaptureDestination;
use fandhe_silicon_core::complex::{ComplexBuffer, ComplexOp, ComplexPrecision};
use fandhe_silicon_core::device::{Device, TraceStatus, as_custom};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::UncapturedErrorNotify;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CommandEncoder, ComputePipelineOptions, ConstantBinding, DType,
    DispatchOptions, ImportedSemaphoreHandle, OperandSpec, PipelineHandle, PipelineInput,
    ThreadgroupMemory,
};
use fandhe_silicon_core::memory::{
    BufferHandle, BufferUsage, HeapDescriptor, MapMode, ResidencyPriority,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::scoped_device::{
    __backend_scoped, __backend_scoped_with_trace, __backend_unscoped,
};
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TextureViewDescriptor,
};

use scoped_device::{Counted, Ports, failable, others, port_failable, timed};

/// `Result` を返さない操作のうち、行を書くもの。
const RECORDED_OTHERS: [&str; 14] = [
    "download_async",
    "map_async",
    "free",
    "MemoryOps::destroy",
    "release_residency_set",
    "release_heap",
    "create_encoder",
    "destroy_texture",
    "destroy_view",
    "destroy_external_texture",
    "QuerySetOps::destroy",
    "destroy_offscreen_target",
    "create_render_encoder",
    "create_render_encoder_with_depth",
];

/// 記録のファイルを 1 つ持つディレクトリ。落とすと消す。
struct Recording {
    dir: PathBuf,
    seen: usize,
}

impl Recording {
    /// `inner` を記録つきで包む。
    fn wrap(inner: Counted) -> (Box<dyn Device>, Self) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "device-trace-ops-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).expect("create a scratch directory");
        let trace = __backend_begin_trace(&Trace::Directory(dir.clone())).expect("begin");
        assert!(trace.is_some());
        let device = __backend_scoped_with_trace(Box::new(inner), trace);
        (device, Self { dir, seen: 1 })
    }

    /// 前に読んだ後に書かれた行。
    fn take(&mut self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join("fandhe-silicon-trace-1.txt"))
            .expect("read the recording");
        assert!(text.ends_with('\n'));
        let lines: Vec<_> = text.lines().skip(self.seen).map(str::to_string).collect();
        self.seen += lines.len();
        lines
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `ScopedDevice` の口の名前つきの行が、操作 `name` の `outcome` の 1 行であること。
fn assert_line(lines: &[String], name: &str, outcome: &str) {
    let [line] = lines else {
        panic!("{name}: expected one line, got {lines:?}");
    };
    let mut words = line.split(' ');
    let (port, method) = words.next().unwrap().split_once('.').expect("port.method");
    let (want_port, want_method) = name.rsplit_once("::").unwrap_or(("", name));
    assert_eq!(method, want_method);
    match want_port {
        "QuerySetOps" => assert_eq!(port, "query_sets"),
        "MemoryOps" => assert_eq!(port, "memory"),
        _ => {}
    }
    assert_eq!(words.next(), Some(outcome), "{name}");
    for word in words {
        let (key, value) = word.split_once('=').expect("key=value");
        assert!(!key.is_empty() && value.parse::<u64>().is_ok(), "{word}");
    }
}

#[test]
fn an_indirect_dispatch_is_written_with_its_arguments_buffer() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let [storage, indirect] = [(21, BufferUsage::STORAGE), (22, BufferUsage::INDIRECT)]
        .map(|(id, usage)| BufferHandle::__backend_new(1, id, 1, 64, usage));
    device
        .queue()
        .dispatch_indirect_ex(
            &mut CommandEncoder::__backend_new(42, None),
            &PipelineHandle::__backend_new(51, 1),
            &[Binding::new(4, &storage, 16)],
            &[ConstantBinding::new(9, b"key.")],
            &indirect,
            12,
            [8, 1, 1],
            &[ThreadgroupMemory::new(0, 16)],
        )
        .unwrap();
    assert_eq!(
        recording.take(),
        [
            "queue.dispatch_indirect_ex ok encoder=42 pipeline=51 indirect=22 indirect_offset=12 \
            slot=4 buffer=21 offset=16 constants=1 threads_x=8 threads_y=1 threads_z=1 \
            threadgroup_memory=1",
        ]
    );
}

#[test]
fn every_operation_that_returns_a_result_writes_one_line() {
    let error = ContractError::AllocationFailed { requested_bytes: 8 };
    for (fail, outcome) in [(None, "ok"), (Some(error), "AllocationFailed")] {
        let (inner, ops, _) = Counted::new(fail.clone());
        let (device, mut recording) = Recording::wrap(inner);
        let mut names = std::collections::BTreeSet::new();
        for (name, call) in failable() {
            ops.borrow_mut().clear();
            assert_eq!(call(&*device).err(), fail, "{name}");
            assert_eq!(ops.borrow().len(), 1);
            let lines = recording.take();
            assert_line(&lines, name, outcome);
            names.insert(lines[0].split(' ').next().unwrap().to_string());
        }
        assert_eq!(names.len(), failable().len(), "line names are distinct");
    }
}

#[test]
fn an_encoder_label_is_written_without_its_text() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let mut encoder = CommandEncoder::__backend_new(42, None);
    device
        .queue()
        .set_encoder_label(&mut encoder, "secret pass")
        .unwrap();
    assert_eq!(recording.take(), ["queue.set_encoder_label ok encoder=42"]);
}

#[test]
fn binding_labels_are_not_written() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let bindings = device.bindings().unwrap();
    let mut desc = BindGroupLayoutDescriptor::new(&[]);
    desc.label = Some("secret layout");
    let layout = bindings.create_bind_group_layout(&desc).unwrap();
    let groups = [Some(&layout)];
    let mut desc = PipelineLayoutDescriptor::new(&groups, 0);
    desc.label = Some("secret pipeline layout");
    bindings.create_pipeline_layout(&desc).unwrap();
    let mut desc = BindGroupDescriptor::new(&layout, &[]);
    desc.label = Some("secret group");
    bindings.create_bind_group(&desc).unwrap();
    assert_eq!(
        recording.take(),
        [
            "bindings.create_bind_group_layout ok entries=0",
            "bindings.create_pipeline_layout ok layouts=1 immediate_size=0",
            "bindings.create_bind_group ok entries=0",
        ]
    );
}

#[test]
fn a_capture_is_written_without_its_destination() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let destination = CaptureDestination::TraceDocument("secret/path".into());
    let region = device.queue().begin_capture(&destination).unwrap();
    let capture = device.start_capture(&destination).unwrap();
    assert_eq!(region.end_capture(), Ok(()));
    assert_eq!(capture.stop_capture(), Ok(()));
    assert_eq!(
        recording.take(),
        ["queue.begin_capture ok", "device.start_capture ok"]
    );
}

#[test]
fn the_identifiers_are_written_without_their_values() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    assert!(device.registry_entry_id().is_ok());
    assert!(device.fingerprint().is_ok());
    assert_eq!(
        recording.take(),
        ["device.registry_entry_id ok", "device.fingerprint ok"]
    );
}

#[test]
fn a_missing_port_is_written_as_unsupported() {
    // 口を得た後に中の口が無くなる場合。
    for index in 0..port_failable().len() {
        let (name, call) = port_failable()[index];
        let (inner, ops, _) = Counted::with_ports(None, Ports::FirstOnly);
        let (device, mut recording) = Recording::wrap(inner);
        assert!(call(&*device).is_err());
        assert!(ops.borrow().is_empty());
        assert_line(&recording.take(), name, "Unsupported");
    }
}

#[test]
fn only_operations_that_make_or_release_a_resource_write_among_the_others() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let mut written = 0;
    for (name, call) in others() {
        call(&*device);
        let lines = recording.take();
        if RECORDED_OTHERS.contains(&name) {
            assert_line(&lines, name, "ok");
            written += 1;
        } else {
            assert!(lines.is_empty(), "{name}: {lines:?}");
        }
    }
    let graphics = 3 * usize::from(cfg!(feature = "graphics"));
    assert_eq!(written, RECORDED_OTHERS.len() - 3 + graphics);
}

#[test]
fn the_numbers_of_a_line_come_from_the_arguments_and_the_result() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let usage = BufferUsage::STORAGE.bits();
    let a = device.memory().allocate(7, BufferUsage::STORAGE).unwrap();
    let id = a.__backend_id();
    device.memory().upload(&a, 3, b"secret").unwrap();
    let mut encoder = device.queue().create_encoder();
    let pipeline = device
        .compute()
        .unwrap()
        .create_pipeline(
            PipelineInput::Wgsl {
                source: "secret",
                entry_point: "secret",
            },
            &BindingLayout::new(vec![0, 4]),
        )
        .unwrap();
    let pid = pipeline.__backend_id();
    device
        .queue()
        .dispatch_ex(
            &mut encoder,
            &pipeline,
            &[Binding::new(4, &a, 16)],
            &[ConstantBinding::new(9, b"secret")],
            [2, 3, 5],
            [8, 1, 1],
            &[],
        )
        .unwrap();
    device
        .queue()
        .submit(encoder, &[ImportedSemaphoreHandle::__backend_new(77)])
        .unwrap();
    device.memory().download_async(&a, 1, 2, Box::new(|_| {}));
    device.memory().free(a);
    device.destroy();
    assert_eq!(
        recording.take(),
        [
            format!("memory.allocate ok bytes=7 usage={usage} id={id}"),
            format!("memory.upload ok dst={id} offset=3 bytes=6"),
            "queue.create_encoder ok id=42".to_string(),
            format!("compute.create_pipeline ok slots=2 id={pid}"),
            format!(
                "queue.dispatch_ex ok encoder=42 pipeline={pid} x=2 y=3 z=5 slot=4 buffer={id} \
                offset=16 constants=1 threads_x=8 threads_y=1 threads_z=1 threadgroup_memory=0"
            ),
            "queue.submit ok encoder=42 wait=77 sequence=101".to_string(),
            format!("memory.download_async ok src={id} offset=1 bytes=2"),
            format!("memory.free ok buffer={id}"),
            "device.destroy ok".to_string(),
        ]
    );
}

// TASK-372
#[test]
fn a_view_creation_is_written_with_the_texture_and_the_ranges() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let textures = device.textures().unwrap();
    let texture = textures
        .create_texture(&scoped_device::texture_desc())
        .unwrap();
    let mut desc = TextureViewDescriptor::new();
    desc.base_mip_level = 2;
    desc.base_array_layer = 3;
    recording.take();
    textures.create_view(&texture, &desc).unwrap();
    assert_eq!(
        recording.take(),
        ["textures.create_view ok texture=61 base_mip_level=2 base_array_layer=3 id=64"]
    );
}

// TASK-373
#[test]
fn external_texture_operations_are_written_with_the_counts_and_ids() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let textures = device.textures().unwrap();
    let texture = textures
        .create_texture(&scoped_device::texture_desc())
        .unwrap();
    let view = textures
        .create_view(&texture, &TextureViewDescriptor::new())
        .unwrap();
    let mut desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
    desc.width = 4;
    desc.height = 8;
    recording.take();
    let external = textures.create_external_texture(&desc, &[&view]).unwrap();
    textures.destroy_external_texture(external);
    assert_eq!(
        recording.take(),
        [
            "textures.create_external_texture ok planes=1 width=4 height=8 id=65",
            "textures.destroy_external_texture ok external_texture=65",
        ]
    );
}

#[test]
fn residency_operations_are_written_with_their_numbers() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let memory = device.memory();
    let buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::STORAGE);
    let set = memory.create_residency_set().unwrap();
    memory.residency_set_add(&set, &buffer).unwrap();
    memory.residency_set_remove(&set, &buffer).unwrap();
    memory.residency_set_commit(&set).unwrap();
    memory
        .set_residency_priority(&buffer, ResidencyPriority::new(0.5).unwrap())
        .unwrap();
    memory.set_residency_limit(Some(4096)).unwrap();
    memory.set_residency_limit(None).unwrap();
    let queue = device.queue();
    let after = [fandhe_silicon_core::execution::SubmitToken::__backend_new(
        1, 7, 1,
    )];
    let commands = vec![queue.create_encoder()];
    queue
        .submit_with_residency_sets(commands, &after, &[], &[&set, &set])
        .unwrap();
    memory.release_residency_set(set);
    let bits = 0.5_f32.to_bits();
    assert_eq!(
        recording.take(),
        [
            "memory.create_residency_set ok id=61".to_string(),
            "memory.residency_set_add ok set=61 buffer=21".to_string(),
            "memory.residency_set_remove ok set=61 buffer=21".to_string(),
            "memory.residency_set_commit ok set=61".to_string(),
            format!("memory.set_residency_priority ok buffer=21 priority_bits={bits}"),
            "memory.set_residency_limit ok bytes=4096".to_string(),
            "memory.set_residency_limit ok".to_string(),
            "queue.create_encoder ok id=42".to_string(),
            "queue.submit_with_residency_sets ok encoder=42 after=7 set=61 set=61 sequence=105"
                .to_string(),
            "memory.release_residency_set ok set=61".to_string(),
        ]
    );
}

/// TASK-1817 のポインタ。
#[test]
fn heap_operations_are_written_with_their_numbers() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let memory = device.memory();
    let usage = BufferUsage::STORAGE;
    let heap = memory
        .create_heap(&HeapDescriptor::new(4096, usage))
        .unwrap();
    memory.place_buffer(&heap, 256, 80, usage).unwrap();
    memory.heap_max_available(&heap, 16).unwrap();
    memory.heap_purgeable_state(&heap).unwrap();
    memory.buffer_requirements(72, usage).unwrap();
    memory.dedicated_requirement(88, usage).unwrap();
    memory.release_heap(heap);
    let bits = usage.bits();
    assert_eq!(
        recording.take(),
        [
            format!("memory.create_heap ok bytes=4096 usage={bits} id=71"),
            format!("memory.place_buffer ok heap=71 offset=256 bytes=80 usage={bits} id=13"),
            "memory.heap_max_available ok heap=71 alignment=16 bytes=768".to_string(),
            "memory.heap_purgeable_state ok heap=71".to_string(),
            format!("memory.buffer_requirements ok bytes=72 usage={bits} size=96 alignment=32"),
            format!("memory.dedicated_requirement ok bytes=88 usage={bits}"),
            "memory.release_heap ok heap=71".to_string(),
        ]
    );
}

#[test]
fn a_mapping_line_carries_the_direction_and_the_range() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let mut buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::MAP_READ);
    let memory = device.memory();
    memory.map_async(&buffer, MapMode::Read, 8, 16, Box::new(|_| {}));
    memory.map_async(&buffer, MapMode::Write, 24, 4, Box::new(|_| {}));
    drop(memory.mapped_range(&buffer, 32, 12));
    drop(memory.mapped_range_mut(&mut buffer, 40, 20));
    memory.unmap(&mut buffer).unwrap();
    assert_eq!(
        recording.take(),
        [
            "memory.map_async ok buffer=21 write=0 offset=8 bytes=16",
            "memory.map_async ok buffer=21 write=1 offset=24 bytes=4",
            "memory.mapped_range ok buffer=21 offset=32 bytes=12",
            "memory.mapped_range_mut ok buffer=21 offset=40 bytes=20",
            "memory.unmap ok buffer=21",
        ]
    );

    let (inner, _, _) = Counted::new(Some(ContractError::DeviceMismatch));
    let (device, mut recording) = Recording::wrap(inner);
    let callback = Box::new(|_: Result<(), ContractError>| {});
    device
        .memory()
        .map_async(&buffer, MapMode::Read, 0, 8, callback);
    assert_eq!(
        recording.take(),
        ["memory.map_async DeviceMismatch buffer=21 write=0 offset=0 bytes=8"]
    );
}

/// 確定の行が書かれるのは、返った値の確定がこの包みを通るときだけ。
#[test]
fn finishing_a_staging_write_goes_through_the_scoped_device() {
    let (inner, _, _) = Counted::new(None);
    let finish_fail = std::rc::Rc::clone(&inner.finish_fail);
    let (device, mut recording) = Recording::wrap(inner);
    let buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::UPLOAD);
    let memory = device.memory();
    let write = memory.write_buffer_with(&buffer, 8, 12).unwrap();
    assert_eq!(
        recording.take(),
        ["memory.write_buffer_with ok dst=21 offset=8 bytes=12"]
    );
    write.finish().unwrap();
    assert_eq!(
        recording.take(),
        ["memory.finish_buffer_write ok dst=21 offset=8 bytes=12"]
    );

    let write = memory.write_buffer_with(&buffer, 16, 4).unwrap();
    recording.take();
    *finish_fail.borrow_mut() = Some(ContractError::InvalidArgument("secret".into()));
    write.finish().unwrap_err();
    assert_eq!(
        recording.take(),
        ["memory.finish_buffer_write InvalidArgument dst=21 offset=16 bytes=4"]
    );
}

#[test]
fn a_checked_set_is_written_when_it_is_made_and_when_it_is_used() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let pipeline = PipelineHandle::__backend_new(51, 1);
    let buffers =
        [21, 22].map(|id| BufferHandle::__backend_new(1, id, 1, 64, BufferUsage::STORAGE));
    let bindings = [
        Binding::new(4, &buffers[0], 16),
        Binding::new(2, &buffers[1], 0),
    ];
    let consts = [ConstantBinding::new(9, b"key.")];
    let declared = [4, 2, 9].map(|slot| OperandSpec {
        slot,
        dtype: DType::U32,
        shape: &[1],
        stride: &[1],
        alignment: 0,
    });
    let queue = device.queue();
    let Ok(checked) = queue.check_bindings(&pipeline, &bindings, &consts, &declared) else {
        panic!("the set passes the checks");
    };
    queue
        .dispatch_prechecked(
            &mut CommandEncoder::__backend_new(42, None),
            &checked,
            [2, 3, 5],
            [8, 1, 1],
            &[ThreadgroupMemory::new(0, 16)],
        )
        .unwrap();
    assert_eq!(
        recording.take(),
        [
            "queue.check_bindings ok pipeline=51 slot=4 buffer=21 offset=16 \
            slot=2 buffer=22 offset=0 constants=1 declared=3",
            "queue.dispatch_prechecked ok encoder=42 pipeline=51 x=2 y=3 z=5 \
            slot=4 buffer=21 offset=16 slot=2 buffer=22 offset=0 \
            constants=1 threads_x=8 threads_y=1 threads_z=1 threadgroup_memory=1",
        ]
    );
}

#[test]
fn launch_attributes_are_written_only_when_they_are_given() {
    use fandhe_silicon_core::launch_attributes::LaunchAttributes;

    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let none = LaunchAttributes::new();
    for attributes in [none, none.with_cluster_size([2, 1, 3]).with_cooperative()] {
        device
            .queue()
            .dispatch_with_attributes(
                &mut CommandEncoder::__backend_new(42, None),
                &PipelineHandle::__backend_new(51, 1),
                &[],
                &[],
                [2, 3, 6],
                [8, 1, 1],
                &[],
                &attributes,
            )
            .unwrap();
    }
    let line = "queue.dispatch_with_attributes ok encoder=42 pipeline=51 x=2 y=3 z=6 \
                constants=0 threads_x=8 threads_y=1 threads_z=1 threadgroup_memory=0";
    assert_eq!(
        recording.take(),
        [
            line.to_string(),
            format!("{line} cluster_x=2 cluster_y=1 cluster_z=3 cooperative=1"),
        ]
    );
}

/// TASK-2803 のポインタ。
#[test]
fn a_complex_operation_is_written_with_its_numbers() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let [a, b, out] =
        [21, 22, 23].map(|id| BufferHandle::__backend_new(1, id, 1, 64, BufferUsage::STORAGE));
    let at = |buffer, offset| ComplexBuffer { buffer, offset };
    device
        .complex()
        .unwrap()
        .record_complex(
            &mut CommandEncoder::__backend_new(42, None),
            ComplexOp::Add,
            ComplexPrecision::F32,
            2,
            &[at(&a, 8), at(&b, 16)],
            at(&out, 24),
        )
        .unwrap();
    assert_eq!(
        recording.take(),
        [
            "complex.record_complex ok encoder=42 elements=2 input=21 offset=8 input=22 offset=16 \
            output=23 offset=24"
        ]
    );
}

#[test]
fn a_thread_grid_and_the_maximum_are_written_under_their_own_names() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let pipeline = PipelineHandle::__backend_new(51, 1);
    device
        .queue()
        .dispatch_threads_ex(
            &mut CommandEncoder::__backend_new(42, None),
            &pipeline,
            &[],
            &[],
            [1001, 3, 5],
            [8, 2, 1],
            &[],
        )
        .unwrap();
    let max = device.compute().unwrap().pipeline_max_threads(&pipeline);
    assert_eq!(max, Ok(896));
    assert_eq!(
        recording.take(),
        [
            "queue.dispatch_threads_ex ok encoder=42 pipeline=51 x=1001 y=3 z=5 \
            constants=0 threads_x=8 threads_y=2 threads_z=1 threadgroup_memory=0",
            "compute.pipeline_max_threads ok pipeline=51",
        ]
    );
}

#[test]
fn options_are_written_only_when_they_are_given() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let mut encoder = CommandEncoder::__backend_new(42, None);
    let pipeline = PipelineHandle::__backend_new(51, 1);
    let set = QuerySetHandle::__backend_new(1, 71, 1, QueryType::Timestamp, 4);
    let mut end_only = timed(&set);
    end_only.timestamp_writes.as_mut().unwrap().beginning_index = None;
    for options in [DispatchOptions::new(), timed(&set), end_only] {
        device
            .queue()
            .dispatch_with_options(
                &mut encoder,
                &pipeline,
                &[],
                &[],
                [2, 3, 5],
                [8, 2, 1],
                &[],
                &options,
            )
            .unwrap();
    }
    device
        .queue()
        .dispatch_checked_with_options(
            &mut encoder,
            &pipeline,
            &[],
            &[],
            &[],
            [2, 3, 5],
            [8, 2, 1],
            &[],
            &timed(&set),
        )
        .unwrap();
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "secret",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![4]);
    let options = ComputePipelineOptions::new(true);
    drop(compute.create_pipeline_with_options(input(), &layout, &options));
    let options = ComputePipelineOptions::new(false);
    drop(compute.create_pipeline_checked_with_options(input(), &layout, &[], &options));
    drop(compute.create_pipeline_with_subgroup_size(input(), &layout, &[], 32));
    let buffer = BufferHandle::__backend_new(1, 21, 1, 64, BufferUsage::STORAGE);
    let bindings = [Binding::new(4, &buffer, 16)];
    let consts = [ConstantBinding::new(9, b"key.")];
    let declared = [4, 9].map(|slot| OperandSpec {
        slot,
        dtype: DType::U32,
        shape: &[1],
        stride: &[1],
        alignment: 0,
    });
    let queue = device.queue();
    let Ok(checked) = queue.check_bindings(&pipeline, &bindings, &consts, &declared) else {
        panic!("the set passes the checks");
    };
    queue
        .dispatch_prechecked_with_options(
            &mut encoder,
            &checked,
            [2, 3, 5],
            [8, 2, 1],
            &[ThreadgroupMemory::new(0, 16)],
            &timed(&set),
        )
        .unwrap();
    let head = "ok encoder=42 pipeline=51 x=2 y=3 z=5 \
                constants=0 threads_x=8 threads_y=2 threads_z=1 threadgroup_memory=0";
    let both = "query_set=71 beginning_index=2 end_index=3";
    assert_eq!(
        recording.take(),
        [
            format!("queue.dispatch_with_options {head}"),
            format!("queue.dispatch_with_options {head} {both}"),
            format!("queue.dispatch_with_options {head} query_set=71 end_index=3"),
            format!("queue.dispatch_checked_with_options {head} declared=0 {both}"),
            "compute.create_pipeline_with_options ok slots=1 zero_initialize_workgroup_memory=1 id=58".to_string(),
            "compute.create_pipeline_checked_with_options ok slots=1 declared=0 \
                zero_initialize_workgroup_memory=0 id=59"
                .to_string(),
            "compute.create_pipeline_with_subgroup_size ok slots=1 requirements=0 subgroup_size=32 \
                id=62"
                .to_string(),
            "queue.check_bindings ok pipeline=51 slot=4 buffer=21 offset=16 constants=1 declared=2"
                .to_string(),
            format!(
                "queue.dispatch_prechecked_with_options ok encoder=42 pipeline=51 x=2 y=3 z=5 \
                slot=4 buffer=21 offset=16 constants=1 threads_x=8 threads_y=2 threads_z=1 \
                threadgroup_memory=1 {both}"
            ),
        ]
    );
}

#[cfg(feature = "shader-validation")]
#[test]
fn creations_with_a_shader_validation_are_written_without_the_source() {
    use fandhe_silicon_core::execution::PipelineShaderValidation::{Default, Enabled};

    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "secret",
        entry_point: "secret",
    };
    let layout = BindingLayout::new(vec![4]);
    drop(compute.create_pipeline_with_validation(input(), &layout, Default));
    drop(compute.create_pipeline_checked_with_validation(input(), &layout, &[], Enabled));
    assert_eq!(
        recording.take(),
        [
            "compute.create_pipeline_with_validation ok slots=1 shader_validation=0 id=60",
            concat!(
                "compute.create_pipeline_checked_with_validation ok slots=1 declared=0 ",
                "shader_validation=1 id=61"
            ),
        ]
    );
}

#[cfg(feature = "hot-reload")]
#[test]
fn replacements_are_written_without_the_source() {
    use fandhe_silicon_core::execution::PipelineHandle;

    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "secret",
        entry_point: "secret",
    };
    let mut pipeline = PipelineHandle::__backend_new(51, 11);
    assert_eq!(compute.replace_pipeline(&mut pipeline, input()), Ok(()));
    assert_eq!(
        compute.replace_pipeline_checked(&mut pipeline, input(), &[]),
        Ok(())
    );
    assert_eq!(
        recording.take(),
        [
            "compute.replace_pipeline ok pipeline=51",
            "compute.replace_pipeline_checked ok pipeline=51 declared=0",
        ]
    );
}

#[test]
fn a_failed_download_is_written_with_the_value_the_callback_receives() {
    let error = ContractError::InvalidArgument("secret".to_string());
    let (inner, _, _) = Counted::new(Some(error.clone()));
    let (device, mut recording) = Recording::wrap(inner);
    let (buffer, _, _) = Counted::new(None);
    let buffer = __backend_scoped(Box::new(buffer))
        .memory()
        .allocate(4, BufferUsage::STORAGE)
        .unwrap();
    let got = std::sync::Arc::new(std::sync::Mutex::new(None));
    let sink = std::sync::Arc::clone(&got);
    device.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| *sink.lock().unwrap() = Some(r)),
    );
    assert_eq!(got.lock().unwrap().take(), Some(Err(error)));
    let id = buffer.__backend_id();
    assert_eq!(
        recording.take(),
        [format!(
            "memory.download_async InvalidArgument src={id} offset=0 bytes=4"
        )]
    );
}

#[test]
fn a_line_is_written_before_the_functions_of_the_caller_run() {
    let (inner, _, _) = Counted::new(None);
    inner
        .reports
        .borrow_mut()
        .push(ContractError::AllocationFailed { requested_bytes: 8 });
    let (device, recording) = Recording::wrap(inner);
    let path = recording.dir.join("fandhe-silicon-trace-1.txt");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // 呼び手の関数が呼ばれた時点の、記録の最後の行を控える。
    let last_line = move || {
        let text = std::fs::read_to_string(&path).expect("read the recording");
        text.lines().last().unwrap().to_string()
    };

    let (read, sink) = (last_line.clone(), std::sync::Arc::clone(&seen));
    device
        .errors()
        .set_uncaptured_error_callback(Box::new(move |_| sink.lock().unwrap().push(read())));
    let buffer = device.memory().allocate(4, BufferUsage::STORAGE).unwrap();

    let sink = std::sync::Arc::clone(&seen);
    device.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |_| sink.lock().unwrap().push(last_line())),
    );

    let seen = seen.lock().unwrap();
    let [report, download] = &seen[..] else {
        panic!("expected two calls, got {seen:?}");
    };
    assert!(report.starts_with("memory.allocate ok "), "{report}");
    assert!(
        download.starts_with("memory.download_async ok "),
        "{download}"
    );
}

#[cfg(feature = "graphics")]
#[test]
fn a_rejected_render_encoder_is_written_by_the_name_of_its_error() {
    use fandhe_silicon_core::render_target::RenderTargetHandle;

    let (mut inner, _, _) = Counted::new(None);
    inner.reject = Some(ContractError::DeviceMismatch);
    let (device, mut recording) = Recording::wrap(inner);
    let target = RenderTargetHandle::__backend_new(1, 5, 1);
    let depth = RenderTargetHandle::__backend_new(1, 6, 1);
    let gfx = device.graphics().unwrap();
    let a = gfx.create_render_encoder(&target).__backend_id();
    let b = gfx
        .create_render_encoder_with_depth(&target, &depth, [0.0; 4])
        .__backend_id();
    assert_eq!(
        recording.take(),
        [
            format!("graphics.create_render_encoder DeviceMismatch target=5 id={a}"),
            format!(
                "graphics.create_render_encoder_with_depth DeviceMismatch target=5 depth_target=6 id={b}"
            ),
        ]
    );
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn waiting_for_the_device_is_written() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    let result = device.wait_device(None);
    assert_line(
        &recording.take(),
        "wait_device",
        if result.is_ok() { "ok" } else { "Unsupported" },
    );
}

#[test]
fn a_recorded_wrapper_can_be_taken_off() {
    let (inner, _, _) = Counted::new(None);
    let (device, _recording) = Recording::wrap(inner);
    assert!(as_custom::<Counted>(__backend_unscoped(&*device)).is_some());
}

/// TASK-1423 のポインタ。
#[test]
fn the_trace_status_of_a_recorded_wrapper_is_read_without_writing_a_line() {
    let (inner, _, _) = Counted::new(None);
    let (device, mut recording) = Recording::wrap(inner);
    assert_eq!(device.trace_status(), TraceStatus::Recording);
    assert_eq!(recording.take(), Vec::<String>::new());
    device
        .memory()
        .allocate(8, BufferUsage::STORAGE)
        .expect("allocate");
    assert_eq!(recording.take().len(), 1);
    assert_eq!(device.trace_status(), TraceStatus::Recording);
    assert_eq!(recording.take(), Vec::<String>::new());
    let again = __backend_scoped(device);
    assert_eq!(again.trace_status(), TraceStatus::Recording);
}
