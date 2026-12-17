//! ラスタライズの状態の型と検査の関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2221）。
//!
//! 期待はリテラルか、この試験の中の表で書く。`InvalidArgument` は文言の頭も照らす。

use std::collections::HashSet;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_CONSERVATIVE_RASTERIZATION, FEATURE_DEPTH_CLIP_CONTROL, FEATURE_POLYGON_MODE_LINE,
    FEATURE_POLYGON_MODE_POINT,
};
use fandhe_silicon_core::graphics::{
    Face, FrontFace, IndexFormat, PolygonMode, PrimitiveState, PrimitiveTopology,
    check_primitive_state, check_strip_index_format, primitive_requirements,
};

use CapabilityLevel::{S0, S1, S2, S3, S4, Unsupported};
use IndexFormat::{Uint16, Uint32};
use PolygonMode::{Fill, Line, Point};
use PrimitiveTopology::{LineList, LineStrip, PointList, TriangleList, TriangleStrip};

const NEEDS_STRIP: &str = "primitive strip_index_format requires a strip topology";
const NEEDS_FILL: &str = "primitive conservative requires polygon_mode Fill";
const NEEDS_TRIANGLE: &str = "primitive conservative requires a triangle topology";
const FORMAT_MISMATCH: &str = "primitive strip_index_format does not match the index buffer format";

const TOPOLOGIES: [PrimitiveTopology; 5] =
    [PointList, LineList, LineStrip, TriangleList, TriangleStrip];
const MODES: [PolygonMode; 3] = [Fill, Line, Point];
const FORMATS: [Option<IndexFormat>; 3] = [None, Some(Uint16), Some(Uint32)];

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 表にある鍵はその段階を、表に無い鍵は `Unsupported` を返す試験の中だけの実装。
struct Dev(Vec<(FeatureId, CapabilityLevel)>);

impl Capabilities for Dev {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.0
            .iter()
            .find(|(f, _)| *f == feature)
            .map_or(Unsupported, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// `InvalidArgument` で、文言が `head` で始まることを照らす。
fn assert_rejected(r: Result<(), ContractError>, head: &str, case: &str) {
    match r {
        Err(ContractError::InvalidArgument(m)) => {
            assert!(m.starts_with(head), "{case}: message {m:?}");
        }
        other => panic!("{case}: expected InvalidArgument, got {other:?}"),
    }
}

/// 鍵ごとに違う段階を返す。
fn level_per_feature(feature: FeatureId) -> CapabilityLevel {
    match feature.0 {
        "feature:DEPTH_CLIP_CONTROL" => S1,
        "feature:POLYGON_MODE_LINE" => S2,
        "feature:POLYGON_MODE_POINT" => S3,
        "feature:CONSERVATIVE_RASTERIZATION" => S4,
        other => panic!("unexpected feature: {other}"),
    }
}

// REND-120
#[test]
fn default_state_values() {
    let s = PrimitiveState::default();
    assert_eq!(s.topology, TriangleList);
    assert_eq!(s.strip_index_format, None);
    assert_eq!(s.front_face, FrontFace::Ccw);
    assert_eq!(s.cull_mode, None);
    assert!(!s.unclipped_depth);
    assert_eq!(s.polygon_mode, Fill);
    assert!(!s.conservative);
    assert_eq!(PrimitiveTopology::default(), TriangleList);
    assert_eq!(FrontFace::default(), FrontFace::Ccw);
    assert_eq!(PolygonMode::default(), Fill);
}

// REND-123
#[test]
fn fields_hold_written_values() {
    let mut s = PrimitiveState::default();
    s.topology = LineStrip;
    s.strip_index_format = Some(Uint16);
    s.front_face = FrontFace::Cw;
    s.cull_mode = Some(Face::Back);
    s.unclipped_depth = true;
    s.polygon_mode = Line;
    s.conservative = true;
    assert_eq!(s.topology, LineStrip);
    assert_eq!(s.strip_index_format, Some(Uint16));
    assert_eq!(s.front_face, FrontFace::Cw);
    assert_eq!(s.cull_mode, Some(Face::Back));
    assert!(s.unclipped_depth);
    assert_eq!(s.polygon_mode, Line);
    assert!(s.conservative);
    assert_ne!(s, PrimitiveState::default());
}

// REND-122
#[test]
fn is_strip_for_every_topology() {
    let got = TOPOLOGIES.map(PrimitiveTopology::is_strip);
    assert_eq!(got, [false, false, true, false, true]);
}

// REND-121
#[test]
fn strip_format_needs_strip_topology() {
    let mut rejected = 0;
    for topology in TOPOLOGIES {
        for format in FORMATS {
            let mut s = PrimitiveState::default();
            s.topology = topology;
            s.strip_index_format = format;
            let case = format!("{topology:?} / {format:?}");
            let strip = matches!(topology, LineStrip | TriangleStrip);
            if format.is_some() && !strip {
                assert_rejected(check_primitive_state(&s), NEEDS_STRIP, &case);
                rejected += 1;
            } else {
                assert_eq!(check_primitive_state(&s), Ok(()), "{case}");
            }
        }
    }
    assert_eq!(rejected, 6);
}

// REND-131
#[test]
fn conservative_needs_fill_and_triangles() {
    let mut accepted = Vec::new();
    for topology in TOPOLOGIES {
        for mode in MODES {
            let mut s = PrimitiveState::default();
            s.topology = topology;
            s.polygon_mode = mode;
            let case = format!("{topology:?} / {mode:?}");
            assert_eq!(check_primitive_state(&s), Ok(()), "{case}");
            s.conservative = true;
            if mode != Fill {
                assert_rejected(check_primitive_state(&s), NEEDS_FILL, &case);
            } else if matches!(topology, PointList | LineList | LineStrip) {
                assert_rejected(check_primitive_state(&s), NEEDS_TRIANGLE, &case);
            } else {
                assert_eq!(check_primitive_state(&s), Ok(()), "{case}");
                accepted.push((topology, mode));
            }
        }
    }
    assert_eq!(accepted, [(TriangleList, Fill), (TriangleStrip, Fill)]);
}

// REND-131
#[test]
fn first_broken_rule_is_returned() {
    let mut s = PrimitiveState::default();
    s.topology = PointList;
    s.strip_index_format = Some(Uint16);
    s.polygon_mode = Line;
    s.conservative = true;
    assert_rejected(check_primitive_state(&s), NEEDS_STRIP, "all three broken");
    s.strip_index_format = None;
    assert_rejected(check_primitive_state(&s), NEEDS_FILL, "two broken");
    s.polygon_mode = Fill;
    assert_rejected(check_primitive_state(&s), NEEDS_TRIANGLE, "one broken");
    s.topology = TriangleList;
    assert_eq!(check_primitive_state(&s), Ok(()));
}

// REND-126
#[test]
fn requirements_for_every_combination() {
    const D: FeatureId = FEATURE_DEPTH_CLIP_CONTROL;
    const L: FeatureId = FEATURE_POLYGON_MODE_LINE;
    const P: FeatureId = FEATURE_POLYGON_MODE_POINT;
    const C: FeatureId = FEATURE_CONSERVATIVE_RASTERIZATION;
    let table: [(bool, PolygonMode, bool, &[FeatureId]); 12] = [
        (false, Fill, false, &[]),
        (false, Fill, true, &[C]),
        (false, Line, false, &[L]),
        (false, Line, true, &[L, C]),
        (false, Point, false, &[P]),
        (false, Point, true, &[P, C]),
        (true, Fill, false, &[D]),
        (true, Fill, true, &[D, C]),
        (true, Line, false, &[D, L]),
        (true, Line, true, &[D, L, C]),
        (true, Point, false, &[D, P]),
        (true, Point, true, &[D, P, C]),
    ];
    for (unclipped, mode, conservative, want) in table {
        let mut s = PrimitiveState::default();
        s.unclipped_depth = unclipped;
        s.polygon_mode = mode;
        s.conservative = conservative;
        let got: Vec<FeatureId> = primitive_requirements(&s, |_| S1)
            .iter()
            .map(|r| r.feature)
            .collect();
        assert_eq!(got, want, "{unclipped} / {mode:?} / {conservative}");
    }
}

// REND-128
#[test]
fn required_level_comes_from_caller() {
    let req = |feature, required| Requirement { feature, required };
    let mut s = PrimitiveState::default();
    s.unclipped_depth = true;
    s.conservative = true;
    for (mode, want) in [
        (Line, req(FEATURE_POLYGON_MODE_LINE, S2)),
        (Point, req(FEATURE_POLYGON_MODE_POINT, S3)),
    ] {
        s.polygon_mode = mode;
        assert_eq!(
            primitive_requirements(&s, level_per_feature),
            [
                req(FEATURE_DEPTH_CLIP_CONTROL, S1),
                want,
                req(FEATURE_CONSERVATIVE_RASTERIZATION, S4),
            ]
        );
    }
}

// REND-129
#[test]
fn missing_features_are_reported_in_order() {
    for (mode, mode_key, mode_level) in [
        (Line, FEATURE_POLYGON_MODE_LINE, S2),
        (Point, FEATURE_POLYGON_MODE_POINT, S3),
    ] {
        // 能力の要求だけを照らすので、状態の組の検査は呼ばない。
        let mut s = PrimitiveState::default();
        s.unclipped_depth = true;
        s.polygon_mode = mode;
        s.conservative = true;
        let reqs = primitive_requirements(&s, level_per_feature);
        for actual in [S0, Unsupported] {
            let order = [
                (FEATURE_DEPTH_CLIP_CONTROL, S1),
                (mode_key, mode_level),
                (FEATURE_CONSERVATIVE_RASTERIZATION, S4),
            ];
            let mut dev = Dev(order.iter().map(|(f, _)| (*f, actual)).collect());
            for (i, (feature, required)) in order.into_iter().enumerate() {
                assert_eq!(
                    check_requirements(&dev, &reqs),
                    Err(ContractError::CapabilityInsufficient {
                        feature,
                        required,
                        actual,
                    })
                );
                dev.0[i].1 = required;
            }
            assert_eq!(check_requirements(&dev, &reqs), Ok(()));
        }
    }
}

// REND-121
#[test]
fn strip_index_format_must_match() {
    let mut rejected = 0;
    for topology in TOPOLOGIES {
        for format in FORMATS {
            for buffer in [Uint16, Uint32] {
                let r = check_strip_index_format(topology, format, buffer);
                let case = format!("{topology:?} / {format:?} / {buffer:?}");
                let strip = matches!(topology, LineStrip | TriangleStrip);
                let same = matches!(
                    (format, buffer),
                    (Some(Uint16), Uint16) | (Some(Uint32), Uint32)
                );
                if strip && !same {
                    assert_rejected(r, FORMAT_MISMATCH, &case);
                    rejected += 1;
                } else {
                    assert_eq!(r, Ok(()), "{case}");
                }
            }
        }
    }
    assert_eq!(rejected, 8);
}

// REND-119
#[test]
fn values_are_distinct() {
    assert_eq!(HashSet::from(TOPOLOGIES).len(), 5);
    assert_eq!(HashSet::from([FrontFace::Ccw, FrontFace::Cw]).len(), 2);
    assert_eq!(HashSet::from([Face::Front, Face::Back]).len(), 2);
    assert_eq!(HashSet::from(MODES).len(), 3);
    let topology = |t| match t {
        PointList => 0,
        LineList => 1,
        LineStrip => 2,
        TriangleList => 3,
        TriangleStrip => 4,
        _ => 5,
    };
    assert_eq!(TOPOLOGIES.map(topology), [0, 1, 2, 3, 4]);
    let front = |f| match f {
        FrontFace::Ccw => 0,
        FrontFace::Cw => 1,
        _ => 2,
    };
    assert_eq!([FrontFace::Ccw, FrontFace::Cw].map(front), [0, 1]);
    let face = |f| match f {
        Face::Front => 0,
        Face::Back => 1,
        _ => 2,
    };
    assert_eq!([Face::Front, Face::Back].map(face), [0, 1]);
    let mode = |m| match m {
        Fill => 0,
        Line => 1,
        Point => 2,
        _ => 3,
    };
    assert_eq!(MODES.map(mode), [0, 1, 2]);
}
