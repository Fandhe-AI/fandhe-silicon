//! 点・線・三角形の塗る画素を計算する CPU の参照の描画（TASK-2222）。試験から呼ばれる。
//!
//! feature `test-support` と `graphics` の両方があるときだけ公開される。
//! 頂点は描画先の画素の座標（左上が原点、y は下向き、画素の中心は 0.5 の所）で受ける。
//! 塗った画素は渡した 1 色、ほかは消去の色になる。深度・切り取り・ブレンドは持たない。
//! 塗る画素が 1 つに決まらない入力は、計算せず `Err` を返す。

use std::fmt;

use crate::graphics::{
    Face, FrontFace, IndexFormat, PolygonMode, PrimitiveState, PrimitiveTopology,
    check_primitive_state, check_strip_index_format,
};
use crate::parity::pixel::CHANNELS_PER_PIXEL;

/// [`reference_raster`] が受ける幅と高さの上限。
pub const MAX_RASTER_REFERENCE_SIZE: usize = 4096;

/// 三角形の辺から画素の中心までの距離の下限（画素）。これより近い中心があれば断る。
const MIN_EDGE_DISTANCE: f64 = 1.0 / 16.0;

/// インデックスの列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterIndices<'a> {
    /// 16 bit のインデックス。
    Uint16(&'a [u16]),
    /// 32 bit のインデックス。
    Uint32(&'a [u32]),
}

/// 参照の描画の入力。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RasterInputs<'a> {
    /// 描画先の幅（画素）。
    pub width: usize,
    /// 描画先の高さ（画素）。
    pub height: usize,
    /// ラスタライズの状態。
    pub state: PrimitiveState,
    /// 頂点の座標（x, y）。
    pub vertices: &'a [[f32; 2]],
    /// インデックスの列。`None` は頂点を並びの順に使う。
    pub indices: Option<RasterIndices<'a>>,
    /// 塗った画素の値（R・G・B・A）。
    pub color: [u8; CHANNELS_PER_PIXEL],
    /// 塗らない画素の値（R・G・B・A）。
    pub clear: [u8; CHANNELS_PER_PIXEL],
}

/// [`reference_raster`] が入力を拒む理由。`primitive` は、組み立てた図形の 0 からの番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterReferenceError {
    /// 幅か高さが 0、または [`MAX_RASTER_REFERENCE_SIZE`] を超える。
    SizeOutOfRange,
    /// 状態の組が誤っている、または `Fill` でない塗り方・深度のクリップなし・保守的なラスタライズを使う。
    UnsupportedState,
    /// strip のトポロジーで、状態のインデックスの形式が列の形式と一致しない。
    IndexFormatMismatch,
    /// 頂点の座標が有限でない、または描画先の外にある。
    VertexOutOfRange {
        /// 頂点の番号。
        vertex: usize,
    },
    /// インデックスが頂点の数以上。strip でないトポロジーでの、形式の最大の値を含む。
    IndexOutOfRange {
        /// インデックスの列の中の位置。
        position: usize,
    },
    /// 点が画素の中心に無い。
    UndecidedPoint {
        /// 図形の番号。
        primitive: usize,
    },
    /// 線が、画素の中心を通る左から右か上から下の向きで、両端が画素の始まりから 0.25 の所にある形でない。
    UndecidedLine {
        /// 図形の番号。
        primitive: usize,
    },
    /// 三角形の面積が 0、または辺から 1/16 画素より近くに画素の中心がある。
    UndecidedTriangle {
        /// 図形の番号。
        primitive: usize,
    },
}

impl fmt::Display for RasterReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SizeOutOfRange => write!(f, "raster reference size is zero or too large"),
            Self::UnsupportedState => write!(f, "raster reference does not take this state"),
            Self::IndexFormatMismatch => {
                write!(f, "strip index format does not match the index list")
            }
            Self::VertexOutOfRange { vertex } => {
                write!(f, "vertex {vertex} is not finite or outside the target")
            }
            Self::IndexOutOfRange { position } => {
                write!(f, "index at {position} is not below the vertex count")
            }
            Self::UndecidedPoint { primitive } => {
                write!(f, "point {primitive} is not at a pixel center")
            }
            Self::UndecidedLine { primitive } => {
                write!(f, "line {primitive} does not decide the pixels it covers")
            }
            Self::UndecidedTriangle { primitive } => write!(
                f,
                "triangle {primitive} does not decide the pixels it covers"
            ),
        }
    }
}

impl std::error::Error for RasterReferenceError {}

type Point = [f64; 2];

/// 図形を描いた画像を、行優先の RGBA の列で返す。長さは `width * height * 4`。
///
/// - 図形に足りない余りの頂点は描かない。strip のトポロジーでは、形式の最大の値のインデックスで列を区切る。
/// - 三角形は、中心が内側にある画素を塗る。カリングは三角形だけに当てる。
/// - 線は、始まりの画素を塗り、終わりの画素を塗らない。点は 1 画素を塗る。
///
/// ```
/// use fandhe_silicon_core::graphics::PrimitiveState;
/// use fandhe_silicon_core::parity::raster_reference::{RasterInputs, reference_raster};
/// let inputs = RasterInputs {
///     width: 2,
///     height: 2,
///     state: PrimitiveState::default(),
///     vertices: &[[0.0, 0.0], [0.0, 1.75], [1.75, 0.0]],
///     indices: None,
///     color: [255; 4],
///     clear: [0; 4],
/// };
/// let image = reference_raster(&inputs).unwrap();
/// let painted: Vec<bool> = image.chunks(4).map(|pixel| pixel == [255; 4]).collect();
/// assert_eq!(painted, [true, false, false, false]);
/// ```
///
/// # Errors
///
/// 入力が [`RasterReferenceError`] のどれかに当たるとき。
pub fn reference_raster(inputs: &RasterInputs<'_>) -> Result<Vec<u8>, RasterReferenceError> {
    let (width, height) = (inputs.width, inputs.height);
    let allowed = 1..=MAX_RASTER_REFERENCE_SIZE;
    if !allowed.contains(&width) || !allowed.contains(&height) {
        return Err(RasterReferenceError::SizeOutOfRange);
    }
    check_state(&inputs.state)?;
    let vertices = check_vertices(inputs)?;
    let mut target = Target {
        width,
        height,
        color: inputs.color,
        pixels: inputs.clear.repeat(width * height),
    };
    let mut primitive = 0;
    for run in vertex_runs(inputs)? {
        for corners in assemble(inputs.state.topology, &run) {
            let points: Vec<Point> = corners.iter().map(|&vertex| vertices[vertex]).collect();
            match points[..] {
                [p] => target.point(p, primitive)?,
                [a, b] => target.line(a, b, primitive)?,
                [a, b, c] => target.triangle([a, b, c], &inputs.state, primitive)?,
                _ => unreachable!("a primitive has one to three corners"),
            }
            primitive += 1;
        }
    }
    Ok(target.pixels)
}

fn check_state(state: &PrimitiveState) -> Result<(), RasterReferenceError> {
    let fill = matches!(state.polygon_mode, PolygonMode::Fill);
    if check_primitive_state(state).is_err() || !fill || state.unclipped_depth || state.conservative
    {
        return Err(RasterReferenceError::UnsupportedState);
    }
    Ok(())
}

fn check_vertices(inputs: &RasterInputs<'_>) -> Result<Vec<Point>, RasterReferenceError> {
    let inside = |value: f32, size: usize| (0.0..=size as f64).contains(&f64::from(value));
    let check = |(vertex, &[x, y]): (usize, &[f32; 2])| {
        // NaN と無限大は範囲に入らない。
        if inside(x, inputs.width) && inside(y, inputs.height) {
            Ok([f64::from(x), f64::from(y)])
        } else {
            Err(RasterReferenceError::VertexOutOfRange { vertex })
        }
    };
    inputs.vertices.iter().enumerate().map(check).collect()
}

/// 図形を組み立てる頂点の番号の並びを返す。strip のトポロジーでは、区切りごとに 1 つの並びになる。
fn vertex_runs(inputs: &RasterInputs<'_>) -> Result<Vec<Vec<usize>>, RasterReferenceError> {
    let count = inputs.vertices.len();
    let (format, restart, indices): (_, _, Vec<u32>) = match inputs.indices {
        None => return Ok(vec![(0..count).collect()]),
        Some(RasterIndices::Uint16(list)) => (
            IndexFormat::Uint16,
            u32::from(u16::MAX),
            list.iter().copied().map(u32::from).collect(),
        ),
        Some(RasterIndices::Uint32(list)) => (IndexFormat::Uint32, u32::MAX, list.to_vec()),
    };
    let state = &inputs.state;
    check_strip_index_format(state.topology, state.strip_index_format, format)
        .map_err(|_| RasterReferenceError::IndexFormatMismatch)?;
    let mut runs = vec![Vec::new()];
    for (position, index) in indices.into_iter().enumerate() {
        if index == restart {
            if !state.topology.is_strip() {
                return Err(RasterReferenceError::IndexOutOfRange { position });
            }
            runs.push(Vec::new());
            continue;
        }
        let vertex = usize::try_from(index).ok().filter(|vertex| *vertex < count);
        let vertex = vertex.ok_or(RasterReferenceError::IndexOutOfRange { position })?;
        if let Some(run) = runs.last_mut() {
            run.push(vertex);
        }
    }
    Ok(runs)
}

/// 1 つの並びを図形に組む。strip の奇数番目の三角形は、向きをそろえるために始めの 2 つを入れ替える。
fn assemble(topology: PrimitiveTopology, run: &[usize]) -> Vec<Vec<usize>> {
    let list = |size: usize| run.chunks_exact(size).map(<[usize]>::to_vec).collect();
    match topology {
        PrimitiveTopology::PointList => list(1),
        PrimitiveTopology::LineList => list(2),
        PrimitiveTopology::TriangleList => list(3),
        PrimitiveTopology::LineStrip => run.windows(2).map(<[usize]>::to_vec).collect(),
        PrimitiveTopology::TriangleStrip => run
            .windows(3)
            .enumerate()
            .map(|(k, w)| match k % 2 {
                0 => vec![w[0], w[1], w[2]],
                _ => vec![w[1], w[0], w[2]],
            })
            .collect(),
    }
}

/// 塗っている途中の画像。
struct Target {
    width: usize,
    height: usize,
    color: [u8; CHANNELS_PER_PIXEL],
    pixels: Vec<u8>,
}

impl Target {
    fn paint(&mut self, x: usize, y: usize) {
        let start = (y * self.width + x) * CHANNELS_PER_PIXEL;
        self.pixels[start..start + CHANNELS_PER_PIXEL].copy_from_slice(&self.color);
    }

    fn point(&mut self, p: Point, primitive: usize) -> Result<(), RasterReferenceError> {
        if p[0].fract() != 0.5 || p[1].fract() != 0.5 {
            return Err(RasterReferenceError::UndecidedPoint { primitive });
        }
        self.paint(p[0] as usize, p[1] as usize);
        Ok(())
    }

    fn line(&mut self, a: Point, b: Point, primitive: usize) -> Result<(), RasterReferenceError> {
        let along = |axis: usize| {
            let across = 1 - axis;
            a[across] == b[across]
                && a[across].fract() == 0.5
                && a[axis].fract() == 0.25
                && b[axis].fract() == 0.25
                && a[axis] < b[axis]
        };
        if along(0) {
            for x in a[0] as usize..b[0] as usize {
                self.paint(x, a[1] as usize);
            }
        } else if along(1) {
            for y in a[1] as usize..b[1] as usize {
                self.paint(a[0] as usize, y);
            }
        } else {
            return Err(RasterReferenceError::UndecidedLine { primitive });
        }
        Ok(())
    }

    fn triangle(
        &mut self,
        corners: [Point; 3],
        state: &PrimitiveState,
        primitive: usize,
    ) -> Result<(), RasterReferenceError> {
        let [a, b, c] = corners;
        let undecided = RasterReferenceError::UndecidedTriangle { primitive };
        // y が下向きなので、正は画面で見て時計回り。
        let area = cross(a, b, c);
        if area == 0.0 {
            return Err(undecided);
        }
        let edges = [(a, b), (b, c), (c, a)];
        let mut covered = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                let center = [x as f64 + 0.5, y as f64 + 0.5];
                if edges.iter().any(|&(from, to)| is_near(from, to, center)) {
                    return Err(undecided);
                }
                if edges
                    .iter()
                    .all(|&(from, to)| cross(from, to, center) * area > 0.0)
                {
                    covered.push((x, y));
                }
            }
        }
        let front = match state.front_face {
            FrontFace::Ccw => area < 0.0,
            FrontFace::Cw => area > 0.0,
        };
        let culled = match state.cull_mode {
            None => false,
            Some(Face::Front) => front,
            Some(Face::Back) => !front,
        };
        if !culled {
            for (x, y) in covered {
                self.paint(x, y);
            }
        }
        Ok(())
    }
}

/// `a` から見た `b` と `p` の外積。
fn cross(a: Point, b: Point, p: Point) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// 線分 `a`–`b` から `p` までの距離が [`MIN_EDGE_DISTANCE`] より短いか。
fn is_near(a: Point, b: Point, p: Point) -> bool {
    let dot = |o: Point, u: Point, v: Point| {
        (u[0] - o[0]) * (v[0] - o[0]) + (u[1] - o[1]) * (v[1] - o[1])
    };
    let limit = MIN_EDGE_DISTANCE * MIN_EDGE_DISTANCE;
    let length = dot(a, b, b);
    let position = dot(a, b, p);
    if position <= 0.0 {
        dot(a, p, p) < limit
    } else if position >= length {
        dot(b, p, p) < limit
    } else {
        let area = cross(a, b, p);
        area * area < limit * length
    }
}
