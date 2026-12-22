//! 添付の中身の台帳と `content_uses` を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2251）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    AttachmentAspect, AttachmentContentUse, AttachmentContents, AttachmentFacts,
    AttachmentResource, AttachmentShape, AttachmentSource, AttachmentSubresource,
    CheckedRenderPass, ColorAttachment, DepthAttachment, LoadOp, RenderPassDescriptor,
    RenderPassLimits, StencilAttachment, StoreOp, ViewMask, check_render_pass_descriptor,
};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::texture::{TextureDimension, TextureExtent};
use fandhe_silicon_core::texture_format::TextureFormat;

use AttachmentAspect::{Color, Depth, Stencil};
use AttachmentContentUse::{Discard, Read, WriteAll, WritePart};

const IMAGE: AttachmentResource = AttachmentResource::Texture(1);

fn shape(
    format: TextureFormat,
    dimension: TextureDimension,
    layers: u32,
    mips: u32,
) -> AttachmentShape {
    let size = TextureExtent {
        width: 16,
        height: 16,
        depth_or_array_layers: layers,
    };
    AttachmentShape::new(format, dimension, size, mips)
}

fn face(
    resource: AttachmentResource,
    aspect: AttachmentAspect,
    mip: u32,
    layer: u32,
) -> AttachmentSubresource {
    AttachmentSubresource::new(resource, aspect, mip, layer)
}

fn color_face() -> AttachmentSubresource {
    face(IMAGE, Color, 0, 0)
}

/// 2 層・3 mip の色の画像を登録した台帳。
fn ledger() -> AttachmentContents {
    let mut contents = AttachmentContents::new();
    contents
        .register(
            IMAGE,
            shape(TextureFormat::Rgba8Unorm, TextureDimension::D2, 2, 3),
        )
        .unwrap();
    contents
}

fn apply(contents: &mut AttachmentContents, uses: &[AttachmentContentUse]) -> Vec<(u32, usize)> {
    let planned = contents.plan(uses).unwrap();
    let fills = planned
        .fills()
        .iter()
        .map(|f| (f.subresource.layer, f.use_index))
        .collect();
    planned.commit();
    fills
}

#[track_caller]
fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
}

/// `is_defined` と `plan` の両方が拒むことを照らす。
#[track_caller]
fn assert_unknown(contents: &mut AttachmentContents, subresource: AttachmentSubresource) {
    assert_invalid(contents.is_defined(subresource));
    assert_invalid(contents.plan(&[WriteAll(subresource)]));
}

#[test]
fn registered_faces_start_undefined() {
    let contents = ledger();
    for mip in 0..3 {
        for layer in 0..2 {
            assert!(!contents.is_defined(face(IMAGE, Color, mip, layer)).unwrap());
        }
    }
}

#[test]
fn each_use_from_each_state() {
    let s = color_face();
    // 操作、前に中身があるか、埋めるか、後に中身があるか。
    let cases = [
        (Read(s), false, true, true),
        (Read(s), true, false, true),
        (WritePart(s), false, true, true),
        (WritePart(s), true, false, true),
        (WriteAll(s), false, false, true),
        (WriteAll(s), true, false, true),
        (Discard(s), false, false, false),
        (Discard(s), true, false, false),
    ];
    for (content_use, before, fills, after) in cases {
        let mut contents = ledger();
        if before {
            apply(&mut contents, &[WriteAll(s)]);
        }
        assert_eq!(contents.is_defined(s).unwrap(), before);
        let expected: &[(u32, usize)] = if fills { &[(0, 0)] } else { &[] };
        assert_eq!(apply(&mut contents, &[content_use]), expected);
        assert_eq!(contents.is_defined(s).unwrap(), after, "{content_use:?}");
    }
}

#[test]
fn uses_in_one_plan_follow_each_other() {
    let s = color_face();
    let other = face(IMAGE, Color, 0, 1);
    let mut contents = ledger();
    let fills = apply(
        &mut contents,
        &[Read(s), Read(s), Discard(s), Read(other), Read(s)],
    );
    assert_eq!(fills, [(0, 0), (1, 3), (0, 4)]);
}

#[test]
fn dropped_or_failed_plan_changes_nothing() {
    let s = color_face();
    let other = face(IMAGE, Color, 0, 1);
    let mut contents = ledger();
    apply(&mut contents, &[WriteAll(other)]);

    let planned = contents.plan(&[WriteAll(s), Discard(other)]).unwrap();
    drop(planned);
    assert!(!contents.is_defined(s).unwrap());
    assert!(contents.is_defined(other).unwrap());

    let outside = face(IMAGE, Color, 3, 0);
    assert_invalid(contents.plan(&[WriteAll(s), Discard(other), Read(outside)]));
    assert!(!contents.is_defined(s).unwrap());
    assert!(contents.is_defined(other).unwrap());
}

#[test]
fn depth_and_stencil_are_separate_faces() {
    let depth = face(IMAGE, Depth, 0, 0);
    let stencil = face(IMAGE, Stencil, 0, 0);
    let mut contents = AttachmentContents::new();
    contents
        .register(
            IMAGE,
            shape(
                TextureFormat::Depth24PlusStencil8,
                TextureDimension::D2,
                1,
                1,
            ),
        )
        .unwrap();
    apply(&mut contents, &[WriteAll(depth), WriteAll(stencil)]);
    apply(&mut contents, &[Discard(depth)]);
    assert!(!contents.is_defined(depth).unwrap());
    assert!(contents.is_defined(stencil).unwrap());
    apply(&mut contents, &[WriteAll(depth), Discard(stencil)]);
    assert!(contents.is_defined(depth).unwrap());
    assert!(!contents.is_defined(stencil).unwrap());
}

#[test]
fn unknown_faces_are_rejected() {
    let mut contents = ledger();
    assert!(!contents.is_defined(face(IMAGE, Color, 2, 1)).unwrap());
    assert_unknown(&mut contents, face(IMAGE, Color, 3, 0));
    assert_unknown(&mut contents, face(IMAGE, Color, 0, 2));
    assert_unknown(&mut contents, face(IMAGE, Depth, 0, 0));
    assert_unknown(&mut contents, face(IMAGE, Stencil, 0, 0));
    assert_unknown(
        &mut contents,
        face(AttachmentResource::Texture(2), Color, 0, 0),
    );
    assert_unknown(
        &mut contents,
        face(AttachmentResource::RenderTargetColor(1), Color, 0, 0),
    );

    for format in [TextureFormat::NV12, TextureFormat::P010] {
        let mut contents = AttachmentContents::new();
        contents
            .register(IMAGE, shape(format, TextureDimension::D2, 1, 1))
            .unwrap();
        for aspect in [Color, Depth, Stencil] {
            assert_unknown(&mut contents, face(IMAGE, aspect, 0, 0));
        }
    }
}

#[test]
fn three_dimensional_layer_count_shrinks_per_mip() {
    let mut contents = AttachmentContents::new();
    contents
        .register(
            IMAGE,
            shape(TextureFormat::Rgba8Unorm, TextureDimension::D3, 5, 4),
        )
        .unwrap();
    for (mip, count) in [(0, 5), (1, 2), (2, 1), (3, 1)] {
        assert!(
            !contents
                .is_defined(face(IMAGE, Color, mip, count - 1))
                .unwrap()
        );
        assert_unknown(&mut contents, face(IMAGE, Color, mip, count));
    }
}

#[test]
fn extreme_shapes_do_not_panic() {
    let max = u32::MAX;
    let mut contents = AttachmentContents::new();
    contents
        .register(
            IMAGE,
            shape(TextureFormat::Rgba8Unorm, TextureDimension::D3, max, max),
        )
        .unwrap();
    let last = face(IMAGE, Color, 0, max - 1);
    apply(&mut contents, &[WriteAll(last)]);
    assert!(contents.is_defined(last).unwrap());
    assert!(!contents.is_defined(face(IMAGE, Color, max - 1, 0)).unwrap());
    assert_unknown(&mut contents, face(IMAGE, Color, max - 1, 1));
    assert_unknown(&mut contents, face(IMAGE, Color, max, 0));
    assert_unknown(&mut contents, face(IMAGE, Color, 0, max));

    for dimension in [TextureDimension::D2, TextureDimension::D3] {
        let mut contents = AttachmentContents::new();
        contents
            .register(IMAGE, shape(TextureFormat::Rgba8Unorm, dimension, 0, 1))
            .unwrap();
        assert_unknown(&mut contents, color_face());
    }
}

#[test]
fn second_registration_keeps_the_state() {
    let s = color_face();
    let mut contents = ledger();
    apply(&mut contents, &[WriteAll(s)]);
    assert_invalid(contents.register(
        IMAGE,
        shape(TextureFormat::Depth32Float, TextureDimension::D2, 1, 1),
    ));
    assert!(contents.is_defined(s).unwrap());
    assert!(!contents.is_defined(face(IMAGE, Color, 2, 1)).unwrap());
}

#[test]
fn release_forgets_the_image() {
    let s = color_face();
    let mut contents = ledger();
    apply(&mut contents, &[WriteAll(s)]);
    contents.release(AttachmentResource::Texture(2));
    assert!(contents.is_defined(s).unwrap());
    contents.release(IMAGE);
    assert_unknown(&mut contents, s);
    contents
        .register(
            IMAGE,
            shape(TextureFormat::Rgba8Unorm, TextureDimension::D2, 1, 1),
        )
        .unwrap();
    assert!(!contents.is_defined(s).unwrap());
}

#[test]
fn subresources_are_ordered_by_fields() {
    let ordered = [
        face(AttachmentResource::RenderTargetColor(9), Color, 0, 0),
        face(AttachmentResource::RenderTargetDepth(0), Depth, 0, 0),
        face(AttachmentResource::Texture(0), Color, 0, 0),
        face(AttachmentResource::Texture(0), Color, 0, 1),
        face(AttachmentResource::Texture(0), Color, 1, 0),
        face(AttachmentResource::Texture(0), Depth, 0, 0),
        face(AttachmentResource::Texture(0), Stencil, 0, 0),
        face(AttachmentResource::Texture(1), Color, 0, 0),
    ];
    for (i, a) in ordered.iter().enumerate() {
        for (j, b) in ordered.iter().enumerate() {
            assert_eq!(a.cmp(b), i.cmp(&j), "{a:?} {b:?}");
            assert_eq!(a == b, i == j);
        }
    }
}

/// 面 3 つと操作 4 種の、長さ 4 までの全部の並びを、状態を持たない式と比べる。
#[test]
fn matches_a_small_model() {
    let combined = AttachmentResource::Texture(1);
    let other = AttachmentResource::Texture(2);
    let faces = [
        face(combined, Depth, 0, 0),
        face(combined, Stencil, 0, 0),
        face(other, Color, 0, 0),
    ];
    let all: Vec<_> = faces
        .iter()
        .flat_map(|&s| [Read(s), WriteAll(s), WritePart(s), Discard(s)])
        .collect();
    let target = |u: AttachmentContentUse| match u {
        Read(s) | WriteAll(s) | WritePart(s) | Discard(s) => s,
        _ => unreachable!(),
    };

    let mut sequences = vec![Vec::new()];
    let mut start = 0;
    for _ in 0..4 {
        let end = sequences.len();
        for i in start..end {
            for &u in &all {
                let mut next: Vec<AttachmentContentUse> = sequences[i].clone();
                next.push(u);
                sequences.push(next);
            }
        }
        start = end;
    }
    assert_eq!(sequences.len(), 22_621);

    for uses in sequences {
        let mut contents = AttachmentContents::new();
        contents
            .register(
                combined,
                shape(
                    TextureFormat::Depth24PlusStencil8,
                    TextureDimension::D2,
                    1,
                    1,
                ),
            )
            .unwrap();
        contents
            .register(
                other,
                shape(TextureFormat::Rgba8Unorm, TextureDimension::D2, 1, 1),
            )
            .unwrap();
        let previous = |s, end: usize| uses[..end].iter().rev().find(|&&u| target(u) == s);
        let expected: Vec<_> = uses
            .iter()
            .enumerate()
            .filter(|&(i, &u)| {
                matches!(u, Read(_) | WritePart(_))
                    && matches!(previous(target(u), i), None | Some(Discard(_)))
            })
            .map(|(i, &u)| (target(u), i))
            .collect();
        let planned = contents.plan(&uses).unwrap();
        let fills: Vec<_> = planned
            .fills()
            .iter()
            .map(|f| (f.subresource, f.use_index))
            .collect();
        assert_eq!(fills, expected, "{uses:?}");
        planned.commit();
        for s in faces {
            let defined = previous(s, uses.len()).is_some_and(|u| !matches!(u, Discard(_)));
            assert_eq!(contents.is_defined(s).unwrap(), defined, "{uses:?}");
        }
    }
}

fn facts(id: u64) -> AttachmentFacts {
    AttachmentFacts::new(
        AttachmentResource::Texture(id),
        TextureFormat::Rgba8Unorm,
        TextureDimension::D2,
        true,
        16,
        16,
        1,
        0,
        1,
        0,
        1,
        1,
        true,
    )
}

fn depth_facts(id: u64) -> AttachmentFacts {
    let mut f = facts(id);
    f.format = TextureFormat::Depth24PlusStencil8;
    f
}

fn target() -> RenderTargetHandle {
    RenderTargetHandle::__backend_new(1, 2, 3)
}

/// `prepared` を `facts` の呼ばれた順に返して照らす。
fn check(desc: &RenderPassDescriptor<'_>, prepared: &[AttachmentFacts]) -> CheckedRenderPass {
    let mut next = prepared.iter().copied();
    check_render_pass_descriptor(desc, &RenderPassLimits::new(4, 16), |_, _| {
        Ok(next.next().unwrap())
    })
    .unwrap()
}

#[test]
fn load_ops_select_the_start_use() {
    let t = target();
    let source = AttachmentSource::RenderTarget(&t);
    let read = Read(face(IMAGE, Color, 0, 0));
    let write = WriteAll(face(IMAGE, Color, 0, 0));
    for (load, expected) in [
        (LoadOp::Load, read),
        (LoadOp::Clear(Default::default()), write),
        (LoadOp::DontCare, write),
    ] {
        let mut c = ColorAttachment::new(source);
        c.ops.load = load;
        let colors = [Some(c)];
        let pass = check(&RenderPassDescriptor::new(&colors), &[facts(1)]);
        assert_eq!(pass.content_uses(), [expected]);
    }

    let mut d = DepthAttachment::new(source);
    d.depth_ops = None;
    let mut s = StencilAttachment::new(source);
    s.stencil_ops = None;
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(d);
    desc.stencil_attachment = Some(s);
    let pass = check(&desc, &[depth_facts(1), depth_facts(1)]);
    assert_eq!(
        pass.content_uses(),
        [
            Read(face(IMAGE, Depth, 0, 0)),
            Read(face(IMAGE, Stencil, 0, 0))
        ]
    );
}

#[test]
fn one_side_of_a_combined_format_touches_one_face() {
    let t = target();
    let source = AttachmentSource::RenderTarget(&t);
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(DepthAttachment::new(source));
    let pass = check(&desc, &[depth_facts(1)]);
    assert_eq!(pass.content_uses(), [WriteAll(face(IMAGE, Depth, 0, 0))]);

    desc.depth_attachment = None;
    desc.stencil_attachment = Some(StencilAttachment::new(source));
    let pass = check(&desc, &[depth_facts(1)]);
    assert_eq!(pass.content_uses(), [WriteAll(face(IMAGE, Stencil, 0, 0))]);
}

#[test]
fn starts_come_first_then_resolves_then_discards() {
    let t = target();
    let source = AttachmentSource::RenderTarget(&t);
    let mut first = ColorAttachment::new(source);
    first.resolve_target = Some(source);
    first.ops.load = LoadOp::Load;
    first.ops.store = StoreOp::Discard;
    let mut second = ColorAttachment::new(source);
    second.resolve_target = Some(source);
    let third = ColorAttachment::new(source);
    let colors = [Some(first), None, Some(second), Some(third)];
    let mut d = DepthAttachment::new(source);
    d.depth_ops = d.depth_ops.map(|mut ops| {
        ops.store = StoreOp::Discard;
        ops
    });
    let mut s = StencilAttachment::new(source);
    s.stencil_ops = s.stencil_ops.map(|mut ops| {
        ops.load = LoadOp::Load;
        ops.store = StoreOp::Discard;
        ops
    });
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(d);
    desc.stencil_attachment = Some(s);

    let multisampled = |mut f: AttachmentFacts| {
        f.sample_count = 4;
        f
    };
    let pass = check(
        &desc,
        &[
            multisampled(facts(1)),
            multisampled(facts(2)),
            multisampled(facts(3)),
            multisampled(depth_facts(4)),
            multisampled(depth_facts(4)),
            facts(5),
            facts(6),
        ],
    );
    let color = |id| face(AttachmentResource::Texture(id), Color, 0, 0);
    let depth = face(AttachmentResource::Texture(4), Depth, 0, 0);
    let stencil = face(AttachmentResource::Texture(4), Stencil, 0, 0);
    assert_eq!(
        pass.content_uses(),
        [
            Read(color(1)),
            WriteAll(color(2)),
            WriteAll(color(3)),
            WriteAll(depth),
            Read(stencil),
            WriteAll(color(5)),
            WriteAll(color(6)),
            Discard(color(1)),
            Discard(depth),
            Discard(stencil),
        ]
    );
}

#[test]
fn view_mask_selects_layers() {
    let t = target();
    let source = AttachmentSource::RenderTarget(&t);
    let layered = |id| {
        let mut f = facts(id);
        f.base_array_layer = 4;
        f.array_layer_count = 3;
        f
    };
    let color = |id, layer| face(AttachmentResource::Texture(id), Color, 0, layer);

    let mut c = ColorAttachment::new(source);
    c.ops.store = StoreOp::Discard;
    let colors = [Some(c)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.view_mask = Some(ViewMask::from_bits(0b101));
    let pass = check(&desc, &[layered(1)]);
    assert_eq!(
        pass.content_uses(),
        [
            WriteAll(color(1, 4)),
            WriteAll(color(1, 6)),
            Discard(color(1, 4)),
            Discard(color(1, 5)),
            Discard(color(1, 6)),
        ]
    );

    let mut c = ColorAttachment::new(source);
    c.ops.load = LoadOp::Load;
    c.resolve_target = Some(source);
    let colors = [Some(c)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.view_mask = Some(ViewMask::from_bits(0b101));
    let mut from = layered(1);
    from.sample_count = 4;
    let pass = check(&desc, &[from, layered(2)]);
    assert_eq!(
        pass.content_uses(),
        [
            Read(color(1, 4)),
            Read(color(1, 5)),
            Read(color(1, 6)),
            WriteAll(color(2, 4)),
            WriteAll(color(2, 6)),
        ]
    );
}

#[test]
fn layer_and_mip_come_from_the_selection() {
    let t = target();
    let mut c = ColorAttachment::new(AttachmentSource::RenderTarget(&t));
    c.depth_slice = Some(3);
    let colors = [Some(c)];
    let mut volume = facts(1);
    volume.dimension = TextureDimension::D3;
    volume.depth = 4;
    volume.base_mip_level = 2;
    let pass = check(&RenderPassDescriptor::new(&colors), &[volume]);
    assert_eq!(pass.content_uses(), [WriteAll(face(IMAGE, Color, 2, 3))]);

    let colors = [Some(ColorAttachment::new(AttachmentSource::RenderTarget(
        &t,
    )))];
    let mut array = facts(1);
    array.base_array_layer = u32::MAX;
    let pass = check(&RenderPassDescriptor::new(&colors), &[array]);
    assert_eq!(
        pass.content_uses(),
        [WriteAll(face(IMAGE, Color, 0, u32::MAX))]
    );
}

#[test]
fn pass_uses_feed_the_ledger() {
    let t = target();
    let mut c = ColorAttachment::new(AttachmentSource::RenderTarget(&t));
    c.ops.load = LoadOp::Load;
    let colors = [Some(c)];
    let pass = check(&RenderPassDescriptor::new(&colors), &[facts(1)]);
    let mut contents = ledger();
    assert_eq!(apply(&mut contents, pass.content_uses()), [(0, 0)]);
    assert_eq!(apply(&mut contents, pass.content_uses()), []);
}
