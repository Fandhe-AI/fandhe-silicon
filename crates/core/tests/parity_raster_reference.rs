//! 点・線・三角形の塗る画素の参照 `parity::raster_reference`（TASK-2222）の結合試験。
//!
//! 期待の画像は、`#`（塗る）と `.`（塗らない）の字の並びで置く。

use fandhe_silicon_core::graphics::{
    Face, FrontFace, IndexFormat, PolygonMode, PrimitiveState, PrimitiveTopology,
};
use fandhe_silicon_core::parity::pixel::{PixelView, compare_pixels_exact};
use fandhe_silicon_core::parity::raster_reference::{
    MAX_RASTER_REFERENCE_SIZE, RasterIndices, RasterInputs, RasterReferenceError, reference_raster,
};

const COLOR: [u8; 4] = [10, 20, 30, 40];
const CLEAR: [u8; 4] = [1, 2, 3, 4];

fn state(topology: PrimitiveTopology) -> PrimitiveState {
    let mut state = PrimitiveState::default();
    state.topology = topology;
    state
}

fn inputs(size: (usize, usize), state: PrimitiveState, vertices: &[[f32; 2]]) -> RasterInputs<'_> {
    RasterInputs {
        width: size.0,
        height: size.1,
        state,
        vertices,
        indices: None,
        color: COLOR,
        clear: CLEAR,
    }
}

/// 画像を字の並びにする。2 つの色のほかの画素があれば落ちる。
fn drawn(inputs: &RasterInputs<'_>) -> Vec<String> {
    let image = reference_raster(inputs).unwrap();
    assert_eq!(image.len(), inputs.width * inputs.height * 4);
    let mark = |pixel: &[u8]| match pixel {
        p if p == COLOR => '#',
        p if p == CLEAR => '.',
        p => panic!("{p:?}"),
    };
    let marks: Vec<char> = image.chunks(4).map(mark).collect();
    marks
        .chunks(inputs.width)
        .map(|row| row.iter().collect())
        .collect()
}

/// 左上が (x, y) の、1 画素だけを塗る三角形。画面で見て反時計回り。
fn small(x: f32, y: f32) -> [[f32; 2]; 3] {
    [[x, y], [x, y + 1.5], [x + 1.5, y]]
}

// REND-119
#[test]
fn a_point_covers_the_pixel_it_is_centered_on() {
    let vertices = [[0.5, 0.5], [3.5, 1.5], [1.5, 2.5]];
    let inputs = inputs((4, 3), state(PrimitiveTopology::PointList), &vertices);
    assert_eq!(drawn(&inputs), ["#...", "...#", ".#.."]);
}

// REND-120
#[test]
fn a_line_list_joins_pairs_and_leaves_the_gap() {
    let state = state(PrimitiveTopology::LineList);
    let row = [[0.25, 0.5], [2.25, 0.5], [4.25, 0.5], [7.25, 0.5]];
    assert_eq!(drawn(&inputs((8, 1), state, &row)), ["##..###."]);
    let column = [[1.5, 0.25], [1.5, 2.25]];
    assert_eq!(
        drawn(&inputs((3, 3), state, &column)),
        [".#.", ".#.", "..."]
    );
    // 余りの頂点は描かない。
    assert_eq!(drawn(&inputs((8, 1), state, &row[..3])), ["##......"]);
}

// REND-121
#[test]
fn a_line_strip_joins_every_neighbor() {
    let state = state(PrimitiveTopology::LineStrip);
    let row = [[0.25, 0.5], [2.25, 0.5], [4.25, 0.5], [7.25, 0.5]];
    assert_eq!(drawn(&inputs((8, 1), state, &row)), ["#######."]);
    assert_eq!(drawn(&inputs((8, 1), state, &row[..1])), ["........"]);
}

// REND-120
#[test]
fn a_triangle_list_takes_three_vertices_each() {
    let state = state(PrimitiveTopology::TriangleList);
    let vertices = [small(0.0, 0.0), small(2.0, 1.0)].concat();
    assert_eq!(
        drawn(&inputs((4, 3), state, &vertices)),
        ["#...", "..#.", "...."]
    );
    assert_eq!(
        drawn(&inputs((4, 3), state, &vertices[..5])),
        ["#...", "....", "...."]
    );
}

/// 上下に折り返す 6 個の頂点。4 つの三角形が、横に並んだ 2 つの長方形になる。
const ZIGZAG: [[f32; 2]; 6] = [
    [0.0, 0.0],
    [0.0, 2.0],
    [4.0, 0.0],
    [4.0, 2.0],
    [8.0, 0.0],
    [8.0, 2.0],
];

// REND-121, REND-124
#[test]
fn every_triangle_of_a_strip_faces_the_same_way() {
    let mut state = state(PrimitiveTopology::TriangleStrip);
    let all = ["########", "########"];
    assert_eq!(drawn(&inputs((8, 2), state, &ZIGZAG)), all);
    state.cull_mode = Some(Face::Back);
    assert_eq!(drawn(&inputs((8, 2), state, &ZIGZAG)), all);
    state.cull_mode = Some(Face::Front);
    assert_eq!(drawn(&inputs((8, 2), state, &ZIGZAG)), ["........"; 2]);
}

// REND-121
#[test]
fn the_order_of_a_strip_is_the_order_of_the_list() {
    let mut strip = state(PrimitiveTopology::TriangleStrip);
    let mut list = state(PrimitiveTopology::TriangleList);
    let order = [0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5];
    for cull in [None, Some(Face::Front), Some(Face::Back)] {
        (strip.cull_mode, list.cull_mode) = (cull, cull);
        let mut listed = inputs((8, 2), list, &ZIGZAG);
        listed.indices = Some(RasterIndices::Uint32(&order));
        assert_eq!(drawn(&listed), drawn(&inputs((8, 2), strip, &ZIGZAG)));
    }
    // 頂点を 4 つまでにすると、始めの 2 つの三角形だけになる。
    strip.cull_mode = None;
    assert_eq!(
        drawn(&inputs((8, 2), strip, &ZIGZAG[..4])),
        ["####....", "####...."]
    );
    // 3 つまでなら、始めの三角形だけになる。
    assert_eq!(
        drawn(&inputs((8, 2), strip, &ZIGZAG[..3])),
        ["###.....", "#......."]
    );
}

// REND-121, REND-122
#[test]
fn the_largest_index_restarts_a_strip() {
    let row = [[0.25, 0.5], [2.25, 0.5], [4.25, 0.5], [7.25, 0.5]];
    let mut lines = state(PrimitiveTopology::LineStrip);
    lines.strip_index_format = Some(IndexFormat::Uint16);
    let mut target = inputs((8, 1), lines, &row);
    target.indices = Some(RasterIndices::Uint16(&[0, 1, 0xFFFF, 2, 3]));
    assert_eq!(drawn(&target), ["##..###."]);
    target.indices = Some(RasterIndices::Uint16(&[0, 1, 2, 3]));
    assert_eq!(drawn(&target), ["#######."]);
    target.state.strip_index_format = Some(IndexFormat::Uint32);
    target.indices = Some(RasterIndices::Uint32(&[0, 1, 0xFFFF_FFFF, 2, 3]));
    assert_eq!(drawn(&target), ["##..###."]);
    // 区切った後の始めの三角形は、また 0 番目の向きになる。
    let mut triangles = state(PrimitiveTopology::TriangleStrip);
    triangles.strip_index_format = Some(IndexFormat::Uint16);
    triangles.cull_mode = Some(Face::Back);
    let mut target = inputs((8, 2), triangles, &ZIGZAG);
    target.indices = Some(RasterIndices::Uint16(&[0, 1, 2, 3, 0xFFFF, 2, 3, 4]));
    assert_eq!(drawn(&target), ["#######.", "#####..."]);
}

// REND-121, REND-122
#[test]
fn the_largest_32_bit_index_restarts_a_triangle_strip() {
    let mut triangles = state(PrimitiveTopology::TriangleStrip);
    triangles.strip_index_format = Some(IndexFormat::Uint32);
    triangles.cull_mode = Some(Face::Back);
    let mut target = inputs((8, 2), triangles, &ZIGZAG);
    target.indices = Some(RasterIndices::Uint32(&[0, 1, 2, 3, 0xFFFF_FFFF, 2, 3, 4]));
    assert_eq!(drawn(&target), ["#######.", "#####..."]);
    // 32 bit の 0xFFFF は区切りではなく、0xFFFF 番の頂点を指す。
    let mut vertices = vec![[0.0, 0.0]; 0x1_0000];
    vertices[..ZIGZAG.len()].copy_from_slice(&ZIGZAG);
    vertices[0xFFFF] = ZIGZAG[2];
    let mut target = inputs((8, 2), triangles, &vertices);
    target.indices = Some(RasterIndices::Uint32(&[0, 1, 0xFFFF, 3]));
    assert_eq!(drawn(&target), ["####....", "####...."]);
}

// REND-123, REND-124
#[test]
fn the_winding_and_the_cull_mode_choose_the_triangles() {
    // 左は反時計回り、右は時計回り。
    let mut right = small(2.0, 0.0);
    right.swap(1, 2);
    let vertices = [small(0.0, 0.0), right].concat();
    for (front_face, cull_mode, expected) in [
        (FrontFace::Ccw, None, "#.#."),
        (FrontFace::Ccw, Some(Face::Back), "#..."),
        (FrontFace::Ccw, Some(Face::Front), "..#."),
        (FrontFace::Cw, None, "#.#."),
        (FrontFace::Cw, Some(Face::Back), "..#."),
        (FrontFace::Cw, Some(Face::Front), "#..."),
    ] {
        let mut state = state(PrimitiveTopology::TriangleList);
        (state.front_face, state.cull_mode) = (front_face, cull_mode);
        let rows = drawn(&inputs((4, 2), state, &vertices));
        assert_eq!(rows, [expected, "...."], "{front_face:?} {cull_mode:?}");
    }
    // 点と線は捨てない。
    for cull_mode in [Some(Face::Front), Some(Face::Back)] {
        let mut points = state(PrimitiveTopology::PointList);
        points.cull_mode = cull_mode;
        assert_eq!(drawn(&inputs((2, 1), points, &[[1.5, 0.5]])), [".#"]);
        let mut lines = state(PrimitiveTopology::LineList);
        lines.cull_mode = cull_mode;
        let vertices = [[0.25, 0.5], [1.25, 0.5]];
        assert_eq!(drawn(&inputs((2, 1), lines, &vertices)), ["#."]);
    }
}

// REND-125
#[test]
fn the_inside_of_a_triangle_is_filled() {
    // 1/8 画素の整数の座標で、3 本の辺の同じ側にあるかを数えた値と比べる。
    let state = state(PrimitiveTopology::TriangleList);
    let (mut decided, mut refused) = (0, 0);
    let corners: Vec<[i64; 2]> = (0..=6)
        .flat_map(|x| (0..=6).map(move |y| [x * 8 + 1, y * 8 + 3]))
        .filter(|[x, y]| *x <= 48 && *y <= 48)
        .collect();
    for (i, &a) in corners.iter().enumerate() {
        for &b in &corners[i + 1..] {
            let c = [25, 43];
            let side = |p: [i64; 2], q: [i64; 2], r: [i64; 2]| {
                (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
            };
            let vertices = [a, b, c].map(|[x, y]| [x as f32 / 8.0, y as f32 / 8.0]);
            match reference_raster(&inputs((6, 6), state, &vertices)) {
                Ok(image) => {
                    decided += 1;
                    for (n, pixel) in image.chunks(4).enumerate() {
                        let center = [n as i64 % 6 * 8 + 4, n as i64 / 6 * 8 + 4];
                        let sides = [side(a, b, center), side(b, c, center), side(c, a, center)];
                        let inside = sides.iter().all(|s| *s > 0) || sides.iter().all(|s| *s < 0);
                        assert_eq!(pixel == COLOR, inside, "{a:?} {b:?} {center:?}");
                    }
                }
                Err(error) => {
                    refused += 1;
                    assert_eq!(
                        error,
                        RasterReferenceError::UndecidedTriangle { primitive: 0 }
                    );
                }
            }
        }
    }
    assert!(decided > 100 && refused > 100, "{decided} {refused}");
}

#[test]
fn a_triangle_with_an_undecided_pixel_is_refused() {
    let list = state(PrimitiveTopology::TriangleList);
    let refuse = |vertices: &[[f32; 2]], primitive| {
        assert_eq!(
            reference_raster(&inputs((4, 4), list, vertices)),
            Err(RasterReferenceError::UndecidedTriangle { primitive }),
            "{vertices:?}"
        );
    };
    // 左の辺から画素の中心までが、ちょうど 1/16 なら通り、少しでも近ければ断る。
    let left = |x: f32| [[x, 0.0], [x, 2.0], [3.75, 0.0]];
    let kept = drawn(&inputs((4, 2), list, &left(0.4375)));
    assert_eq!(kept, ["###.", "#..."]);
    refuse(&left(0.4376), 0);
    refuse(&left(0.5), 0);
    let outside = drawn(&inputs((4, 2), list, &left(0.5625)));
    assert_eq!(outside, [".##.", "...."]);
    refuse(&left(0.5624), 0);
    // 頂点の近くも、辺の近くとして断る。
    refuse(&[[1.5, 1.45], [1.25, 1.0], [1.75, 1.0]], 0);
    // 面積が 0。
    refuse(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]], 0);
    refuse(&[[1.0, 1.0]; 3], 0);
    // 番号は、断った図形を指す。
    refuse(&[small(0.0, 0.0), [[1.0, 1.0]; 3]].concat(), 1);
    // 捨てる三角形も断る。
    let mut culled = list;
    culled.cull_mode = Some(Face::Front);
    assert!(reference_raster(&inputs((4, 4), culled, &left(0.5))).is_err());
}

#[test]
fn a_line_or_a_point_with_an_undecided_pixel_is_refused() {
    let lines = state(PrimitiveTopology::LineList);
    for vertices in [
        [[2.25, 0.5], [0.25, 0.5]],
        [[1.5, 2.25], [1.5, 0.25]],
        [[0.25, 0.5], [0.25, 0.5]],
        [[0.25, 0.5], [2.25, 1.5]],
        [[0.25, 0.75], [2.25, 0.75]],
        [[0.5, 0.5], [2.25, 0.5]],
        [[0.25, 0.5], [2.75, 0.5]],
    ] {
        assert_eq!(
            reference_raster(&inputs((4, 4), lines, &vertices)),
            Err(RasterReferenceError::UndecidedLine { primitive: 0 }),
            "{vertices:?}"
        );
    }
    let points = state(PrimitiveTopology::PointList);
    for vertices in [[[0.5, 0.5], [1.0, 0.5]], [[0.5, 0.5], [0.5, 1.25]]] {
        assert_eq!(
            reference_raster(&inputs((4, 4), points, &vertices)),
            Err(RasterReferenceError::UndecidedPoint { primitive: 1 }),
            "{vertices:?}"
        );
    }
}

#[test]
fn vertices_outside_the_target_are_refused() {
    let list = state(PrimitiveTopology::TriangleList);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.25, 4.25] {
        for vertex in [[bad, 0.0], [0.0, bad]] {
            // 図形に使わない頂点も断る。
            let vertices = [small(0.0, 0.0).as_slice(), &[vertex]].concat();
            assert_eq!(
                reference_raster(&inputs((4, 4), list, &vertices)),
                Err(RasterReferenceError::VertexOutOfRange { vertex: 3 }),
                "{vertex:?}"
            );
        }
    }
    // x は幅、y は高さと比べる。
    for (vertex, inside) in [([3.5, 0.0], true), ([0.0, 3.5], false)] {
        let vertices = [small(0.0, 0.0).as_slice(), &[vertex]].concat();
        let image = reference_raster(&inputs((4, 3), list, &vertices));
        assert_eq!(image.is_ok(), inside, "{vertex:?}");
    }
    // 縁の上は通す。
    let edge = [[0.0, 0.0], [0.0, 3.0], [4.0, 0.0]];
    assert_eq!(
        drawn(&inputs((4, 3), list, &edge)),
        ["###.", "##..", "#..."]
    );
}

// REND-121, REND-122
#[test]
fn indices_that_do_not_fit_are_refused() {
    let vertices = small(0.0, 0.0);
    let list = state(PrimitiveTopology::TriangleList);
    let draw = |state, indices| {
        let mut inputs = inputs((2, 2), state, &vertices);
        inputs.indices = Some(indices);
        reference_raster(&inputs)
    };
    assert!(draw(list, RasterIndices::Uint16(&[0, 1, 2])).is_ok());
    for (indices, position) in [
        (RasterIndices::Uint16(&[0, 1, 3]), 2),
        (RasterIndices::Uint32(&[3, 1, 2]), 0),
        // list では、最大の値も区切りにならない。
        (RasterIndices::Uint16(&[0, 0xFFFF, 1, 2]), 1),
        (RasterIndices::Uint32(&[0xFFFF_FFFF]), 0),
    ] {
        assert_eq!(
            draw(list, indices),
            Err(RasterReferenceError::IndexOutOfRange { position })
        );
    }
    // 32 bit では、0xFFFF は区切りではなく、ただの番号。
    let mut strip = state(PrimitiveTopology::TriangleStrip);
    strip.strip_index_format = Some(IndexFormat::Uint32);
    assert_eq!(
        draw(strip, RasterIndices::Uint32(&[0, 0xFFFF])),
        Err(RasterReferenceError::IndexOutOfRange { position: 1 })
    );
    for format in [None, Some(IndexFormat::Uint16)] {
        strip.strip_index_format = format;
        assert_eq!(
            draw(strip, RasterIndices::Uint32(&[0, 1, 2])),
            Err(RasterReferenceError::IndexFormatMismatch)
        );
    }
}

#[test]
fn sizes_and_states_out_of_the_scope_are_refused() {
    let list = state(PrimitiveTopology::TriangleList);
    for size in [
        (0, 1),
        (1, 0),
        (MAX_RASTER_REFERENCE_SIZE + 1, 1),
        (1, MAX_RASTER_REFERENCE_SIZE + 1),
        (usize::MAX, usize::MAX),
    ] {
        assert_eq!(
            reference_raster(&inputs(size, list, &[])),
            Err(RasterReferenceError::SizeOutOfRange),
            "{size:?}"
        );
    }
    assert!(reference_raster(&inputs((MAX_RASTER_REFERENCE_SIZE, 1), list, &[])).is_ok());
    let change: [fn(&mut PrimitiveState); 5] = [
        |s| s.polygon_mode = PolygonMode::Line,
        |s| s.polygon_mode = PolygonMode::Point,
        |s| s.unclipped_depth = true,
        |s| s.conservative = true,
        |s| s.strip_index_format = Some(IndexFormat::Uint16),
    ];
    for (n, change) in change.iter().enumerate() {
        let mut state = list;
        change(&mut state);
        assert_eq!(
            reference_raster(&inputs((1, 1), state, &[])),
            Err(RasterReferenceError::UnsupportedState),
            "{n}"
        );
    }
}

#[test]
fn the_image_can_be_compared_with_the_pixel_tool() {
    let state = state(PrimitiveTopology::PointList);
    let image = reference_raster(&inputs((2, 2), state, &[[0.5, 0.5]])).unwrap();
    let other = reference_raster(&inputs((2, 2), state, &[[1.5, 0.5]])).unwrap();
    let same = |a: &[u8], b: &[u8]| {
        let view = |image| PixelView::new(image, 2, 2).unwrap();
        compare_pixels_exact(view(a), view(b)).unwrap().is_match()
    };
    assert!(same(&image, &image));
    assert!(!same(&image, &other));
}
