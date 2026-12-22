//! 描画パスの記述子の検査を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2251）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{
    AttachmentFacts, AttachmentResource, AttachmentRole, AttachmentSource, CheckedRenderPass,
    ColorAttachment, DepthAttachment, DepthStencilPlacement, LoadOp, RenderPassDescriptor,
    RenderPassLimits, RenderPassTimestampWrites, StencilAttachment, StoreOp, ViewMask,
    check_render_pass_descriptor,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::texture::TextureDimension;
use fandhe_silicon_core::texture_format::TextureFormat;

/// 通る色の添付の値。`id` が違えば別の画像。
fn color(id: u64) -> AttachmentFacts {
    AttachmentFacts::new(
        AttachmentResource::Texture(id),
        TextureFormat::Rgba8Unorm,
        TextureDimension::D2,
        true,
        64,
        32,
        1,
        0,
        1,
        0,
        1,
        1,
        true,
    )
}

/// 通る深度とステンシルの添付の値。
fn depth_stencil(id: u64) -> AttachmentFacts {
    with(color(id), |f| {
        f.format = TextureFormat::Depth24PlusStencil8;
    })
}

/// 4 サンプルの色の添付の値。
fn multisampled(id: u64) -> AttachmentFacts {
    with(color(id), |f| f.sample_count = 4)
}

fn with(mut facts: AttachmentFacts, edit: impl FnOnce(&mut AttachmentFacts)) -> AttachmentFacts {
    edit(&mut facts);
    facts
}

fn limits() -> RenderPassLimits {
    RenderPassLimits::new(4, 16)
}

fn target() -> RenderTargetHandle {
    RenderTargetHandle::__backend_new(1, 2, 3)
}

fn source(target: &RenderTargetHandle) -> AttachmentSource<'_> {
    AttachmentSource::RenderTarget(target)
}

/// `prepared` を呼ばれた順に返して照らす。呼ばれた回数は `prepared` の長さに等しいことも照らす。
fn run(
    desc: &RenderPassDescriptor<'_>,
    prepared: &[AttachmentFacts],
) -> Result<CheckedRenderPass, ContractError> {
    let mut calls = 0;
    let result = check_render_pass_descriptor(desc, &limits(), |_, _| {
        calls += 1;
        Ok(prepared[calls - 1])
    });
    assert_eq!(calls, prepared.len());
    result
}

#[track_caller]
fn assert_rejects(result: Result<CheckedRenderPass, ContractError>, head: &str) {
    match result {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.starts_with(head), "{message}");
        }
        other => panic!("expected `{head}`, got {other:?}"),
    }
}

/// 色の添付だけを並べた記述子を照らす。
fn run_colors(
    prepared: &[AttachmentFacts],
    view_mask: Option<u32>,
    depth_slice: Option<u32>,
) -> Result<CheckedRenderPass, ContractError> {
    let t = target();
    let colors: Vec<_> = prepared
        .iter()
        .map(|_| {
            let mut c = ColorAttachment::new(source(&t));
            c.depth_slice = depth_slice;
            Some(c)
        })
        .collect();
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.view_mask = view_mask.map(ViewMask::from_bits);
    run(&desc, prepared)
}

/// 色 1 つと解決先 1 つの記述子を照らす。
fn run_resolve(
    from: AttachmentFacts,
    to: AttachmentFacts,
    store: StoreOp,
) -> Result<CheckedRenderPass, ContractError> {
    let t = target();
    let mut c = ColorAttachment::new(source(&t));
    c.resolve_target = Some(source(&t));
    c.ops.store = store;
    let colors = [Some(c)];
    run(&RenderPassDescriptor::new(&colors), &[from, to])
}

/// 深度とステンシルだけの記述子を照らす。
fn run_depth_stencil(
    depth: AttachmentFacts,
    stencil: AttachmentFacts,
    depth_has_ops: bool,
    stencil_has_ops: bool,
) -> Result<CheckedRenderPass, ContractError> {
    let t = target();
    let mut d = DepthAttachment::new(source(&t));
    if !depth_has_ops {
        d.depth_ops = None;
    }
    let mut s = StencilAttachment::new(source(&t));
    if !stencil_has_ops {
        s.stencil_ops = None;
    }
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(d);
    desc.stencil_attachment = Some(s);
    run(&desc, &[depth, stencil])
}

#[test]
fn color_count_limit() {
    let t = target();
    let one = Some(ColorAttachment::new(source(&t)));
    let four = [one, None, None, None];
    assert!(run(&RenderPassDescriptor::new(&four), &[color(1)]).is_ok());
    let five = [one, None, None, None, None];
    let mut calls = 0;
    let result =
        check_render_pass_descriptor(&RenderPassDescriptor::new(&five), &limits(), |_, _| {
            calls += 1;
            Ok(color(1))
        });
    assert_rejects(result, "too many color attachments");
    assert_eq!(calls, 0);
}

#[test]
fn required_aspects() {
    const HEAD: &str = "attachment format does not have the required aspect";
    let depth_only = with(color(1), |f| f.format = TextureFormat::Depth32Float);
    let stencil_only = with(color(2), |f| f.format = TextureFormat::Stencil8);

    assert!(run_colors(&[color(1)], None, None).is_ok());
    assert_rejects(run_colors(&[depth_only], None, None), HEAD);
    assert_rejects(
        run_resolve(
            multisampled(1),
            with(color(2), |f| f.format = TextureFormat::Stencil8),
            StoreOp::Store,
        ),
        HEAD,
    );
    assert!(run_depth_stencil(depth_only, stencil_only, true, true).is_ok());
    assert_rejects(
        run_depth_stencil(stencil_only, stencil_only, true, true),
        HEAD,
    );
    assert_rejects(run_depth_stencil(depth_only, depth_only, true, true), HEAD);
}

#[test]
fn render_attachment_usage() {
    const HEAD: &str = "attachment does not declare the render attachment usage";
    let unusable = with(color(2), |f| f.render_attachment = false);
    assert!(run_colors(&[color(1), color(2)], None, None).is_ok());
    assert_rejects(run_colors(&[color(1), unusable], None, None), HEAD);
}

#[test]
fn single_mip_level() {
    const HEAD: &str = "attachment view must have exactly one mip level";
    for count in [0, 2] {
        let facts = with(color(1), |f| f.mip_level_count = count);
        assert_rejects(run_colors(&[facts], None, None), HEAD);
    }
    assert!(run_colors(&[with(color(1), |f| f.base_mip_level = 3)], None, None).is_ok());
}

#[test]
fn zero_view_mask() {
    assert_rejects(
        run_colors(&[color(1)], Some(0), None),
        "view mask must not be zero",
    );
    assert!(run_colors(&[color(1)], Some(1), None).is_ok());
}

#[test]
fn layer_count_matches_the_pass() {
    const HEAD: &str = "attachment layer count does not match the render pass";
    let layers = |n| with(color(1), |f| f.array_layer_count = n);

    assert!(run_colors(&[layers(1)], None, None).is_ok());
    assert_rejects(run_colors(&[layers(2)], None, None), HEAD);
    assert_rejects(run_colors(&[layers(0)], None, None), HEAD);

    assert_rejects(run_colors(&[layers(2)], Some(0b101), None), HEAD);
    assert!(run_colors(&[layers(3)], Some(0b101), None).is_ok());
    assert!(run_colors(&[layers(4)], Some(0b101), None).is_ok());

    for dimension in [TextureDimension::D1, TextureDimension::D3] {
        let facts = with(layers(1), |f| f.dimension = dimension);
        assert_rejects(run_colors(&[facts], Some(1), None), HEAD);
    }

    let overflow = with(layers(3), |f| f.base_array_layer = u32::MAX - 2);
    assert_rejects(run_colors(&[overflow], Some(0b101), None), HEAD);
    let edge = with(layers(3), |f| f.base_array_layer = u32::MAX - 3);
    assert!(run_colors(&[edge], Some(0b101), None).is_ok());
}

#[test]
fn depth_slice_matches_the_attachment() {
    const HEAD: &str = "depth_slice does not match the attachment";
    let volume = with(color(1), |f| {
        f.dimension = TextureDimension::D3;
        f.depth = 4;
    });
    assert!(run_colors(&[volume], None, Some(3)).is_ok());
    assert_rejects(run_colors(&[volume], None, Some(4)), HEAD);
    assert_rejects(run_colors(&[volume], None, None), HEAD);
    assert_rejects(run_colors(&[color(1)], None, Some(0)), HEAD);
    assert!(run_colors(&[color(1)], None, None).is_ok());

    let volume_depth = with(depth_stencil(2), |f| f.dimension = TextureDimension::D3);
    let flat = depth_stencil(3);
    assert_rejects(run_depth_stencil(volume_depth, flat, true, true), HEAD);
    assert_rejects(run_depth_stencil(flat, volume_depth, true, true), HEAD);
    let volume_resolve = with(color(4), |f| f.dimension = TextureDimension::D3);
    assert_rejects(
        run_resolve(multisampled(1), volume_resolve, StoreOp::Store),
        HEAD,
    );
}

#[test]
fn at_least_one_attachment() {
    const HEAD: &str = "render pass has no attachment";
    assert_rejects(run(&RenderPassDescriptor::new(&[]), &[]), HEAD);
    assert_rejects(run(&RenderPassDescriptor::new(&[None, None]), &[]), HEAD);
    let t = target();
    let mut desc = RenderPassDescriptor::new(&[None]);
    desc.depth_attachment = Some(DepthAttachment::new(source(&t)));
    assert!(run(&desc, &[depth_stencil(1)]).is_ok());
    desc.depth_attachment = None;
    desc.stencil_attachment = Some(StencilAttachment::new(source(&t)));
    assert!(run(&desc, &[depth_stencil(1)]).is_ok());
}

#[test]
fn same_size_and_sample_count() {
    const HEAD: &str = "attachments must have the same size and sample count";
    let edits: [fn(&mut AttachmentFacts); 3] =
        [|f| f.width = 63, |f| f.height = 31, |f| f.sample_count = 4];
    for edit in edits {
        assert_rejects(
            run_colors(&[color(1), with(color(2), edit)], None, None),
            HEAD,
        );
        assert_rejects(
            run_depth_stencil(depth_stencil(1), with(depth_stencil(1), edit), true, true),
            HEAD,
        );
    }
    let zeros: [fn(&mut AttachmentFacts); 3] =
        [|f| f.width = 0, |f| f.height = 0, |f| f.sample_count = 0];
    for edit in zeros {
        assert_rejects(run_colors(&[with(color(1), edit)], None, None), HEAD);
    }
    let pass = run_colors(&[multisampled(1), multisampled(2)], None, None).expect("same size");
    assert_eq!(
        (pass.width(), pass.height(), pass.sample_count()),
        (64, 32, 4)
    );
}

#[test]
fn overlapping_attachments() {
    const HEAD: &str = "attachments overlap";
    assert_rejects(run_colors(&[color(1), color(1)], None, None), HEAD);

    let mip = with(color(1), |f| f.base_mip_level = 1);
    assert!(run_colors(&[color(1), mip], None, None).is_ok());
    let layer = with(color(1), |f| f.base_array_layer = 1);
    assert!(run_colors(&[color(1), layer], None, None).is_ok());

    // 層の範囲は view の層の全部で比べる。
    let range = |base| {
        with(color(1), |f| {
            f.base_array_layer = base;
            f.array_layer_count = 3;
        })
    };
    assert_rejects(run_colors(&[range(2), range(0)], Some(0b101), None), HEAD);
    assert!(run_colors(&[range(0), range(3)], Some(0b101), None).is_ok());

    let volume = with(color(1), |f| {
        f.dimension = TextureDimension::D3;
        f.depth = 4;
    });
    assert_rejects(run_colors(&[volume, volume], None, Some(2)), HEAD);
    let t = target();
    let slice = |n| {
        let mut c = ColorAttachment::new(source(&t));
        c.depth_slice = Some(n);
        Some(c)
    };
    let colors = [slice(1), slice(2)];
    assert!(run(&RenderPassDescriptor::new(&colors), &[volume, volume]).is_ok());

    // 解決先も数える。
    let colors = {
        let mut a = ColorAttachment::new(source(&t));
        a.resolve_target = Some(source(&t));
        let mut b = ColorAttachment::new(source(&t));
        b.resolve_target = Some(source(&t));
        [Some(a), Some(b)]
    };
    let prepared = [multisampled(1), multisampled(2), color(3), color(3)];
    assert_rejects(run(&RenderPassDescriptor::new(&colors), &prepared), HEAD);

    // 深度の欄とステンシルの欄の組は除く。色とは比べる。
    assert!(run_depth_stencil(depth_stencil(1), depth_stencil(1), true, true).is_ok());
    let colors = [Some(ColorAttachment::new(source(&t)))];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(DepthAttachment::new(source(&t)));
    assert_rejects(run(&desc, &[color(1), depth_stencil(1)]), HEAD);
}

#[test]
fn color_bytes_per_sample() {
    const HEAD: &str = "color attachment bytes per sample exceed the limit";
    let wide = |id, format| with(color(id), |f| f.format = format);
    let eight = wide(1, TextureFormat::Rgba16Float);
    let other = wide(2, TextureFormat::Rgba16Float);
    assert!(run_colors(&[eight, other], None, None).is_ok());
    let one = wide(3, TextureFormat::R8Unorm);
    assert_rejects(run_colors(&[eight, other, one], None, None), HEAD);
    // 解決先は数えない。
    let full = wide(1, TextureFormat::Rgba32Float);
    let from = with(full, |f| f.sample_count = 4);
    let to = wide(2, TextureFormat::Rgba32Float);
    assert!(run_resolve(from, to, StoreOp::Store).is_ok());
}

#[test]
fn resolve_target_matches_the_color_attachment() {
    const HEAD: &str = "resolve target does not match the color attachment";
    let from = multisampled(1);
    assert!(run_resolve(from, color(2), StoreOp::Store).is_ok());
    assert_rejects(run_resolve(color(1), color(2), StoreOp::Store), HEAD);
    let bad: [fn(&mut AttachmentFacts); 4] = [
        |f| f.sample_count = 4,
        |f| f.format = TextureFormat::Bgra8Unorm,
        |f| f.width = 63,
        |f| f.height = 31,
    ];
    for edit in bad {
        assert_rejects(
            run_resolve(from, with(color(2), edit), StoreOp::Store),
            HEAD,
        );
    }
    // 元と同じ画像は、mip をずらして重なりを避けても拒む。
    let same = with(color(1), |f| f.base_mip_level = 1);
    assert_rejects(run_resolve(from, same, StoreOp::Store), HEAD);
    let unresolvable = with(from, |f| f.resolvable = false);
    assert_rejects(run_resolve(unresolvable, color(2), StoreOp::Store), HEAD);
}

#[test]
fn depth_clear_value_range() {
    let t = target();
    let check = |load| {
        let mut depth = DepthAttachment::new(source(&t));
        if let Some(ops) = depth.depth_ops.as_mut() {
            ops.load = load;
        }
        let mut desc = RenderPassDescriptor::new(&[]);
        desc.depth_attachment = Some(depth);
        run(&desc, &[depth_stencil(1)])
    };
    for value in [0.0, -0.0, 0.5, 1.0] {
        assert!(check(LoadOp::Clear(value)).is_ok(), "{value}");
    }
    for value in [
        -f32::MIN_POSITIVE,
        1.000_000_1,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        assert_rejects(
            check(LoadOp::Clear(value)),
            "depth clear value must be within 0..=1",
        );
    }
    assert!(check(LoadOp::Load).is_ok());
    assert!(check(LoadOp::DontCare).is_ok());
}

#[test]
fn occlusion_query_set_type() {
    let check = |ty| {
        let set = QuerySetHandle::__backend_new(1, 2, 3, ty, 1);
        let t = target();
        let colors = [Some(ColorAttachment::new(source(&t)))];
        let mut desc = RenderPassDescriptor::new(&colors);
        desc.occlusion_query_set = Some(&set);
        run(&desc, &[color(1)])
    };
    assert!(check(QueryType::Occlusion).is_ok());
    assert_rejects(
        check(QueryType::Timestamp),
        "occlusion query set must have the occlusion type",
    );
}

#[test]
fn timestamp_writes() {
    const HEAD: &str = "timestamp writes are not valid";
    let check = |ty, begin, end| {
        let set = QuerySetHandle::__backend_new(1, 2, 3, ty, 2);
        let t = target();
        let colors = [Some(ColorAttachment::new(source(&t)))];
        let mut writes = RenderPassTimestampWrites::new(&set);
        writes.beginning_index = begin;
        writes.end_index = end;
        let mut desc = RenderPassDescriptor::new(&colors);
        desc.timestamp_writes = Some(writes);
        run(&desc, &[color(1)])
    };
    let ts = QueryType::Timestamp;
    for (begin, end) in [(Some(0), Some(1)), (Some(1), None), (None, Some(1))] {
        assert!(check(ts, begin, end).is_ok());
    }
    for (begin, end) in [
        (None, None),
        (Some(1), Some(1)),
        (Some(2), None),
        (None, Some(2)),
        (Some(0), Some(u32::MAX)),
    ] {
        assert_rejects(check(ts, begin, end), HEAD);
    }
    assert_rejects(check(QueryType::Occlusion, Some(0), Some(1)), HEAD);
}

#[test]
fn earlier_rule_wins() {
    // 色の数と形式。
    let t = target();
    let five = [Some(ColorAttachment::new(source(&t))); 5];
    let result =
        check_render_pass_descriptor(&RenderPassDescriptor::new(&five), &limits(), |_, _| {
            Ok(with(color(1), |f| f.format = TextureFormat::Depth32Float))
        });
    assert_rejects(result, "too many color attachments");

    // 後の枠の形式が、前の枠の用途より先。
    let unusable = with(color(1), |f| f.render_attachment = false);
    let depth_format = with(color(2), |f| f.format = TextureFormat::Depth32Float);
    assert_rejects(
        run_colors(&[unusable, depth_format], None, None),
        "attachment format does not have the required aspect",
    );
    // 用途と mip の数。
    let two_mips = with(color(1), |f| f.mip_level_count = 2);
    assert_rejects(
        run_colors(&[two_mips, unusable], None, None),
        "attachment does not declare the render attachment usage",
    );
    // mip の数と 0 のマスク。
    assert_rejects(
        run_colors(&[two_mips], Some(0), None),
        "attachment view must have exactly one mip level",
    );
    // 層の数と depth_slice。
    let two_layers = with(color(1), |f| f.array_layer_count = 2);
    assert_rejects(
        run_colors(&[two_layers], None, Some(0)),
        "attachment layer count does not match the render pass",
    );
    // 大きさと重なり。
    let narrow = with(color(1), |f| f.width = 63);
    assert_rejects(
        run_colors(&[color(1), narrow], None, None),
        "attachments must have the same size and sample count",
    );
    // 重なりと解決先。
    assert_rejects(
        run_resolve(multisampled(1), color(1), StoreOp::Store),
        "attachments overlap",
    );
    // 1 サンプルあたりのバイト数と解決先。
    let huge = with(color(1), |f| f.format = TextureFormat::Rgba32Float);
    let huge_ms = with(huge, |f| f.sample_count = 4);
    let t = target();
    let mut first = ColorAttachment::new(source(&t));
    first.resolve_target = Some(source(&t));
    let colors = [Some(first), Some(ColorAttachment::new(source(&t)))];
    let other = with(multisampled(2), |f| f.format = TextureFormat::Rgba8Unorm);
    assert_rejects(
        run(
            &RenderPassDescriptor::new(&colors),
            &[huge_ms, other, color(3)],
        ),
        "color attachment bytes per sample exceed the limit",
    );
    // 0 のマスクと層の数。
    assert_rejects(
        run_colors(&[two_layers], Some(0), None),
        "view mask must not be zero",
    );
    // 重なりと 1 サンプルあたりのバイト数。
    assert_rejects(run_colors(&[huge, huge], None, None), "attachments overlap");

    // 解決先と深度の Clear の値。
    let occlusion = QuerySetHandle::__backend_new(1, 2, 3, QueryType::Occlusion, 2);
    let timestamp = QuerySetHandle::__backend_new(1, 2, 4, QueryType::Timestamp, 2);
    let mut bad_depth = DepthAttachment::new(source(&t));
    if let Some(ops) = bad_depth.depth_ops.as_mut() {
        ops.load = LoadOp::Clear(2.0);
    }
    let mut resolving = ColorAttachment::new(source(&t));
    resolving.resolve_target = Some(source(&t));
    let colors = [Some(resolving)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(bad_depth);
    assert_rejects(
        run(&desc, &[color(1), depth_stencil(2), color(3)]),
        "resolve target does not match the color attachment",
    );
    // 深度の Clear の値と遮蔽の問合せの組の種類。
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(bad_depth);
    desc.occlusion_query_set = Some(&timestamp);
    assert_rejects(
        run(&desc, &[depth_stencil(1)]),
        "depth clear value must be within 0..=1",
    );
    // 遮蔽の問合せの組の種類とタイムスタンプ。
    desc.depth_attachment = Some(DepthAttachment::new(source(&t)));
    desc.timestamp_writes = Some(RenderPassTimestampWrites::new(&occlusion));
    desc.occlusion_query_set = Some(&timestamp);
    assert_rejects(
        run(&desc, &[depth_stencil(1)]),
        "occlusion query set must have the occlusion type",
    );
}

#[test]
fn facts_error_is_returned_and_stops_the_calls() {
    let t = target();
    let mut c = ColorAttachment::new(source(&t));
    c.resolve_target = Some(source(&t));
    let colors = [Some(c), Some(c)];
    let desc = RenderPassDescriptor::new(&colors);
    for fail_at in 1..=4 {
        let mut calls = 0;
        let result = check_render_pass_descriptor(&desc, &limits(), |_, _| {
            calls += 1;
            if calls == fail_at {
                Err(ContractError::DeviceMismatch)
            } else {
                Ok(color(calls))
            }
        });
        assert_eq!(result.map(|_| ()), Err(ContractError::DeviceMismatch));
        assert_eq!(calls, fail_at);
    }
}

#[test]
fn facts_is_called_in_order_and_skips_empty_slots() {
    let targets: Vec<_> = (0..6)
        .map(|id| RenderTargetHandle::__backend_new(1, id, 3))
        .collect();
    let mut first = ColorAttachment::new(source(&targets[0]));
    first.resolve_target = Some(source(&targets[1]));
    let mut second = ColorAttachment::new(source(&targets[2]));
    second.resolve_target = Some(source(&targets[3]));
    let colors = [None, Some(first), None, Some(second)];
    let mut desc = RenderPassDescriptor::new(&colors);
    desc.depth_attachment = Some(DepthAttachment::new(source(&targets[4])));
    desc.stencil_attachment = Some(StencilAttachment::new(source(&targets[5])));

    let mut seen = Vec::new();
    let result = check_render_pass_descriptor(&desc, &limits(), |role, s| {
        let index = match s {
            AttachmentSource::RenderTarget(h) => targets.iter().position(|t| std::ptr::eq(t, *h)),
            _ => None,
        };
        seen.push((role, index));
        let id = seen.len() as u64;
        Ok(match role {
            AttachmentRole::Color => multisampled(id),
            AttachmentRole::Resolve => color(id),
            _ => with(depth_stencil(9), |f| f.sample_count = 4),
        })
    });
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        seen,
        [
            (AttachmentRole::Color, Some(0)),
            (AttachmentRole::Color, Some(2)),
            (AttachmentRole::Depth, Some(4)),
            (AttachmentRole::Stencil, Some(5)),
            (AttachmentRole::Resolve, Some(1)),
            (AttachmentRole::Resolve, Some(3)),
        ]
    );
}

#[test]
fn largest_values_do_not_panic() {
    let huge = with(color(1), |f| {
        f.width = u32::MAX;
        f.height = u32::MAX;
        f.depth = u32::MAX;
        f.base_array_layer = u32::MAX;
        f.base_mip_level = u32::MAX;
    });
    let pass = run_colors(&[huge], None, None).expect("no sum without a mask");
    assert_eq!((pass.width(), pass.height()), (u32::MAX, u32::MAX));
    assert!(run_colors(&[huge, huge], None, None).is_err());
    assert_rejects(
        run_colors(&[huge], Some(1), None),
        "attachment layer count does not match the render pass",
    );
    let all_layers = with(color(1), |f| f.array_layer_count = u32::MAX);
    assert!(run_colors(&[all_layers], Some(u32::MAX), None).is_ok());
    assert_rejects(
        run_colors(&[all_layers], None, None),
        "attachment layer count does not match the render pass",
    );
    let volume = with(huge, |f| f.dimension = TextureDimension::D3);
    assert!(run_colors(&[volume], None, Some(u32::MAX - 1)).is_ok());
    assert_rejects(
        run_colors(&[volume], None, Some(u32::MAX)),
        "depth_slice does not match the attachment",
    );
}

#[test]
fn depth_stencil_placement() {
    let placement = |d, s, d_ops, s_ops| {
        run_depth_stencil(d, s, d_ops, s_ops)
            .expect("valid pass")
            .depth_stencil_placement()
    };
    let base = depth_stencil(1);
    assert_eq!(
        placement(base, base, true, true),
        DepthStencilPlacement::Shared
    );
    assert_eq!(
        placement(base, base, false, false),
        DepthStencilPlacement::Shared
    );
    for (d_ops, s_ops) in [(true, false), (false, true)] {
        assert_eq!(
            placement(base, base, d_ops, s_ops),
            DepthStencilPlacement::SharedMixed
        );
    }
    let others: [fn(&mut AttachmentFacts); 3] = [
        |f| f.resource = AttachmentResource::RenderTargetDepth(1),
        |f| f.base_mip_level = 1,
        |f| f.base_array_layer = 1,
    ];
    for edit in others {
        assert_eq!(
            placement(base, with(base, edit), true, true),
            DepthStencilPlacement::Separate
        );
    }
    // 層の数だけが違う場合。
    let t = target();
    let mut desc = RenderPassDescriptor::new(&[]);
    desc.depth_attachment = Some(DepthAttachment::new(source(&t)));
    desc.stencil_attachment = Some(StencilAttachment::new(source(&t)));
    desc.view_mask = Some(ViewMask::from_bits(1));
    let wide = with(base, |f| f.array_layer_count = 2);
    let pass = run(&desc, &[base, wide]).expect("valid pass");
    assert_eq!(
        pass.depth_stencil_placement(),
        DepthStencilPlacement::Separate
    );

    // 片方だけ。
    desc.view_mask = None;
    desc.stencil_attachment = None;
    let pass = run(&desc, &[base]).expect("depth only");
    assert_eq!(
        pass.depth_stencil_placement(),
        DepthStencilPlacement::NotPaired
    );
    desc.depth_attachment = None;
    desc.stencil_attachment = Some(StencilAttachment::new(source(&t)));
    let pass = run(&desc, &[base]).expect("stencil only");
    assert_eq!(
        pass.depth_stencil_placement(),
        DepthStencilPlacement::NotPaired
    );
}

#[test]
fn stores_and_resolves() {
    let value = |store| {
        run_resolve(multisampled(1), color(2), store)
            .expect("valid pass")
            .stores_and_resolves()
    };
    assert!(value(StoreOp::Store));
    assert!(!value(StoreOp::Discard));
    let pass = run_colors(&[color(1)], None, None).expect("valid pass");
    assert!(!pass.stores_and_resolves());
}
