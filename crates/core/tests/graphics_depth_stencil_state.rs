//! 深度・ステンシルの状態の型と検査の関数を、外の crate から公開のパスだけで確かめる統合テスト（TASK-2243）。

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
use fandhe_silicon_core::downlevel_key::DOWNLEVEL_DEPTH_BIAS_CLAMP;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_DEPTH32FLOAT_STENCIL8;
use fandhe_silicon_core::graphics::{
    CompareFunction, DepthBiasState, DepthStencilState, StencilFaceState, StencilOperation,
    StencilState, check_depth_stencil_state, depth_stencil_requirements,
};
use fandhe_silicon_core::texture_format::TextureFormat;

const COMPARES: [CompareFunction; 8] = [
    CompareFunction::Never,
    CompareFunction::Less,
    CompareFunction::Equal,
    CompareFunction::LessEqual,
    CompareFunction::Greater,
    CompareFunction::NotEqual,
    CompareFunction::GreaterEqual,
    CompareFunction::Always,
];
const OPERATIONS: [StencilOperation; 8] = [
    StencilOperation::Keep,
    StencilOperation::Zero,
    StencilOperation::Replace,
    StencilOperation::Invert,
    StencilOperation::IncrementClamp,
    StencilOperation::DecrementClamp,
    StencilOperation::IncrementWrap,
    StencilOperation::DecrementWrap,
];

const NOT_DEPTH_STENCIL: &str = "format has neither";
const NEEDS_WRITE: &str = "depth_write_enabled is required";
const NEEDS_COMPARE: &str = "depth_compare is required";
const NEEDS_DEPTH: &str = "the depth test requires";
const NEEDS_STENCIL: &str = "the stencil test requires";
const NEEDS_FINITE: &str = "bias slope_scale and clamp must be finite";

/// 深度もステンシルも使わない指定。
fn state(format: TextureFormat) -> DepthStencilState {
    DepthStencilState {
        format,
        depth_write_enabled: Some(false),
        depth_compare: None,
        stencil: StencilState::default(),
        bias: DepthBiasState::default(),
    }
}

/// `depth_fail_op` だけが `IGNORE` と違う面。
fn depth_fail(op: StencilOperation) -> StencilFaceState {
    StencilFaceState {
        depth_fail_op: op,
        ..StencilFaceState::IGNORE
    }
}

#[track_caller]
fn assert_rejected(state: &DepthStencilState, reason: &str) {
    match check_depth_stencil_state(state) {
        Err(ContractError::InvalidArgument(message)) => assert!(
            message.starts_with(&format!("depth stencil state: {reason}")),
            "{message}"
        ),
        other => panic!("{state:?}: {other:?}"),
    }
}

#[test]
fn defaults_disable_every_test() {
    assert_eq!(CompareFunction::default(), CompareFunction::Always);
    assert_eq!(StencilOperation::default(), StencilOperation::Keep);
    assert_eq!(StencilFaceState::default(), StencilFaceState::IGNORE);
    let stencil = StencilState::default();
    assert_eq!((stencil.read_mask, stencil.write_mask), (0, 0));
    assert!(!stencil.is_enabled() && !stencil.needs_ref_value());
    assert!(!DepthBiasState::default().is_enabled());
}

// REND-143
#[test]
fn reference_value_is_used_by_comparisons_and_replace() {
    for compare in COMPARES {
        let want = !matches!(compare, CompareFunction::Never | CompareFunction::Always);
        assert_eq!(compare.needs_ref_value(), want, "{compare:?}");
        let face = StencilFaceState {
            compare,
            ..StencilFaceState::IGNORE
        };
        assert_eq!(face.needs_ref_value(), want, "{compare:?}");
    }
    for op in OPERATIONS {
        let ignore = StencilFaceState::IGNORE;
        for face in [
            StencilFaceState {
                fail_op: op,
                ..ignore
            },
            depth_fail(op),
            StencilFaceState {
                pass_op: op,
                ..ignore
            },
        ] {
            let want = op == StencilOperation::Replace;
            assert_eq!(face.needs_ref_value(), want, "{face:?}");
            let default = StencilState::default();
            let front = StencilState {
                front: face,
                ..default
            };
            let back = StencilState {
                back: face,
                ..default
            };
            assert_eq!(front.needs_ref_value(), want);
            assert_eq!(back.needs_ref_value(), want);
        }
    }
}

// REND-145
#[test]
fn stencil_test_needs_a_face_and_a_mask() {
    let used = depth_fail(StencilOperation::Zero);
    let ignore = StencilFaceState::IGNORE;
    for (front, back) in [
        (ignore, ignore),
        (used, ignore),
        (ignore, used),
        (used, used),
    ] {
        for (read_mask, write_mask) in [(0, 0), (1, 0), (0, 0x100), (u32::MAX, u32::MAX)] {
            let stencil = StencilState {
                front,
                back,
                read_mask,
                write_mask,
            };
            let want = (front == used || back == used) && (read_mask != 0 || write_mask != 0);
            assert_eq!(stencil.is_enabled(), want, "{stencil:?}");
        }
    }
}

// REND-146
#[test]
fn bias_is_enabled_by_constant_or_slope_scale() {
    for (constant, slope_scale, clamp, want) in [
        (0, 0.0, 0.0, false),
        (0, -0.0, 0.0, false),
        (0, 0.0, 1.0, false),
        (1, 0.0, 0.0, true),
        (-1, 0.0, 0.0, true),
        (0, 0.5, 0.0, true),
        (0, -0.5, 0.0, true),
    ] {
        let bias = DepthBiasState {
            constant,
            slope_scale,
            clamp,
        };
        assert_eq!(bias.is_enabled(), want, "{bias:?}");
    }
}

// REND-147
#[test]
fn depth_test_follows_compare_and_write() {
    for write in [None, Some(false), Some(true)] {
        for compare in COMPARES.map(Some).into_iter().chain([None]) {
            let state = DepthStencilState {
                depth_write_enabled: write,
                depth_compare: compare,
                ..state(TextureFormat::Depth32Float)
            };
            let want =
                write == Some(true) || !matches!(compare, None | Some(CompareFunction::Always));
            assert_eq!(state.is_depth_enabled(), want, "{state:?}");
        }
    }
}

// REND-147
#[test]
fn format_must_have_a_depth_or_stencil_aspect() {
    for format in [
        TextureFormat::Depth16Unorm,
        TextureFormat::Depth24Plus,
        TextureFormat::Depth24PlusStencil8,
        TextureFormat::Depth32Float,
        TextureFormat::Depth32FloatStencil8,
        TextureFormat::Stencil8,
    ] {
        assert_eq!(
            check_depth_stencil_state(&state(format)),
            Ok(()),
            "{format:?}"
        );
    }
    for format in [
        TextureFormat::Rgba8Unorm,
        TextureFormat::R32Float,
        TextureFormat::NV12,
    ] {
        assert_rejected(&state(format), NOT_DEPTH_STENCIL);
    }
}

// REND-147
#[test]
fn depth_write_enabled_is_required_by_the_depth_aspect() {
    for (format, required) in [
        (TextureFormat::Depth32Float, true),
        (TextureFormat::Depth24PlusStencil8, true),
        (TextureFormat::Stencil8, false),
    ] {
        let state = DepthStencilState {
            depth_write_enabled: None,
            ..state(format)
        };
        if required {
            assert_rejected(&state, NEEDS_WRITE);
        } else {
            assert_eq!(check_depth_stencil_state(&state), Ok(()));
        }
    }
}

// REND-147
#[test]
fn depth_compare_is_required_by_write_or_depth_fail_op() {
    let base = state(TextureFormat::Depth32FloatStencil8);
    let with = |write, front, back, compare| DepthStencilState {
        depth_write_enabled: Some(write),
        depth_compare: compare,
        stencil: StencilState {
            front,
            back,
            ..StencilState::default()
        },
        ..base
    };
    let ignore = StencilFaceState::IGNORE;
    for op in OPERATIONS {
        for (write, front, back) in [
            (false, ignore, ignore),
            (true, ignore, ignore),
            (false, depth_fail(op), ignore),
            (false, ignore, depth_fail(op)),
        ] {
            let required = write || front != ignore || back != ignore;
            let missing = with(write, front, back, None);
            if required {
                assert_rejected(&missing, NEEDS_COMPARE);
            } else {
                assert_eq!(check_depth_stencil_state(&missing), Ok(()));
            }
            let given = with(write, front, back, Some(CompareFunction::Always));
            assert_eq!(check_depth_stencil_state(&given), Ok(()));
        }
    }
}

// REND-145・REND-147
#[test]
fn enabled_tests_need_their_aspect() {
    let depth = DepthStencilState {
        depth_compare: Some(CompareFunction::Less),
        ..state(TextureFormat::Stencil8)
    };
    assert_rejected(&depth, NEEDS_DEPTH);
    let format = TextureFormat::Depth24PlusStencil8;
    assert_eq!(
        check_depth_stencil_state(&DepthStencilState { format, ..depth }),
        Ok(())
    );

    let face = StencilFaceState {
        pass_op: StencilOperation::Replace,
        ..StencilFaceState::IGNORE
    };
    let mut stencil = DepthStencilState {
        stencil: StencilState {
            front: face,
            back: face,
            read_mask: 0,
            write_mask: 1,
        },
        ..state(TextureFormat::Depth32Float)
    };
    assert_rejected(&stencil, NEEDS_STENCIL);
    assert_eq!(
        check_depth_stencil_state(&DepthStencilState { format, ..stencil }),
        Ok(())
    );
    stencil.stencil.write_mask = 0;
    assert_eq!(check_depth_stencil_state(&stencil), Ok(()));
}

// REND-146
#[test]
fn bias_values_must_be_finite() {
    let with = |slope_scale, clamp| DepthStencilState {
        bias: DepthBiasState {
            constant: 0,
            slope_scale,
            clamp,
        },
        ..state(TextureFormat::Depth32Float)
    };
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_rejected(&with(bad, 0.0), NEEDS_FINITE);
        assert_rejected(&with(0.0, bad), NEEDS_FINITE);
    }
    for good in [f32::MAX, f32::MIN, f32::MIN_POSITIVE, -1.0, 0.0] {
        assert_eq!(check_depth_stencil_state(&with(good, good)), Ok(()));
    }
}

#[test]
fn first_broken_rule_is_returned() {
    let face = depth_fail(StencilOperation::Zero);
    let mut broken = DepthStencilState {
        format: TextureFormat::Rgba8Unorm,
        depth_write_enabled: None,
        depth_compare: None,
        stencil: StencilState {
            front: face,
            back: face,
            read_mask: 1,
            write_mask: 1,
        },
        bias: DepthBiasState {
            constant: 0,
            slope_scale: f32::NAN,
            clamp: 0.0,
        },
    };
    assert_rejected(&broken, NOT_DEPTH_STENCIL);
    broken.format = TextureFormat::Depth32Float;
    assert_rejected(&broken, NEEDS_WRITE);
    broken.depth_write_enabled = Some(true);
    assert_rejected(&broken, NEEDS_COMPARE);
    broken.depth_compare = Some(CompareFunction::Less);
    assert_rejected(&broken, NEEDS_STENCIL);
    broken.format = TextureFormat::Stencil8;
    assert_rejected(&broken, NEEDS_DEPTH);
    broken.format = TextureFormat::Depth24PlusStencil8;
    assert_rejected(&broken, NEEDS_FINITE);
    broken.bias.slope_scale = 1.0;
    assert_eq!(check_depth_stencil_state(&broken), Ok(()));
}

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// どの鍵にも同じ段階を返す。
struct Dev(CapabilityLevel);

impl Capabilities for Dev {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        self.0
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

// REND-146
#[test]
fn a_nonzero_clamp_and_the_format_are_requirements() {
    let with = |format, clamp| DepthStencilState {
        bias: DepthBiasState {
            clamp,
            ..DepthBiasState::default()
        },
        ..state(format)
    };
    let plain = TextureFormat::Depth32Float;
    let gated = TextureFormat::Depth32FloatStencil8;
    let level = |feature| {
        if feature == DOWNLEVEL_DEPTH_BIAS_CLAMP {
            CapabilityLevel::S1
        } else {
            CapabilityLevel::S2
        }
    };
    let clamp = Requirement {
        feature: DOWNLEVEL_DEPTH_BIAS_CLAMP,
        required: CapabilityLevel::S1,
    };
    let format = Requirement {
        feature: FEATURE_DEPTH32FLOAT_STENCIL8,
        required: CapabilityLevel::S2,
    };
    for (state, want) in [
        (with(plain, 0.0), vec![]),
        (with(plain, -0.0), vec![]),
        (with(plain, 0.5), vec![clamp]),
        (with(plain, -0.5), vec![clamp]),
        (with(gated, 0.0), vec![format]),
        (with(gated, 1.0), vec![format, clamp]),
    ] {
        assert_eq!(check_depth_stencil_state(&state), Ok(()));
        assert_eq!(depth_stencil_requirements(&state, level), want, "{state:?}");
    }
    let needed = depth_stencil_requirements(&with(plain, 1.0), level);
    assert_eq!(
        check_requirements(&Dev(CapabilityLevel::S1), &needed),
        Ok(())
    );
    assert_eq!(
        check_requirements(&Dev(CapabilityLevel::Unsupported), &needed),
        Err(ContractError::CapabilityInsufficient {
            feature: DOWNLEVEL_DEPTH_BIAS_CLAMP,
            required: CapabilityLevel::S1,
            actual: CapabilityLevel::Unsupported,
        })
    );
}
