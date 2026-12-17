//! 能力を要さない組み込み関数の群の受理と拒否を、公開のパスだけで確かめる（TASK-1624）。
//!
//! 語の一覧は試験の中にリテラルで書き、全語を 9 つのステージの全部に当てる。
//! 受理でも拒否でも、能力の問合せの記録が空であることを確かめる。
//!
//! atomic・テクスチャの atomic・`textureStore`・subgroup・quad の群は能力を要るので、
//! 結果に加えて、引いた鍵の並びと拒否の `reason` の全文も照らす。
//!
//! 要る feature は `wgsl` と `test-support`。

use std::sync::Arc;

use fandhe_silicon_core::binding::ShaderStageSet;
use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_rule::{CapabilityTable, Step, StepLog};
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_SUBGROUP;
use fandhe_silicon_core::texture::StorageTextureAccess;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::wgsl::check_atomic_type;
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

type Outcome = Result<BuiltinAcceptance, String>;
type TableBuilder = fn() -> CapabilityTable;

const S0: CapabilityLevel = CapabilityLevel::S0;
const S2: CapabilityLevel = CapabilityLevel::S2;

const KEY_VERTEX_WRITE: &str = "feature:VERTEX_WRITABLE_STORAGE";
const KEY_FRAGMENT_WRITE: &str = "downlevel:FRAGMENT_WRITABLE_STORAGE";
const KEY_INT64_MIN_MAX: &str = "feature:SHADER_INT64_ATOMIC_MIN_MAX";
const KEY_INT64_ALL_OPS: &str = "feature:SHADER_INT64_ATOMIC_ALL_OPS";
const KEY_FLOAT32: &str = "feature:SHADER_FLOAT32_ATOMIC";
const KEY_TEXTURE_ATOMIC: &str = "feature:TEXTURE_ATOMIC";
const KEY_TEXTURE_INT64: &str = "feature:TEXTURE_INT64_ATOMIC";
const KEY_SUBGROUP: &str = "feature:SUBGROUP";
const KEY_SUBGROUP_VERTEX: &str = "feature:SUBGROUP_VERTEX";
const KEY_SUBGROUP_BARRIER: &str = "feature:SUBGROUP_BARRIER";
const KEY_BASIC: &str = "feature:SUBGROUP.BASIC";
const KEY_VOTE: &str = "feature:SUBGROUP.VOTE";
const KEY_ARITHMETIC: &str = "feature:SUBGROUP.ARITHMETIC";
const KEY_BALLOT: &str = "feature:SUBGROUP.BALLOT";
const KEY_SHUFFLE: &str = "feature:SUBGROUP.SHUFFLE";
const KEY_SHUFFLE_RELATIVE: &str = "feature:SUBGROUP.SHUFFLE_RELATIVE";
const KEY_QUAD: &str = "feature:SUBGROUP.QUAD_FRAGMENT_COMPUTE";

const ATOMIC_WORDS: [&str; 11] = [
    "atomicLoad",
    "atomicStore",
    "atomicAdd",
    "atomicSub",
    "atomicMax",
    "atomicMin",
    "atomicAnd",
    "atomicOr",
    "atomicXor",
    "atomicExchange",
    "atomicCompareExchangeWeak",
];

const ATOMIC_MIN_MAX_WORDS: [&str; 2] = ["atomicMax", "atomicMin"];

const ATOMIC_FLOAT_WORDS: [&str; 3] = ["atomicAdd", "atomicSub", "atomicExchange"];

const TEXTURE_ATOMIC_WORDS: [&str; 6] = [
    "textureAtomicAdd",
    "textureAtomicMax",
    "textureAtomicMin",
    "textureAtomicAnd",
    "textureAtomicOr",
    "textureAtomicXor",
];

const TEXTURE_ATOMIC_WIDE_WORDS: [&str; 2] = ["textureAtomicMax", "textureAtomicMin"];

/// subgroup の 21 語と、語が要る集合の鍵。
const SUBGROUP_WORDS: [(&str, &str); 21] = [
    ("subgroupAll", KEY_VOTE),
    ("subgroupAny", KEY_VOTE),
    ("subgroupAdd", KEY_ARITHMETIC),
    ("subgroupMul", KEY_ARITHMETIC),
    ("subgroupMin", KEY_ARITHMETIC),
    ("subgroupMax", KEY_ARITHMETIC),
    ("subgroupAnd", KEY_ARITHMETIC),
    ("subgroupOr", KEY_ARITHMETIC),
    ("subgroupXor", KEY_ARITHMETIC),
    ("subgroupInclusiveAdd", KEY_ARITHMETIC),
    ("subgroupInclusiveMul", KEY_ARITHMETIC),
    ("subgroupExclusiveAdd", KEY_ARITHMETIC),
    ("subgroupExclusiveMul", KEY_ARITHMETIC),
    ("subgroupBallot", KEY_BALLOT),
    ("subgroupBroadcast", KEY_BALLOT),
    ("subgroupBroadcastFirst", KEY_BALLOT),
    ("subgroupShuffle", KEY_SHUFFLE),
    ("subgroupShuffleXor", KEY_SHUFFLE),
    ("subgroupShuffleUp", KEY_SHUFFLE_RELATIVE),
    ("subgroupShuffleDown", KEY_SHUFFLE_RELATIVE),
    ("subgroupBarrier", KEY_BASIC),
];

const QUAD_WORDS: [&str; 4] = [
    "quadBroadcast",
    "quadSwapX",
    "quadSwapY",
    "quadSwapDiagonal",
];

const STORAGE_RW: AddressSpace = AddressSpace::Storage(AccessMode::ReadWrite);

/// `Storage` をアクセスの 3 値に分けた全 11 通り。
const ALL_SPACES: [AddressSpace; 11] = [
    AddressSpace::Function,
    AddressSpace::Private,
    AddressSpace::Uniform,
    AddressSpace::Storage(AccessMode::Read),
    AddressSpace::Storage(AccessMode::Write),
    AddressSpace::Storage(AccessMode::ReadWrite),
    AddressSpace::Workgroup,
    AddressSpace::Immediate,
    AddressSpace::TaskPayload,
    AddressSpace::RayPayload,
    AddressSpace::IncomingRayPayload,
];

const ALL_ACCESSES: [StorageTextureAccess; 4] = [
    StorageTextureAccess::WriteOnly,
    StorageTextureAccess::ReadOnly,
    StorageTextureAccess::ReadWrite,
    StorageTextureAccess::Atomic,
];

const NON_ATOMIC_SCALARS: [WgslScalar; 5] = [
    WgslScalar::Bool,
    WgslScalar::F16,
    WgslScalar::F64,
    WgslScalar::I16,
    WgslScalar::U16,
];

fn level(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: None,
        evidence: None,
    }
}

/// 表に無い鍵が `default` を返す表。
fn table_at(default: CapabilityLevel) -> CapabilityTable {
    CapabilityTable::new().with_default(level(default))
}

fn set(table: CapabilityTable, key: &'static str, value: CapabilityLevel) -> CapabilityTable {
    table.with(FeatureId(key), level(value))
}

fn ids(keys: &[&'static str]) -> Vec<FeatureId> {
    keys.iter().map(|key| FeatureId(key)).collect()
}

/// `feature:` だけを外した鍵の名前（拒否の文言に載る形）。
fn short(key: &str) -> &str {
    key.strip_prefix("feature:").unwrap_or(key)
}

/// 能力の不足の拒否。`detail` は `<名前>=<段階>` を `, ` でつないだ並び。
fn unsupported(word: &str, detail: &str) -> Outcome {
    Err(format!(
        "language item not supported by device: {word}: {detail}"
    ))
}

/// 鍵がどれも `S0` で足りないときの拒否。
fn lacks(word: &str, keys: &[&str]) -> Outcome {
    let detail: Vec<String> = keys
        .iter()
        .map(|key| format!("{}=S0", short(key)))
        .collect();
    unsupported(word, &detail.join(", "))
}

fn flatten<T>(result: Result<T, ContractError>) -> Result<T, String> {
    match result {
        Ok(value) => Ok(value),
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl");
            Err(reason)
        }
        Err(other) => panic!("{other:?}"),
    }
}

fn read_keys(log: &StepLog) -> Vec<FeatureId> {
    log.steps()
        .into_iter()
        .map(|step| match step {
            Step::ReadFeature(feature) => feature,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// `table` で照らし、結果と引いた鍵の並びを返す。
fn probe(call: &BuiltinCall<'_>, table: CapabilityTable) -> (Outcome, Vec<FeatureId>) {
    let log = Arc::new(StepLog::new());
    let table = table.with_log(Arc::clone(&log));
    let result = check_builtin_function(call, &EnabledExtensions::default(), &table);
    (flatten(result), read_keys(&log))
}

fn expect(
    call: &BuiltinCall<'_>,
    table: CapabilityTable,
    outcome: Outcome,
    keys: &[&'static str],
    note: &str,
) {
    let (got, read) = probe(call, table);
    assert_eq!(got, outcome, "{call:?} {note}");
    assert_eq!(read, ids(keys), "{call:?} {note}");
}

fn atomic_call(
    word: &str,
    scalar: WgslScalar,
    space: AddressSpace,
    result_used: bool,
    stages: ShaderStageSet,
) -> BuiltinCall<'_> {
    BuiltinCall::new(word, stages).with_operand(BuiltinOperand::AtomicPointer {
        scalar,
        space,
        result_used,
    })
}

fn storage_call(
    word: &str,
    format: TextureFormat,
    access: StorageTextureAccess,
    stages: ShaderStageSet,
) -> BuiltinCall<'_> {
    BuiltinCall::new(word, stages).with_operand(BuiltinOperand::StorageTexture { format, access })
}

/// atomic の空間だけで決まる拒否の規則。通る空間は `None`。
fn space_rule(space: AddressSpace) -> Option<&'static str> {
    match space {
        AddressSpace::Storage(AccessMode::ReadWrite) | AddressSpace::Workgroup => None,
        AddressSpace::Storage(_) => Some("access mode"),
        _ => Some("address space"),
    }
}

/// 書き込みの鍵を要る 18 語（atomic 11・テクスチャの atomic 6・`textureStore`）。
fn write_words() -> Vec<&'static str> {
    let mut words: Vec<&'static str> = Vec::new();
    words.extend(ATOMIC_WORDS);
    words.extend(TEXTURE_ATOMIC_WORDS);
    words.push("textureStore");
    words
}

/// 書き込みの鍵の試験の入力と、語の機能の鍵。`Storage(ReadWrite)` の `I32` か `R32Uint` を使う。
fn write_case(
    word: &'static str,
    stages: ShaderStageSet,
) -> (BuiltinCall<'static>, Vec<&'static str>) {
    if word == "textureStore" {
        let call = storage_call(
            word,
            TextureFormat::R32Uint,
            StorageTextureAccess::WriteOnly,
            stages,
        );
        (call, Vec::new())
    } else if TEXTURE_ATOMIC_WORDS.contains(&word) {
        let call = storage_call(
            word,
            TextureFormat::R32Uint,
            StorageTextureAccess::Atomic,
            stages,
        );
        (call, vec![KEY_TEXTURE_ATOMIC])
    } else {
        (
            atomic_call(word, WgslScalar::I32, STORAGE_RW, false, stages),
            Vec::new(),
        )
    }
}

/// `sequence` の鍵をこの順に引いて通ること、どの 1 つを `S0` にしても、その鍵まで引いて拒むことを照らす。
fn expect_sequence(
    word: &str,
    call: &BuiltinCall<'_>,
    sequence: &[&'static str],
    accepted: BuiltinAcceptance,
) {
    expect(call, table_at(S2), Ok(accepted), sequence, "all present");
    for (index, key) in sequence.iter().enumerate() {
        expect(
            call,
            set(table_at(S2), key, S0),
            lacks(word, &[key]),
            &sequence[..=index],
            key,
        );
    }
}

// TASK-1624（ART-117）: 32 ビットの atomic は `Storage(ReadWrite)` と `Workgroup` だけ通り、能力を引かない。
#[test]
fn atomic_32_bit_words_pass_only_in_read_write_storage_and_workgroup() {
    assert_eq!(ATOMIC_WORDS.len(), 11);
    assert_eq!(ALL_SPACES.len(), 11);
    for word in ATOMIC_WORDS {
        for scalar in [WgslScalar::I32, WgslScalar::U32] {
            for space in ALL_SPACES {
                let call = atomic_call(word, scalar, space, false, ShaderStageSet::COMPUTE);
                let expected = match space_rule(space) {
                    None => Ok(BuiltinAcceptance::Accepted),
                    Some(name) => rule(word, name),
                };
                expect(
                    &call,
                    table_at(S0),
                    expected,
                    &[],
                    &format!("{scalar:?} {space:?}"),
                );
            }
        }
    }
}

// TASK-1624（ART-117・ART-118）: 書き込みの鍵は、頂点なら頂点の鍵、fragment なら fragment の鍵だけを要る。
#[test]
fn write_keys_apply_to_vertex_and_fragment_only() {
    let words = write_words();
    assert_eq!(words.len(), 18);
    for word in words {
        for stages in ALL_STAGES {
            for (vertex_on, fragment_on) in
                [(true, true), (true, false), (false, true), (false, false)]
            {
                let (call, mut keys) = write_case(word, stages);
                let mut table = table_at(S2);
                if !vertex_on {
                    table = set(table, KEY_VERTEX_WRITE, S0);
                }
                if !fragment_on {
                    table = set(table, KEY_FRAGMENT_WRITE, S0);
                }
                let expected = if stages == ShaderStageSet::VERTEX {
                    keys.push(KEY_VERTEX_WRITE);
                    if vertex_on {
                        Ok(BuiltinAcceptance::Accepted)
                    } else {
                        lacks(word, &[KEY_VERTEX_WRITE])
                    }
                } else if stages == ShaderStageSet::FRAGMENT {
                    keys.push(KEY_FRAGMENT_WRITE);
                    if fragment_on {
                        Ok(BuiltinAcceptance::Accepted)
                    } else {
                        lacks(word, &[KEY_FRAGMENT_WRITE])
                    }
                } else {
                    Ok(BuiltinAcceptance::Accepted)
                };
                let note = format!("{stages:?} vertex={vertex_on} fragment={fragment_on}");
                expect(&call, table, expected, &keys, &note);
            }
        }
    }
}

// TASK-1624（ART-117・ART-118）: 鍵は語の機能、頂点、fragment の順に引き、最初の不足で止まる。
#[test]
fn write_keys_follow_the_word_key_and_stop_at_the_first_shortfall() {
    let both = ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT;
    for word in write_words() {
        let (call, main) = write_case(word, both);
        let with = |vertex: CapabilityLevel, fragment: CapabilityLevel| {
            set(
                set(table_at(S2), KEY_VERTEX_WRITE, vertex),
                KEY_FRAGMENT_WRITE,
                fragment,
            )
        };
        let mut keys = main.clone();
        keys.push(KEY_VERTEX_WRITE);
        expect(
            &call,
            with(S0, S0),
            lacks(word, &[KEY_VERTEX_WRITE]),
            &keys,
            "both short",
        );
        keys.push(KEY_FRAGMENT_WRITE);
        expect(
            &call,
            with(S2, S0),
            lacks(word, &[KEY_FRAGMENT_WRITE]),
            &keys,
            "fragment short",
        );
        expect(
            &call,
            with(S2, S2),
            Ok(BuiltinAcceptance::Accepted),
            &keys,
            "all present",
        );
    }
    let cases: [(&str, BuiltinCall<'_>, &'static str); 3] = [
        (
            "atomicAdd",
            atomic_call("atomicAdd", WgslScalar::F32, STORAGE_RW, false, both),
            KEY_FLOAT32,
        ),
        (
            "atomicAdd",
            atomic_call("atomicAdd", WgslScalar::U64, STORAGE_RW, false, both),
            KEY_INT64_ALL_OPS,
        ),
        (
            "textureAtomicAdd",
            storage_call(
                "textureAtomicAdd",
                TextureFormat::R32Uint,
                StorageTextureAccess::Atomic,
                both,
            ),
            KEY_TEXTURE_ATOMIC,
        ),
    ];
    for (word, call, key) in cases {
        let short_table = set(
            set(set(table_at(S2), key, S0), KEY_VERTEX_WRITE, S0),
            KEY_FRAGMENT_WRITE,
            S0,
        );
        expect(
            &call,
            short_table,
            lacks(word, &[key]),
            &[key],
            "word key short",
        );
        expect(
            &call,
            table_at(S2),
            Ok(BuiltinAcceptance::Accepted),
            &[key, KEY_VERTEX_WRITE, KEY_FRAGMENT_WRITE],
            "all present",
        );
    }
}

// TASK-1624（ART-118）: `textureStore` は `WriteOnly` と `ReadWrite` だけ通り、ほかのアクセスはどの段でも `access mode`。
#[test]
fn texture_store_accepts_only_write_access() {
    let formats = [
        TextureFormat::R32Uint,
        TextureFormat::Rgba8Unorm,
        TextureFormat::R64Uint,
    ];
    for format in formats {
        for access in ALL_ACCESSES {
            let writable = matches!(
                access,
                StorageTextureAccess::WriteOnly | StorageTextureAccess::ReadWrite
            );
            let note = format!("{format:?} {access:?}");
            if writable {
                let call = storage_call("textureStore", format, access, ShaderStageSet::COMPUTE);
                let expected = Ok(BuiltinAcceptance::Accepted);
                expect(&call, table_at(S0), expected, &[], &note);
                continue;
            }
            for stages in ALL_STAGES {
                let call = storage_call("textureStore", format, access, stages);
                let expected = rule("textureStore", "access mode");
                expect(
                    &call,
                    table_at(S2),
                    expected,
                    &[],
                    &format!("{note} {stages:?}"),
                );
            }
        }
    }
}

// TASK-1624（ART-117）: `Workgroup` の atomic は compute 系だけ通り、ほかの段は全機能があっても `stage`。
#[test]
fn workgroup_atomics_are_compute_family_only() {
    let compute_vertex = ShaderStageSet::COMPUTE | ShaderStageSet::VERTEX;
    let compute_family = ShaderStageSet::COMPUTE | ShaderStageSet::TASK | ShaderStageSet::MESH;
    for word in ATOMIC_WORDS {
        for scalar in [WgslScalar::I32, WgslScalar::U32] {
            let accepted = Ok(BuiltinAcceptance::Accepted);
            for stages in ALL_STAGES {
                let call = atomic_call(word, scalar, AddressSpace::Workgroup, false, stages);
                let expected = if COMPUTE_FAMILY.contains(&stages) {
                    accepted.clone()
                } else {
                    rule(word, "stage")
                };
                expect(&call, table_at(S2), expected, &[], &format!("{stages:?}"));
            }
            for (stages, expected) in [
                (ShaderStageSet::NONE, accepted.clone()),
                (compute_family, accepted.clone()),
                (compute_vertex, rule(word, "stage")),
            ] {
                let call = atomic_call(word, scalar, AddressSpace::Workgroup, false, stages);
                expect(&call, table_at(S2), expected, &[], &format!("{stages:?}"));
            }
        }
    }
}

// TASK-1624（ART-117）: 64 ビットの min と max は storage で戻り値を使わないときだけ、どちらか 1 つの機能で通る。
#[test]
fn atomic_64_bit_words_need_the_matching_features() {
    for word in ATOMIC_WORDS {
        for scalar in [WgslScalar::I64, WgslScalar::U64] {
            for space in [STORAGE_RW, AddressSpace::Workgroup] {
                for result_used in [false, true] {
                    for (min_max_on, all_ops_on) in
                        [(true, true), (true, false), (false, true), (false, false)]
                    {
                        let call =
                            atomic_call(word, scalar, space, result_used, ShaderStageSet::COMPUTE);
                        let mut table = table_at(S0);
                        if min_max_on {
                            table = set(table, KEY_INT64_MIN_MAX, S2);
                        }
                        if all_ops_on {
                            table = set(table, KEY_INT64_ALL_OPS, S2);
                        }
                        let relaxed = ATOMIC_MIN_MAX_WORDS.contains(&word)
                            && space == STORAGE_RW
                            && !result_used;
                        let (expected, keys) = if relaxed {
                            let keys = if min_max_on {
                                vec![KEY_INT64_MIN_MAX]
                            } else {
                                vec![KEY_INT64_MIN_MAX, KEY_INT64_ALL_OPS]
                            };
                            let expected = if min_max_on || all_ops_on {
                                Ok(BuiltinAcceptance::Accepted)
                            } else {
                                lacks(word, &[KEY_INT64_MIN_MAX, KEY_INT64_ALL_OPS])
                            };
                            (expected, keys)
                        } else {
                            let expected = if all_ops_on {
                                Ok(BuiltinAcceptance::Accepted)
                            } else {
                                lacks(word, &[KEY_INT64_ALL_OPS])
                            };
                            (expected, vec![KEY_INT64_ALL_OPS])
                        };
                        let note = format!(
                            "{scalar:?} {space:?} used={result_used} min_max={min_max_on} all_ops={all_ops_on}"
                        );
                        expect(&call, table, expected, &keys, &note);
                    }
                }
            }
        }
    }
}

// TASK-1624（ART-117）: `f32` の atomic は add・sub・exchange の `Storage(ReadWrite)` だけが通り、機能を要る。
#[test]
fn atomic_f32_words_pass_only_for_three_words_in_storage() {
    for word in ATOMIC_WORDS {
        for space in [STORAGE_RW, AddressSpace::Workgroup] {
            for feature_on in [true, false] {
                let call =
                    atomic_call(word, WgslScalar::F32, space, false, ShaderStageSet::COMPUTE);
                let table = if feature_on {
                    set(table_at(S0), KEY_FLOAT32, S2)
                } else {
                    table_at(S0)
                };
                let (expected, keys): (Outcome, &[&'static str]) =
                    if !ATOMIC_FLOAT_WORDS.contains(&word) {
                        (rule(word, "operand"), &[])
                    } else if space == AddressSpace::Workgroup {
                        (rule(word, "address space"), &[])
                    } else if feature_on {
                        (Ok(BuiltinAcceptance::Accepted), &[KEY_FLOAT32])
                    } else {
                        (lacks(word, &[KEY_FLOAT32]), &[KEY_FLOAT32])
                    };
                expect(
                    &call,
                    table,
                    expected,
                    keys,
                    &format!("{space:?} on={feature_on}"),
                );
            }
        }
    }
}

// TASK-1624（ART-117）: 32 ビット・64 ビット・`f32` 以外の数値型は空間に依らず `operand`。
#[test]
fn atomic_other_scalars_are_operand_errors() {
    for word in ATOMIC_WORDS {
        for scalar in NON_ATOMIC_SCALARS {
            for space in ALL_SPACES {
                let call = atomic_call(word, scalar, space, false, ShaderStageSet::COMPUTE);
                let note = format!("{scalar:?} {space:?}");
                expect(&call, table_at(S2), rule(word, "operand"), &[], &note);
            }
        }
    }
}

// TASK-1624（ART-117）: テクスチャの atomic は形式、アクセスの順に照らし、形式ごとの機能だけを引く。
#[test]
fn texture_atomics_follow_format_then_access() {
    assert_eq!(TEXTURE_ATOMIC_WORDS.len(), 6);
    let formats = [
        TextureFormat::R32Sint,
        TextureFormat::R32Uint,
        TextureFormat::R64Uint,
        TextureFormat::Rgba8Unorm,
    ];
    for word in TEXTURE_ATOMIC_WORDS {
        let wide = TEXTURE_ATOMIC_WIDE_WORDS.contains(&word);
        for format in formats {
            for access in ALL_ACCESSES {
                let call = storage_call(word, format, access, ShaderStageSet::COMPUTE);
                let key = match format {
                    TextureFormat::R32Sint | TextureFormat::R32Uint => Some(KEY_TEXTURE_ATOMIC),
                    TextureFormat::R64Uint if wide => Some(KEY_TEXTURE_INT64),
                    _ => None,
                };
                let note = format!("{format:?} {access:?}");
                let Some(key) = key else {
                    expect(&call, table_at(S2), rule(word, "operand"), &[], &note);
                    continue;
                };
                if access != StorageTextureAccess::Atomic {
                    expect(&call, table_at(S2), rule(word, "access mode"), &[], &note);
                    continue;
                }
                let accepted = Ok(BuiltinAcceptance::Accepted);
                expect(&call, table_at(S2), accepted, &[key], &note);
                expect(&call, table_at(S0), lacks(word, &[key]), &[key], &note);
            }
        }
    }
}

// TASK-1624（ART-117）: `atomic<T>` の型は数値型、空間、機能の順に照らし、書き込みの鍵を引かない。
#[test]
fn atomic_types_follow_scalar_then_space_then_features() {
    let scalars: [(WgslScalar, &str); 10] = [
        (WgslScalar::Bool, "atomic<bool>"),
        (WgslScalar::I32, "atomic<i32>"),
        (WgslScalar::U32, "atomic<u32>"),
        (WgslScalar::F32, "atomic<f32>"),
        (WgslScalar::F16, "atomic<f16>"),
        (WgslScalar::F64, "atomic<f64>"),
        (WgslScalar::I16, "atomic<i16>"),
        (WgslScalar::U16, "atomic<u16>"),
        (WgslScalar::I64, "atomic<i64>"),
        (WgslScalar::U64, "atomic<u64>"),
    ];
    let tables: [(&str, TableBuilder); 4] = [
        ("all", || table_at(S2)),
        ("none", || table_at(S0)),
        ("min_max", || set(table_at(S0), KEY_INT64_MIN_MAX, S2)),
        ("all_ops", || set(table_at(S0), KEY_INT64_ALL_OPS, S2)),
    ];
    for (scalar, word) in scalars {
        for space in ALL_SPACES {
            for (name, build) in tables {
                let log = Arc::new(StepLog::new());
                let table = build().with_log(Arc::clone(&log));
                let got = flatten(check_atomic_type(scalar, space, None, &table));
                let note = format!("{word} {space:?} {name}");
                let on = |key: &str| {
                    key == KEY_INT64_MIN_MAX && matches!(name, "all" | "min_max")
                        || key == KEY_INT64_ALL_OPS && matches!(name, "all" | "all_ops")
                };
                let (expected, keys): (Result<(), String>, Vec<&'static str>) = match scalar {
                    WgslScalar::I32 | WgslScalar::U32 => match space_rule(space) {
                        None => (Ok(()), vec![]),
                        Some(rule_name) => (rule_err(word, rule_name), vec![]),
                    },
                    WgslScalar::I64 | WgslScalar::U64 => match space_rule(space) {
                        Some(rule_name) => (rule_err(word, rule_name), vec![]),
                        None if on(KEY_INT64_MIN_MAX) => (Ok(()), vec![KEY_INT64_MIN_MAX]),
                        None if on(KEY_INT64_ALL_OPS) => {
                            (Ok(()), vec![KEY_INT64_MIN_MAX, KEY_INT64_ALL_OPS])
                        }
                        None => (
                            unsupported(
                                word,
                                "SHADER_INT64_ATOMIC_MIN_MAX=S0, SHADER_INT64_ATOMIC_ALL_OPS=S0",
                            )
                            .map(|_| ()),
                            vec![KEY_INT64_MIN_MAX, KEY_INT64_ALL_OPS],
                        ),
                    },
                    WgslScalar::F32 => match space {
                        AddressSpace::Storage(AccessMode::ReadWrite) if name == "all" => {
                            (Ok(()), vec![KEY_FLOAT32])
                        }
                        AddressSpace::Storage(AccessMode::ReadWrite) => (
                            unsupported(word, "SHADER_FLOAT32_ATOMIC=S0").map(|_| ()),
                            vec![KEY_FLOAT32],
                        ),
                        AddressSpace::Workgroup => (rule_err(word, "address space"), vec![]),
                        _ => match space_rule(space) {
                            Some(rule_name) => (rule_err(word, rule_name), vec![]),
                            None => unreachable!(),
                        },
                    },
                    _ => (rule_err(word, "operand"), vec![]),
                };
                assert_eq!(got, expected, "{note}");
                assert_eq!(read_keys(&log), ids(&keys), "{note}");
            }
        }
    }
}

fn rule_err(word: &str, name: &str) -> Result<(), String> {
    rule(word, name).map(|_| ())
}

// TASK-1624（ART-121）: subgroup の 21 語は、要る鍵を順に引いて通り、欠けた鍵の名前で拒む。
#[test]
fn subgroup_words_need_their_keys_in_order() {
    assert_eq!(SUBGROUP_WORDS.len(), 21);
    for (word, set_key) in SUBGROUP_WORDS {
        let barrier = word == "subgroupBarrier";
        let mut needs = vec![KEY_SUBGROUP, set_key];
        if barrier {
            needs = vec![KEY_SUBGROUP, KEY_SUBGROUP_BARRIER, set_key];
        }
        let accepted = if barrier {
            BuiltinAcceptance::RequiresUniformControlFlow
        } else {
            BuiltinAcceptance::Accepted
        };
        for stages in ALL_STAGES {
            let call = BuiltinCall::new(word, stages);
            if COMPUTE_FAMILY.contains(&stages) {
                expect_sequence(word, &call, &needs, accepted);
            } else if stages == ShaderStageSet::VERTEX && !barrier {
                let mut with_vertex = needs.clone();
                with_vertex.push(KEY_SUBGROUP_VERTEX);
                expect_sequence(word, &call, &with_vertex, accepted);
            } else {
                expect(
                    &call,
                    table_at(S2),
                    rule(word, "stage"),
                    &[],
                    &format!("{stages:?}"),
                );
            }
        }
    }
}

// TASK-1624（ART-122）: quad の 4 語は compute 系だけで、`SUBGROUP`、集合の鍵の順に引く。
#[test]
fn quad_words_need_their_keys_in_compute_family() {
    for word in QUAD_WORDS {
        for stages in ALL_STAGES {
            let call = BuiltinCall::new(word, stages);
            if COMPUTE_FAMILY.contains(&stages) {
                let needs = [KEY_SUBGROUP, KEY_QUAD];
                expect_sequence(word, &call, &needs, BuiltinAcceptance::Accepted);
            } else {
                expect(
                    &call,
                    table_at(S2),
                    rule(word, "stage"),
                    &[],
                    &format!("{stages:?}"),
                );
            }
        }
    }
}

// TASK-1624（ART-121）: 集合の鍵に行が無いと `Unsupported(UnknownFeature)` の拒否になる。
#[test]
fn subgroup_set_keys_without_rows_are_unknown_features() {
    let listed = |keys: &[&'static str]| {
        keys.iter().fold(
            CapabilityTable::new().with_default(UNLISTED_FEATURE_QUERY),
            |table, key| set(table, key, S2),
        )
    };
    for (word, set_key) in SUBGROUP_WORDS {
        let call = BuiltinCall::new(word, ShaderStageSet::COMPUTE);
        if word == "subgroupBarrier" {
            let detail = "SUBGROUP_BARRIER=Unsupported(UnknownFeature)";
            let table = listed(&[KEY_SUBGROUP]);
            let keys = [KEY_SUBGROUP, KEY_SUBGROUP_BARRIER];
            expect(
                &call,
                table,
                unsupported(word, detail),
                &keys,
                "barrier key",
            );
            let detail = "SUBGROUP.BASIC=Unsupported(UnknownFeature)";
            let table = listed(&[KEY_SUBGROUP, KEY_SUBGROUP_BARRIER]);
            let keys = [KEY_SUBGROUP, KEY_SUBGROUP_BARRIER, KEY_BASIC];
            expect(&call, table, unsupported(word, detail), &keys, "basic set");
        } else {
            let detail = format!("{}=Unsupported(UnknownFeature)", short(set_key));
            let table = listed(&[KEY_SUBGROUP]);
            let keys = [KEY_SUBGROUP, set_key];
            expect(&call, table, unsupported(word, &detail), &keys, "set key");
        }
    }
}

// TASK-1624（ART-121）: 頂点の鍵は、頂点を含む呼び出しの 20 語だけが要り、compute では引かない。
#[test]
fn subgroup_vertex_key_is_needed_only_when_vertex_is_included() {
    let compute_vertex = ShaderStageSet::COMPUTE | ShaderStageSet::VERTEX;
    for (word, set_key) in SUBGROUP_WORDS {
        if word == "subgroupBarrier" {
            for stages in [ShaderStageSet::VERTEX, compute_vertex] {
                let call = BuiltinCall::new(word, stages);
                expect(
                    &call,
                    table_at(S2),
                    rule(word, "stage"),
                    &[],
                    &format!("{stages:?}"),
                );
            }
            continue;
        }
        let needs = [KEY_SUBGROUP, set_key];
        let with_vertex = [KEY_SUBGROUP, set_key, KEY_SUBGROUP_VERTEX];
        let off = set(table_at(S2), KEY_SUBGROUP_VERTEX, S0);
        let accepted = Ok(BuiltinAcceptance::Accepted);
        for stages in [ShaderStageSet::VERTEX, compute_vertex] {
            let call = BuiltinCall::new(word, stages);
            let note = format!("{stages:?}");
            let missing = lacks(word, &[KEY_SUBGROUP_VERTEX]);
            expect(&call, off.clone(), missing, &with_vertex, &note);
            expect(&call, table_at(S2), accepted.clone(), &with_vertex, &note);
        }
        let call = BuiltinCall::new(word, ShaderStageSet::COMPUTE);
        expect(&call, off, accepted, &needs, "compute");
    }
    for word in QUAD_WORDS {
        let call = BuiltinCall::new(word, ShaderStageSet::VERTEX);
        expect(&call, table_at(S2), rule(word, "stage"), &[], word);
    }
}

// TASK-1624（ART-121・ART-122）: fragment を含む呼び出しは、全機能があっても subgroup と quad の 25 語を `stage` で拒む。
#[test]
fn fragment_rejects_subgroup_and_quad_words() {
    let mut words: Vec<&str> = SUBGROUP_WORDS.iter().map(|(word, _)| *word).collect();
    words.extend(QUAD_WORDS);
    assert_eq!(words.len(), 25);
    let compute_fragment = ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT;
    for word in words {
        for stages in [ShaderStageSet::FRAGMENT, compute_fragment] {
            let call = BuiltinCall::new(word, stages);
            expect(
                &call,
                table_at(S2),
                rule(word, "stage"),
                &[],
                &format!("{stages:?}"),
            );
        }
    }
}
