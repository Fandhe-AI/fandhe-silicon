//! 描画パスの記述子の型を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2251）。

use core::ptr;

use fandhe_silicon_core::graphics::{
    AttachmentSource, Color, ColorAttachment, DepthAttachment, LoadOp, Operations,
    RenderPassDescriptor, RenderPassTimestampWrites, StencilAttachment, StoreOp, ViewMask,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureUsage, TextureView,
};
use fandhe_silicon_core::texture_format::TextureFormat;

const BLACK: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

fn texture() -> TextureHandle {
    let desc = TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        TextureFormat::Rgba8Unorm,
        TextureUsage::empty(),
    );
    TextureHandle::__backend_new(1, 2, 3, &desc)
}

fn assert_render_target(source: AttachmentSource<'_>, expected: &RenderTargetHandle) {
    match source {
        AttachmentSource::RenderTarget(h) => assert!(ptr::eq(h, expected)),
        _ => panic!("expected a render target"),
    }
}

fn assert_texture_view(source: AttachmentSource<'_>, expected: &TextureView<'_>) {
    match source {
        AttachmentSource::TextureView(v) => assert!(ptr::eq(v, expected)),
        _ => panic!("expected a texture view"),
    }
}

#[test]
fn value_defaults() {
    assert_eq!(LoadOp::<f32>::default(), LoadOp::Clear(0.0));
    assert_eq!(LoadOp::<u32>::default(), LoadOp::Clear(0));
    assert_eq!(LoadOp::<Color>::default(), LoadOp::Clear(BLACK));
    assert_eq!(StoreOp::default(), StoreOp::Store);
    let ops = Operations::<f32>::default();
    assert_eq!(ops.load, LoadOp::Clear(0.0));
    assert_eq!(ops.store, StoreOp::Store);
    assert_eq!(Color::default(), BLACK);
}

#[test]
fn attachment_new_fills_the_fields() {
    let target = RenderTargetHandle::__backend_new(1, 2, 3);
    let source = AttachmentSource::RenderTarget(&target);

    let color = ColorAttachment::new(source);
    assert_render_target(color.source, &target);
    assert_eq!(color.depth_slice, None);
    assert!(color.resolve_target.is_none());
    assert_eq!(color.ops.load, LoadOp::Clear(BLACK));
    assert_eq!(color.ops.store, StoreOp::Store);

    let depth = DepthAttachment::new(source);
    assert_render_target(depth.source, &target);
    assert_eq!(
        depth.depth_ops,
        Some(Operations {
            load: LoadOp::Clear(0.0),
            store: StoreOp::Store,
        })
    );

    let stencil = StencilAttachment::new(source);
    assert_render_target(stencil.source, &target);
    assert_eq!(
        stencil.stencil_ops,
        Some(Operations {
            load: LoadOp::Clear(0),
            store: StoreOp::Store,
        })
    );
}

#[test]
fn timestamp_writes_and_descriptor_new_fill_the_fields() {
    let set = QuerySetHandle::__backend_new(1, 2, 3, QueryType::Timestamp, 2);
    let writes = RenderPassTimestampWrites::new(&set);
    assert!(ptr::eq(writes.query_set, &set));
    assert_eq!(writes.beginning_index, None);
    assert_eq!(writes.end_index, None);

    let colors: [Option<ColorAttachment<'_>>; 1] = [None];
    let desc = RenderPassDescriptor::new(&colors);
    assert!(ptr::eq(desc.color_attachments, &colors[..]));
    assert!(desc.depth_attachment.is_none());
    assert!(desc.stencil_attachment.is_none());
    assert!(desc.occlusion_query_set.is_none());
    assert!(desc.timestamp_writes.is_none());
    assert_eq!(desc.view_mask, None);
}

#[test]
fn modified_descriptor_reads_back() {
    let target = RenderTargetHandle::__backend_new(1, 2, 3);
    let handle = texture();
    let view = TextureView::__backend_new(&handle, 1, 4, 3);
    let occlusion = QuerySetHandle::__backend_new(1, 5, 3, QueryType::Occlusion, 4);
    let timestamps = QuerySetHandle::__backend_new(1, 6, 3, QueryType::Timestamp, 2);

    let red = Color {
        r: 1.0,
        g: 0.25,
        b: 0.5,
        a: 0.75,
    };
    let mut color = ColorAttachment::new(AttachmentSource::TextureView(&view));
    color.depth_slice = Some(3);
    color.resolve_target = Some(AttachmentSource::RenderTarget(&target));
    color.ops = Operations {
        load: LoadOp::Clear(red),
        store: StoreOp::Discard,
    };
    let colors = [None, Some(color)];

    let mut depth = DepthAttachment::new(AttachmentSource::RenderTarget(&target));
    depth.depth_ops = None;
    let mut stencil = StencilAttachment::new(AttachmentSource::TextureView(&view));
    stencil.stencil_ops = Some(Operations {
        load: LoadOp::Load,
        store: StoreOp::Discard,
    });
    let mut writes = RenderPassTimestampWrites::new(&timestamps);
    writes.beginning_index = Some(0);
    writes.end_index = Some(1);

    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(depth);
    desc.stencil_attachment = Some(stencil);
    desc.occlusion_query_set = Some(&occlusion);
    desc.timestamp_writes = Some(writes);
    desc.view_mask = Some(ViewMask::from_bits(0b101));

    assert_eq!(desc.color_attachments.len(), 2);
    assert!(desc.color_attachments[0].is_none());
    let read = desc.color_attachments[1].expect("second slot");
    assert_texture_view(read.source, &view);
    assert_eq!(read.depth_slice, Some(3));
    assert_render_target(read.resolve_target.expect("resolve target"), &target);
    assert_eq!(read.ops.load, LoadOp::Clear(red));
    assert_eq!(read.ops.store, StoreOp::Discard);

    let read = desc.depth_attachment.expect("depth");
    assert_render_target(read.source, &target);
    assert_eq!(read.depth_ops, None);

    let read = desc.stencil_attachment.expect("stencil");
    assert_texture_view(read.source, &view);
    assert_eq!(
        read.stencil_ops,
        Some(Operations {
            load: LoadOp::Load,
            store: StoreOp::Discard,
        })
    );

    assert!(ptr::eq(
        desc.occlusion_query_set.expect("occlusion set"),
        &occlusion
    ));
    let read = desc.timestamp_writes.expect("timestamp writes");
    assert!(ptr::eq(read.query_set, &timestamps));
    assert_eq!(read.beginning_index, Some(0));
    assert_eq!(read.end_index, Some(1));
    assert_eq!(desc.view_mask, Some(ViewMask::from_bits(0b101)));
}

#[test]
fn dont_care_has_no_value() {
    let op: LoadOp<f32> = LoadOp::DontCare;
    assert_ne!(op, LoadOp::Clear(0.0));
    assert_ne!(op, LoadOp::Load);
}
