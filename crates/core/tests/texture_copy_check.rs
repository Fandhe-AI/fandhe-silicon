//! テクスチャのコピーの検査の 2 関数を、公開の API だけで照らす公開テスト（TASK-1947）。
//!
//! 基準の通る組から入力を 1 つだけ外し、`InvalidArgument` になることを段ごとに確かめる。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::texture::{
    TextureAspect, TextureCopySpec, TextureDataLayout, TextureDescriptor, TextureDimension,
    TextureExtent, TextureHandle, TextureOrigin, TextureUsage, validate_buffer_to_texture_copy,
    validate_texture_to_texture_copy,
};
use fandhe_silicon_core::texture_format::TextureFormat;

type Res = Result<(), ContractError>;

fn ext(width: u32, height: u32, depth_or_array_layers: u32) -> TextureExtent {
    TextureExtent {
        width,
        height,
        depth_or_array_layers,
    }
}

fn desc(
    format: TextureFormat,
    e: TextureExtent,
    usage: TextureUsage,
) -> TextureDescriptor<'static> {
    TextureDescriptor::new(TextureDimension::D2, e, format, usage)
}

fn lay(offset: u64, bpr: Option<u32>, rpi: Option<u32>) -> TextureDataLayout {
    TextureDataLayout {
        offset,
        bytes_per_row: bpr,
        rows_per_image: rpi,
    }
}

fn spec<'a>(
    d: &'a TextureDescriptor<'static>,
    mip: u32,
    origin: TextureOrigin,
    aspect: TextureAspect,
) -> TextureCopySpec<&'a TextureDescriptor<'static>> {
    let mut s = TextureCopySpec::new(d, mip, origin);
    s.aspect = aspect;
    s
}

const O0: TextureOrigin = TextureOrigin { x: 0, y: 0, z: 0 };

fn rejected(r: &Res) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

/// バッファから、面 `aspect`・原点 0・mip 0 のコピーを検査する。
fn bt(
    size: u64,
    bu: BufferUsage,
    l: TextureDataLayout,
    d: &TextureDescriptor<'static>,
    aspect: TextureAspect,
    e: TextureExtent,
) -> Res {
    validate_buffer_to_texture_copy(size, bu, l, spec(d, 0, O0, aspect), e)
}

/// 基準: Rgba8Unorm 8x4x1・`COPY_DST`・バッファ 4096・`bytes_per_row` 256。
fn base_desc() -> TextureDescriptor<'static> {
    desc(
        TextureFormat::Rgba8Unorm,
        ext(8, 4, 1),
        TextureUsage::COPY_DST,
    )
}

fn base(l: TextureDataLayout, d: &TextureDescriptor<'static>, e: TextureExtent) -> Res {
    bt(4096, BufferUsage::DOWNLOAD, l, d, TextureAspect::All, e)
}

fn base_layout() -> TextureDataLayout {
    lay(0, Some(256), None)
}

// TEX-109
#[test]
fn buffer_to_texture_base_passes() {
    let d = base_desc();
    assert!(base(base_layout(), &d, ext(8, 4, 1)).is_ok());
}

// TEX-109
#[test]
fn buffer_to_texture_usage_stage() {
    let no_dst = desc(
        TextureFormat::Rgba8Unorm,
        ext(8, 4, 1),
        TextureUsage::COPY_SRC,
    );
    assert!(rejected(&base(base_layout(), &no_dst, ext(8, 4, 1))));
    let d = base_desc();
    let r = bt(
        4096,
        BufferUsage::UPLOAD,
        base_layout(),
        &d,
        TextureAspect::All,
        ext(8, 4, 1),
    );
    assert!(rejected(&r));
}

// TEX-109
#[test]
fn buffer_to_texture_range_stage() {
    let mut d = base_desc();
    assert!(rejected(&validate_buffer_to_texture_copy(
        4096,
        BufferUsage::DOWNLOAD,
        base_layout(),
        TextureCopySpec::new(&d, 1, O0),
        ext(4, 2, 1)
    )));
    d.mip_level_count = 2;
    assert!(
        validate_buffer_to_texture_copy(
            4096,
            BufferUsage::DOWNLOAD,
            base_layout(),
            TextureCopySpec::new(&d, 1, O0),
            ext(4, 2, 1)
        )
        .is_ok()
    );
    let d = base_desc();
    assert!(rejected(&base(base_layout(), &d, ext(9, 4, 1))));
    assert!(rejected(&base(base_layout(), &d, ext(8, 5, 1))));
    assert!(rejected(&base(base_layout(), &d, ext(8, 4, 2))));
    // 足し算があふれても panic せず拒む。
    for origin in [
        TextureOrigin {
            x: u32::MAX,
            y: 0,
            z: 0,
        },
        TextureOrigin {
            x: 0,
            y: u32::MAX,
            z: 0,
        },
        TextureOrigin {
            x: 0,
            y: 0,
            z: u32::MAX,
        },
    ] {
        let r = validate_buffer_to_texture_copy(
            4096,
            BufferUsage::DOWNLOAD,
            base_layout(),
            TextureCopySpec::new(&d, 0, origin),
            ext(8, 4, 1),
        );
        assert!(rejected(&r));
    }
}

// TEX-109
#[test]
fn buffer_to_texture_small_compressed_mip_rounds_up() {
    let mut d = desc(
        TextureFormat::Bc1RgbaUnorm,
        ext(16, 16, 1),
        TextureUsage::COPY_DST,
    );
    d.mip_level_count = 5;
    let at = |mip| TextureCopySpec::new(&d, mip, O0);
    let run = |mip, e| {
        validate_buffer_to_texture_copy(4096, BufferUsage::DOWNLOAD, lay(0, None, None), at(mip), e)
    };
    assert!(run(3, ext(4, 4, 1)).is_ok());
    assert!(rejected(&run(3, ext(8, 8, 1))));
}

// TEX-109
#[test]
fn buffer_to_texture_multi_planar_stage() {
    for f in [TextureFormat::NV12, TextureFormat::P010] {
        let d = desc(f, ext(8, 4, 1), TextureUsage::COPY_DST);
        for a in [
            TextureAspect::Plane0,
            TextureAspect::Plane1,
            TextureAspect::All,
        ] {
            let r = bt(
                4096,
                BufferUsage::DOWNLOAD,
                base_layout(),
                &d,
                a,
                ext(8, 4, 1),
            );
            assert!(rejected(&r));
        }
    }
}

// TEX-109
#[test]
fn buffer_to_texture_aspect_stage() {
    let e = ext(4, 4, 1);
    let run = |f, a| {
        let d = desc(f, e, TextureUsage::COPY_DST);
        bt(4096, BufferUsage::DOWNLOAD, base_layout(), &d, a, e)
    };
    for a in [
        TextureAspect::DepthOnly,
        TextureAspect::StencilOnly,
        TextureAspect::Plane0,
    ] {
        assert!(rejected(&run(TextureFormat::Rgba8Unorm, a)));
    }
    for f in [
        TextureFormat::Depth24PlusStencil8,
        TextureFormat::Depth32FloatStencil8,
    ] {
        assert!(rejected(&run(f, TextureAspect::All)));
    }
    assert!(rejected(&run(
        TextureFormat::Stencil8,
        TextureAspect::DepthOnly
    )));
}

// TEX-109
#[test]
fn buffer_to_texture_format_stage() {
    let e = ext(4, 4, 1);
    let run = |f, a| {
        let d = desc(f, e, TextureUsage::COPY_DST);
        bt(4096, BufferUsage::DOWNLOAD, base_layout(), &d, a, e)
    };
    for (f, a) in [
        (TextureFormat::Depth24Plus, TextureAspect::All),
        (TextureFormat::Depth24Plus, TextureAspect::DepthOnly),
        (TextureFormat::Depth32Float, TextureAspect::All),
        (TextureFormat::Depth32Float, TextureAspect::DepthOnly),
        (TextureFormat::Depth24PlusStencil8, TextureAspect::DepthOnly),
        (
            TextureFormat::Depth32FloatStencil8,
            TextureAspect::DepthOnly,
        ),
    ] {
        assert!(rejected(&run(f, a)), "{f:?} {a:?}");
    }
    for (f, a) in [
        (
            TextureFormat::Depth24PlusStencil8,
            TextureAspect::StencilOnly,
        ),
        (
            TextureFormat::Depth32FloatStencil8,
            TextureAspect::StencilOnly,
        ),
        (TextureFormat::Depth16Unorm, TextureAspect::DepthOnly),
    ] {
        assert!(run(f, a).is_ok(), "{f:?} {a:?}");
    }
}

// TEX-109
#[test]
fn buffer_to_texture_sample_count_stage() {
    let mut d = base_desc();
    d.sample_count = 4;
    assert!(rejected(&base(base_layout(), &d, ext(8, 4, 1))));
}

// TEX-109
#[test]
fn buffer_to_texture_block_stage() {
    let d = desc(
        TextureFormat::Bc1RgbaUnorm,
        ext(8, 8, 1),
        TextureUsage::COPY_DST,
    );
    let l = base_layout();
    let run = |origin, e| {
        validate_buffer_to_texture_copy(
            4096,
            BufferUsage::DOWNLOAD,
            l,
            TextureCopySpec::new(&d, 0, origin),
            e,
        )
    };
    assert!(run(O0, ext(8, 8, 1)).is_ok());
    assert!(rejected(&run(O0, ext(6, 8, 1))));
    assert!(rejected(&run(O0, ext(8, 6, 1))));
    assert!(rejected(&run(
        TextureOrigin { x: 2, y: 0, z: 0 },
        ext(4, 4, 1)
    )));
    // 深度・ステンシルの形式は段の全体だけ。
    let s8 = desc(
        TextureFormat::Stencil8,
        ext(8, 8, 1),
        TextureUsage::COPY_DST,
    );
    let run_s = |origin, e| {
        validate_buffer_to_texture_copy(
            4096,
            BufferUsage::DOWNLOAD,
            l,
            spec(&s8, 0, origin, TextureAspect::StencilOnly),
            e,
        )
    };
    assert!(run_s(O0, ext(8, 8, 1)).is_ok());
    assert!(rejected(&run_s(O0, ext(2, 8, 1))));
    assert!(rejected(&run_s(
        TextureOrigin { x: 0, y: 4, z: 0 },
        ext(8, 4, 1)
    )));
}

// TEX-109
#[test]
fn buffer_to_texture_layout_presence_and_lower_bounds() {
    let d = base_desc();
    let e = ext(8, 4, 1);
    assert!(rejected(&base(lay(0, None, None), &d, e)));
    let d2 = desc(
        TextureFormat::Rgba8Unorm,
        ext(8, 4, 2),
        TextureUsage::COPY_DST,
    );
    let e2 = ext(8, 4, 2);
    assert!(rejected(&base(lay(0, Some(256), None), &d2, e2)));
    assert!(base(lay(0, Some(256), Some(4)), &d2, e2).is_ok());
    // 行のバイト数より小さい bytes_per_row（1 行 512 バイト）。
    let wide = desc(
        TextureFormat::Rgba8Unorm,
        ext(128, 2, 1),
        TextureUsage::COPY_DST,
    );
    assert!(rejected(&base(
        lay(0, Some(256), None),
        &wide,
        ext(128, 2, 1)
    )));
    assert!(base(lay(0, Some(512), None), &wide, ext(128, 2, 1)).is_ok());
    // 高さのブロック数より小さい rows_per_image。
    assert!(rejected(&base(lay(0, Some(256), Some(3)), &d2, e2)));
}

// TEX-109
#[test]
fn buffer_to_texture_offset_alignment() {
    let e = ext(4, 4, 1);
    let l = |off| lay(off, Some(256), None);
    let run = |f, off, a| {
        let d = desc(f, e, TextureUsage::COPY_DST);
        bt(4096, BufferUsage::DOWNLOAD, l(off), &d, a, e)
    };
    let r8 = TextureFormat::R8Unorm;
    assert!(rejected(&run(r8, 2, TextureAspect::All)));
    assert!(run(r8, 4, TextureAspect::All).is_ok());
    let rgba = TextureFormat::Rgba8Unorm;
    assert!(rejected(&run(rgba, 2, TextureAspect::All)));
    assert!(run(rgba, 4, TextureAspect::All).is_ok());
    // ブロック 8 バイトの形式。
    let bc1 = TextureFormat::Bc1RgbaUnorm;
    assert!(rejected(&run(bc1, 4, TextureAspect::All)));
    assert!(run(bc1, 8, TextureAspect::All).is_ok());
}

// TEX-112
#[test]
fn buffer_to_texture_bytes_per_row_pitch() {
    let d = base_desc();
    // 1 行だけなら 256 の倍数でなくてよい。
    assert!(base(lay(0, Some(32), None), &d, ext(8, 1, 1)).is_ok());
    // 複数行では行のバイト数以上でも 256 の倍数でなければ拒む。
    assert!(rejected(&base(lay(0, Some(288), None), &d, ext(8, 4, 1))));
    assert!(base(lay(0, Some(256), None), &d, ext(8, 4, 1)).is_ok());
}

// TEX-109
#[test]
fn buffer_to_texture_buffer_range_boundaries() {
    let d = base_desc();
    let e = ext(8, 4, 1);
    let need = 256 * 3 + 32;
    for off in [0u64, 256] {
        let l = lay(off, Some(256), None);
        let run = |size| bt(size, BufferUsage::DOWNLOAD, l, &d, TextureAspect::All, e);
        assert!(run(off + need).is_ok());
        assert!(rejected(&run(off + need - 1)));
    }
    let d2 = desc(
        TextureFormat::Rgba8Unorm,
        ext(8, 4, 2),
        TextureUsage::COPY_DST,
    );
    let e2 = ext(8, 4, 2);
    let l2 = lay(256, Some(256), Some(4));
    let need2 = 256 * 4 + 256 * 3 + 32;
    let run2 = |size| bt(size, BufferUsage::DOWNLOAD, l2, &d2, TextureAspect::All, e2);
    assert!(run2(256 + need2).is_ok());
    assert!(rejected(&run2(256 + need2 - 1)));
}

// TEX-109
#[test]
fn buffer_to_texture_size_overflow_is_rejected() {
    let layers = u32::MAX;
    let d = desc(
        TextureFormat::Rgba8Unorm,
        ext(8, 4, layers),
        TextureUsage::COPY_DST,
    );
    let r = bt(
        u64::MAX,
        BufferUsage::DOWNLOAD,
        lay(0, Some(u32::MAX - 255), Some(u32::MAX)),
        &d,
        TextureAspect::All,
        ext(8, 4, layers),
    );
    assert!(rejected(&r));
    // offset に required を足してあふれる。
    let d = base_desc();
    let r = bt(
        u64::MAX,
        BufferUsage::DOWNLOAD,
        lay(u64::MAX - 3, Some(256), None),
        &d,
        TextureAspect::All,
        ext(8, 4, 1),
    );
    assert!(rejected(&r));
}

fn tt(
    src: TextureCopySpec<&TextureDescriptor<'static>>,
    dst: TextureCopySpec<&TextureDescriptor<'static>>,
    e: TextureExtent,
) -> Res {
    validate_texture_to_texture_copy(src, dst, false, e)
}

fn pair(
    f: TextureFormat,
    e: TextureExtent,
) -> (TextureDescriptor<'static>, TextureDescriptor<'static>) {
    (
        desc(f, e, TextureUsage::COPY_SRC),
        desc(f, e, TextureUsage::COPY_DST),
    )
}

// TEX-111
#[test]
fn texture_to_texture_passing_pairs() {
    let e = ext(8, 8, 1);
    let w = TextureCopySpec::whole;
    let (s, d) = pair(TextureFormat::Rgba8Unorm, e);
    assert!(tt(w(&s), w(&d), e).is_ok());
    let srgb = desc(TextureFormat::Rgba8UnormSrgb, e, TextureUsage::COPY_DST);
    assert!(tt(w(&s), w(&srgb), e).is_ok());
    let srgb_src = desc(TextureFormat::Rgba8UnormSrgb, e, TextureUsage::COPY_SRC);
    assert!(tt(w(&srgb_src), w(&d), e).is_ok());
    let (s, d) = pair(TextureFormat::Depth32Float, e);
    let da = |t| spec(t, 0, O0, TextureAspect::DepthOnly);
    assert!(tt(da(&s), da(&d), e).is_ok());
    let (s, d) = pair(TextureFormat::Stencil8, e);
    let sa = |t| spec(t, 0, O0, TextureAspect::StencilOnly);
    assert!(tt(sa(&s), sa(&d), e).is_ok());
}

// TEX-111
#[test]
fn texture_to_texture_usage_and_range_stages() {
    let e = ext(8, 8, 1);
    let w = TextureCopySpec::whole;
    let (s, d) = pair(TextureFormat::Rgba8Unorm, e);
    assert!(rejected(&tt(w(&d), w(&d), e)));
    assert!(rejected(&tt(w(&s), w(&s), e)));
    assert!(rejected(&tt(TextureCopySpec::new(&s, 1, O0), w(&d), e)));
    assert!(rejected(&tt(w(&s), TextureCopySpec::new(&d, 1, O0), e)));
    let far = TextureOrigin {
        x: u32::MAX,
        y: 0,
        z: 0,
    };
    assert!(rejected(&tt(w(&s), TextureCopySpec::new(&d, 0, far), e)));
    assert!(rejected(&tt(TextureCopySpec::new(&s, 0, far), w(&d), e)));
    assert!(rejected(&tt(w(&s), w(&d), ext(9, 8, 1))));
    assert!(rejected(&tt(w(&s), w(&d), ext(8, 8, 2))));
}

// TEX-111
#[test]
fn texture_to_texture_multi_planar_stage() {
    let e = ext(8, 8, 1);
    for f in [TextureFormat::NV12, TextureFormat::P010] {
        let (s, d) = pair(f, e);
        let w = TextureCopySpec::whole;
        assert!(rejected(&tt(w(&s), w(&d), e)));
        let p = |t| spec(t, 0, O0, TextureAspect::Plane0);
        assert!(rejected(&tt(p(&s), p(&d), e)));
    }
}

// TEX-111
#[test]
fn texture_to_texture_aspect_stage() {
    let e = ext(8, 8, 1);
    let (s, d) = pair(TextureFormat::Depth24PlusStencil8, e);
    let w = TextureCopySpec::whole;
    for a in [TextureAspect::DepthOnly, TextureAspect::StencilOnly] {
        let x = |t| spec(t, 0, O0, a);
        assert!(rejected(&tt(x(&s), w(&d), e)));
        assert!(rejected(&tt(w(&s), x(&d), e)));
        assert!(rejected(&tt(x(&s), x(&d), e)));
    }
    let (s, d) = pair(TextureFormat::Rgba8Unorm, e);
    let dep = |t| spec(t, 0, O0, TextureAspect::DepthOnly);
    assert!(rejected(&tt(dep(&s), w(&d), e)));
    assert!(rejected(&tt(w(&s), dep(&d), e)));
}

// TEX-111
#[test]
fn texture_to_texture_format_and_sample_count_stages() {
    let e = ext(8, 8, 1);
    let w = TextureCopySpec::whole;
    let s = desc(TextureFormat::Rgba8Unorm, e, TextureUsage::COPY_SRC);
    for f in [TextureFormat::Bgra8Unorm, TextureFormat::R8Unorm] {
        let d = desc(f, e, TextureUsage::COPY_DST);
        assert!(rejected(&tt(
            TextureCopySpec::whole(&s),
            TextureCopySpec::whole(&d),
            e
        )));
    }
    let (s, d) = pair(TextureFormat::Rgba8Unorm, e);
    let mut ms = s.clone();
    ms.sample_count = 4;
    assert!(rejected(&tt(w(&ms), w(&d), e)));
    let mut md = d.clone();
    md.sample_count = 4;
    assert!(rejected(&tt(w(&s), w(&md), e)));
}

// TEX-111
#[test]
fn texture_to_texture_block_stage() {
    let e = ext(8, 8, 1);
    let w = TextureCopySpec::whole;
    let (s, d) = pair(TextureFormat::Bc1RgbaUnorm, e);
    assert!(rejected(&tt(w(&s), w(&d), ext(6, 8, 1))));
    let at2 = TextureOrigin { x: 2, y: 0, z: 0 };
    assert!(rejected(&tt(
        TextureCopySpec::new(&s, 0, at2),
        w(&d),
        ext(4, 4, 1)
    )));
    assert!(rejected(&tt(
        w(&s),
        TextureCopySpec::new(&d, 0, at2),
        ext(4, 4, 1)
    )));
    let (s, d) = pair(TextureFormat::Depth32Float, e);
    let da = |t| spec(t, 0, O0, TextureAspect::DepthOnly);
    assert!(rejected(&tt(da(&s), da(&d), ext(4, 8, 1))));
}

#[test]
fn whole_and_new_use_aspect_all() {
    let d = base_desc();
    let h = TextureHandle::__backend_new(1, 1, 1, &d);
    assert_eq!(TextureCopySpec::whole(&h).aspect, TextureAspect::All);
    assert_eq!(TextureCopySpec::new(&h, 0, O0).aspect, TextureAspect::All);
    assert_eq!(TextureCopySpec::whole(&d).aspect, TextureAspect::All);
    assert_eq!(TextureCopySpec::new(&d, 0, O0).aspect, TextureAspect::All);
}

// TEX-109
#[test]
fn accepted_pairs_have_a_block_copy_size() {
    let aspects = [
        TextureAspect::All,
        TextureAspect::StencilOnly,
        TextureAspect::DepthOnly,
        TextureAspect::Plane0,
        TextureAspect::Plane1,
        TextureAspect::Plane2,
    ];
    let e = ext(120, 120, 1);
    let l = lay(0, Some(2048), None);
    let run = |f: TextureFormat, a| {
        let d = desc(f, e, TextureUsage::COPY_DST);
        bt(1 << 24, BufferUsage::DOWNLOAD, l, &d, a, e)
    };
    let mut passed = 0;
    for &f in TextureFormat::all() {
        for a in aspects {
            if run(f, a).is_ok() {
                passed += 1;
                assert!(f.block_copy_size(a).is_some(), "{f:?} {a:?}");
            }
        }
    }
    assert!(passed > 0);
    for (f, a) in [
        (TextureFormat::Rgba8Unorm, TextureAspect::All),
        (TextureFormat::Stencil8, TextureAspect::StencilOnly),
        (TextureFormat::Depth16Unorm, TextureAspect::DepthOnly),
        (
            TextureFormat::Depth24PlusStencil8,
            TextureAspect::StencilOnly,
        ),
        (
            TextureFormat::Depth32FloatStencil8,
            TextureAspect::StencilOnly,
        ),
    ] {
        assert!(run(f, a).is_ok(), "{f:?} {a:?}");
        assert!(f.block_copy_size(a).is_some(), "{f:?} {a:?}");
    }
}

// TEX-109
#[test]
fn same_input_gives_same_result() {
    let d = base_desc();
    let e = ext(8, 4, 1);
    for l in [base_layout(), lay(2, Some(256), None)] {
        assert_eq!(base(l, &d, e), base(l, &d, e));
    }
    let w = TextureCopySpec::whole;
    let (s, dd) = pair(TextureFormat::Rgba8Unorm, ext(8, 8, 1));
    let bad = desc(
        TextureFormat::Bgra8Unorm,
        ext(8, 8, 1),
        TextureUsage::COPY_DST,
    );
    for t in [&dd, &bad] {
        assert_eq!(tt(w(&s), w(t), ext(8, 8, 1)), tt(w(&s), w(t), ext(8, 8, 1)));
    }
}

// TEX-111
#[test]
fn texture_to_texture_dimension_stage() {
    let e = ext(8, 8, 1);
    let (s, d) = pair(TextureFormat::Rgba8Unorm, e);
    let w = TextureCopySpec::whole;
    assert!(tt(w(&s), w(&d), e).is_ok());
    let d3 = TextureDescriptor::new(
        TextureDimension::D3,
        e,
        TextureFormat::Rgba8Unorm,
        TextureUsage::COPY_DST,
    );
    assert!(rejected(&tt(w(&s), w(&d3), e)));
    let s3 = TextureDescriptor::new(
        TextureDimension::D3,
        e,
        TextureFormat::Rgba8Unorm,
        TextureUsage::COPY_SRC,
    );
    assert!(rejected(&tt(w(&s3), w(&d), e)));
}

// TEX-111
#[test]
fn texture_to_texture_same_texture_overlap_stage() {
    let e = ext(8, 8, 1);
    let t = desc(
        TextureFormat::Rgba8Unorm,
        e,
        TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
    );
    let at = |x| TextureCopySpec::new(&t, 0, TextureOrigin { x, y: 0, z: 0 });
    let half = ext(4, 8, 1);
    let same = |a, b| validate_texture_to_texture_copy(a, b, true, half);
    // 重なる組は拒否し、接するだけの組は通る。
    assert!(rejected(&same(at(0), at(2))));
    assert!(rejected(&same(at(0), at(0))));
    assert!(same(at(0), at(4)).is_ok());
    // 別のテクスチャとして渡せば、同じ位置でも通る。
    assert!(validate_texture_to_texture_copy(at(0), at(0), false, half).is_ok());
    // 大きさ 0 は重ならない。
    let zero = ext(0, 8, 1);
    assert!(validate_texture_to_texture_copy(at(0), at(0), true, zero).is_ok());
}
