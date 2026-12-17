//! 能力を要さない組み込み関数の群の受理と拒否を、公開のパスだけで確かめる（TASK-1624）。
//!
//! 語の一覧は試験の中にリテラルで書き、全語を 9 つのステージの全部に当てる。
//! 受理でも拒否でも、能力の問合せの記録が空であることを確かめる。
//!
//! 要る feature は `wgsl` と `test-support`。

use std::sync::Arc;

use fandhe_silicon_core::binding::ShaderStageSet;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_SUBGROUP;
use fandhe_silicon_core::wgsl::{
    AccessMode, AddressSpace, BuiltinAcceptance, BuiltinCall, BuiltinOperand, EnabledExtensions,
    WgslScalar, check_builtin_function,
};

const ALL_STAGES: [ShaderStageSet; 9] = [
    ShaderStageSet::VERTEX,
    ShaderStageSet::FRAGMENT,
    ShaderStageSet::COMPUTE,
    ShaderStageSet::TASK,
    ShaderStageSet::MESH,
    ShaderStageSet::RAY_GENERATION,
    ShaderStageSet::ANY_HIT,
    ShaderStageSet::CLOSEST_HIT,
    ShaderStageSet::MISS,
];

const COMPUTE_FAMILY: [ShaderStageSet; 3] = [
    ShaderStageSet::COMPUTE,
    ShaderStageSet::TASK,
    ShaderStageSet::MESH,
];

const MATH: [&str; 54] = [
    "abs",
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "ceil",
    "clamp",
    "cos",
    "cosh",
    "cross",
    "degrees",
    "determinant",
    "distance",
    "dot",
    "exp",
    "exp2",
    "faceForward",
    "floor",
    "fma",
    "fract",
    "frexp",
    "inverseSqrt",
    "ldexp",
    "length",
    "log",
    "log2",
    "max",
    "min",
    "mix",
    "modf",
    "normalize",
    "pow",
    "quantizeToF16",
    "radians",
    "reflect",
    "refract",
    "round",
    "saturate",
    "sign",
    "sin",
    "sinh",
    "smoothstep",
    "sqrt",
    "step",
    "tan",
    "tanh",
    "transpose",
    "trunc",
    "select",
    "all",
    "any",
];

/// 定数式で通る整数の 8 語。
const INTEGER_CONST: [&str; 8] = [
    "countLeadingZeros",
    "countOneBits",
    "countTrailingZeros",
    "firstLeadingBit",
    "firstTrailingBit",
    "reverseBits",
    "dot4I8Packed",
    "dot4U8Packed",
];

/// 定数式で拒む整数の 9 語。
const INTEGER_NON_CONST: [&str; 9] = [
    "extractBits",
    "insertBits",
    "bitcast",
    "pack4xI8",
    "pack4xU8",
    "pack4xI8Clamp",
    "pack4xU8Clamp",
    "unpack4xI8",
    "unpack4xU8",
];

const PACK: [&str; 10] = [
    "pack2x16float",
    "pack2x16snorm",
    "pack2x16unorm",
    "pack4x8snorm",
    "pack4x8unorm",
    "unpack2x16float",
    "unpack2x16snorm",
    "unpack2x16unorm",
    "unpack4x8snorm",
    "unpack4x8unorm",
];

const IMPLICIT_DERIVATIVE_TEXTURE: [&str; 3] =
    ["textureSample", "textureSampleBias", "textureSampleCompare"];

const OTHER_TEXTURE: [&str; 11] = [
    "textureDimensions",
    "textureGather",
    "textureGatherCompare",
    "textureLoad",
    "textureNumLayers",
    "textureNumLevels",
    "textureNumSamples",
    "textureSampleBaseClampToEdge",
    "textureSampleCompareLevel",
    "textureSampleGrad",
    "textureSampleLevel",
];

const BARRIER: [&str; 3] = ["textureBarrier", "workgroupBarrier", "storageBarrier"];

const DERIVATIVE: [&str; 9] = [
    "dpdx",
    "dpdxCoarse",
    "dpdxFine",
    "dpdy",
    "dpdyCoarse",
    "dpdyFine",
    "fwidth",
    "fwidthCoarse",
    "fwidthFine",
];

const SYNC: [&str; 4] = [
    "textureBarrier",
    "workgroupBarrier",
    "storageBarrier",
    "workgroupUniformLoad",
];

/// 能力を要る群から 1 語ずつ。
const CAPABILITY_REPRESENTATIVE: [&str; 7] = [
    "atomicAdd",
    "textureAtomicAdd",
    "textureStore",
    "subgroupAll",
    "quadSwapX",
    "coopMultiplyAdd",
    "rayQueryInitialize",
];

const WORKGROUP_PTR: BuiltinOperand = BuiltinOperand::Pointer {
    space: AddressSpace::Workgroup,
};

fn f32_scalar() -> BuiltinOperand {
    BuiltinOperand::Scalar(WgslScalar::F32)
}

/// 語に応じた正しい引数を付ける（微分は `F32`、`workgroupUniformLoad` は `Workgroup`）。
fn call<'a>(word: &'a str, stages: ShaderStageSet) -> BuiltinCall<'a> {
    let base = BuiltinCall::new(word, stages);
    if DERIVATIVE.contains(&word) {
        base.with_operand(f32_scalar())
    } else if word == "workgroupUniformLoad" {
        base.with_operand(WORKGROUP_PTR)
    } else {
        base
    }
}

/// 既定の `S0` の表で照らす。記録が空であることを確かめ、拒否は `reason` を返す。
fn check(call: &BuiltinCall<'_>) -> Result<BuiltinAcceptance, String> {
    let log = Arc::new(StepLog::new());
    let table = CapabilityTable::new().with_log(Arc::clone(&log));
    let result = check_builtin_function(call, &EnabledExtensions::default(), &table);
    assert!(log.steps().is_empty(), "{call:?}");
    match result {
        Ok(accepted) => Ok(accepted),
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl", "{call:?}");
            Err(reason)
        }
        Err(other) => panic!("{call:?}: {other:?}"),
    }
}

fn rule(word: &str, rule: &str) -> Result<BuiltinAcceptance, String> {
    Err(format!("language rule not satisfied: {word}: {rule}"))
}

fn accepted_everywhere(words: &[&str]) {
    for word in words {
        for stages in ALL_STAGES {
            assert_eq!(
                check(&BuiltinCall::new(word, stages)),
                Ok(BuiltinAcceptance::Accepted),
                "{word} {stages:?}"
            );
        }
    }
}

// TASK-1624（ART-114）: 数学の 54 語は全ステージで通る。
#[test]
fn math_words_are_accepted_in_every_stage() {
    assert_eq!(MATH.len(), 54);
    accepted_everywhere(&MATH);
}

// TASK-1624（ART-115）: 整数とビットの 17 語は全ステージで通る。
#[test]
fn integer_words_are_accepted_in_every_stage() {
    let all: Vec<&str> = INTEGER_CONST
        .iter()
        .chain(INTEGER_NON_CONST.iter())
        .copied()
        .collect();
    assert_eq!(all.len(), 17);
    accepted_everywhere(&all);
}

// TASK-1624（ART-116）: pack と unpack の 10 語は全ステージで通る。
#[test]
fn pack_words_are_accepted_in_every_stage() {
    assert_eq!(PACK.len(), 10);
    accepted_everywhere(&PACK);
}

// TASK-1624: 定数式で通る語は、数学の 54 語と整数の 8 語。
#[test]
fn const_expression_accepts_listed_words() {
    for word in MATH.iter().chain(INTEGER_CONST.iter()) {
        let call = BuiltinCall::new(word, ShaderStageSet::COMPUTE).in_const_expression();
        assert_eq!(check(&call), Ok(BuiltinAcceptance::Accepted), "{word}");
    }
}

// TASK-1624: 定数式で拒む語は規則 `const expression` で拒む。
#[test]
fn const_expression_rejects_other_words() {
    let mut rejected: Vec<&str> = Vec::new();
    rejected.extend(INTEGER_NON_CONST);
    rejected.extend(PACK);
    rejected.extend(IMPLICIT_DERIVATIVE_TEXTURE);
    rejected.extend(OTHER_TEXTURE);
    rejected.extend(BARRIER);
    rejected.extend(DERIVATIVE);
    rejected.push("workgroupUniformLoad");
    rejected.extend(CAPABILITY_REPRESENTATIVE);
    assert_eq!(rejected.len(), 9 + 10 + 3 + 11 + 3 + 9 + 1 + 7);
    for word in rejected {
        let call = BuiltinCall::new(word, ShaderStageSet::COMPUTE).in_const_expression();
        assert_eq!(check(&call), rule(word, "const expression"), "{word}");
    }
}

// TASK-1624（ART-120）: 定数式の `arrayLength` は表の拒否になる。
#[test]
fn const_expression_array_length_is_not_accepted() {
    let call = BuiltinCall::new("arrayLength", ShaderStageSet::COMPUTE).in_const_expression();
    assert_eq!(
        check(&call),
        Err("language item not accepted: arrayLength".to_string())
    );
}

// TASK-1624（ART-118）: 暗黙の導関数のテクスチャ 3 語は fragment だけで通る。
#[test]
fn implicit_derivative_textures_are_fragment_only() {
    for word in IMPLICIT_DERIVATIVE_TEXTURE {
        for stages in ALL_STAGES {
            let expected = if stages == ShaderStageSet::FRAGMENT {
                Ok(BuiltinAcceptance::Accepted)
            } else {
                rule(word, "stage")
            };
            assert_eq!(
                check(&BuiltinCall::new(word, stages)),
                expected,
                "{word} {stages:?}"
            );
        }
    }
}

// TASK-1624（ART-118）: ほかのテクスチャ 11 語は全ステージで通る。
#[test]
fn other_texture_words_are_accepted_in_every_stage() {
    assert_eq!(OTHER_TEXTURE.len(), 11);
    accepted_everywhere(&OTHER_TEXTURE);
}

// TASK-1624（ART-119）: 微分 9 語は fragment だけで通り、`F32` 以外の引数は拒む。
#[test]
fn derivatives_are_fragment_only_and_f32_only() {
    assert_eq!(DERIVATIVE.len(), 9);
    for word in DERIVATIVE {
        for stages in ALL_STAGES {
            let expected = if stages == ShaderStageSet::FRAGMENT {
                Ok(BuiltinAcceptance::Accepted)
            } else {
                rule(word, "stage")
            };
            assert_eq!(check(&call(word, stages)), expected, "{word} {stages:?}");
        }
        for scalar in [WgslScalar::F16, WgslScalar::I32] {
            let call = BuiltinCall::new(word, ShaderStageSet::FRAGMENT)
                .with_operand(BuiltinOperand::Scalar(scalar));
            assert_eq!(check(&call), rule(word, "operand"), "{word} {scalar:?}");
        }
    }
}

// TASK-1624（ART-120）: 同期の 4 語は compute 系だけで、一様な制御流の確かめを求める。
#[test]
fn sync_words_need_uniform_control_flow_in_compute_family() {
    for word in SYNC {
        for stages in ALL_STAGES {
            let expected = if COMPUTE_FAMILY.contains(&stages) {
                Ok(BuiltinAcceptance::RequiresUniformControlFlow)
            } else {
                rule(word, "stage")
            };
            assert_eq!(check(&call(word, stages)), expected, "{word} {stages:?}");
        }
    }
}

// TASK-1624（ART-120）: `workgroupUniformLoad` は `Workgroup` 以外の空間を拒む。
#[test]
fn workgroup_uniform_load_rejects_other_spaces() {
    let spaces = [
        AddressSpace::Function,
        AddressSpace::Private,
        AddressSpace::Uniform,
        AddressSpace::Storage(AccessMode::Read),
        AddressSpace::Storage(AccessMode::Write),
        AddressSpace::Storage(AccessMode::ReadWrite),
        AddressSpace::Immediate,
        AddressSpace::TaskPayload,
        AddressSpace::RayPayload,
        AddressSpace::IncomingRayPayload,
    ];
    for space in spaces {
        let call = BuiltinCall::new("workgroupUniformLoad", ShaderStageSet::COMPUTE)
            .with_operand(BuiltinOperand::Pointer { space });
        assert_eq!(
            check(&call),
            rule("workgroupUniformLoad", "address space"),
            "{space:?}"
        );
    }
}

// TASK-1624（ART-120）: `arrayLength` はどの組でも拒む。
#[test]
fn array_length_is_never_accepted() {
    let operands = [
        None,
        Some(BuiltinOperand::Pointer {
            space: AddressSpace::Storage(AccessMode::Read),
        }),
        Some(BuiltinOperand::Pointer {
            space: AddressSpace::Storage(AccessMode::ReadWrite),
        }),
    ];
    for stages in ALL_STAGES {
        for operand in operands {
            let mut call = BuiltinCall::new("arrayLength", stages);
            if let Some(operand) = operand {
                call = call.with_operand(operand);
            }
            assert_eq!(
                check(&call),
                Err("language item not accepted: arrayLength".to_string()),
                "{stages:?} {operand:?}"
            );
        }
    }
}

// TASK-1624: 段の和は、和の全体が許す語だけが通る。
#[test]
fn stage_unions_follow_the_allowed_set() {
    let compute_fragment = ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT;
    for word in IMPLICIT_DERIVATIVE_TEXTURE.iter().chain(DERIVATIVE.iter()) {
        assert_eq!(
            check(&call(word, compute_fragment)),
            rule(word, "stage"),
            "{word}"
        );
    }
    for word in SYNC {
        assert_eq!(
            check(&call(word, compute_fragment)),
            rule(word, "stage"),
            "{word}"
        );
    }
    let compute_family = ShaderStageSet::COMPUTE | ShaderStageSet::TASK | ShaderStageSet::MESH;
    for word in SYNC {
        assert_eq!(
            check(&call(word, compute_family)),
            Ok(BuiltinAcceptance::RequiresUniformControlFlow),
            "{word}"
        );
    }
    for word in ["sin", "pack4xI8", "textureLoad"] {
        assert_eq!(
            check(&BuiltinCall::new(word, compute_fragment)),
            Ok(BuiltinAcceptance::Accepted),
            "{word}"
        );
    }
}

// TASK-1624: 空の集合は段の規則を当てず、引数の規則だけが残る。
#[test]
fn empty_stage_set_skips_the_stage_rule() {
    for word in IMPLICIT_DERIVATIVE_TEXTURE.iter().chain(DERIVATIVE.iter()) {
        assert_eq!(
            check(&call(word, ShaderStageSet::NONE)),
            Ok(BuiltinAcceptance::Accepted),
            "{word}"
        );
    }
    for word in SYNC {
        assert_eq!(
            check(&call(word, ShaderStageSet::NONE)),
            Ok(BuiltinAcceptance::RequiresUniformControlFlow),
            "{word}"
        );
    }
    assert_eq!(
        check(&BuiltinCall::new("dpdx", ShaderStageSet::NONE)),
        rule("dpdx", "operand")
    );
}

// TASK-1624: 引数の種別が無い・違う、または要らない語に付けたときは `operand` で拒む。
#[test]
fn operand_kind_mismatches_are_rejected() {
    let wrong = [
        BuiltinOperand::Pointer {
            space: AddressSpace::Workgroup,
        },
        BuiltinOperand::AtomicPointer {
            scalar: WgslScalar::U32,
            space: AddressSpace::Workgroup,
            result_used: false,
        },
        BuiltinOperand::StorageTexture {
            format: fandhe_silicon_core::texture_format::TextureFormat::R32Uint,
            access: fandhe_silicon_core::texture::StorageTextureAccess::WriteOnly,
        },
    ];
    for word in DERIVATIVE {
        assert_eq!(
            check(&BuiltinCall::new(word, ShaderStageSet::FRAGMENT)),
            rule(word, "operand"),
            "{word}"
        );
        for operand in wrong {
            let call = BuiltinCall::new(word, ShaderStageSet::FRAGMENT).with_operand(operand);
            assert_eq!(check(&call), rule(word, "operand"), "{word} {operand:?}");
        }
    }
    let load = "workgroupUniformLoad";
    assert_eq!(
        check(&BuiltinCall::new(load, ShaderStageSet::COMPUTE)),
        rule(load, "operand")
    );
    for operand in [f32_scalar(), wrong[1], wrong[2]] {
        let call = BuiltinCall::new(load, ShaderStageSet::COMPUTE).with_operand(operand);
        assert_eq!(check(&call), rule(load, "operand"), "{operand:?}");
    }
    for word in [
        "sin",
        "pack4xI8",
        "pack2x16float",
        "textureLoad",
        "workgroupBarrier",
    ] {
        let call = BuiltinCall::new(word, ShaderStageSet::COMPUTE).with_operand(f32_scalar());
        assert_eq!(check(&call), rule(word, "operand"), "{word}");
    }
}

// TASK-1624: 対照。能力を要る語では問い合わせが記録に残り、上の「記録が空」は空振りでない。
#[test]
fn capability_word_leaves_a_read_trail() {
    let log = Arc::new(StepLog::new());
    let table = CapabilityTable::new()
        .with_default(CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        })
        .with_log(Arc::clone(&log));
    let call = BuiltinCall::new("subgroupAll", ShaderStageSet::COMPUTE);
    let result = check_builtin_function(&call, &EnabledExtensions::default(), &table);
    assert_eq!(result.ok(), Some(BuiltinAcceptance::Accepted));
    assert_eq!(
        log.steps(),
        vec![
            Step::ReadFeature(FEATURE_SUBGROUP),
            Step::ReadFeature(FeatureId("feature:SUBGROUP.VOTE")),
        ]
    );
}
