//! BLAS の構築の項目の検査を、外の crate から公開のパスだけで固定する統合テスト（TASK-2085）。
//!
//! 期待は値のリテラルで書く。断る行は、通る行と欄 1 つだけが違う形にする。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::ray_tracing::{
    AccelerationStructureFlags as F, AccelerationStructureGeometryFlags as G,
    AccelerationStructureIndexFormat as IndexFormat, AccelerationStructureVertexFormat as Format,
    BlasAabbGeometry, BlasAabbSize, BlasBuildEntry, BlasGeometries, BlasGeometrySizes, BlasHandle,
    BlasIndexBuffer, BlasIndexSize, BlasTransformBuffer, BlasTriangleGeometry, BlasTriangleSize,
    CreatedBlas, check_blas_builds,
};

type Checked = Result<(), ContractError>;

const INPUT: BufferUsage = BufferUsage::BLAS_INPUT;

/// バッファの実際の長さと用途。
#[derive(Clone, Copy)]
struct Buf {
    len: u64,
    usage: BufferUsage,
}

fn buf(len: u64) -> Buf {
    Buf { len, usage: INPUT }
}

/// 三角形の 1 件分。`created` は作成の値、`size` は構築の値。
#[derive(Clone, Copy)]
struct Tri {
    create_flags: F,
    created: BlasTriangleSize,
    size: BlasTriangleSize,
    first_vertex: u32,
    stride: u64,
    vertex: Buf,
    index: Option<(u32, Buf)>,
    transform: Option<(u64, Buf)>,
}

/// AABB の 1 件分。
#[derive(Clone, Copy)]
struct Boxes {
    create_flags: F,
    created: BlasAabbSize,
    size: BlasAabbSize,
    first: u32,
    stride: u64,
    buffer: Buf,
}

#[derive(Clone)]
enum Item {
    Triangles(Vec<Tri>),
    Aabbs(Vec<Boxes>),
}

fn size(vertex_count: u32) -> BlasTriangleSize {
    BlasTriangleSize {
        vertex_format: Format::Float32x3,
        vertex_count,
        index: None,
        flags: G::empty(),
    }
}

fn index_size(format: IndexFormat, count: u32) -> Option<BlasIndexSize> {
    Some(BlasIndexSize { format, count })
}

/// 索引なしの通る三角形。
fn tri() -> Tri {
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
fn indexed(format: IndexFormat, first_index: u32, len: u64) -> Tri {
    let mut row = tri();
    row.created.index = index_size(format, 3);
    row.size.index = row.created.index;
    row.index = Some((first_index, buf(len)));
    row
}

/// 変換つきの通る三角形。
fn transformed(offset: u64, len: u64) -> Tri {
    Tri {
        create_flags: F::USE_TRANSFORM,
        transform: Some((offset, buf(len))),
        ..tri()
    }
}

/// 通る AABB。
fn boxes() -> Boxes {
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
fn with<T>(mut row: T, change: impl FnOnce(&mut T)) -> T {
    change(&mut row);
    row
}

/// 項目の列を組み立てて検査に流す。BLAS とバッファの識別子は表の位置。
fn run(items: &[Item]) -> Checked {
    let blases: Vec<BlasHandle> = (0_u64..)
        .take(items.len())
        .map(|id| BlasHandle::__backend_new(0, id, 7))
        .collect();
    let records: Vec<(F, BlasGeometrySizes)> = items
        .iter()
        .map(|item| match item {
            Item::Triangles(list) => (
                list.first().map_or(F::empty(), |t| t.create_flags),
                BlasGeometrySizes::Triangles(list.iter().map(|t| t.created).collect()),
            ),
            Item::Aabbs(list) => (
                list.first().map_or(F::empty(), |b| b.create_flags),
                BlasGeometrySizes::Aabbs(list.iter().map(|b| b.created).collect()),
            ),
        })
        .collect();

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
    let ids: Vec<Vec<[usize; 3]>> = items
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

    let entries: Vec<BlasBuildEntry<'_>> = items
        .iter()
        .zip(&blases)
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
            let (flags, sizes) = &records[usize::try_from(blas.__backend_id()).unwrap()];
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

fn run_tri(row: Tri) -> Checked {
    run(&[Item::Triangles(vec![row])])
}

fn run_boxes(row: Boxes) -> Checked {
    run(&[Item::Aabbs(vec![row])])
}

#[track_caller]
fn assert_refused(result: Checked, name: &str) {
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{name}: {result:?}"
    );
}

#[track_caller]
fn pass_tri(name: &str, row: Tri) {
    assert_eq!(run_tri(row), Ok(()), "{name}");
}

#[track_caller]
fn refuse_tri(name: &str, row: Tri) {
    assert_refused(run_tri(row), name);
}

#[track_caller]
fn pass_boxes(name: &str, row: Boxes) {
    assert_eq!(run_boxes(row), Ok(()), "{name}");
}

#[track_caller]
fn refuse_boxes(name: &str, row: Boxes) {
    assert_refused(run_boxes(row), name);
}

#[test]
fn base_rows_pass() {
    pass_tri("plain", tri());
    pass_tri("uint16", indexed(IndexFormat::Uint16, 0, 6));
    pass_tri("uint32", indexed(IndexFormat::Uint32, 0, 12));
    pass_tri("transform", transformed(0, 48));
    pass_boxes("aabb", boxes());
}

#[test]
fn triangle_counts_follow_the_creation() {
    let made = with(tri(), |t| {
        t.created.vertex_count = 6;
        t.vertex = buf(1000);
    });
    let count = |n| with(made, |t| t.size.vertex_count = n);
    pass_tri("same", count(6));
    pass_tri("smaller", count(3));
    refuse_tri("larger", count(9));
    refuse_tri("zero", count(0));
    refuse_tri("not triangles", count(4));

    let made = with(indexed(IndexFormat::Uint16, 0, 1000), |t| {
        t.created.vertex_count = 6;
        t.created.index = index_size(IndexFormat::Uint16, 6);
        t.size.vertex_count = 6;
        t.size.index = t.created.index;
        t.vertex = buf(1000);
    });
    let indices = |n| with(made, |t| t.size.index = index_size(IndexFormat::Uint16, n));
    pass_tri("same index", indices(6));
    pass_tri("smaller index", indices(3));
    refuse_tri("larger index", indices(9));
    refuse_tri("zero index", indices(0));
    refuse_tri("index not triangles", indices(4));
    pass_tri(
        "indexed vertex count",
        with(made, |t| t.size.vertex_count = 4),
    );
    refuse_tri(
        "indexed larger vertex count",
        with(made, |t| t.size.vertex_count = 7),
    );
    refuse_tri(
        "indexed zero vertex count",
        with(made, |t| t.size.vertex_count = 0),
    );
}

#[test]
fn triangle_attributes_follow_the_creation() {
    refuse_tri(
        "format",
        with(tri(), |t| t.created.vertex_format = Format::Float32x2),
    );
    refuse_tri(
        "geometry flags",
        with(tri(), |t| t.created.flags = G::OPAQUE),
    );
    let plain = with(tri(), |t| t.vertex = buf(36));
    refuse_tri(
        "index only in creation",
        with(plain, |t| {
            t.created.index = index_size(IndexFormat::Uint16, 3);
        }),
    );
    let index = indexed(IndexFormat::Uint16, 0, 12);
    refuse_tri(
        "index only in build",
        with(index, |t| t.created.index = None),
    );
    refuse_tri(
        "index format",
        with(index, |t| {
            t.created.index = index_size(IndexFormat::Uint32, 3);
        }),
    );
    refuse_tri("size index without buffer", with(index, |t| t.index = None));
    refuse_tri(
        "buffer without size index",
        with(plain, |t| t.index = Some((0, buf(12)))),
    );
}

#[test]
fn transform_presence_follows_the_creation_flag() {
    pass_tri("neither", tri());
    pass_tri("both", transformed(0, 48));
    refuse_tri(
        "flag only",
        with(transformed(0, 48), |t| t.transform = None),
    );
    refuse_tri(
        "transform only",
        with(transformed(0, 48), |t| t.create_flags = F::empty()),
    );
    pass_boxes(
        "aabb ignores the flag",
        with(boxes(), |b| b.create_flags = F::USE_TRANSFORM),
    );
}

#[test]
fn aabbs_follow_the_creation() {
    let made = with(boxes(), |b| b.buffer = buf(1000));
    let count = |n| with(made, |b| b.size.primitive_count = n);
    pass_boxes("same", count(2));
    pass_boxes("smaller", count(1));
    refuse_boxes("larger", count(3));
    refuse_boxes("zero", count(0));
    refuse_boxes("flags", with(made, |b| b.created.flags = G::OPAQUE));
}

#[test]
fn kind_and_geometry_count_follow_the_creation() {
    let blas = BlasHandle::__backend_new(0, 0, 7);
    let buffer = BufferHandle::__backend_new(0, 1, 7, 36, INPUT);
    let triangle = size(3);
    let aabb = boxes().size;
    let triangle_geometry = BlasTriangleGeometry {
        size: &triangle,
        vertex_buffer: &buffer,
        first_vertex: 0,
        vertex_stride: 12,
        index: None,
        transform: None,
    };
    let aabb_geometry = BlasAabbGeometry {
        size: &aabb,
        aabb_buffer: &buffer,
        stride: 24,
        first_primitive: 0,
    };
    let run = |geometry: BlasGeometries<'_>, sizes: &BlasGeometrySizes| {
        check_blas_builds(
            &[BlasBuildEntry {
                blas: &blas,
                geometry,
            }],
            |_| {
                Ok(CreatedBlas {
                    flags: F::empty(),
                    sizes,
                })
            },
            |_| Ok((48, INPUT)),
        )
    };
    let one_triangle = BlasGeometrySizes::Triangles(vec![triangle]);
    let one_aabb = BlasGeometrySizes::Aabbs(vec![aabb]);
    let triangles = |n: usize| BlasGeometries::Triangles(vec![triangle_geometry; n]);
    let aabbs = |n: usize| BlasGeometries::Aabbs(vec![aabb_geometry; n]);

    assert_eq!(run(triangles(1), &one_triangle), Ok(()));
    assert_eq!(run(aabbs(1), &one_aabb), Ok(()));
    assert_refused(run(triangles(1), &one_aabb), "triangles for aabbs");
    assert_refused(run(aabbs(1), &one_triangle), "aabbs for triangles");
    assert_refused(run(triangles(0), &one_triangle), "fewer triangles");
    assert_refused(run(triangles(2), &one_triangle), "more triangles");
    assert_refused(run(aabbs(0), &one_aabb), "fewer aabbs");
    assert_refused(run(aabbs(2), &one_aabb), "more aabbs");
}

#[test]
fn every_input_buffer_requires_the_blas_input_usage() {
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

    pass_tri("vertex", vertex(both));
    refuse_tri("vertex", vertex(other));
    pass_tri("index", index(both));
    refuse_tri("index", index(other));
    pass_tri("transform", transform(both));
    refuse_tri("transform", transform(other));
    pass_boxes("aabb", aabb(both));
    refuse_boxes("aabb", aabb(other));
}

#[test]
fn vertex_range_stays_in_the_buffer() {
    let at = |len| {
        with(tri(), |t| {
            t.first_vertex = 2;
            t.vertex = buf(len);
        })
    };
    pass_tri("fits", at(60));
    refuse_tri("one byte short", at(59));

    let padded = |len| {
        with(tri(), |t| {
            t.stride = 16;
            t.vertex = buf(len);
        })
    };
    pass_tri("padded fits", padded(48));
    refuse_tri("padded short", padded(47));

    let large = |len| {
        with(tri(), |t| {
            t.created.vertex_count = u32::MAX;
            t.size.vertex_count = u32::MAX;
            t.first_vertex = u32::MAX;
            t.vertex = buf(len);
        })
    };
    pass_tri("u32 max fits", large(103_079_215_080));
    refuse_tri("u32 max short", large(103_079_215_079));

    let wide = |first, stride| {
        with(tri(), |t| {
            t.first_vertex = first;
            t.stride = stride;
            t.vertex = buf(u64::MAX);
        })
    };
    pass_tri("near u64 max", wide(0, 1 << 62));
    refuse_tri("end overflows", wide(1, 1 << 62));
    refuse_tri("length overflows", wide(0, 1 << 63));
    refuse_tri("start overflows", wide(u32::MAX, 1 << 62));
}

#[test]
fn vertex_stride_covers_the_format_and_its_components() {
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
        assert_eq!(run_tri(at(exact)), Ok(()), "{format:?}");
        assert_refused(run_tri(at(short)), "short stride");
        assert_refused(run_tri(at(uneven)), "uneven stride");
    }
}

#[test]
fn index_range_stays_in_the_buffer_and_in_u32() {
    pass_tri("uint16 fits", indexed(IndexFormat::Uint16, 3, 12));
    refuse_tri("uint16 short", indexed(IndexFormat::Uint16, 3, 11));
    pass_tri("uint32 fits", indexed(IndexFormat::Uint32, 3, 24));
    refuse_tri("uint32 short", indexed(IndexFormat::Uint32, 3, 23));

    let far = |format, first| indexed(format, first, u64::MAX);
    pass_tri("uint16 last", far(IndexFormat::Uint16, 2_147_483_647));
    refuse_tri("uint16 past", far(IndexFormat::Uint16, 2_147_483_648));
    refuse_tri("uint16 max", far(IndexFormat::Uint16, u32::MAX));
    pass_tri("uint32 last", far(IndexFormat::Uint32, 1_073_741_823));
    refuse_tri("uint32 past", far(IndexFormat::Uint32, 1_073_741_824));
    refuse_tri("uint32 max", far(IndexFormat::Uint32, u32::MAX));
}

#[test]
fn transform_is_aligned_in_the_buffer_and_in_u32() {
    pass_tri("fits", transformed(0, 48));
    refuse_tri("short", transformed(0, 47));
    pass_tri("offset fits", transformed(16, 64));
    refuse_tri("offset short", transformed(16, 63));
    pass_tri("aligned", transformed(16, 1000));
    refuse_tri("half aligned", transformed(8, 1000));
    refuse_tri("unaligned", transformed(17, 1000));
    pass_tri("last", transformed(4_294_967_280, 4_294_967_328));
    refuse_tri("last short", transformed(4_294_967_280, 4_294_967_327));
    refuse_tri("past u32", transformed(4_294_967_296, u64::MAX));
    refuse_tri(
        "end overflows",
        transformed(18_446_744_073_709_551_600, u64::MAX),
    );
}

#[test]
fn aabb_range_and_stride_are_checked() {
    let at = |len| {
        with(boxes(), |b| {
            b.first = 1;
            b.buffer = buf(len);
        })
    };
    pass_boxes("fits", at(72));
    refuse_boxes("short", at(71));

    let stride = |stride| {
        with(boxes(), |b| {
            b.stride = stride;
            b.buffer = buf(1000);
        })
    };
    pass_boxes("stride 24", stride(24));
    pass_boxes("stride 32", stride(32));
    refuse_boxes("stride 16", stride(16));
    refuse_boxes("stride 28", stride(28));

    let far = |first| {
        with(boxes(), |b| {
            b.size.primitive_count = 1;
            b.first = first;
            b.buffer = buf(u64::MAX);
        })
    };
    pass_boxes("last", far(178_956_970));
    refuse_boxes("past u32", far(178_956_971));

    let wide = |count| {
        with(boxes(), |b| {
            b.created.primitive_count = 8;
            b.size.primitive_count = count;
            b.stride = 1 << 61;
            b.buffer = buf(u64::MAX);
        })
    };
    pass_boxes("near u64 max", wide(7));
    refuse_boxes("length overflows", wide(8));
}

#[test]
fn one_bad_geometry_or_entry_refuses_the_whole_build() {
    let bad_tri = with(tri(), |t| t.vertex = buf(35));
    let bad_boxes = with(boxes(), |b| b.buffer = buf(47));
    let triangles = |list: &[Tri]| Item::Triangles(list.to_vec());
    let aabbs = |list: &[Boxes]| Item::Aabbs(list.to_vec());

    assert_eq!(run(&[triangles(&[tri(), tri()])]), Ok(()));
    assert_refused(run(&[triangles(&[tri(), bad_tri])]), "second triangles");
    assert_eq!(run(&[aabbs(&[boxes(), boxes()])]), Ok(()));
    assert_refused(run(&[aabbs(&[boxes(), bad_boxes])]), "second aabbs");

    // 項目ごとに違う記録（種類と数）が引かれる。
    let six = with(tri(), |t| {
        t.created.vertex_count = 6;
        t.size.vertex_count = 6;
        t.vertex = buf(72);
    });
    assert_eq!(
        run(&[triangles(&[tri()]), triangles(&[six]), aabbs(&[boxes()])]),
        Ok(())
    );
    assert_refused(
        run(&[triangles(&[tri()]), triangles(&[bad_tri])]),
        "second triangle entry",
    );
    assert_refused(
        run(&[triangles(&[tri()]), aabbs(&[bad_boxes])]),
        "second aabb entry",
    );
}

#[test]
fn lookup_errors_come_back_unchanged() {
    let blas = BlasHandle::__backend_new(0, 0, 7);
    let buffer = BufferHandle::__backend_new(0, 1, 7, 48, INPUT);
    let size = boxes().size;
    let sizes = BlasGeometrySizes::Aabbs(vec![size]);
    let entries = [BlasBuildEntry {
        blas: &blas,
        geometry: BlasGeometries::Aabbs(vec![BlasAabbGeometry {
            size: &size,
            aabb_buffer: &buffer,
            stride: 24,
            first_primitive: 0,
        }]),
    }];
    let record = CreatedBlas {
        flags: F::empty(),
        sizes: &sizes,
    };
    for error in [
        ContractError::DeviceMismatch,
        ContractError::InvalidArgument("unknown handle".to_string()),
    ] {
        let from_created = check_blas_builds(&entries, |_| Err(error.clone()), |_| Ok((48, INPUT)));
        assert_eq!(from_created, Err(error.clone()));
        let from_buffer = check_blas_builds(&entries, |_| Ok(record), |_| Err(error.clone()));
        assert_eq!(from_buffer, Err(error.clone()));
    }
}

/// handle の申告の長さと用途は使わない。
#[test]
fn handle_claims_are_not_read() {
    let blas = BlasHandle::__backend_new(0, 0, 7);
    let size = boxes().size;
    let sizes = BlasGeometrySizes::Aabbs(vec![size]);
    let run = |claimed_len, claimed_usage, len, usage| {
        let buffer = BufferHandle::__backend_new(0, 1, 7, claimed_len, claimed_usage);
        check_blas_builds(
            &[BlasBuildEntry {
                blas: &blas,
                geometry: BlasGeometries::Aabbs(vec![BlasAabbGeometry {
                    size: &size,
                    aabb_buffer: &buffer,
                    stride: 24,
                    first_primitive: 0,
                }]),
            }],
            |_| {
                Ok(CreatedBlas {
                    flags: F::empty(),
                    sizes: &sizes,
                })
            },
            |_| Ok((len, usage)),
        )
    };
    let other = BufferUsage::STORAGE;
    assert_eq!(run(0, other, 48, INPUT), Ok(()));
    assert_refused(run(u64::MAX, INPUT, 47, INPUT), "claimed length");
    assert_refused(run(u64::MAX, INPUT, 48, other), "claimed usage");
}
