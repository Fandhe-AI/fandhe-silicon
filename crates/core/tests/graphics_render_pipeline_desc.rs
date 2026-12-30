//! 描画パイプラインの記述子の型と検査を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2260）。

use core::ptr;

use fandhe_silicon_core::binding::{PipelineLayout, PipelineLayoutDescriptor};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    ColorTargetState, DepthBiasState, DepthStencilState, FragmentState, MeshPipelineDescriptor,
    MeshState, MultisampleState, PrimitiveState, PrimitiveTopology, RenderPipelineDescriptor,
    ShaderEntry, ShaderEntryStage, ShaderModuleSource, StencilState, TaskState, VertexBufferLayout,
    VertexState, VertexStepMode, ViewMask, check_color_formats_match, check_color_target_formats,
    check_pipeline_outputs, select_shader_entry,
};
use fandhe_silicon_core::pipeline_cache::PipelineCacheHandle;
use fandhe_silicon_core::texture_format::TextureFormat;

const WGSL: ShaderModuleSource<'static> = ShaderModuleSource::Wgsl { source: "" };

fn invalid<T>(message: &str) -> Result<T, ContractError> {
    Err(ContractError::InvalidArgument(message.to_string()))
}

fn rejected<T>(kind: &'static str, reason: &str) -> Result<T, ContractError> {
    Err(ContractError::ArtifactRejected {
        kind,
        reason: reason.to_string(),
    })
}

fn depth_state() -> DepthStencilState {
    DepthStencilState {
        format: TextureFormat::Depth32Float,
        depth_write_enabled: Some(true),
        depth_compare: None,
        stencil: StencilState::default(),
        bias: DepthBiasState::default(),
    }
}

fn target(format: TextureFormat) -> Option<ColorTargetState> {
    Some(ColorTargetState::new(format))
}

fn formats(targets: &[Option<ColorTargetState>]) -> Vec<Option<TextureFormat>> {
    targets
        .iter()
        .map(|t| t.as_ref().map(|t| t.format))
        .collect()
}

fn pipeline_layout() -> PipelineLayout {
    PipelineLayout::__backend_new(1, &PipelineLayoutDescriptor::new(&[], 0))
}

fn line_list() -> PrimitiveState {
    let mut primitive = PrimitiveState::default();
    primitive.topology = PrimitiveTopology::LineList;
    primitive
}

fn four_samples() -> MultisampleState {
    let mut multisample = MultisampleState::default();
    multisample.count = 4;
    multisample
}

#[test]
fn render_descriptor_keeps_every_field() {
    let layout = pipeline_layout();
    let cache = PipelineCacheHandle::__backend_new(1, ());
    let buffers = [
        None,
        Some(VertexBufferLayout {
            array_stride: 16,
            step_mode: VertexStepMode::Instance,
            attributes: &[],
        }),
    ];
    let targets = [None, target(TextureFormat::Rgba8Unorm), None];

    let mut vertex = VertexState::new(ShaderModuleSource::Wgsl { source: "vs" });
    vertex.entry_point = Some("vs_main");
    vertex.buffers = &buffers;
    let mut fragment = FragmentState::new(ShaderModuleSource::Msl { source: "fs" });
    fragment.entry_point = Some("fs_main");
    fragment.targets = &targets;

    let mut desc = RenderPipelineDescriptor::new(vertex);
    desc.label = Some("render");
    desc.fragment = Some(fragment);
    desc.layout = Some(&layout);
    desc.primitive = line_list();
    desc.depth_stencil = Some(depth_state());
    desc.multisample = four_samples();
    desc.multiview_mask = Some(ViewMask::from_bits(0b11));
    desc.cache = Some(&cache);

    assert_eq!(desc.label, Some("render"));
    assert!(matches!(
        desc.vertex.module,
        ShaderModuleSource::Wgsl { source: "vs" }
    ));
    assert_eq!(desc.vertex.entry_point, Some("vs_main"));
    assert_eq!(desc.vertex.buffers, &buffers);
    let fragment = desc.fragment.as_ref().expect("fragment");
    assert!(matches!(
        fragment.module,
        ShaderModuleSource::Msl { source: "fs" }
    ));
    assert_eq!(fragment.entry_point, Some("fs_main"));
    assert_eq!(fragment.targets, &targets);
    assert_eq!(desc.color_targets(), &targets);
    assert!(desc.layout.is_some_and(|l| ptr::eq(l, &layout)));
    assert_eq!(desc.primitive, line_list());
    assert_eq!(desc.depth_stencil, Some(depth_state()));
    assert_eq!(desc.multisample, four_samples());
    assert_eq!(desc.multiview_mask, Some(ViewMask::from_bits(0b11)));
    assert!(desc.cache.is_some_and(|c| ptr::eq(c, &cache)));
}

#[test]
fn mesh_descriptor_keeps_every_field() {
    let layout = pipeline_layout();
    let cache = PipelineCacheHandle::__backend_new(1, ());
    let targets = [target(TextureFormat::Bgra8Unorm), None];

    let mut mesh = MeshState::new(ShaderModuleSource::Msl { source: "ms" });
    mesh.entry_point = Some("ms_main");
    let mut desc = MeshPipelineDescriptor::new(mesh);
    assert!(desc.task.is_none());

    let mut task = TaskState::new(ShaderModuleSource::Msl { source: "ts" });
    task.entry_point = Some("ts_main");
    let mut fragment = FragmentState::new(ShaderModuleSource::Msl { source: "fs" });
    fragment.targets = &targets;

    desc.label = Some("mesh");
    desc.task = Some(task);
    desc.fragment = Some(fragment);
    desc.layout = Some(&layout);
    desc.primitive = line_list();
    desc.depth_stencil = Some(depth_state());
    desc.multisample = four_samples();
    desc.multiview_mask = Some(ViewMask::from_bits(0b101));
    desc.cache = Some(&cache);

    assert_eq!(desc.label, Some("mesh"));
    let task = desc.task.as_ref().expect("task");
    assert!(matches!(
        task.module,
        ShaderModuleSource::Msl { source: "ts" }
    ));
    assert_eq!(task.entry_point, Some("ts_main"));
    assert!(matches!(
        desc.mesh.module,
        ShaderModuleSource::Msl { source: "ms" }
    ));
    assert_eq!(desc.mesh.entry_point, Some("ms_main"));
    let fragment = desc.fragment.as_ref().expect("fragment");
    assert!(matches!(
        fragment.module,
        ShaderModuleSource::Msl { source: "fs" }
    ));
    assert_eq!(desc.color_targets(), &targets);
    assert!(desc.layout.is_some_and(|l| ptr::eq(l, &layout)));
    assert_eq!(desc.primitive, line_list());
    assert_eq!(desc.depth_stencil, Some(depth_state()));
    assert_eq!(desc.multisample, four_samples());
    assert_eq!(desc.multiview_mask, Some(ViewMask::from_bits(0b101)));
    assert!(desc.cache.is_some_and(|c| ptr::eq(c, &cache)));
}

fn entries() -> [ShaderEntry<'static>; 4] {
    [
        ShaderEntry::new("main", ShaderEntryStage::Vertex),
        ShaderEntry::new("main", ShaderEntryStage::Fragment),
        ShaderEntry::new("a", ShaderEntryStage::Compute),
        ShaderEntry::new("b", ShaderEntryStage::Compute),
    ]
}

fn select(
    stage: ShaderEntryStage,
    entry_point: Option<&str>,
) -> Result<ShaderEntry<'static>, ContractError> {
    select_shader_entry("msl", &entries(), stage, entry_point)
}

#[test]
fn entry_is_selected_by_stage_and_name() {
    let entries = entries();
    assert_eq!(
        select(ShaderEntryStage::Vertex, Some("main")),
        Ok(entries[0])
    );
    assert_eq!(
        select(ShaderEntryStage::Fragment, Some("main")),
        Ok(entries[1])
    );
    assert_eq!(select(ShaderEntryStage::Compute, Some("b")), Ok(entries[3]));
}

#[test]
fn unnamed_entry_is_selected_only_when_the_stage_has_one() {
    assert_eq!(select(ShaderEntryStage::Fragment, None), Ok(entries()[1]));
    assert_eq!(
        select(ShaderEntryStage::Mesh, None),
        rejected("msl", "no entry point was found for stage mesh")
    );
    assert_eq!(
        select_shader_entry("msl", &[], ShaderEntryStage::Vertex, None),
        rejected("msl", "no entry point was found for stage vertex")
    );
    assert_eq!(
        select(ShaderEntryStage::Compute, None),
        rejected(
            "msl",
            "multiple entry points were found for stage compute, but no entry point was specified"
        )
    );
}

#[test]
fn unmatched_name_is_rejected_without_echoing_it() {
    assert_eq!(
        select(ShaderEntryStage::Vertex, Some("hidden_name")),
        rejected("msl", "entry point not found")
    );
    assert_eq!(
        select(ShaderEntryStage::Vertex, Some("")),
        rejected("msl", "entry point not found")
    );
    assert_eq!(
        select(ShaderEntryStage::Mesh, Some("a")),
        rejected(
            "msl",
            "entry point not found: declared for stage compute, not mesh"
        )
    );
}

#[test]
fn rejection_carries_the_passed_kind() {
    assert_eq!(
        select_shader_entry("spirv", &[], ShaderEntryStage::Vertex, Some("main")),
        rejected::<ShaderEntry<'_>>("spirv", "entry point not found")
    );
}

#[test]
fn nul_in_entry_name_is_invalid() {
    assert_eq!(
        select(ShaderEntryStage::Vertex, Some("main\0")),
        invalid("entry point name contains NUL")
    );
    let entries = [ShaderEntry::new("ma\0in", ShaderEntryStage::Vertex)];
    assert_eq!(
        select_shader_entry("msl", &entries, ShaderEntryStage::Vertex, None),
        invalid("entry point name contains NUL")
    );
}

#[test]
fn descriptor_entry_points_drive_the_selection() {
    let mut vertex = VertexState::new(WGSL);
    vertex.entry_point = Some("main");
    let mut render = RenderPipelineDescriptor::new(vertex);
    render.fragment = Some(FragmentState::new(WGSL));
    let listed = entries();
    assert_eq!(
        select(ShaderEntryStage::Vertex, render.vertex.entry_point),
        Ok(listed[0])
    );
    let fragment_name = render.fragment.as_ref().and_then(|f| f.entry_point);
    assert_eq!(
        select(ShaderEntryStage::Fragment, fragment_name),
        Ok(listed[1])
    );

    let mesh_entries = [
        ShaderEntry::new("ts", ShaderEntryStage::Task),
        ShaderEntry::new("ms", ShaderEntryStage::Mesh),
    ];
    let mut mesh = MeshState::new(WGSL);
    mesh.entry_point = Some("ms");
    let mut desc = MeshPipelineDescriptor::new(mesh);
    desc.task = Some(TaskState::new(WGSL));
    let task_name = desc.task.as_ref().and_then(|t| t.entry_point);
    assert_eq!(
        select_shader_entry("msl", &mesh_entries, ShaderEntryStage::Task, task_name),
        Ok(mesh_entries[0])
    );
    assert_eq!(
        select_shader_entry(
            "msl",
            &mesh_entries,
            ShaderEntryStage::Mesh,
            desc.mesh.entry_point
        ),
        Ok(mesh_entries[1])
    );
}

/// `targets` を持つ描画の記述子。
fn with_targets(targets: &[Option<ColorTargetState>]) -> RenderPipelineDescriptor<'_> {
    let mut fragment = FragmentState::new(WGSL);
    fragment.targets = targets;
    let mut desc = RenderPipelineDescriptor::new(VertexState::new(WGSL));
    desc.fragment = Some(fragment);
    desc
}

#[test]
fn color_target_count_is_limited_including_gaps() {
    let targets = [target(TextureFormat::Rgba8Unorm), None];
    let desc = with_targets(&targets);
    assert_eq!(check_color_target_formats(desc.color_targets(), 2), Ok(()));
    assert_eq!(
        check_color_target_formats(desc.color_targets(), 1),
        invalid("too many color targets: 2 > 1")
    );
    assert_eq!(
        check_color_target_formats(with_targets(&[]).color_targets(), 0),
        Ok(())
    );
}

#[test]
fn color_target_without_color_aspect_is_invalid() {
    let cases = [
        (
            TextureFormat::Depth32Float,
            "color target 1 has no color aspect: Depth32Float",
        ),
        (
            TextureFormat::Stencil8,
            "color target 1 has no color aspect: Stencil8",
        ),
        (
            TextureFormat::NV12,
            "color target 1 has no color aspect: NV12",
        ),
    ];
    for (format, message) in cases {
        let targets = [target(TextureFormat::Rgba8Unorm), target(format)];
        let desc = with_targets(&targets);
        assert_eq!(
            check_color_target_formats(desc.color_targets(), 8),
            invalid(message)
        );
        // 長さと形式の両方が誤りなら、長さが先。
        assert_eq!(
            check_color_target_formats(desc.color_targets(), 1),
            invalid("too many color targets: 2 > 1")
        );
    }
    let two_bad = [
        None,
        target(TextureFormat::Stencil8),
        target(TextureFormat::Depth32Float),
    ];
    assert_eq!(
        check_color_target_formats(with_targets(&two_bad).color_targets(), 8),
        invalid("color target 1 has no color aspect: Stencil8")
    );
}

#[test]
fn pipeline_colors_match_the_render_pass_slot_by_slot() {
    const A: Option<TextureFormat> = Some(TextureFormat::Rgba8Unorm);
    const B: Option<TextureFormat> = Some(TextureFormat::Bgra8Unorm);
    let targets = [
        target(TextureFormat::Rgba8Unorm),
        None,
        target(TextureFormat::Bgra8Unorm),
        None,
    ];
    let pipeline = formats(with_targets(&targets).color_targets());
    let check = |pass: &[Option<TextureFormat>]| check_color_formats_match(&pipeline, pass);

    assert_eq!(check(&[A, None, B, None]), Ok(()));
    assert_eq!(
        check(&[A, None, B]),
        invalid("color target count mismatch: pipeline has 4, render pass has 3")
    );
    assert_eq!(
        check(&[A, None, B, None, None]),
        invalid("color target count mismatch: pipeline has 4, render pass has 5")
    );
    assert_eq!(
        check(&[B, None, B, None]),
        invalid(
            "color target 0 mismatch: pipeline has Some(Rgba8Unorm), render pass has Some(Bgra8Unorm)"
        )
    );
    assert_eq!(
        check(&[A, A, B, None]),
        invalid("color target 1 mismatch: pipeline has None, render pass has Some(Rgba8Unorm)")
    );
    assert_eq!(
        check(&[A, None, None, None]),
        invalid("color target 2 mismatch: pipeline has Some(Bgra8Unorm), render pass has None")
    );
    assert_eq!(
        check(&[B, None, A, None]),
        invalid(
            "color target 0 mismatch: pipeline has Some(Rgba8Unorm), render pass has Some(Bgra8Unorm)"
        )
    );
}

#[test]
fn descriptor_without_fragment_has_no_color_outputs() {
    let render = RenderPipelineDescriptor::new(VertexState::new(WGSL));
    let mesh = MeshPipelineDescriptor::new(MeshState::new(WGSL));
    for targets in [render.color_targets(), mesh.color_targets()] {
        assert!(targets.is_empty());
        assert_eq!(check_color_target_formats(targets, 0), Ok(()));
        assert_eq!(check_color_formats_match(&formats(targets), &[]), Ok(()));
        assert_eq!(
            check_color_formats_match(&formats(targets), &[Some(TextureFormat::Rgba8Unorm)]),
            invalid("color target count mismatch: pipeline has 0, render pass has 1")
        );
    }
}

#[test]
fn render_descriptor_needs_a_fragment_or_depth_stencil() {
    let check = |d: &RenderPipelineDescriptor<'_>| {
        check_pipeline_outputs(d.fragment.as_ref(), d.depth_stencil.as_ref())
    };
    let mut desc = RenderPipelineDescriptor::new(VertexState::new(WGSL));
    assert_eq!(
        check(&desc),
        invalid("pipeline has neither a fragment state nor a depth stencil state")
    );
    desc.depth_stencil = Some(depth_state());
    assert_eq!(check(&desc), Ok(()));
    // `targets` が空でも、フラグメントの段があれば通る。
    desc.fragment = Some(FragmentState::new(WGSL));
    assert_eq!(check(&desc), Ok(()));
    desc.depth_stencil = None;
    assert_eq!(check(&desc), Ok(()));
}

#[test]
fn mesh_descriptor_needs_a_fragment_or_depth_stencil() {
    let check = |d: &MeshPipelineDescriptor<'_>| {
        check_pipeline_outputs(d.fragment.as_ref(), d.depth_stencil.as_ref())
    };
    let mut desc = MeshPipelineDescriptor::new(MeshState::new(WGSL));
    assert_eq!(
        check(&desc),
        invalid("pipeline has neither a fragment state nor a depth stencil state")
    );
    desc.depth_stencil = Some(depth_state());
    assert_eq!(check(&desc), Ok(()));
    desc.fragment = Some(FragmentState::new(WGSL));
    assert_eq!(check(&desc), Ok(()));
    desc.depth_stencil = None;
    assert_eq!(check(&desc), Ok(()));
}
