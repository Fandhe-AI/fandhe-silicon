//! BLAS の構築の検査の入力の表（TASK-2085）。検査とスタブの試験が共有する。
//!
//! 断る行は、通る行と欄 1 つだけが違う形にする。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, AccelerationStructureGeometryFlags as G,
    AccelerationStructureIndexFormat as IndexFormat, AccelerationStructureVertexFormat as Format,
    BlasAabbGeometry, BlasAabbSize, BlasBuildEntry, BlasGeometries, BlasGeometrySizes, BlasHandle,
    BlasIndexBuffer, BlasIndexSize, BlasTransformBuffer, BlasTriangleGeometry, BlasTriangleSize,
    CreatedBlas, check_blas_builds,
};

pub type Checked = Result<(), ContractError>;

pub const INPUT: BufferUsage = BufferUsage::BLAS_INPUT;

/// バッファの実際の長さと用途。
#[derive(Clone, Copy)]
pub struct Buf {
    pub len: u64,
    pub usage: BufferUsage,
}

pub fn buf(len: u64) -> Buf {
    Buf { len, usage: INPUT }
}

/// 三角形の 1 件分。`created` は作成の値、`size` は構築の値。
#[derive(Clone, Copy)]
pub struct Tri {
    pub create_flags: F,
    pub created: BlasTriangleSize,
    pub size: BlasTriangleSize,
    pub first_vertex: u32,
    pub stride: u64,
    pub vertex: Buf,
    pub index: Option<(u32, Buf)>,
    pub transform: Option<(u64, Buf)>,
}

/// AABB の 1 件分。
#[derive(Clone, Copy)]
pub struct Boxes {
    pub create_flags: F,
    pub created: BlasAabbSize,
    pub size: BlasAabbSize,
    pub first: u32,
    pub stride: u64,
    pub buffer: Buf,
}

#[derive(Clone)]
pub enum Item {
    Triangles(Vec<Tri>),
    Aabbs(Vec<Boxes>),
}

pub fn size(vertex_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format: Format::Float32x3,
        vertex_count,
        index: None,
        flags: G::empty(),
    }
}

pub fn index_size(format: IndexFormat, count: u32) -> Option<BlasIndexSize> {
    Some(BlasIndexSize { format, count })
}

/// 索引なしの通る三角形。
pub fn tri() -> Tri {
    Tri {
        create_flags: F::empty(),
        created: size(3),
        size: size(3),
        first_vertex: 0,
        stride: 12,
        vertex: buf(36),
        index: None,
        transform: None,
    }
}

/// 索引つきの通る三角形。
pub fn indexed(format: IndexFormat, first_index: u32, len: u64) -> Tri {
    let mut row = tri();
    row.created.index = index_size(format, 3);
    row.size.index = row.created.index;
    row.index = Some((first_index, buf(len)));
    row
}

/// 変換つきの通る三角形。
pub fn transformed(offset: u64, len: u64) -> Tri {
    Tri {
        create_flags: F::USE_TRANSFORM,
        transform: Some((offset, buf(len))),
        ..tri()
    }
}

/// 通る AABB。
pub fn boxes() -> Boxes {
    let size = BlasAabbSize {
        primitive_count: 2,
        flags: G::empty(),
    };
    Boxes {
        create_flags: F::empty(),
        created: size,
        size,
        first: 0,
        stride: 24,
        buffer: buf(48),
    }
}

/// 通る行を 1 か所だけ変えた行。
pub fn with<T>(mut row: T, change: impl FnOnce(&mut T)) -> T {
    change(&mut row);
    row
}

/// BLAS の作成の旗と大きさ。
pub fn record_of(item: &Item) -> (F, BlasGeometrySizes) {
    match item {
        Item::Triangles(list) => (
            list.first().map_or(F::empty(), |t| t.create_flags),
            BlasGeometrySizes::Triangles(list.iter().map(|t| t.created).collect()),
        ),
        Item::Aabbs(list) => (
            list.first().map_or(F::empty(), |b| b.create_flags),
            BlasGeometrySizes::Aabbs(list.iter().map(|b| b.created).collect()),
        ),
    }
}

/// `created` を作成の記録に、`given` を構築の入力にして検査に流す。
///
/// `blases` の位置が `created` と `given` の位置に対応する。バッファの識別子は表の位置。
pub fn check(created: &[Item], given: &[Item], blases: &[BlasHandle]) -> Checked {
    let records: Vec<(F, BlasGeometrySizes)> = created.iter().map(record_of).collect();

    let mut table: Vec<Buf> = Vec::new();
    let mut handles: Vec<BufferHandle> = Vec::new();
    let mut add = |b: Buf| {
        let id = table.len();
        table.push(b);
        // handle の申告は表の値と別にする。
        handles.push(BufferHandle::__backend_new(
            0,
            u64::try_from(id).unwrap(),
            7,
            0,
            BufferUsage::STORAGE,
        ));
        id
    };
    let ids: Vec<Vec<[usize; 3]>> = given
        .iter()
        .map(|item| match item {
            Item::Triangles(list) => list
                .iter()
                .map(|t| {
                    [
                        add(t.vertex),
                        t.index.map_or(0, |(_, b)| add(b)),
                        t.transform.map_or(0, |(_, b)| add(b)),
                    ]
                })
                .collect(),
            Item::Aabbs(list) => list.iter().map(|b| [add(b.buffer), 0, 0]).collect(),
        })
        .collect();

    let entries: Vec<BlasBuildEntry<'_>> = given
        .iter()
        .zip(blases)
        .zip(&ids)
        .map(|((item, blas), ids)| BlasBuildEntry {
            blas,
            geometry: match item {
                Item::Triangles(list) => BlasGeometries::Triangles(
                    list.iter()
                        .zip(ids)
                        .map(|(t, &[vertex, index, transform])| BlasTriangleGeometry {
                            size: &t.size,
                            vertex_buffer: &handles[vertex],
                            first_vertex: t.first_vertex,
                            vertex_stride: t.stride,
                            index: t.index.map(|(first_index, _)| BlasIndexBuffer {
                                buffer: &handles[index],
                                first_index,
                            }),
                            transform: t.transform.map(|(offset, _)| BlasTransformBuffer {
                                buffer: &handles[transform],
                                offset,
                            }),
                        })
                        .collect(),
                ),
                Item::Aabbs(list) => BlasGeometries::Aabbs(
                    list.iter()
                        .zip(ids)
                        .map(|(b, &[buffer, _, _])| BlasAabbGeometry {
                            size: &b.size,
                            aabb_buffer: &handles[buffer],
                            stride: b.stride,
                            first_primitive: b.first,
                        })
                        .collect(),
                ),
            },
        })
        .collect();

    check_blas_builds(
        &entries,
        |blas| {
            let at = blases
                .iter()
                .position(|b| b.__backend_id() == blas.__backend_id())
                .unwrap();
            let (flags, sizes) = &records[at];
            Ok(CreatedBlas {
                flags: *flags,
                sizes,
            })
        },
        |buffer| {
            let found = table[usize::try_from(buffer.__backend_id()).unwrap()];
            Ok((found.len, found.usage))
        },
    )
}

/// 構築の検査の 1 行。`created` は作成のときの項目、`given` は構築に渡す項目。
pub struct BuildRow {
    pub name: String,
    pub created: Vec<Item>,
    pub given: Vec<Item>,
    pub ok: bool,
}

/// 作成と構築が同じ列の行。
fn row(name: &str, items: Vec<Item>, ok: bool) -> BuildRow {
    BuildRow {
        name: name.to_string(),
        created: items.clone(),
        given: items,
        ok,
    }
}

fn pass_tri(name: &str, tri: Tri) -> BuildRow {
    row(name, vec![Item::Triangles(vec![tri])], true)
}

fn refuse_tri(name: &str, tri: Tri) -> BuildRow {
    row(name, vec![Item::Triangles(vec![tri])], false)
}

fn pass_boxes(name: &str, boxes: Boxes) -> BuildRow {
    row(name, vec![Item::Aabbs(vec![boxes])], true)
}

fn refuse_boxes(name: &str, boxes: Boxes) -> BuildRow {
    row(name, vec![Item::Aabbs(vec![boxes])], false)
}

pub fn base_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    rows.push(pass_tri("plain", tri()));
    rows.push(pass_tri("uint16", indexed(IndexFormat::Uint16, 0, 6)));
    rows.push(pass_tri("uint32", indexed(IndexFormat::Uint32, 0, 12)));
    rows.push(pass_tri("transform", transformed(0, 48)));
    rows.push(pass_boxes("aabb", boxes()));
    rows
}

pub fn triangle_count_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    let made = with(tri(), |t| {
        t.created.vertex_count = 6;
        t.vertex = buf(1000);
    });
    let count = |n| with(made, |t| t.size.vertex_count = n);
    rows.push(pass_tri("same", count(6)));
    rows.push(pass_tri("smaller", count(3)));
    rows.push(refuse_tri("larger", count(9)));
    rows.push(refuse_tri("zero", count(0)));
    rows.push(refuse_tri("not triangles", count(4)));

    let made = with(indexed(IndexFormat::Uint16, 0, 1000), |t| {
        t.created.vertex_count = 6;
        t.created.index = index_size(IndexFormat::Uint16, 6);
        t.size.vertex_count = 6;
        t.size.index = t.created.index;
        t.vertex = buf(1000);
    });
    let indices = |n| with(made, |t| t.size.index = index_size(IndexFormat::Uint16, n));
    rows.push(pass_tri("same index", indices(6)));
    rows.push(pass_tri("smaller index", indices(3)));
    rows.push(refuse_tri("larger index", indices(9)));
    rows.push(refuse_tri("zero index", indices(0)));
    rows.push(refuse_tri("index not triangles", indices(4)));
    rows.push(pass_tri(
        "indexed vertex count",
        with(made, |t| t.size.vertex_count = 4),
    ));
    rows.push(refuse_tri(
        "indexed larger vertex count",
        with(made, |t| t.size.vertex_count = 7),
    ));
    rows.push(refuse_tri(
        "indexed zero vertex count",
        with(made, |t| t.size.vertex_count = 0),
    ));
    rows
}

pub fn triangle_attribute_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    rows.push(refuse_tri(
        "format",
        with(tri(), |t| t.created.vertex_format = Format::Float32x2),
    ));
    rows.push(refuse_tri(
        "geometry flags",
        with(tri(), |t| t.created.flags = G::OPAQUE),
    ));
    let plain = with(tri(), |t| t.vertex = buf(36));
    rows.push(refuse_tri(
        "index only in creation",
        with(plain, |t| {
            t.created.index = index_size(IndexFormat::Uint16, 3);
        }),
    ));
    let index = indexed(IndexFormat::Uint16, 0, 12);
    rows.push(refuse_tri(
        "index only in build",
        with(index, |t| t.created.index = None),
    ));
    rows.push(refuse_tri(
        "index format",
        with(index, |t| {
            t.created.index = index_size(IndexFormat::Uint32, 3);
        }),
    ));
    rows.push(refuse_tri(
        "size index without buffer",
        with(index, |t| t.index = None),
    ));
    rows.push(refuse_tri(
        "buffer without size index",
        with(plain, |t| t.index = Some((0, buf(12)))),
    ));
    rows
}

pub fn transform_presence_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    rows.push(pass_tri("neither", tri()));
    rows.push(pass_tri("both", transformed(0, 48)));
    rows.push(refuse_tri(
        "flag only",
        with(transformed(0, 48), |t| t.transform = None),
    ));
    rows.push(refuse_tri(
        "transform only",
        with(transformed(0, 48), |t| t.create_flags = F::empty()),
    ));
    rows.push(pass_boxes(
        "aabb ignores the flag",
        with(boxes(), |b| b.create_flags = F::USE_TRANSFORM),
    ));
    rows
}

pub fn aabb_creation_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    let made = with(boxes(), |b| b.buffer = buf(1000));
    let count = |n| with(made, |b| b.size.primitive_count = n);
    rows.push(pass_boxes("same", count(2)));
    rows.push(pass_boxes("smaller", count(1)));
    rows.push(refuse_boxes("larger", count(3)));
    rows.push(refuse_boxes("zero", count(0)));
    rows.push(refuse_boxes(
        "flags",
        with(made, |b| b.created.flags = G::OPAQUE),
    ));
    rows
}

pub fn kind_and_count_rows() -> Vec<BuildRow> {
    let triangles = |n: usize| vec![Item::Triangles(vec![tri(); n])];
    let aabbs = |n: usize| vec![Item::Aabbs(vec![boxes(); n])];
    let pair = |name: &str, created, given, ok| BuildRow {
        name: name.to_string(),
        created,
        given,
        ok,
    };
    vec![
        pair("triangles", triangles(1), triangles(1), true),
        pair("aabbs", aabbs(1), aabbs(1), true),
        pair("triangles for aabbs", aabbs(1), triangles(1), false),
        pair("aabbs for triangles", triangles(1), aabbs(1), false),
        pair("fewer triangles", triangles(1), triangles(0), false),
        pair("more triangles", triangles(1), triangles(2), false),
        pair("fewer aabbs", aabbs(1), aabbs(0), false),
        pair("more aabbs", aabbs(1), aabbs(2), false),
    ]
}

pub fn usage_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    let both = BufferUsage::BLAS_INPUT | BufferUsage::STORAGE;
    let other = BufferUsage::STORAGE;
    let vertex = |u| with(tri(), |t| t.vertex.usage = u);
    let index = |u| {
        with(indexed(IndexFormat::Uint16, 0, 6), |t| {
            t.index = Some((0, Buf { len: 6, usage: u }));
        })
    };
    let transform = |u| {
        with(transformed(0, 48), |t| {
            t.transform = Some((0, Buf { len: 48, usage: u }));
        })
    };
    let aabb = |u| with(boxes(), |b| b.buffer.usage = u);

    rows.push(pass_tri("vertex", vertex(both)));
    rows.push(refuse_tri("vertex", vertex(other)));
    rows.push(pass_tri("index", index(both)));
    rows.push(refuse_tri("index", index(other)));
    rows.push(pass_tri("transform", transform(both)));
    rows.push(refuse_tri("transform", transform(other)));
    rows.push(pass_boxes("aabb", aabb(both)));
    rows.push(refuse_boxes("aabb", aabb(other)));
    rows
}

pub fn vertex_range_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    let at = |len| {
        with(tri(), |t| {
            t.first_vertex = 2;
            t.vertex = buf(len);
        })
    };
    rows.push(pass_tri("fits", at(60)));
    rows.push(refuse_tri("one byte short", at(59)));

    let padded = |len| {
        with(tri(), |t| {
            t.stride = 16;
            t.vertex = buf(len);
        })
    };
    rows.push(pass_tri("padded fits", padded(48)));
    rows.push(refuse_tri("padded short", padded(47)));

    let large = |len| {
        with(tri(), |t| {
            t.created.vertex_count = u32::MAX;
            t.size.vertex_count = u32::MAX;
            t.first_vertex = u32::MAX;
            t.vertex = buf(len);
        })
    };
    rows.push(pass_tri("u32 max fits", large(103_079_215_080)));
    rows.push(refuse_tri("u32 max short", large(103_079_215_079)));

    let wide = |first, stride| {
        with(tri(), |t| {
            t.first_vertex = first;
            t.stride = stride;
            t.vertex = buf(u64::MAX);
        })
    };
    rows.push(pass_tri("near u64 max", wide(0, 1 << 62)));
    rows.push(refuse_tri("end overflows", wide(1, 1 << 62)));
    rows.push(refuse_tri("length overflows", wide(0, 1 << 63)));
    rows.push(refuse_tri("start overflows", wide(u32::MAX, 1 << 62)));
    rows
}

pub fn stride_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    // 形式、バイト長、1 成分分小さい値、成分の倍数でない値。
    let rows = [
        (Format::Float32x3, 12, 8, 13),
        (Format::Float32x2, 8, 4, 9),
        (Format::Float16x2, 4, 2, 5),
        (Format::Float16x4, 8, 6, 9),
        (Format::Snorm16x2, 4, 2, 5),
        (Format::Snorm16x4, 8, 6, 9),
    ];
    for (format, exact, short, uneven) in rows {
        let at = |stride| {
            with(tri(), |t| {
                t.created.vertex_format = format;
                t.size.vertex_format = format;
                t.stride = stride;
                t.vertex = buf(1000);
            })
        };
        rows.push(pass_tri(&format!("{format:?}"), at(exact)));
        rows.push(refuse_tri("short stride", at(short)));
        rows.push(refuse_tri("uneven stride", at(uneven)));
    }
    rows
}

pub fn index_range_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    rows.push(pass_tri("uint16 fits", indexed(IndexFormat::Uint16, 3, 12)));
    rows.push(refuse_tri(
        "uint16 short",
        indexed(IndexFormat::Uint16, 3, 11),
    ));
    rows.push(pass_tri("uint32 fits", indexed(IndexFormat::Uint32, 3, 24)));
    rows.push(refuse_tri(
        "uint32 short",
        indexed(IndexFormat::Uint32, 3, 23),
    ));

    let far = |format, first| indexed(format, first, u64::MAX);
    rows.push(pass_tri(
        "uint16 last",
        far(IndexFormat::Uint16, 2_147_483_647),
    ));
    rows.push(refuse_tri(
        "uint16 past",
        far(IndexFormat::Uint16, 2_147_483_648),
    ));
    rows.push(refuse_tri("uint16 max", far(IndexFormat::Uint16, u32::MAX)));
    rows.push(pass_tri(
        "uint32 last",
        far(IndexFormat::Uint32, 1_073_741_823),
    ));
    rows.push(refuse_tri(
        "uint32 past",
        far(IndexFormat::Uint32, 1_073_741_824),
    ));
    rows.push(refuse_tri("uint32 max", far(IndexFormat::Uint32, u32::MAX)));
    rows
}

pub fn transform_alignment_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    rows.push(pass_tri("fits", transformed(0, 48)));
    rows.push(refuse_tri("short", transformed(0, 47)));
    rows.push(pass_tri("offset fits", transformed(16, 64)));
    rows.push(refuse_tri("offset short", transformed(16, 63)));
    rows.push(pass_tri("aligned", transformed(16, 1000)));
    rows.push(refuse_tri("half aligned", transformed(8, 1000)));
    rows.push(refuse_tri("unaligned", transformed(17, 1000)));
    rows.push(pass_tri("last", transformed(4_294_967_280, 4_294_967_328)));
    rows.push(refuse_tri(
        "last short",
        transformed(4_294_967_280, 4_294_967_327),
    ));
    rows.push(refuse_tri("past u32", transformed(4_294_967_296, u64::MAX)));
    rows.push(refuse_tri(
        "end overflows",
        transformed(18_446_744_073_709_551_600, u64::MAX),
    ));
    rows
}

pub fn aabb_range_rows() -> Vec<BuildRow> {
    let mut rows = Vec::new();
    let at = |len| {
        with(boxes(), |b| {
            b.first = 1;
            b.buffer = buf(len);
        })
    };
    rows.push(pass_boxes("fits", at(72)));
    rows.push(refuse_boxes("short", at(71)));

    let stride = |stride| {
        with(boxes(), |b| {
            b.stride = stride;
            b.buffer = buf(1000);
        })
    };
    rows.push(pass_boxes("stride 24", stride(24)));
    rows.push(pass_boxes("stride 32", stride(32)));
    rows.push(refuse_boxes("stride 16", stride(16)));
    rows.push(refuse_boxes("stride 28", stride(28)));

    let far = |first| {
        with(boxes(), |b| {
            b.size.primitive_count = 1;
            b.first = first;
            b.buffer = buf(u64::MAX);
        })
    };
    rows.push(pass_boxes("last", far(178_956_970)));
    rows.push(refuse_boxes("past u32", far(178_956_971)));

    let wide = |count| {
        with(boxes(), |b| {
            b.created.primitive_count = 8;
            b.size.primitive_count = count;
            b.stride = 1 << 61;
            b.buffer = buf(u64::MAX);
        })
    };
    rows.push(pass_boxes("near u64 max", wide(7)));
    rows.push(refuse_boxes("length overflows", wide(8)));
    rows
}

pub fn whole_build_rows() -> Vec<BuildRow> {
    let bad_tri = with(tri(), |t| t.vertex = buf(35));
    let bad_boxes = with(boxes(), |b| b.buffer = buf(47));
    let triangles = |list: &[Tri]| Item::Triangles(list.to_vec());
    let aabbs = |list: &[Boxes]| Item::Aabbs(list.to_vec());

    let mut rows = vec![
        row("two triangles", vec![triangles(&[tri(), tri()])], true),
        row(
            "second triangles",
            vec![triangles(&[tri(), bad_tri])],
            false,
        ),
        row("two aabbs", vec![aabbs(&[boxes(), boxes()])], true),
        row("second aabbs", vec![aabbs(&[boxes(), bad_boxes])], false),
    ];

    // 項目ごとに違う記録（種類と数）が引かれる。
    let six = with(tri(), |t| {
        t.created.vertex_count = 6;
        t.size.vertex_count = 6;
        t.vertex = buf(72);
    });
    rows.push(row(
        "three entries",
        vec![triangles(&[tri()]), triangles(&[six]), aabbs(&[boxes()])],
        true,
    ));
    rows.push(row(
        "second triangle entry",
        vec![triangles(&[tri()]), triangles(&[bad_tri])],
        false,
    ));
    rows.push(row(
        "second aabb entry",
        vec![triangles(&[tri()]), aabbs(&[bad_boxes])],
        false,
    ));
    rows
}
