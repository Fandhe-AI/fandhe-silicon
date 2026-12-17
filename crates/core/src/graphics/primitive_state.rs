//! ラスタライズの状態の値の型と、状態の組の検査・能力の要求を作る純粋関数の置き場（TASK-2221）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use super::IndexFormat;
use crate::capability::{CapabilityLevel, FeatureId};
use crate::capability_requirement::Requirement;
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_CONSERVATIVE_RASTERIZATION, FEATURE_DEPTH_CLIP_CONTROL, FEATURE_POLYGON_MODE_LINE,
    FEATURE_POLYGON_MODE_POINT,
};

/// 頂点の並びを図形に組む方法。既定は `TriangleList`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```
/// use fandhe_silicon_core::graphics::PrimitiveTopology;
/// assert_eq!(PrimitiveTopology::default(), PrimitiveTopology::TriangleList);
/// ```
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::PrimitiveTopology;
/// fn f(t: PrimitiveTopology) -> u8 {
///     match t {
///         PrimitiveTopology::PointList => 0,
///         PrimitiveTopology::LineList => 1,
///         PrimitiveTopology::LineStrip => 2,
///         PrimitiveTopology::TriangleList => 3,
///         PrimitiveTopology::TriangleStrip => 4,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PrimitiveTopology {
    /// 頂点 1 個ごとに点 1 個。
    PointList,
    /// 頂点 2 個ごとに線 1 本。
    LineList,
    /// 隣り合う頂点をつないだ線の列。
    LineStrip,
    /// 頂点 3 個ごとに三角形 1 個。
    #[default]
    TriangleList,
    /// 隣り合う頂点をつないだ三角形の列。
    TriangleStrip,
}

impl PrimitiveTopology {
    /// `LineStrip`・`TriangleStrip` のときだけ `true`。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::PrimitiveTopology as T;
    /// assert!(!T::PointList.is_strip());
    /// assert!(!T::LineList.is_strip());
    /// assert!(T::LineStrip.is_strip());
    /// assert!(!T::TriangleList.is_strip());
    /// assert!(T::TriangleStrip.is_strip());
    /// ```
    #[must_use]
    pub const fn is_strip(self) -> bool {
        match self {
            Self::LineStrip | Self::TriangleStrip => true,
            Self::PointList | Self::LineList | Self::TriangleList => false,
        }
    }
}

/// 表向きとみなす頂点の巻き方向。既定は `Ccw`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```
/// use fandhe_silicon_core::graphics::FrontFace;
/// assert_eq!(FrontFace::default(), FrontFace::Ccw);
/// ```
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::FrontFace;
/// fn f(x: FrontFace) -> u8 {
///     match x {
///         FrontFace::Ccw => 0,
///         FrontFace::Cw => 1,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum FrontFace {
    /// 反時計回り。
    #[default]
    Ccw,
    /// 時計回り。
    Cw,
}

/// 面の表裏。`Default` は実装されていない。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::Face;
/// fn f(x: Face) -> u8 {
///     match x {
///         Face::Front => 0,
///         Face::Back => 1,
///     }
/// }
/// ```
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::graphics::Face;
/// fn needs_default<T: Default>() {}
/// needs_default::<Face>();
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Face {
    /// 表。
    Front,
    /// 裏。
    Back,
}

/// 図形の塗り方。既定は `Fill`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```
/// use fandhe_silicon_core::graphics::PolygonMode;
/// assert_eq!(PolygonMode::default(), PolygonMode::Fill);
/// ```
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::PolygonMode;
/// fn f(x: PolygonMode) -> u8 {
///     match x {
///         PolygonMode::Fill => 0,
///         PolygonMode::Line => 1,
///         PolygonMode::Point => 2,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PolygonMode {
    /// 内側を塗る。
    #[default]
    Fill,
    /// 辺を線にする。
    Line,
    /// 頂点を点にする。
    Point,
}

/// ラスタライズの状態の値。欄は公開で、`Default` から書き換えて作る。
/// `#[non_exhaustive]` なので、外の crate から構造体式では作れない。
///
/// ```
/// use fandhe_silicon_core::graphics::{FrontFace, PolygonMode, PrimitiveState, PrimitiveTopology};
/// let mut s = PrimitiveState::default();
/// assert_eq!(s.topology, PrimitiveTopology::TriangleList);
/// assert_eq!(s.front_face, FrontFace::Ccw);
/// assert_eq!(s.polygon_mode, PolygonMode::Fill);
/// assert!(s.strip_index_format.is_none() && s.cull_mode.is_none());
/// assert!(!s.unclipped_depth && !s.conservative);
/// s.topology = PrimitiveTopology::LineStrip;
/// s.unclipped_depth = true;
/// assert_eq!(s.topology, PrimitiveTopology::LineStrip);
/// assert!(s.unclipped_depth);
/// ```
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::{PrimitiveState, PrimitiveTopology};
/// let _ = PrimitiveState { topology: PrimitiveTopology::PointList, ..PrimitiveState::default() };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct PrimitiveState {
    /// 頂点の並びを図形に組む方法。
    pub topology: PrimitiveTopology,
    /// strip のトポロジーで使うインデックスの形式。
    pub strip_index_format: Option<IndexFormat>,
    /// 表向きとみなす巻き方向。
    pub front_face: FrontFace,
    /// 捨てる面。`None` は捨てない。
    pub cull_mode: Option<Face>,
    /// 深度のクリップをしないか。
    pub unclipped_depth: bool,
    /// 図形の塗り方。
    pub polygon_mode: PolygonMode,
    /// 保守的なラスタライズを使うか。
    pub conservative: bool,
}

/// 状態の組の誤りを、上から照らして最初の 1 件だけ返す。
///
/// 1. `strip_index_format` が `Some` で、トポロジーが strip でない。
/// 2. `conservative` で、`polygon_mode` が `Fill` でない。
/// 3. `conservative` で、トポロジーが三角形でない。
///
/// strip のトポロジーで `strip_index_format` が `None` のときは通す。
///
/// ```
/// use fandhe_silicon_core::graphics::{PrimitiveState, check_primitive_state};
/// assert!(check_primitive_state(&PrimitiveState::default()).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{
///     IndexFormat, PolygonMode, PrimitiveState, PrimitiveTopology, check_primitive_state,
/// };
/// let mut s = PrimitiveState::default();
/// s.strip_index_format = Some(IndexFormat::Uint16);
/// s.polygon_mode = PolygonMode::Line;
/// s.conservative = true;
/// let Err(ContractError::InvalidArgument(m)) = check_primitive_state(&s) else { panic!() };
/// assert!(m.starts_with("primitive strip_index_format requires a strip topology"));
/// s.strip_index_format = None;
/// let Err(ContractError::InvalidArgument(m)) = check_primitive_state(&s) else { panic!() };
/// assert!(m.starts_with("primitive conservative requires polygon_mode Fill"));
/// s.polygon_mode = PolygonMode::Fill;
/// s.topology = PrimitiveTopology::LineList;
/// let Err(ContractError::InvalidArgument(m)) = check_primitive_state(&s) else { panic!() };
/// assert!(m.starts_with("primitive conservative requires a triangle topology"));
/// s.topology = PrimitiveTopology::TriangleStrip;
/// assert!(check_primitive_state(&s).is_ok());
/// ```
///
/// # Errors
///
/// 上の規則のどれかに当たると `ContractError::InvalidArgument`。
pub fn check_primitive_state(state: &PrimitiveState) -> Result<(), ContractError> {
    if state.strip_index_format.is_some() && !state.topology.is_strip() {
        return Err(ContractError::InvalidArgument(format!(
            "primitive strip_index_format requires a strip topology: {:?}",
            state.topology
        )));
    }
    if state.conservative {
        if state.polygon_mode != PolygonMode::Fill {
            return Err(ContractError::InvalidArgument(format!(
                "primitive conservative requires polygon_mode Fill: {:?}",
                state.polygon_mode
            )));
        }
        let triangle = match state.topology {
            PrimitiveTopology::TriangleList | PrimitiveTopology::TriangleStrip => true,
            PrimitiveTopology::PointList
            | PrimitiveTopology::LineList
            | PrimitiveTopology::LineStrip => false,
        };
        if !triangle {
            return Err(ContractError::InvalidArgument(format!(
                "primitive conservative requires a triangle topology: {:?}",
                state.topology
            )));
        }
    }
    Ok(())
}

/// 状態が要る機能を、深度のクリップ・塗り方（`Line`／`Point`）・保守的なラスタライズの順に並べる。
/// 1 つも要らなければ空。`required` は `required_level(feature)` の値。
/// 状態の組の誤りは照らさないので、先に [`check_primitive_state`] を呼ぶ。
/// 返した列は `check_requirements` に渡せる。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::graphics::{PrimitiveState, primitive_requirements};
/// let r = primitive_requirements(&PrimitiveState::default(), |_| CapabilityLevel::S1);
/// assert!(r.is_empty());
/// ```
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::feature_key::{
///     FEATURE_CONSERVATIVE_RASTERIZATION, FEATURE_DEPTH_CLIP_CONTROL, FEATURE_POLYGON_MODE_LINE,
/// };
/// use fandhe_silicon_core::graphics::{PolygonMode, PrimitiveState, primitive_requirements};
/// let mut s = PrimitiveState::default();
/// s.unclipped_depth = true;
/// s.polygon_mode = PolygonMode::Line;
/// s.conservative = true;
/// let r = primitive_requirements(&s, |_| CapabilityLevel::S2);
/// let keys: Vec<_> = r.iter().map(|x| x.feature).collect();
/// assert_eq!(
///     keys,
///     [FEATURE_DEPTH_CLIP_CONTROL, FEATURE_POLYGON_MODE_LINE, FEATURE_CONSERVATIVE_RASTERIZATION]
/// );
/// assert!(r.iter().all(|x| x.required == CapabilityLevel::S2));
/// ```
#[must_use]
pub fn primitive_requirements(
    state: &PrimitiveState,
    required_level: fn(FeatureId) -> CapabilityLevel,
) -> Vec<Requirement> {
    let mut out = Vec::new();
    let mut push = |feature: FeatureId| {
        out.push(Requirement {
            feature,
            required: required_level(feature),
        });
    };
    if state.unclipped_depth {
        push(FEATURE_DEPTH_CLIP_CONTROL);
    }
    match state.polygon_mode {
        PolygonMode::Fill => {}
        PolygonMode::Line => push(FEATURE_POLYGON_MODE_LINE),
        PolygonMode::Point => push(FEATURE_POLYGON_MODE_POINT),
    }
    if state.conservative {
        push(FEATURE_CONSERVATIVE_RASTERIZATION);
    }
    out
}

/// strip のトポロジーで、`strip_index_format` がバッファのインデックスの形式と一致するかを照らす。
/// `None` は不一致として拒む。strip でないトポロジーは照らさず `Ok(())`。
///
/// ```
/// use fandhe_silicon_core::graphics::{IndexFormat, PrimitiveTopology, check_strip_index_format};
/// let t = PrimitiveTopology::TriangleStrip;
/// let u16s = Some(IndexFormat::Uint16);
/// assert!(check_strip_index_format(t, u16s, IndexFormat::Uint16).is_ok());
/// assert!(check_strip_index_format(PrimitiveTopology::TriangleList, None, IndexFormat::Uint32).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{IndexFormat, PrimitiveTopology, check_strip_index_format};
/// let t = PrimitiveTopology::LineStrip;
/// for given in [None, Some(IndexFormat::Uint16)] {
///     let Err(ContractError::InvalidArgument(m)) =
///         check_strip_index_format(t, given, IndexFormat::Uint32)
///     else {
///         panic!()
///     };
///     assert!(m.starts_with("primitive strip_index_format does not match the index buffer format"));
/// }
/// ```
///
/// # Errors
///
/// strip のトポロジーで一致しないとき `ContractError::InvalidArgument`。
pub fn check_strip_index_format(
    topology: PrimitiveTopology,
    strip_index_format: Option<IndexFormat>,
    index_buffer_format: IndexFormat,
) -> Result<(), ContractError> {
    if topology.is_strip() && strip_index_format != Some(index_buffer_format) {
        return Err(ContractError::InvalidArgument(format!(
            "primitive strip_index_format does not match the index buffer format: {strip_index_format:?} vs {index_buffer_format:?}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn topology_ordinal(t: PrimitiveTopology) -> usize {
        match t {
            PrimitiveTopology::PointList => 0,
            PrimitiveTopology::LineList => 1,
            PrimitiveTopology::LineStrip => 2,
            PrimitiveTopology::TriangleList => 3,
            PrimitiveTopology::TriangleStrip => 4,
        }
    }

    const fn front_face_ordinal(f: FrontFace) -> usize {
        match f {
            FrontFace::Ccw => 0,
            FrontFace::Cw => 1,
        }
    }

    const fn face_ordinal(f: Face) -> usize {
        match f {
            Face::Front => 0,
            Face::Back => 1,
        }
    }

    const fn polygon_mode_ordinal(p: PolygonMode) -> usize {
        match p {
            PolygonMode::Fill => 0,
            PolygonMode::Line => 1,
            PolygonMode::Point => 2,
        }
    }

    #[test]
    fn topology_has_five_values() {
        let all = [
            PrimitiveTopology::PointList,
            PrimitiveTopology::LineList,
            PrimitiveTopology::LineStrip,
            PrimitiveTopology::TriangleList,
            PrimitiveTopology::TriangleStrip,
        ];
        let mut seen = [0usize; 5];
        for v in all {
            seen[topology_ordinal(v)] += 1;
        }
        assert_eq!(seen, [1; 5]);
    }

    #[test]
    fn front_face_has_two_values() {
        let mut seen = [0usize; 2];
        for v in [FrontFace::Ccw, FrontFace::Cw] {
            seen[front_face_ordinal(v)] += 1;
        }
        assert_eq!(seen, [1; 2]);
    }

    #[test]
    fn face_has_two_values() {
        let mut seen = [0usize; 2];
        for v in [Face::Front, Face::Back] {
            seen[face_ordinal(v)] += 1;
        }
        assert_eq!(seen, [1; 2]);
    }

    #[test]
    fn polygon_mode_has_three_values() {
        let mut seen = [0usize; 3];
        for v in [PolygonMode::Fill, PolygonMode::Line, PolygonMode::Point] {
            seen[polygon_mode_ordinal(v)] += 1;
        }
        assert_eq!(seen, [1; 3]);
    }

    #[test]
    fn default_state_values() {
        let PrimitiveState {
            topology,
            strip_index_format,
            front_face,
            cull_mode,
            unclipped_depth,
            polygon_mode,
            conservative,
        } = PrimitiveState::default();
        assert_eq!(topology, PrimitiveTopology::TriangleList);
        assert_eq!(strip_index_format, None);
        assert_eq!(front_face, FrontFace::Ccw);
        assert_eq!(cull_mode, None);
        assert!(!unclipped_depth);
        assert_eq!(polygon_mode, PolygonMode::Fill);
        assert!(!conservative);
        assert_eq!(
            PrimitiveTopology::default(),
            PrimitiveTopology::TriangleList
        );
        assert_eq!(FrontFace::default(), FrontFace::Ccw);
        assert_eq!(PolygonMode::default(), PolygonMode::Fill);
    }

    const ALL_TOPOLOGIES: [PrimitiveTopology; 5] = [
        PrimitiveTopology::PointList,
        PrimitiveTopology::LineList,
        PrimitiveTopology::LineStrip,
        PrimitiveTopology::TriangleList,
        PrimitiveTopology::TriangleStrip,
    ];

    fn msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument: {other:?}"),
        }
    }

    #[test]
    fn check_state_strip_format_on_every_topology() {
        for t in ALL_TOPOLOGIES {
            let s = PrimitiveState {
                topology: t,
                strip_index_format: Some(IndexFormat::Uint32),
                ..PrimitiveState::default()
            };
            let r = check_primitive_state(&s);
            if t.is_strip() {
                assert!(r.is_ok());
            } else {
                assert!(
                    msg(r).starts_with("primitive strip_index_format requires a strip topology")
                );
            }
        }
    }

    #[test]
    fn check_state_conservative_boundaries() {
        for t in ALL_TOPOLOGIES {
            for mode in [PolygonMode::Fill, PolygonMode::Line, PolygonMode::Point] {
                let s = PrimitiveState {
                    topology: t,
                    polygon_mode: mode,
                    conservative: true,
                    ..PrimitiveState::default()
                };
                let r = check_primitive_state(&s);
                let triangle = matches!(
                    t,
                    PrimitiveTopology::TriangleList | PrimitiveTopology::TriangleStrip
                );
                if mode != PolygonMode::Fill {
                    assert!(
                        msg(r).starts_with("primitive conservative requires polygon_mode Fill")
                    );
                } else if !triangle {
                    assert!(
                        msg(r).starts_with("primitive conservative requires a triangle topology")
                    );
                } else {
                    assert!(r.is_ok());
                }
                let off = PrimitiveState {
                    conservative: false,
                    ..s
                };
                assert!(check_primitive_state(&off).is_ok());
            }
        }
    }

    #[test]
    fn check_state_reports_first_error_only() {
        let s = PrimitiveState {
            topology: PrimitiveTopology::PointList,
            strip_index_format: Some(IndexFormat::Uint16),
            polygon_mode: PolygonMode::Point,
            conservative: true,
            ..PrimitiveState::default()
        };
        assert!(msg(check_primitive_state(&s)).starts_with("primitive strip_index_format"));
    }

    #[test]
    fn requirements_each_feature_alone() {
        let level = |_: FeatureId| CapabilityLevel::S1;
        let keys = |s: &PrimitiveState| -> Vec<FeatureId> {
            primitive_requirements(s, level)
                .iter()
                .map(|r| r.feature)
                .collect()
        };
        let mut s = PrimitiveState::default();
        assert!(keys(&s).is_empty());
        s.unclipped_depth = true;
        assert_eq!(keys(&s), [FEATURE_DEPTH_CLIP_CONTROL]);
        s.unclipped_depth = false;
        s.polygon_mode = PolygonMode::Line;
        assert_eq!(keys(&s), [FEATURE_POLYGON_MODE_LINE]);
        s.polygon_mode = PolygonMode::Point;
        assert_eq!(keys(&s), [FEATURE_POLYGON_MODE_POINT]);
        s.polygon_mode = PolygonMode::Fill;
        s.conservative = true;
        assert_eq!(keys(&s), [FEATURE_CONSERVATIVE_RASTERIZATION]);
    }

    #[test]
    fn requirements_point_mode_order_and_level() {
        let s = PrimitiveState {
            unclipped_depth: true,
            polygon_mode: PolygonMode::Point,
            conservative: true,
            ..PrimitiveState::default()
        };
        let r = primitive_requirements(&s, |_| CapabilityLevel::S2);
        let keys: Vec<_> = r.iter().map(|x| x.feature).collect();
        assert_eq!(
            keys,
            [
                FEATURE_DEPTH_CLIP_CONTROL,
                FEATURE_POLYGON_MODE_POINT,
                FEATURE_CONSERVATIVE_RASTERIZATION
            ]
        );
        assert!(r.iter().all(|x| x.required == CapabilityLevel::S2));
    }

    #[test]
    fn strip_index_format_all_branches() {
        for t in ALL_TOPOLOGIES {
            for given in [None, Some(IndexFormat::Uint16), Some(IndexFormat::Uint32)] {
                for buf in [IndexFormat::Uint16, IndexFormat::Uint32] {
                    let r = check_strip_index_format(t, given, buf);
                    if !t.is_strip() || given == Some(buf) {
                        assert!(r.is_ok());
                    } else {
                        assert!(msg(r).starts_with(
                            "primitive strip_index_format does not match the index buffer format"
                        ));
                    }
                }
            }
        }
    }
}
