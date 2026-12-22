//! `check_transient_attachments` を外の crate から公開のパスだけで確かめる試験（TASK-1942）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    AttachmentSource, Color, ColorAttachment, DepthAttachment, LoadOp, Operations,
    RenderPassDescriptor, StencilAttachment, StoreOp, check_transient_attachments,
};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureUsage, TextureView,
};
use fandhe_silicon_core::texture_format::TextureFormat;

const LOAD: &str = "transient attachment must be cleared or marked as don't care on load";
const STORE: &str = "transient attachment must be discarded on store";
const NO_OPS: &str = "transient attachment must have load and store operations";
const RESOLVE: &str = "transient attachment must not be a resolve target";

const BLACK: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.0,
};

fn target(id: u64) -> RenderTargetHandle {
    RenderTargetHandle::__backend_new(1, id, 3)
}

fn texture(usage: TextureUsage) -> TextureHandle {
    let desc = TextureDescriptor::new(
        TextureDimension::D2,
        TextureExtent {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        TextureFormat::Rgba8Unorm,
        usage,
    );
    TextureHandle::__backend_new(1, 2, 3, &desc)
}

fn id_of(source: &AttachmentSource<'_>) -> u64 {
    match source {
        AttachmentSource::RenderTarget(h) => h.__backend_id(),
        AttachmentSource::TextureView(v) => v.__backend_id(),
        _ => panic!("unexpected attachment source"),
    }
}

fn transient_usage() -> TextureUsage {
    TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT
}

/// `transient` に含まれる識別子の対象だけを一時的な描画先として照らす。
fn check(desc: &RenderPassDescriptor<'_>, transient: &[u64]) -> Result<(), ContractError> {
    check_transient_attachments(desc, |source| {
        Ok(if transient.contains(&id_of(source)) {
            transient_usage()
        } else {
            TextureUsage::RENDER_ATTACHMENT
        })
    })
}

/// `InvalidArgument` で、文言が `head` と `target` の並びであることを照らす。
fn assert_rejected(r: Result<(), ContractError>, head: &str, target: &str, case: &str) {
    match r {
        Err(ContractError::InvalidArgument(m)) => {
            assert!(m.starts_with(head), "{case}: message {m:?}");
            assert_eq!(m, format!("{head}: {target}"), "{case}");
        }
        other => panic!("{case}: expected InvalidArgument, got {other:?}"),
    }
}

/// load 3 値と store 2 値の全部の組と、期待する文の頭（`None` は通る）。
fn combinations<V: Copy>(clear: V) -> [(Operations<V>, Option<&'static str>); 6] {
    let ops = |load, store| Operations { load, store };
    [
        (ops(LoadOp::Clear(clear), StoreOp::Discard), None),
        (ops(LoadOp::DontCare, StoreOp::Discard), None),
        (ops(LoadOp::Load, StoreOp::Discard), Some(LOAD)),
        (ops(LoadOp::Clear(clear), StoreOp::Store), Some(STORE)),
        (ops(LoadOp::DontCare, StoreOp::Store), Some(STORE)),
        (ops(LoadOp::Load, StoreOp::Store), Some(LOAD)),
    ]
}

fn assert_outcome(r: Result<(), ContractError>, head: Option<&str>, target: &str, case: &str) {
    match head {
        Some(head) => assert_rejected(r, head, target, case),
        None => assert_eq!(r, Ok(()), "{case}"),
    }
}

fn color<'a>(
    source: AttachmentSource<'a>,
    load: LoadOp<Color>,
    store: StoreOp,
) -> ColorAttachment<'a> {
    let mut a = ColorAttachment::new(source);
    a.ops = Operations { load, store };
    a
}

fn passing_color(source: AttachmentSource<'_>) -> ColorAttachment<'_> {
    color(source, LoadOp::DontCare, StoreOp::Discard)
}

#[test]
fn color_load_store_combinations() {
    let t = target(10);
    for (ops, head) in combinations(BLACK) {
        let mut a = ColorAttachment::new(AttachmentSource::RenderTarget(&t));
        a.ops = ops;
        let colors = [Some(a)];
        let desc = RenderPassDescriptor::new(&colors);
        let case = format!("{ops:?}");
        assert_outcome(check(&desc, &[10]), head, "color attachment 0", &case);
    }
}

#[test]
fn depth_load_store_combinations() {
    let t = target(10);
    for (ops, head) in combinations(1.0_f32) {
        let mut a = DepthAttachment::new(AttachmentSource::RenderTarget(&t));
        a.depth_ops = Some(ops);
        let mut desc = RenderPassDescriptor::new(&[]);
        desc.depth_attachment = Some(a);
        let case = format!("{ops:?}");
        assert_outcome(check(&desc, &[10]), head, "depth attachment", &case);
    }
}

#[test]
fn stencil_load_store_combinations() {
    let t = target(10);
    for (ops, head) in combinations(1_u32) {
        let mut a = StencilAttachment::new(AttachmentSource::RenderTarget(&t));
        a.stencil_ops = Some(ops);
        let mut desc = RenderPassDescriptor::new(&[]);
        desc.stencil_attachment = Some(a);
        let case = format!("{ops:?}");
        assert_outcome(check(&desc, &[10]), head, "stencil attachment", &case);
    }
}

#[test]
fn transient_depth_and_stencil_require_operations() {
    let t = target(10);
    let source = AttachmentSource::RenderTarget(&t);

    let mut depth = DepthAttachment::new(source);
    depth.depth_ops = None;
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(depth);
    assert_rejected(check(&desc, &[10]), NO_OPS, "depth attachment", "depth");

    let mut stencil = StencilAttachment::new(source);
    stencil.stencil_ops = None;
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.stencil_attachment = Some(stencil);
    assert_rejected(check(&desc, &[10]), NO_OPS, "stencil attachment", "stencil");
}

#[test]
fn only_the_transient_side_of_depth_and_stencil_is_checked() {
    let d = target(10);
    let s = target(11);
    let depth_source = AttachmentSource::RenderTarget(&d);
    let stencil_source = AttachmentSource::RenderTarget(&s);

    for other in [
        Some(Operations {
            load: LoadOp::Load,
            store: StoreOp::Store,
        }),
        None,
    ] {
        let mut depth = DepthAttachment::new(depth_source);
        depth.depth_ops = Some(Operations {
            load: LoadOp::DontCare,
            store: StoreOp::Discard,
        });
        let mut stencil = StencilAttachment::new(stencil_source);
        stencil.stencil_ops = other;
        let mut desc = RenderPassDescriptor::new(&[]);
        desc.depth_attachment = Some(depth);
        desc.stencil_attachment = Some(stencil);
        assert_eq!(check(&desc, &[10]), Ok(()), "transient depth: {other:?}");
    }

    for other in [
        Some(Operations {
            load: LoadOp::Load,
            store: StoreOp::Store,
        }),
        None,
    ] {
        let mut depth = DepthAttachment::new(depth_source);
        depth.depth_ops = other;
        let mut stencil = StencilAttachment::new(stencil_source);
        stencil.stencil_ops = Some(Operations {
            load: LoadOp::DontCare,
            store: StoreOp::Discard,
        });
        let mut desc = RenderPassDescriptor::new(&[]);
        desc.depth_attachment = Some(depth);
        desc.stencil_attachment = Some(stencil);
        assert_eq!(check(&desc, &[11]), Ok(()), "transient stencil: {other:?}");
    }
}

#[test]
fn transient_resolve_target_is_rejected() {
    let source = target(10);
    let resolve = target(11);
    for (load, store) in [
        (LoadOp::DontCare, StoreOp::Discard),
        (LoadOp::Load, StoreOp::Store),
    ] {
        let mut a = color(AttachmentSource::RenderTarget(&source), load, store);
        a.resolve_target = Some(AttachmentSource::RenderTarget(&resolve));
        let colors = [Some(a)];
        let desc = RenderPassDescriptor::new(&colors);
        assert_rejected(check(&desc, &[11]), RESOLVE, "resolve target 0", "resolve");
    }
}

#[test]
fn transient_resolve_source_is_allowed() {
    let source = target(10);
    let resolve = target(11);
    let mut a = passing_color(AttachmentSource::RenderTarget(&source));
    a.resolve_target = Some(AttachmentSource::RenderTarget(&resolve));
    let colors = [Some(a)];
    let desc = RenderPassDescriptor::new(&colors);
    assert_eq!(check(&desc, &[10]), Ok(()));
}

#[test]
fn non_transient_attachments_accept_every_combination() {
    let t = target(10);
    let resolve = target(11);
    let tex = texture(TextureUsage::RENDER_ATTACHMENT);
    let view = TextureView::__backend_new(&tex, 1, 12, 3);
    for source in [
        AttachmentSource::RenderTarget(&t),
        AttachmentSource::TextureView(&view),
    ] {
        for (ops, _) in combinations(BLACK) {
            let mut a = ColorAttachment::new(source);
            a.ops = ops;
            a.resolve_target = Some(AttachmentSource::RenderTarget(&resolve));
            let colors = [Some(a)];
            let desc = RenderPassDescriptor::new(&colors);
            assert_eq!(check(&desc, &[]), Ok(()), "color {ops:?}");
        }
        for ops in combinations(1.0_f32)
            .map(|(o, _)| Some(o))
            .into_iter()
            .chain([None])
        {
            let mut depth = DepthAttachment::new(source);
            depth.depth_ops = ops;
            let mut desc = RenderPassDescriptor::new(&[]);
            desc.depth_attachment = Some(depth);
            assert_eq!(check(&desc, &[]), Ok(()), "depth {ops:?}");
        }
        for ops in combinations(1_u32)
            .map(|(o, _)| Some(o))
            .into_iter()
            .chain([None])
        {
            let mut stencil = StencilAttachment::new(source);
            stencil.stencil_ops = ops;
            let mut desc = RenderPassDescriptor::new(&[]);
            desc.stencil_attachment = Some(stencil);
            assert_eq!(check(&desc, &[]), Ok(()), "stencil {ops:?}");
        }
    }
}

#[test]
fn the_first_violation_wins() {
    let c0 = target(10);
    let c1 = target(11);
    let d = target(12);
    let s = target(13);
    let r = target(14);

    let load_and_store = color(
        AttachmentSource::RenderTarget(&c0),
        LoadOp::Load,
        StoreOp::Store,
    );
    let colors = [Some(load_and_store)];
    let desc = RenderPassDescriptor::new(&colors);
    assert_rejected(
        check(&desc, &[10]),
        LOAD,
        "color attachment 0",
        "load first",
    );

    let mut depth = DepthAttachment::new(AttachmentSource::RenderTarget(&d));
    depth.depth_ops = None;
    let mut stencil = StencilAttachment::new(AttachmentSource::RenderTarget(&s));
    stencil.stencil_ops = None;
    let mut first = passing_color(AttachmentSource::RenderTarget(&c0));
    first.resolve_target = Some(AttachmentSource::RenderTarget(&r));
    let second = color(
        AttachmentSource::RenderTarget(&c1),
        LoadOp::DontCare,
        StoreOp::Store,
    );
    let colors = [Some(first), Some(second)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(depth);
    desc.stencil_attachment = Some(stencil);

    assert_rejected(
        check(&desc, &[11, 12, 13, 14]),
        STORE,
        "color attachment 1",
        "color before depth and resolve",
    );
    assert_rejected(
        check(&desc, &[12, 13, 14]),
        NO_OPS,
        "depth attachment",
        "depth before stencil and resolve",
    );
    assert_rejected(
        check(&desc, &[13, 14]),
        NO_OPS,
        "stencil attachment",
        "stencil before resolve",
    );
    assert_rejected(check(&desc, &[14]), RESOLVE, "resolve target 0", "resolve");
}

#[test]
fn usage_is_called_once_per_target_in_order() {
    let c0 = target(10);
    let c1 = target(11);
    let shared = target(12);
    let r0 = target(13);
    let r1 = target(14);

    let mut first = passing_color(AttachmentSource::RenderTarget(&c0));
    first.resolve_target = Some(AttachmentSource::RenderTarget(&r0));
    let mut second = passing_color(AttachmentSource::RenderTarget(&c1));
    second.resolve_target = Some(AttachmentSource::RenderTarget(&r1));
    let colors = [Some(first), Some(second)];
    let mut depth = DepthAttachment::new(AttachmentSource::RenderTarget(&shared));
    depth.depth_ops = None;
    let mut stencil = StencilAttachment::new(AttachmentSource::RenderTarget(&shared));
    stencil.stencil_ops = None;
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(depth);
    desc.stencil_attachment = Some(stencil);

    let mut calls = Vec::new();
    let result = check_transient_attachments(&desc, |source| {
        calls.push(id_of(source));
        Ok(TextureUsage::RENDER_ATTACHMENT)
    });
    assert_eq!(result, Ok(()));
    assert_eq!(calls, [10, 11, 12, 12, 13, 14]);
}

#[test]
fn a_usage_error_is_returned_as_is_and_stops_the_check() {
    let c = target(10);
    let d = target(11);
    let r = target(12);
    let mut a = passing_color(AttachmentSource::RenderTarget(&c));
    a.resolve_target = Some(AttachmentSource::RenderTarget(&r));
    let colors = [Some(a)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(DepthAttachment::new(AttachmentSource::RenderTarget(&d)));

    for (failing, expected_calls) in [(10, vec![10]), (11, vec![10, 11]), (12, vec![10, 11, 12])] {
        let mut calls = Vec::new();
        let result = check_transient_attachments(&desc, |source| {
            let id = id_of(source);
            calls.push(id);
            if id == failing {
                Err(ContractError::DeviceLost { generation: 7 })
            } else {
                Ok(TextureUsage::RENDER_ATTACHMENT)
            }
        });
        assert_eq!(result, Err(ContractError::DeviceLost { generation: 7 }));
        assert_eq!(calls, expected_calls, "failing {failing}");
    }
}

#[test]
fn the_returned_usage_decides_not_the_handle_usage() {
    for (handle_usage, returned, head) in [
        (transient_usage(), TextureUsage::RENDER_ATTACHMENT, None),
        (
            TextureUsage::RENDER_ATTACHMENT,
            transient_usage(),
            Some(LOAD),
        ),
    ] {
        let tex = texture(handle_usage);
        let view = TextureView::__backend_new(&tex, 1, 10, 3);
        let a = color(
            AttachmentSource::TextureView(&view),
            LoadOp::Load,
            StoreOp::Store,
        );
        let colors = [Some(a)];
        let desc = RenderPassDescriptor::new(&colors);
        let result = check_transient_attachments(&desc, |_| Ok(returned));
        assert_outcome(result, head, "color attachment 0", "handle usage");
    }
}

#[test]
fn empty_and_none_slots() {
    let empty = RenderPassDescriptor::new(&[]);
    let mut calls = 0;
    let result = check_transient_attachments(&empty, |_| {
        calls += 1;
        Ok(transient_usage())
    });
    assert_eq!(result, Ok(()));
    assert_eq!(calls, 0);

    let t = target(10);
    let resolve = target(11);
    let mut a = passing_color(AttachmentSource::RenderTarget(&t));
    a.resolve_target = Some(AttachmentSource::RenderTarget(&resolve));
    let colors = [None, Some(a), None];
    let desc = RenderPassDescriptor::new(&colors);
    assert_rejected(check(&desc, &[11]), RESOLVE, "resolve target 1", "resolve");

    let bad = color(
        AttachmentSource::RenderTarget(&t),
        LoadOp::Load,
        StoreOp::Discard,
    );
    let colors = [None, Some(bad)];
    let desc = RenderPassDescriptor::new(&colors);
    assert_rejected(check(&desc, &[10]), LOAD, "color attachment 1", "color");
}

#[test]
fn the_same_input_gives_the_same_result() {
    let t = target(10);
    let colors = [Some(ColorAttachment::new(AttachmentSource::RenderTarget(
        &t,
    )))];
    let desc = RenderPassDescriptor::new(&colors);
    let first = check(&desc, &[10]);
    assert_rejected(first.clone(), STORE, "color attachment 0", "first");
    assert_eq!(check(&desc, &[10]), first);
}
