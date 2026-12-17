//! 組み込み関数の名前と使われ方の組を受理表に照らす入口（TASK-1624）。feature `wgsl` の裏。
//!
//! 入力は語・届くステージ・引数の種別・定数式の文脈の組と、`enable` の宣言の集合・能力。
//! 名前解決も型検査もせず、状態・ファイル・背後実装に触れない純粋関数で、panic しない。
//! 能力は、宣言・ステージ・引数の規則を全部通った後にだけ問い合わせる。
//! 型の綴りを照らす `check_atomic_type`・`check_ray_struct_type`・`check_cooperative_matrix_type` も持つ。

use super::acceptance::{
    AccessMode, AddressSpace, EnabledExtensions, Rule, WgslScalar, capability_insufficient,
    missing_declaration, not_accepted, not_recognized, rule_violation,
};
use super::extensions::first_satisfied;
use crate::binding::ShaderStageSet;
use crate::capability::{Capabilities, FeatureId};
use crate::compile_diagnostic::DiagnosticLocation;
use crate::downlevel_key::DOWNLEVEL_FRAGMENT_WRITABLE_STORAGE;
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN,
    FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
    FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SHADER_INT64_ATOMIC_ALL_OPS,
    FEATURE_SHADER_INT64_ATOMIC_MIN_MAX, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER,
    FEATURE_SUBGROUP_VERTEX, FEATURE_TEXTURE_ATOMIC, FEATURE_TEXTURE_INT64_ATOMIC,
    FEATURE_VERTEX_WRITABLE_STORAGE,
};
use crate::texture::StorageTextureAccess;
use crate::texture_format::TextureFormat;

/// 組み込み関数の引数の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BuiltinOperand {
    /// 数値型の引数（微分の引数の成分）。
    Scalar(WgslScalar),
    /// atomic へのポインタ。
    AtomicPointer {
        /// 要素の数値型。
        scalar: WgslScalar,
        /// ポインタのアドレス空間。
        space: AddressSpace,
        /// 戻り値を使うか。
        result_used: bool,
    },
    /// storage texture。
    StorageTexture {
        /// テクスチャの形式。
        format: TextureFormat,
        /// アクセス。
        access: StorageTextureAccess,
    },
    /// ポインタ。
    Pointer {
        /// ポインタのアドレス空間。
        space: AddressSpace,
    },
}

/// 受理表に照らす 1 回の呼び出しの記述。
///
/// `stages` は、語を含む関数が届く入口点のステージの和。
#[derive(Debug, Clone, Copy)]
pub struct BuiltinCall<'a> {
    name: &'a str,
    stages: ShaderStageSet,
    operand: Option<BuiltinOperand>,
    const_expression: bool,
    location: Option<DiagnosticLocation>,
}

impl<'a> BuiltinCall<'a> {
    /// 語と届くステージの和から作る。引数の種別・定数式・位置は持たない。
    pub const fn new(name: &'a str, stages: ShaderStageSet) -> Self {
        Self {
            name,
            stages,
            operand: None,
            const_expression: false,
            location: None,
        }
    }

    /// 引数の種別を付ける。
    pub const fn with_operand(mut self, operand: BuiltinOperand) -> Self {
        self.operand = Some(operand);
        self
    }

    /// 呼び出しが定数式の文脈にあることを示す。
    pub const fn in_const_expression(mut self) -> Self {
        self.const_expression = true;
        self
    }

    /// 拒否の文言の前に付ける位置を指定する。
    pub const fn at(mut self, location: DiagnosticLocation) -> Self {
        self.location = Some(location);
        self
    }
}

/// 受理の結果。
///
/// 受け付けたことを示すのは `Accepted` だけ。`RequiresUniformControlFlow` は、
/// 呼び手が制御流の一様性を確かめるまで受け付けたと扱わない。`Ok` であることだけで受理と読まない。
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BuiltinAcceptance {
    /// 受け付けた。
    Accepted,
    /// 一様な制御流の確かめが要る。確かめるまで受け付けたと扱わない。
    RequiresUniformControlFlow,
}

/// 語を含む関数が届くステージの条件。
#[derive(Clone, Copy)]
enum StageKind {
    All,
    FragmentOnly,
    ComputeFamily,
    ComputeOnly,
    ComputeFamilyOrVertex,
}

impl StageKind {
    /// 許すステージの集合。
    fn allowed(self) -> ShaderStageSet {
        match self {
            Self::All => {
                ShaderStageSet::VERTEX
                    | ShaderStageSet::FRAGMENT
                    | ShaderStageSet::COMPUTE
                    | ShaderStageSet::TASK
                    | ShaderStageSet::MESH
                    | ShaderStageSet::RAY_GENERATION
                    | ShaderStageSet::ANY_HIT
                    | ShaderStageSet::CLOSEST_HIT
                    | ShaderStageSet::MISS
            }
            Self::FragmentOnly => ShaderStageSet::FRAGMENT,
            Self::ComputeFamily => {
                ShaderStageSet::COMPUTE | ShaderStageSet::TASK | ShaderStageSet::MESH
            }
            Self::ComputeOnly => ShaderStageSet::COMPUTE,
            Self::ComputeFamilyOrVertex => {
                ShaderStageSet::COMPUTE
                    | ShaderStageSet::TASK
                    | ShaderStageSet::MESH
                    | ShaderStageSet::VERTEX
            }
        }
    }
}

/// 要る引数の種別。
#[derive(Clone, Copy)]
enum OperandKind {
    NotAllowed,
    ScalarF32,
    WorkgroupPointer,
    AtomicMinMax,
    AtomicFloat,
    AtomicOther,
    StorageWrite,
    TextureAtomicWide,
    TextureAtomicNarrow,
}

/// 能力の要件。`groups` は順に照らし、組の中はどれか 1 つが `S2` 以上ならよい。
/// `by_stage` は届く段が含むときだけ、`groups` に続けて照らす。
#[derive(Clone, Copy)]
struct Needs {
    groups: &'static [&'static [FeatureId]],
    by_stage: &'static [(ShaderStageSet, FeatureId)],
}

/// 表の 1 行。語の並びが同じ規則を共有する。`outcome` が `None` の語はどの組でも拒む。
struct Row {
    names: &'static [&'static str],
    in_const: bool,
    stages: StageKind,
    operand: OperandKind,
    outcome: Option<BuiltinAcceptance>,
    enable: Option<&'static str>,
    needs: Needs,
}

const NO_NEEDS: Needs = Needs {
    groups: &[],
    by_stage: &[],
};
/// 書き込みを許さない段で storage を見せるための鍵。頂点・fragment の順。
const WRITE_KEYS: &[(ShaderStageSet, FeatureId)] = &[
    (ShaderStageSet::VERTEX, FEATURE_VERTEX_WRITABLE_STORAGE),
    (
        ShaderStageSet::FRAGMENT,
        DOWNLEVEL_FRAGMENT_WRITABLE_STORAGE,
    ),
];
const WRITE_ONLY: Needs = Needs {
    groups: &[],
    by_stage: WRITE_KEYS,
};
const INT64_MIN_MAX: &[FeatureId] = &[
    FEATURE_SHADER_INT64_ATOMIC_MIN_MAX,
    FEATURE_SHADER_INT64_ATOMIC_ALL_OPS,
];
const INT64_MIN_MAX_STORAGE: Needs = Needs {
    groups: &[INT64_MIN_MAX],
    by_stage: WRITE_KEYS,
};
const INT64_ALL_STORAGE: Needs = Needs {
    groups: &[&[FEATURE_SHADER_INT64_ATOMIC_ALL_OPS]],
    by_stage: WRITE_KEYS,
};
const INT64_ALL_WORKGROUP: Needs = Needs {
    groups: &[&[FEATURE_SHADER_INT64_ATOMIC_ALL_OPS]],
    by_stage: &[],
};
const FLOAT32_STORAGE: Needs = Needs {
    groups: &[&[FEATURE_SHADER_FLOAT32_ATOMIC]],
    by_stage: WRITE_KEYS,
};
const INT64_TYPE: Needs = Needs {
    groups: &[INT64_MIN_MAX],
    by_stage: &[],
};
const FLOAT32_TYPE: Needs = Needs {
    groups: &[&[FEATURE_SHADER_FLOAT32_ATOMIC]],
    by_stage: &[],
};
const TEXTURE_ATOMIC_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_TEXTURE_ATOMIC]],
    by_stage: WRITE_KEYS,
};
const TEXTURE_INT64_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_TEXTURE_INT64_ATOMIC]],
    by_stage: WRITE_KEYS,
};

/// subgroup の集合の鍵（`feature:SUBGROUP` の下の細目）。
const KEY_SUBGROUP_BASIC: FeatureId = FeatureId("feature:SUBGROUP.BASIC");
const KEY_SUBGROUP_VOTE: FeatureId = FeatureId("feature:SUBGROUP.VOTE");
const KEY_SUBGROUP_ARITHMETIC: FeatureId = FeatureId("feature:SUBGROUP.ARITHMETIC");
const KEY_SUBGROUP_BALLOT: FeatureId = FeatureId("feature:SUBGROUP.BALLOT");
const KEY_SUBGROUP_SHUFFLE: FeatureId = FeatureId("feature:SUBGROUP.SHUFFLE");
const KEY_SUBGROUP_SHUFFLE_RELATIVE: FeatureId = FeatureId("feature:SUBGROUP.SHUFFLE_RELATIVE");
const KEY_SUBGROUP_QUAD: FeatureId = FeatureId("feature:SUBGROUP.QUAD_FRAGMENT_COMPUTE");

const SUBGROUP_VERTEX: &[(ShaderStageSet, FeatureId)] =
    &[(ShaderStageSet::VERTEX, FEATURE_SUBGROUP_VERTEX)];
const VOTE_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_VOTE]],
    by_stage: SUBGROUP_VERTEX,
};
const ARITHMETIC_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_ARITHMETIC]],
    by_stage: SUBGROUP_VERTEX,
};
const BALLOT_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_BALLOT]],
    by_stage: SUBGROUP_VERTEX,
};
const SHUFFLE_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_SHUFFLE]],
    by_stage: SUBGROUP_VERTEX,
};
const SHUFFLE_RELATIVE_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_SHUFFLE_RELATIVE]],
    by_stage: SUBGROUP_VERTEX,
};
const SUBGROUP_BARRIER_NEEDS: Needs = Needs {
    groups: &[
        &[FEATURE_SUBGROUP],
        &[FEATURE_SUBGROUP_BARRIER],
        &[KEY_SUBGROUP_BASIC],
    ],
    by_stage: &[],
};
const QUAD_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_SUBGROUP], &[KEY_SUBGROUP_QUAD]],
    by_stage: &[],
};
const COOPERATIVE_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX]],
    by_stage: &[],
};
const RAY_QUERY_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_EXPERIMENTAL_RAY_QUERY]],
    by_stage: &[],
};
const RAY_VERTEX_NEEDS: Needs = Needs {
    groups: &[
        &[FEATURE_EXPERIMENTAL_RAY_QUERY],
        &[FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN],
    ],
    by_stage: &[],
};
const RAY_TRACE_NEEDS: Needs = Needs {
    groups: &[&[FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES]],
    by_stage: &[],
};
const RAY_STRUCT_NEEDS: Needs = Needs {
    groups: &[&[
        FEATURE_EXPERIMENTAL_RAY_QUERY,
        FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
    ]],
    by_stage: &[],
};

const ENABLE_COOPERATIVE: &str = "wgpu_cooperative_matrix";
const ENABLE_RAY_QUERY: &str = "wgpu_ray_query";
const ENABLE_RAY_VERTEX: &str = "wgpu_ray_query_vertex_return";
const ENABLE_RAY_TRACING: &str = "wgpu_ray_tracing_pipeline";

const MATH: &[&str] = &[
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
const INT_CONST: &[&str] = &[
    "countLeadingZeros",
    "countOneBits",
    "countTrailingZeros",
    "firstLeadingBit",
    "firstTrailingBit",
    "reverseBits",
    "dot4I8Packed",
    "dot4U8Packed",
];
const INT_RUNTIME: &[&str] = &[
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
const PACK: &[&str] = &[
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
const TEXTURE_FRAGMENT: &[&str] = &["textureSample", "textureSampleBias", "textureSampleCompare"];
const BARRIER: &[&str] = &["textureBarrier", "workgroupBarrier", "storageBarrier"];
const TEXTURE_ANY: &[&str] = &[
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
const DERIVATIVE: &[&str] = &[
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
const WORKGROUP_LOAD: &[&str] = &["workgroupUniformLoad"];
const NEVER: &[&str] = &["arrayLength"];
const NEVER_COOPERATIVE: &[&str] = &["coopLoadT", "coopStoreT"];
const ATOMIC_MIN_MAX: &[&str] = &["atomicMax", "atomicMin"];
const ATOMIC_FLOAT: &[&str] = &["atomicAdd", "atomicSub", "atomicExchange"];
const ATOMIC_OTHER: &[&str] = &[
    "atomicLoad",
    "atomicStore",
    "atomicAnd",
    "atomicOr",
    "atomicXor",
    "atomicCompareExchangeWeak",
];
const TEXTURE_ATOMIC_WIDE: &[&str] = &["textureAtomicMax", "textureAtomicMin"];
const TEXTURE_ATOMIC_NARROW: &[&str] = &[
    "textureAtomicAdd",
    "textureAtomicAnd",
    "textureAtomicOr",
    "textureAtomicXor",
];
const TEXTURE_STORE: &[&str] = &["textureStore"];
const SUBGROUP_VOTE_WORDS: &[&str] = &["subgroupAll", "subgroupAny"];
const SUBGROUP_ARITHMETIC_WORDS: &[&str] = &[
    "subgroupAdd",
    "subgroupMul",
    "subgroupMin",
    "subgroupMax",
    "subgroupAnd",
    "subgroupOr",
    "subgroupXor",
    "subgroupInclusiveAdd",
    "subgroupInclusiveMul",
    "subgroupExclusiveAdd",
    "subgroupExclusiveMul",
];
const SUBGROUP_BALLOT_WORDS: &[&str] = &[
    "subgroupBallot",
    "subgroupBroadcast",
    "subgroupBroadcastFirst",
];
const SUBGROUP_SHUFFLE_WORDS: &[&str] = &["subgroupShuffle", "subgroupShuffleXor"];
const SUBGROUP_SHUFFLE_RELATIVE_WORDS: &[&str] = &["subgroupShuffleUp", "subgroupShuffleDown"];
const SUBGROUP_BARRIER_WORDS: &[&str] = &["subgroupBarrier"];
const QUAD: &[&str] = &[
    "quadBroadcast",
    "quadSwapX",
    "quadSwapY",
    "quadSwapDiagonal",
];
const COOPERATIVE_MULTIPLY_ADD: &[&str] = &["coopMultiplyAdd"];
const RAY_QUERY: &[&str] = &[
    "rayQueryInitialize",
    "rayQueryProceed",
    "rayQueryTerminate",
    "rayQueryGetCommittedIntersection",
    "rayQueryGetCandidateIntersection",
    "rayQueryConfirmIntersection",
    "rayQueryGenerateIntersection",
];
const RAY_VERTEX: &[&str] = &[
    "getCommittedHitVertexPositions",
    "getCandidateHitVertexPositions",
];
const RAY_TRACE: &[&str] = &["traceRay"];

const fn row(
    names: &'static [&'static str],
    in_const: bool,
    stages: StageKind,
    operand: OperandKind,
    outcome: Option<BuiltinAcceptance>,
) -> Row {
    Row {
        names,
        in_const,
        stages,
        operand,
        outcome,
        enable: None,
        needs: NO_NEEDS,
    }
}

impl Row {
    /// 要る宣言の名前を付ける。
    const fn with_enable(mut self, name: &'static str) -> Self {
        self.enable = Some(name);
        self
    }

    /// 要る能力を付ける。
    const fn with_needs(mut self, needs: Needs) -> Self {
        self.needs = needs;
        self
    }
}

const ACCEPTED: Option<BuiltinAcceptance> = Some(BuiltinAcceptance::Accepted);
const UNIFORM: Option<BuiltinAcceptance> = Some(BuiltinAcceptance::RequiresUniformControlFlow);

static ROWS: &[Row] = &[
    row(
        MATH,
        true,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        INT_CONST,
        true,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        INT_RUNTIME,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        PACK,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        TEXTURE_FRAGMENT,
        false,
        StageKind::FragmentOnly,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        BARRIER,
        false,
        StageKind::ComputeFamily,
        OperandKind::NotAllowed,
        UNIFORM,
    ),
    row(
        TEXTURE_ANY,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    ),
    row(
        DERIVATIVE,
        false,
        StageKind::FragmentOnly,
        OperandKind::ScalarF32,
        ACCEPTED,
    ),
    row(
        WORKGROUP_LOAD,
        false,
        StageKind::ComputeFamily,
        OperandKind::WorkgroupPointer,
        UNIFORM,
    ),
    row(NEVER, false, StageKind::All, OperandKind::NotAllowed, None),
    row(
        NEVER_COOPERATIVE,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        None,
    ),
    row(
        ATOMIC_MIN_MAX,
        false,
        StageKind::All,
        OperandKind::AtomicMinMax,
        ACCEPTED,
    ),
    row(
        ATOMIC_FLOAT,
        false,
        StageKind::All,
        OperandKind::AtomicFloat,
        ACCEPTED,
    ),
    row(
        ATOMIC_OTHER,
        false,
        StageKind::All,
        OperandKind::AtomicOther,
        ACCEPTED,
    ),
    row(
        TEXTURE_ATOMIC_WIDE,
        false,
        StageKind::All,
        OperandKind::TextureAtomicWide,
        ACCEPTED,
    )
    .with_needs(TEXTURE_ATOMIC_NEEDS),
    row(
        TEXTURE_ATOMIC_NARROW,
        false,
        StageKind::All,
        OperandKind::TextureAtomicNarrow,
        ACCEPTED,
    )
    .with_needs(TEXTURE_ATOMIC_NEEDS),
    row(
        TEXTURE_STORE,
        false,
        StageKind::All,
        OperandKind::StorageWrite,
        ACCEPTED,
    )
    .with_needs(WRITE_ONLY),
    row(
        SUBGROUP_VOTE_WORDS,
        false,
        StageKind::ComputeFamilyOrVertex,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(VOTE_NEEDS),
    row(
        SUBGROUP_ARITHMETIC_WORDS,
        false,
        StageKind::ComputeFamilyOrVertex,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(ARITHMETIC_NEEDS),
    row(
        SUBGROUP_BALLOT_WORDS,
        false,
        StageKind::ComputeFamilyOrVertex,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(BALLOT_NEEDS),
    row(
        SUBGROUP_SHUFFLE_WORDS,
        false,
        StageKind::ComputeFamilyOrVertex,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(SHUFFLE_NEEDS),
    row(
        SUBGROUP_SHUFFLE_RELATIVE_WORDS,
        false,
        StageKind::ComputeFamilyOrVertex,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(SHUFFLE_RELATIVE_NEEDS),
    row(
        SUBGROUP_BARRIER_WORDS,
        false,
        StageKind::ComputeFamily,
        OperandKind::NotAllowed,
        UNIFORM,
    )
    .with_needs(SUBGROUP_BARRIER_NEEDS),
    row(
        QUAD,
        false,
        StageKind::ComputeFamily,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_needs(QUAD_NEEDS),
    row(
        COOPERATIVE_MULTIPLY_ADD,
        false,
        StageKind::ComputeOnly,
        OperandKind::NotAllowed,
        UNIFORM,
    )
    .with_enable(ENABLE_COOPERATIVE)
    .with_needs(COOPERATIVE_NEEDS),
    row(
        RAY_QUERY,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_enable(ENABLE_RAY_QUERY)
    .with_needs(RAY_QUERY_NEEDS),
    row(
        RAY_VERTEX,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_enable(ENABLE_RAY_VERTEX)
    .with_needs(RAY_VERTEX_NEEDS),
    row(
        RAY_TRACE,
        false,
        StageKind::All,
        OperandKind::NotAllowed,
        ACCEPTED,
    )
    .with_enable(ENABLE_RAY_TRACING)
    .with_needs(RAY_TRACE_NEEDS),
];

/// 表から語を引く。語の綴りは表の `'static` の文字列で返す。
fn lookup(name: &str) -> Option<(&'static Row, &'static str)> {
    ROWS.iter().find_map(|r| {
        r.names
            .iter()
            .copied()
            .find(|n| *n == name)
            .map(|word| (r, word))
    })
}

/// 能力の要件を照らす。組を順に、続けて届く段に応じた鍵を照らし、最初の不足を返す。
fn check_needs<C: Capabilities + ?Sized>(
    word: &'static str,
    needs: Needs,
    stages: ShaderStageSet,
    caps: &C,
    location: Option<DiagnosticLocation>,
) -> Result<(), ContractError> {
    for group in needs.groups {
        first_satisfied(group, caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    for (stage, feature) in needs.by_stage {
        if stages.contains(*stage) {
            first_satisfied(std::slice::from_ref(feature), caps)
                .map_err(|seen| capability_insufficient(word, &seen, location))?;
        }
    }
    Ok(())
}

/// atomic の要素の数値型の区分。
#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomicClass {
    Int32,
    Int64,
    Float32,
}

/// atomic を置く空間の区分。
#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomicPlace {
    Storage,
    Workgroup,
}

/// atomic の語の区分。
#[derive(Clone, Copy, PartialEq, Eq)]
enum AtomicKind {
    MinMax,
    Float,
    Other,
}

/// atomic の数値型・空間・語の区分の規則。先に外れた規則を返す。
fn atomic_base(
    scalar: WgslScalar,
    space: AddressSpace,
    kind: AtomicKind,
) -> Result<(AtomicClass, AtomicPlace), Rule> {
    let class = match scalar {
        WgslScalar::I32 | WgslScalar::U32 => AtomicClass::Int32,
        WgslScalar::I64 | WgslScalar::U64 => AtomicClass::Int64,
        WgslScalar::F32 => AtomicClass::Float32,
        _ => return Err(Rule::Operand),
    };
    if class == AtomicClass::Float32 && kind != AtomicKind::Float {
        return Err(Rule::Operand);
    }
    let place = match space {
        AddressSpace::Storage(AccessMode::ReadWrite) => AtomicPlace::Storage,
        AddressSpace::Workgroup => AtomicPlace::Workgroup,
        AddressSpace::Storage(_) => return Err(Rule::AccessMode),
        _ => return Err(Rule::AddressSpace),
    };
    if class == AtomicClass::Float32 && place == AtomicPlace::Workgroup {
        return Err(Rule::AddressSpace);
    }
    Ok((class, place))
}

/// atomic の語を、数値型・空間・戻り値の使用に照らして要る能力を決める。
fn atomic_needs(
    kind: AtomicKind,
    scalar: WgslScalar,
    space: AddressSpace,
    result_used: bool,
    stages: ShaderStageSet,
) -> Result<Needs, Rule> {
    let (class, place) = atomic_base(scalar, space, kind)?;
    if place == AtomicPlace::Workgroup && !StageKind::ComputeFamily.allowed().contains(stages) {
        return Err(Rule::Stage);
    }
    Ok(match (class, place) {
        (AtomicClass::Int32, AtomicPlace::Storage) => WRITE_ONLY,
        (AtomicClass::Int32, AtomicPlace::Workgroup) => NO_NEEDS,
        (AtomicClass::Int64, AtomicPlace::Storage)
            if kind == AtomicKind::MinMax && !result_used =>
        {
            INT64_MIN_MAX_STORAGE
        }
        (AtomicClass::Int64, AtomicPlace::Storage) => INT64_ALL_STORAGE,
        (AtomicClass::Int64, AtomicPlace::Workgroup) => INT64_ALL_WORKGROUP,
        (AtomicClass::Float32, _) => FLOAT32_STORAGE,
    })
}

/// 引数の種別・数値型・形式・空間・アクセスを照らし、要る能力を返す。既定の腕は拒否。
fn check_operand(row: &Row, call: &BuiltinCall<'_>) -> Result<Needs, Rule> {
    let atomic_kind = match row.operand {
        OperandKind::AtomicMinMax => Some(AtomicKind::MinMax),
        OperandKind::AtomicFloat => Some(AtomicKind::Float),
        OperandKind::AtomicOther => Some(AtomicKind::Other),
        _ => None,
    };
    if let (
        Some(kind),
        Some(BuiltinOperand::AtomicPointer {
            scalar,
            space,
            result_used,
        }),
    ) = (atomic_kind, call.operand)
    {
        return atomic_needs(kind, scalar, space, result_used, call.stages);
    }
    match (row.operand, call.operand) {
        (OperandKind::NotAllowed, None) => Ok(row.needs),
        (OperandKind::ScalarF32, Some(BuiltinOperand::Scalar(WgslScalar::F32))) => Ok(row.needs),
        (OperandKind::WorkgroupPointer, Some(BuiltinOperand::Pointer { space })) => {
            if space == AddressSpace::Workgroup {
                Ok(row.needs)
            } else {
                Err(Rule::AddressSpace)
            }
        }
        (OperandKind::StorageWrite, Some(BuiltinOperand::StorageTexture { access, .. })) => {
            match access {
                StorageTextureAccess::WriteOnly | StorageTextureAccess::ReadWrite => Ok(row.needs),
                _ => Err(Rule::AccessMode),
            }
        }
        (
            OperandKind::TextureAtomicWide | OperandKind::TextureAtomicNarrow,
            Some(BuiltinOperand::StorageTexture { format, access }),
        ) => {
            let needs = match format {
                TextureFormat::R32Sint | TextureFormat::R32Uint => row.needs,
                TextureFormat::R64Uint if matches!(row.operand, OperandKind::TextureAtomicWide) => {
                    TEXTURE_INT64_NEEDS
                }
                _ => return Err(Rule::Operand),
            };
            if access == StorageTextureAccess::Atomic {
                Ok(needs)
            } else {
                Err(Rule::AccessMode)
            }
        }
        _ => Err(Rule::Operand),
    }
}

/// 組み込み関数の呼び出しを受理表に照らし、受理か拒否を返す。
///
/// 照らす順は、表に無い名前、どの組でも拒む語、定数式の文脈、`enable` の宣言、ステージ、
/// 引数の種別と数値型と形式、アドレス空間、`Workgroup` の atomic のステージ、アクセス、能力。
/// 最初に外れた 1 件だけを返す。ステージは `stages` の含む段の全部が許されるときだけ通り、
/// 空の集合ではステージの規則を当てない。能力は、能力より前の規則を全部通った後にだけ問い合わせる。
/// 能力の要る語が `S2` 未満の機能を要すると拒む。
///
/// 引数の型の組・個数・オーバーロードは見ない。通ったことは型が正しいことを意味しない。
/// `requires` の宣言は見ない。`enabled` は `EnabledExtensions::from_unit` で作る。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
///
/// # Examples
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps;
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// use fandhe_silicon_core::wgsl::{
///     BuiltinAcceptance, BuiltinCall, EnabledExtensions, check_builtin_function,
/// };
///
/// let call = BuiltinCall::new("sin", ShaderStageSet::VERTEX);
/// let enabled = EnabledExtensions::default();
/// assert_eq!(
///     check_builtin_function(&call, &enabled, &Caps).unwrap(),
///     BuiltinAcceptance::Accepted
/// );
/// ```
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps;
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticLocation;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::{BuiltinCall, EnabledExtensions, check_builtin_function};
///
/// let call = BuiltinCall::new("textureSample", ShaderStageSet::COMPUTE)
///     .at(DiagnosticLocation::new(3, 5, 20, 13));
/// let enabled = EnabledExtensions::default();
/// match check_builtin_function(&call, &enabled, &Caps) {
///     Err(ContractError::ArtifactRejected { kind, reason }) => {
///         assert_eq!(kind, "wgsl");
///         assert_eq!(reason, "3:5: language rule not satisfied: textureSample: stage");
///     }
///     other => panic!("{other:?}"),
/// }
/// ```
pub fn check_builtin_function<C: Capabilities + ?Sized>(
    call: &BuiltinCall<'_>,
    enabled: &EnabledExtensions,
    caps: &C,
) -> Result<BuiltinAcceptance, ContractError> {
    let location = call.location;
    let Some((row, word)) = lookup(call.name) else {
        return Err(not_recognized(call.name, location));
    };
    let Some(outcome) = row.outcome else {
        return Err(not_accepted(word, location));
    };
    if call.const_expression && !row.in_const {
        return Err(rule_violation(word, Rule::ConstExpression, location));
    }
    if let Some(name) = row.enable
        && !enabled.contains(name)
    {
        return Err(missing_declaration(word, &[name], location));
    }
    if !row.stages.allowed().contains(call.stages) {
        return Err(rule_violation(word, Rule::Stage, location));
    }
    let needs = check_operand(row, call).map_err(|rule| rule_violation(word, rule, location))?;
    check_needs(word, needs, call.stages, caps, location)?;
    Ok(outcome)
}

/// atomic の型の綴り。数値型ごとの固定の文字列。
fn atomic_word(scalar: WgslScalar) -> &'static str {
    match scalar {
        WgslScalar::Bool => "atomic<bool>",
        WgslScalar::I32 => "atomic<i32>",
        WgslScalar::U32 => "atomic<u32>",
        WgslScalar::F32 => "atomic<f32>",
        WgslScalar::F16 => "atomic<f16>",
        WgslScalar::F64 => "atomic<f64>",
        WgslScalar::I16 => "atomic<i16>",
        WgslScalar::U16 => "atomic<u16>",
        WgslScalar::I64 => "atomic<i64>",
        WgslScalar::U64 => "atomic<u64>",
    }
}

/// `atomic<T>` の型を数値型とアドレス空間に照らす。
///
/// 照らす順は、数値型、アドレス空間、アクセス、能力。段は見ないので、段の規則も
/// 書き込みの鍵も当てない。要素が `i32`・`u32` なら能力は要らず、`i64`・`u64` は
/// 64 ビットの atomic の機能のどれか 1 つ、`f32` は 32 ビット浮動小数点の atomic の機能を要る。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
///
/// # Examples
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps;
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S0
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::wgsl::{AccessMode, AddressSpace, WgslScalar, check_atomic_type};
///
/// let space = AddressSpace::Storage(AccessMode::ReadWrite);
/// assert!(check_atomic_type(WgslScalar::U32, space, None, &Caps).is_ok());
/// assert!(check_atomic_type(WgslScalar::U64, space, None, &Caps).is_err());
/// ```
pub fn check_atomic_type<C: Capabilities + ?Sized>(
    scalar: WgslScalar,
    space: AddressSpace,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let word = atomic_word(scalar);
    let (class, _) = atomic_base(scalar, space, AtomicKind::Float)
        .map_err(|rule| rule_violation(word, rule, location))?;
    let needs = match class {
        AtomicClass::Int32 => NO_NEEDS,
        AtomicClass::Int64 => INT64_TYPE,
        AtomicClass::Float32 => FLOAT32_TYPE,
    };
    check_needs(word, needs, ShaderStageSet::NONE, caps, location)
}

/// レイの構造体の型名を宣言と能力に照らす。
///
/// 名前は `RayDesc`・`RayIntersection` だけを受ける。照らす順は、名前、宣言、能力。
/// 宣言は `wgpu_ray_query` か `wgpu_ray_tracing_pipeline` のどちらか 1 つ、
/// 能力はレイクエリかレイトレーシングパイプラインの機能のどれか 1 つを要る。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
///
/// # Examples
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps;
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::wgsl::{EnabledExtensions, check_ray_struct_type, parse_source};
///
/// let source = "enable wgpu_ray_query;";
/// let unit = parse_source(source).unwrap();
/// let enabled = EnabledExtensions::from_unit(&unit, source);
/// assert!(check_ray_struct_type("RayDesc", &enabled, None, &Caps).is_ok());
/// assert!(check_ray_struct_type("RayDesc", &EnabledExtensions::default(), None, &Caps).is_err());
/// ```
pub fn check_ray_struct_type<C: Capabilities + ?Sized>(
    name: &str,
    enabled: &EnabledExtensions,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let word = match name {
        "RayDesc" => "RayDesc",
        "RayIntersection" => "RayIntersection",
        _ => return Err(not_recognized(name, location)),
    };
    if !enabled.contains(ENABLE_RAY_QUERY) && !enabled.contains(ENABLE_RAY_TRACING) {
        return Err(missing_declaration(
            word,
            &[ENABLE_RAY_QUERY, ENABLE_RAY_TRACING],
            location,
        ));
    }
    check_needs(word, RAY_STRUCT_NEEDS, ShaderStageSet::NONE, caps, location)
}

/// 協調行列の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CooperativeMatrixSize {
    /// 8 行 8 列。
    Size8x8,
    /// 16 行 16 列。
    Size16x16,
}

/// 協調行列の型の綴り。形と数値型ごとの固定の文字列。
fn cooperative_word(size: CooperativeMatrixSize, scalar: WgslScalar) -> &'static str {
    match (size, scalar) {
        (CooperativeMatrixSize::Size8x8, WgslScalar::Bool) => "coop_mat8x8<bool>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::I32) => "coop_mat8x8<i32>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::U32) => "coop_mat8x8<u32>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::F32) => "coop_mat8x8<f32>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::F16) => "coop_mat8x8<f16>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::F64) => "coop_mat8x8<f64>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::I16) => "coop_mat8x8<i16>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::U16) => "coop_mat8x8<u16>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::I64) => "coop_mat8x8<i64>",
        (CooperativeMatrixSize::Size8x8, WgslScalar::U64) => "coop_mat8x8<u64>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::Bool) => "coop_mat16x16<bool>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::I32) => "coop_mat16x16<i32>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::U32) => "coop_mat16x16<u32>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::F32) => "coop_mat16x16<f32>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::F16) => "coop_mat16x16<f16>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::F64) => "coop_mat16x16<f64>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::I16) => "coop_mat16x16<i16>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::U16) => "coop_mat16x16<u16>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::I64) => "coop_mat16x16<i64>",
        (CooperativeMatrixSize::Size16x16, WgslScalar::U64) => "coop_mat16x16<u64>",
    }
}

/// 協調行列の型を宣言・数値型・形の一覧・能力に照らす。
///
/// 照らす順は、`wgpu_cooperative_matrix` の宣言、数値型（`f16`・`f32` だけ）、
/// 形の一覧、能力。`device_shapes` に組が無ければ、空のときも含めて `matrix shape` で拒む。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
///
/// # Examples
///
/// ```
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Caps;
/// # impl Capabilities for Caps {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// use fandhe_silicon_core::wgsl::{
///     CooperativeMatrixSize, EnabledExtensions, WgslScalar, check_cooperative_matrix_type,
///     parse_source,
/// };
///
/// let source = "enable wgpu_cooperative_matrix;";
/// let unit = parse_source(source).unwrap();
/// let enabled = EnabledExtensions::from_unit(&unit, source);
/// let shapes = [(CooperativeMatrixSize::Size8x8, WgslScalar::F16)];
/// let size = CooperativeMatrixSize::Size8x8;
/// assert!(check_cooperative_matrix_type(size, WgslScalar::F16, &shapes, &enabled, None, &Caps).is_ok());
/// assert!(check_cooperative_matrix_type(size, WgslScalar::F32, &shapes, &enabled, None, &Caps).is_err());
/// ```
pub fn check_cooperative_matrix_type<C: Capabilities + ?Sized>(
    size: CooperativeMatrixSize,
    scalar: WgslScalar,
    device_shapes: &[(CooperativeMatrixSize, WgslScalar)],
    enabled: &EnabledExtensions,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let word = cooperative_word(size, scalar);
    if !enabled.contains(ENABLE_COOPERATIVE) {
        return Err(missing_declaration(word, &[ENABLE_COOPERATIVE], location));
    }
    if !matches!(scalar, WgslScalar::F16 | WgslScalar::F32) {
        return Err(rule_violation(word, Rule::Operand, location));
    }
    if !device_shapes.contains(&(size, scalar)) {
        return Err(rule_violation(word, Rule::MatrixShape, location));
    }
    check_needs(
        word,
        COOPERATIVE_NEEDS,
        ShaderStageSet::NONE,
        caps,
        location,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityLevel, LimitsTable};
    use crate::wgsl::{REJECTION_KIND, parse_source};
    use std::cell::RefCell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 鍵ごとの段階を返し、引いた鍵を順に記録する。
    struct Recorder {
        levels: Vec<(&'static str, CapabilityLevel)>,
        default: CapabilityLevel,
        asked: RefCell<Vec<&'static str>>,
    }

    impl Recorder {
        fn new(default: CapabilityLevel) -> Self {
            Self {
                levels: Vec::new(),
                default,
                asked: RefCell::new(Vec::new()),
            }
        }
        fn with(mut self, key: &'static str, level: CapabilityLevel) -> Self {
            self.levels.push((key, level));
            self
        }
        fn asked(&self) -> Vec<&'static str> {
            self.asked.borrow().clone()
        }
    }

    impl Capabilities for Recorder {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.asked.borrow_mut().push(feature.0);
            self.levels
                .iter()
                .find(|(k, _)| *k == feature.0)
                .map_or(self.default, |(_, l)| *l)
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn all_on() -> Recorder {
        Recorder::new(CapabilityLevel::S2)
    }

    fn all_off() -> Recorder {
        Recorder::new(CapabilityLevel::S0)
    }

    fn enabled(source: &str) -> EnabledExtensions {
        let unit = parse_source(source).unwrap();
        EnabledExtensions::from_unit(&unit, source)
    }

    fn reject_reason(e: ContractError) -> String {
        match e {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, REJECTION_KIND);
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("{other:?}"),
        }
    }

    fn check_with(
        call: BuiltinCall<'_>,
        enabled: &EnabledExtensions,
        caps: &Recorder,
    ) -> Result<BuiltinAcceptance, String> {
        check_builtin_function(&call, enabled, caps).map_err(reject_reason)
    }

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

    fn check(call: BuiltinCall<'_>) -> Result<BuiltinAcceptance, String> {
        let caps = all_off();
        let result = check_with(call, &EnabledExtensions::default(), &caps);
        assert!(caps.asked().is_empty());
        result
    }

    fn call(name: &str, stages: ShaderStageSet) -> BuiltinCall<'_> {
        BuiltinCall::new(name, stages)
    }

    // TASK-1624: 語は群ごとの数のとおりで、全体で重ならない。
    #[test]
    fn table_has_no_duplicate_words() {
        let groups: [(&[&str], usize); 28] = [
            (MATH, 54),
            (INT_CONST, 8),
            (INT_RUNTIME, 9),
            (PACK, 10),
            (TEXTURE_FRAGMENT, 3),
            (BARRIER, 3),
            (TEXTURE_ANY, 11),
            (DERIVATIVE, 9),
            (WORKGROUP_LOAD, 1),
            (NEVER, 1),
            (NEVER_COOPERATIVE, 2),
            (ATOMIC_MIN_MAX, 2),
            (ATOMIC_FLOAT, 3),
            (ATOMIC_OTHER, 6),
            (TEXTURE_ATOMIC_WIDE, 2),
            (TEXTURE_ATOMIC_NARROW, 4),
            (TEXTURE_STORE, 1),
            (SUBGROUP_VOTE_WORDS, 2),
            (SUBGROUP_ARITHMETIC_WORDS, 11),
            (SUBGROUP_BALLOT_WORDS, 3),
            (SUBGROUP_SHUFFLE_WORDS, 2),
            (SUBGROUP_SHUFFLE_RELATIVE_WORDS, 2),
            (SUBGROUP_BARRIER_WORDS, 1),
            (QUAD, 4),
            (COOPERATIVE_MULTIPLY_ADD, 1),
            (RAY_QUERY, 7),
            (RAY_VERTEX, 2),
            (RAY_TRACE, 1),
        ];
        let mut all: Vec<&str> = Vec::new();
        for (names, count) in groups {
            assert_eq!(names.len(), count);
            all.extend_from_slice(names);
        }
        let total = all.len();
        assert_eq!(total, 165);
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), total);
    }

    // TASK-1624: 数学・整数・pack は全ステージで通る。
    #[test]
    fn plain_groups_accept_every_stage() {
        for stage in ALL_STAGES {
            for word in [
                "sin",
                "countOneBits",
                "bitcast",
                "pack2x16float",
                "textureLoad",
            ] {
                assert_eq!(check(call(word, stage)), Ok(BuiltinAcceptance::Accepted));
            }
        }
    }

    // TASK-1624: 定数式の文脈で通る語と拒む語。
    #[test]
    fn const_expression_context() {
        let s = ShaderStageSet::COMPUTE;
        for word in ["sin", "select", "any", "countOneBits", "dot4U8Packed"] {
            assert_eq!(
                check(call(word, s).in_const_expression()),
                Ok(BuiltinAcceptance::Accepted)
            );
        }
        for word in [
            "bitcast",
            "extractBits",
            "pack4xI8",
            "pack2x16float",
            "textureLoad",
        ] {
            assert_eq!(
                check(call(word, s).in_const_expression()),
                Err(format!(
                    "language rule not satisfied: {word}: const expression"
                ))
            );
        }
        assert_eq!(
            check(call("arrayLength", s).in_const_expression()),
            Err("language item not accepted: arrayLength".to_string())
        );
    }

    // TASK-1624: fragment だけの語は、含む段の全部が fragment のときだけ通る。
    #[test]
    fn fragment_only_words() {
        let frag = ShaderStageSet::FRAGMENT;
        for word in ["textureSample", "textureSampleBias", "textureSampleCompare"] {
            assert_eq!(check(call(word, frag)), Ok(BuiltinAcceptance::Accepted));
            for stage in ALL_STAGES.into_iter().filter(|s| *s != frag) {
                assert_eq!(
                    check(call(word, stage)),
                    Err(format!("language rule not satisfied: {word}: stage"))
                );
            }
            assert_eq!(
                check(call(word, frag | ShaderStageSet::VERTEX)),
                Err(format!("language rule not satisfied: {word}: stage"))
            );
        }
    }

    // TASK-1624: 空の集合ではステージの規則を当てない。
    #[test]
    fn empty_stage_set_skips_stage_rule() {
        assert_eq!(
            check(call("textureSample", ShaderStageSet::NONE)),
            Ok(BuiltinAcceptance::Accepted)
        );
        assert_eq!(
            check(call("workgroupBarrier", ShaderStageSet::NONE)),
            Ok(BuiltinAcceptance::RequiresUniformControlFlow)
        );
        assert_eq!(
            check(call("dpdx", ShaderStageSet::NONE)),
            Err("language rule not satisfied: dpdx: operand".to_string())
        );
    }

    // TASK-1624: 一様な制御流を要する語は Accepted を返さない。
    #[test]
    fn barriers_require_uniform_control_flow() {
        let compute_family = [
            ShaderStageSet::COMPUTE,
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
            ShaderStageSet::COMPUTE | ShaderStageSet::MESH,
        ];
        for word in ["textureBarrier", "workgroupBarrier", "storageBarrier"] {
            for stage in compute_family {
                assert_eq!(
                    check(call(word, stage)),
                    Ok(BuiltinAcceptance::RequiresUniformControlFlow)
                );
            }
            for stage in [ShaderStageSet::VERTEX, ShaderStageSet::FRAGMENT] {
                assert_eq!(
                    check(call(word, stage)),
                    Err(format!("language rule not satisfied: {word}: stage"))
                );
            }
            assert_eq!(
                check(call(
                    word,
                    ShaderStageSet::COMPUTE | ShaderStageSet::FRAGMENT
                )),
                Err(format!("language rule not satisfied: {word}: stage"))
            );
        }
    }

    // TASK-1624: 微分は fragment と f32 の成分だけ。
    #[test]
    fn derivative_operand_rules() {
        let frag = ShaderStageSet::FRAGMENT;
        let f32_operand = BuiltinOperand::Scalar(WgslScalar::F32);
        for word in DERIVATIVE {
            assert_eq!(
                check(call(word, frag).with_operand(f32_operand)),
                Ok(BuiltinAcceptance::Accepted)
            );
        }
        let operand_err = "language rule not satisfied: dpdx: operand".to_string();
        assert_eq!(check(call("dpdx", frag)), Err(operand_err.clone()));
        assert_eq!(
            check(call("dpdx", frag).with_operand(BuiltinOperand::Scalar(WgslScalar::F16))),
            Err(operand_err.clone())
        );
        assert_eq!(
            check(call("dpdx", frag).with_operand(BuiltinOperand::Pointer {
                space: AddressSpace::Workgroup
            })),
            Err(operand_err)
        );
        assert_eq!(
            check(call("dpdx", ShaderStageSet::COMPUTE).with_operand(f32_operand)),
            Err("language rule not satisfied: dpdx: stage".to_string())
        );
    }

    // TASK-1624: 引数を要らない語に引数があれば拒む。
    #[test]
    fn unexpected_operand_is_rejected() {
        assert_eq!(
            check(
                call("sin", ShaderStageSet::VERTEX)
                    .with_operand(BuiltinOperand::Scalar(WgslScalar::F32))
            ),
            Err("language rule not satisfied: sin: operand".to_string())
        );
    }

    // TASK-1624: workgroupUniformLoad は workgroup のポインタだけ。
    #[test]
    fn workgroup_uniform_load_rules() {
        let compute = ShaderStageSet::COMPUTE;
        let pointer = |space| BuiltinOperand::Pointer { space };
        assert_eq!(
            check(
                call("workgroupUniformLoad", compute)
                    .with_operand(pointer(AddressSpace::Workgroup))
            ),
            Ok(BuiltinAcceptance::RequiresUniformControlFlow)
        );
        for space in [
            AddressSpace::Private,
            AddressSpace::Function,
            AddressSpace::Uniform,
        ] {
            assert_eq!(
                check(call("workgroupUniformLoad", compute).with_operand(pointer(space))),
                Err("language rule not satisfied: workgroupUniformLoad: address space".to_string())
            );
        }
        assert_eq!(
            check(call("workgroupUniformLoad", compute)),
            Err("language rule not satisfied: workgroupUniformLoad: operand".to_string())
        );
    }

    // TASK-1624: どの組でも拒む語。
    #[test]
    fn never_accepted_word() {
        for stage in ALL_STAGES {
            assert_eq!(
                check(call("arrayLength", stage)),
                Err("language item not accepted: arrayLength".to_string())
            );
        }
    }

    // TASK-1624: 2 つ以上の違反があるときは先の規則の文言が返る。
    #[test]
    fn first_violation_wins() {
        let bad = ShaderStageSet::VERTEX;
        let f32_operand = BuiltinOperand::Scalar(WgslScalar::F32);
        assert_eq!(
            check(
                call("textureSample", bad)
                    .in_const_expression()
                    .with_operand(f32_operand)
            ),
            Err("language rule not satisfied: textureSample: const expression".to_string())
        );
        assert_eq!(
            check(call("textureSample", bad).with_operand(f32_operand)),
            Err("language rule not satisfied: textureSample: stage".to_string())
        );
        assert_eq!(
            check(
                call("dpdx", ShaderStageSet::FRAGMENT)
                    .with_operand(BuiltinOperand::Scalar(WgslScalar::I32))
            ),
            Err("language rule not satisfied: dpdx: operand".to_string())
        );
        assert_eq!(
            check(
                call("workgroupUniformLoad", ShaderStageSet::VERTEX).with_operand(
                    BuiltinOperand::Pointer {
                        space: AddressSpace::Private
                    }
                )
            ),
            Err("language rule not satisfied: workgroupUniformLoad: stage".to_string())
        );
    }

    // TASK-1624: 名前の境と大文字小文字。
    #[test]
    fn name_boundaries() {
        let s = ShaderStageSet::COMPUTE;
        assert_eq!(
            check(call("noSuch", s)),
            Err("language item not recognized: noSuch".to_string())
        );
        assert_eq!(
            check(call("Sin", s)),
            Err("language item not recognized: Sin".to_string())
        );
        let n64 = "a".repeat(64);
        assert_eq!(
            check(call(&n64, s)),
            Err(format!("language item not recognized: {n64}"))
        );
        let n65 = "a".repeat(65);
        assert_eq!(
            check(call(&n65, s)),
            Err("language item not recognized: 65 bytes".to_string())
        );
        assert_eq!(
            check(call("\u{3042}", s)),
            Err("language item not recognized: 3 bytes".to_string())
        );
        assert_eq!(
            check(call("", s)),
            Err("language item not recognized: ".to_string())
        );
    }

    // TASK-1624: 位置があるときだけ前置きが付く。
    #[test]
    fn location_prefix() {
        let loc = DiagnosticLocation::new(2, 7, 30, 4);
        assert_eq!(
            check(call("noSuch", ShaderStageSet::VERTEX).at(loc)),
            Err("2:7: language item not recognized: noSuch".to_string())
        );
        assert_eq!(
            check(call("arrayLength", ShaderStageSet::VERTEX).at(loc)),
            Err("2:7: language item not accepted: arrayLength".to_string())
        );
        assert_eq!(
            check(call("textureSample", ShaderStageSet::VERTEX)),
            Err("language rule not satisfied: textureSample: stage".to_string())
        );
    }

    const RW: AddressSpace = AddressSpace::Storage(AccessMode::ReadWrite);
    const NO_ENABLE: &str = "";

    fn atomic(scalar: WgslScalar, space: AddressSpace, result_used: bool) -> BuiltinOperand {
        BuiltinOperand::AtomicPointer {
            scalar,
            space,
            result_used,
        }
    }

    fn texture(format: TextureFormat, access: StorageTextureAccess) -> BuiltinOperand {
        BuiltinOperand::StorageTexture { format, access }
    }

    fn reason(
        word: &str,
        stages: ShaderStageSet,
        operand: Option<BuiltinOperand>,
        source: &str,
        caps: &Recorder,
    ) -> String {
        let mut c = BuiltinCall::new(word, stages);
        if let Some(o) = operand {
            c = c.with_operand(o);
        }
        check_with(c, &enabled(source), caps).unwrap_err()
    }

    fn ok(
        word: &str,
        stages: ShaderStageSet,
        operand: Option<BuiltinOperand>,
        source: &str,
        caps: &Recorder,
    ) -> BuiltinAcceptance {
        let mut c = BuiltinCall::new(word, stages);
        if let Some(o) = operand {
            c = c.with_operand(o);
        }
        check_with(c, &enabled(source), caps).unwrap()
    }

    // TASK-1624: subgroup の集合の鍵の文字列。
    #[test]
    fn subgroup_set_keys_literals() {
        assert_eq!(KEY_SUBGROUP_BASIC.0, "feature:SUBGROUP.BASIC");
        assert_eq!(KEY_SUBGROUP_VOTE.0, "feature:SUBGROUP.VOTE");
        assert_eq!(KEY_SUBGROUP_ARITHMETIC.0, "feature:SUBGROUP.ARITHMETIC");
        assert_eq!(KEY_SUBGROUP_BALLOT.0, "feature:SUBGROUP.BALLOT");
        assert_eq!(KEY_SUBGROUP_SHUFFLE.0, "feature:SUBGROUP.SHUFFLE");
        assert_eq!(
            KEY_SUBGROUP_SHUFFLE_RELATIVE.0,
            "feature:SUBGROUP.SHUFFLE_RELATIVE"
        );
        assert_eq!(
            KEY_SUBGROUP_QUAD.0,
            "feature:SUBGROUP.QUAD_FRAGMENT_COMPUTE"
        );
    }

    // TASK-1624: 能力の不足の文言（1 つ・どれか 1 つ・downlevel・段階の名前）。
    #[test]
    fn capability_messages() {
        let c = ShaderStageSet::COMPUTE;
        assert_eq!(
            reason(
                "atomicAdd",
                c,
                Some(atomic(WgslScalar::F32, RW, false)),
                NO_ENABLE,
                &all_off()
            ),
            "language item not supported by device: atomicAdd: SHADER_FLOAT32_ATOMIC=S0"
        );
        assert_eq!(
            reason(
                "atomicMax",
                c,
                Some(atomic(WgslScalar::I64, RW, false)),
                NO_ENABLE,
                &all_off()
            ),
            concat!(
                "language item not supported by device: atomicMax: ",
                "SHADER_INT64_ATOMIC_MIN_MAX=S0, SHADER_INT64_ATOMIC_ALL_OPS=S0"
            )
        );
        let frag = all_on().with("downlevel:FRAGMENT_WRITABLE_STORAGE", CapabilityLevel::S0);
        assert_eq!(
            reason(
                "atomicAdd",
                ShaderStageSet::FRAGMENT,
                Some(atomic(WgslScalar::I32, RW, true)),
                NO_ENABLE,
                &frag
            ),
            concat!(
                "language item not supported by device: atomicAdd: ",
                "downlevel:FRAGMENT_WRITABLE_STORAGE=S0"
            )
        );
        let unsupported = Recorder::new(CapabilityLevel::Unsupported);
        assert_eq!(
            reason("subgroupAll", c, None, NO_ENABLE, &unsupported),
            "language item not supported by device: subgroupAll: SUBGROUP=Unsupported"
        );
    }

    // TASK-1624: 宣言が無い文言。
    #[test]
    fn declaration_messages() {
        let c = ShaderStageSet::COMPUTE;
        assert_eq!(
            reason("coopMultiplyAdd", c, None, NO_ENABLE, &all_on()),
            "language rule not satisfied: coopMultiplyAdd: enable wgpu_cooperative_matrix"
        );
        assert_eq!(
            reason("traceRay", c, None, "enable wgpu_ray_query;", &all_on()),
            "language rule not satisfied: traceRay: enable wgpu_ray_tracing_pipeline"
        );
        assert_eq!(
            reason(
                "getCommittedHitVertexPositions",
                c,
                None,
                "enable wgpu_ray_query;",
                &all_on()
            ),
            concat!(
                "language rule not satisfied: getCommittedHitVertexPositions: ",
                "enable wgpu_ray_query_vertex_return"
            )
        );
        assert_eq!(
            reason("rayQueryProceed", c, None, "enable f16;", &all_on()),
            "language rule not satisfied: rayQueryProceed: enable wgpu_ray_query"
        );
    }

    // TASK-1624: 書き込みの鍵は届く段に応じて頂点・fragment の順に引く。
    #[test]
    fn write_keys_by_stage() {
        const V: &str = "feature:VERTEX_WRITABLE_STORAGE";
        const F: &str = "downlevel:FRAGMENT_WRITABLE_STORAGE";
        let cases: [(ShaderStageSet, Vec<&str>); 5] = [
            (ShaderStageSet::VERTEX, vec![V]),
            (ShaderStageSet::FRAGMENT, vec![F]),
            (
                ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT,
                vec![V, F],
            ),
            (ShaderStageSet::COMPUTE, vec![]),
            (ShaderStageSet::NONE, vec![]),
        ];
        for (stages, keys) in cases {
            let caps = all_on();
            let result = ok(
                "atomicAdd",
                stages,
                Some(atomic(WgslScalar::I32, RW, true)),
                NO_ENABLE,
                &caps,
            );
            assert_eq!(result, BuiltinAcceptance::Accepted);
            assert_eq!(caps.asked(), keys);

            let caps = all_on();
            let operand = texture(TextureFormat::Rgba8Unorm, StorageTextureAccess::WriteOnly);
            let _ = ok("textureStore", stages, Some(operand), NO_ENABLE, &caps);
            assert_eq!(caps.asked(), keys);

            let caps = all_on();
            let operand = texture(TextureFormat::R32Uint, StorageTextureAccess::Atomic);
            let _ = ok("textureAtomicAdd", stages, Some(operand), NO_ENABLE, &caps);
            let mut want = vec!["feature:TEXTURE_ATOMIC"];
            want.extend(keys);
            assert_eq!(caps.asked(), want);
        }
        let off = all_on().with(V, CapabilityLevel::S0);
        assert_eq!(
            reason(
                "textureStore",
                ShaderStageSet::VERTEX,
                Some(texture(
                    TextureFormat::R32Float,
                    StorageTextureAccess::ReadWrite
                )),
                NO_ENABLE,
                &off
            ),
            "language item not supported by device: textureStore: VERTEX_WRITABLE_STORAGE=S0"
        );
    }

    // TASK-1624: Workgroup の atomic は鍵を引かず、compute 系だけで通る。
    #[test]
    fn workgroup_atomic_stage_rule() {
        for stage in [
            ShaderStageSet::COMPUTE,
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
            ShaderStageSet::NONE,
        ] {
            let caps = all_on();
            let r = ok(
                "atomicLoad",
                stage,
                Some(atomic(WgslScalar::U32, AddressSpace::Workgroup, false)),
                NO_ENABLE,
                &caps,
            );
            assert_eq!(r, BuiltinAcceptance::Accepted);
            assert!(caps.asked().is_empty());
        }
        for stage in [
            ShaderStageSet::VERTEX,
            ShaderStageSet::FRAGMENT,
            ShaderStageSet::RAY_GENERATION,
            ShaderStageSet::MISS,
            ShaderStageSet::COMPUTE | ShaderStageSet::VERTEX,
        ] {
            let caps = all_on();
            assert_eq!(
                reason(
                    "atomicLoad",
                    stage,
                    Some(atomic(WgslScalar::I32, AddressSpace::Workgroup, false)),
                    NO_ENABLE,
                    &caps
                ),
                "language rule not satisfied: atomicLoad: stage"
            );
            assert!(caps.asked().is_empty());
        }
    }

    // TASK-1624: atomic の引数の規則（数値型・空間・アクセス）。
    #[test]
    fn atomic_operand_rules() {
        let c = ShaderStageSet::COMPUTE;
        let caps = all_on();
        let r = |word: &str, operand| reason(word, c, Some(operand), NO_ENABLE, &caps);
        for scalar in [
            WgslScalar::Bool,
            WgslScalar::F16,
            WgslScalar::F64,
            WgslScalar::I16,
        ] {
            assert_eq!(
                r("atomicAdd", atomic(scalar, RW, false)),
                "language rule not satisfied: atomicAdd: operand"
            );
        }
        for word in ["atomicLoad", "atomicMax", "atomicCompareExchangeWeak"] {
            assert_eq!(
                r(word, atomic(WgslScalar::F32, RW, false)),
                format!("language rule not satisfied: {word}: operand")
            );
        }
        assert_eq!(
            r(
                "atomicAdd",
                atomic(WgslScalar::F32, AddressSpace::Workgroup, false)
            ),
            "language rule not satisfied: atomicAdd: address space"
        );
        assert_eq!(
            r(
                "atomicAdd",
                atomic(WgslScalar::I32, AddressSpace::Private, false)
            ),
            "language rule not satisfied: atomicAdd: address space"
        );
        for mode in [AccessMode::Read, AccessMode::Write] {
            assert_eq!(
                r(
                    "atomicLoad",
                    atomic(WgslScalar::U32, AddressSpace::Storage(mode), false)
                ),
                "language rule not satisfied: atomicLoad: access mode"
            );
        }
        assert_eq!(
            reason("atomicLoad", c, None, NO_ENABLE, &caps),
            "language rule not satisfied: atomicLoad: operand"
        );
        assert!(caps.asked().is_empty());
    }

    // TASK-1624: 64 ビットの atomic は緩い組と厳しい組で要る機能が分かれる。
    #[test]
    fn int64_atomic_needs() {
        const MM: &str = "feature:SHADER_INT64_ATOMIC_MIN_MAX";
        const ALL: &str = "feature:SHADER_INT64_ATOMIC_ALL_OPS";
        let c = ShaderStageSet::COMPUTE;
        let only = |key| Recorder::new(CapabilityLevel::S0).with(key, CapabilityLevel::S2);
        for word in ["atomicMin", "atomicMax"] {
            for scalar in [WgslScalar::I64, WgslScalar::U64] {
                let op = Some(atomic(scalar, RW, false));
                assert_eq!(
                    ok(word, c, op, NO_ENABLE, &only(MM)),
                    BuiltinAcceptance::Accepted
                );
                assert_eq!(
                    ok(word, c, op, NO_ENABLE, &only(ALL)),
                    BuiltinAcceptance::Accepted
                );
            }
        }
        let strict = [
            ("atomicMax", atomic(WgslScalar::I64, RW, true)),
            (
                "atomicMax",
                atomic(WgslScalar::I64, AddressSpace::Workgroup, false),
            ),
            ("atomicAdd", atomic(WgslScalar::U64, RW, false)),
            (
                "atomicLoad",
                atomic(WgslScalar::U64, AddressSpace::Workgroup, false),
            ),
        ];
        for (word, op) in strict {
            assert_eq!(
                reason(word, c, Some(op), NO_ENABLE, &only(MM)),
                format!(
                    "language item not supported by device: {word}: SHADER_INT64_ATOMIC_ALL_OPS=S0"
                )
            );
            assert_eq!(
                ok(word, c, Some(op), NO_ENABLE, &only(ALL)),
                BuiltinAcceptance::Accepted
            );
        }
    }

    // TASK-1624: テクスチャの atomic と textureStore の引数の規則。
    #[test]
    fn texture_operand_rules() {
        let c = ShaderStageSet::COMPUTE;
        let caps = all_on();
        let at = StorageTextureAccess::Atomic;
        for word in ["textureAtomicAdd", "textureAtomicMax", "textureAtomicXor"] {
            for format in [TextureFormat::R32Sint, TextureFormat::R32Uint] {
                assert_eq!(
                    ok(word, c, Some(texture(format, at)), NO_ENABLE, &caps),
                    BuiltinAcceptance::Accepted
                );
            }
            assert_eq!(
                reason(
                    word,
                    c,
                    Some(texture(TextureFormat::R32Float, at)),
                    NO_ENABLE,
                    &caps
                ),
                format!("language rule not satisfied: {word}: operand")
            );
            assert_eq!(
                reason(
                    word,
                    c,
                    Some(texture(
                        TextureFormat::R32Uint,
                        StorageTextureAccess::ReadWrite
                    )),
                    NO_ENABLE,
                    &caps
                ),
                format!("language rule not satisfied: {word}: access mode")
            );
        }
        for word in ["textureAtomicMin", "textureAtomicMax"] {
            let off = all_on().with("feature:TEXTURE_INT64_ATOMIC", CapabilityLevel::S0);
            assert_eq!(
                reason(
                    word,
                    c,
                    Some(texture(TextureFormat::R64Uint, at)),
                    NO_ENABLE,
                    &off
                ),
                format!("language item not supported by device: {word}: TEXTURE_INT64_ATOMIC=S0")
            );
            assert_eq!(
                ok(
                    word,
                    c,
                    Some(texture(TextureFormat::R64Uint, at)),
                    NO_ENABLE,
                    &caps
                ),
                BuiltinAcceptance::Accepted
            );
        }
        for word in [
            "textureAtomicAdd",
            "textureAtomicAnd",
            "textureAtomicOr",
            "textureAtomicXor",
        ] {
            assert_eq!(
                reason(
                    word,
                    c,
                    Some(texture(TextureFormat::R64Uint, at)),
                    NO_ENABLE,
                    &caps
                ),
                format!("language rule not satisfied: {word}: operand")
            );
        }
        for access in [
            StorageTextureAccess::WriteOnly,
            StorageTextureAccess::ReadWrite,
        ] {
            for format in [TextureFormat::Rgba8Unorm, TextureFormat::R32Float] {
                assert_eq!(
                    ok(
                        "textureStore",
                        c,
                        Some(texture(format, access)),
                        NO_ENABLE,
                        &caps
                    ),
                    BuiltinAcceptance::Accepted
                );
            }
        }
        for access in [StorageTextureAccess::ReadOnly, StorageTextureAccess::Atomic] {
            assert_eq!(
                reason(
                    "textureStore",
                    c,
                    Some(texture(TextureFormat::Rgba8Unorm, access)),
                    NO_ENABLE,
                    &caps
                ),
                "language rule not satisfied: textureStore: access mode"
            );
        }
        assert_eq!(
            reason("textureStore", c, None, NO_ENABLE, &caps),
            "language rule not satisfied: textureStore: operand"
        );
    }

    // TASK-1624: subgroup と quad の機能・ステージ・値。
    #[test]
    fn subgroup_rules() {
        let c = ShaderStageSet::COMPUTE;
        let caps = all_on();
        assert_eq!(
            ok("subgroupAll", c, None, NO_ENABLE, &caps),
            BuiltinAcceptance::Accepted
        );
        assert_eq!(caps.asked(), ["feature:SUBGROUP", "feature:SUBGROUP.VOTE"]);
        let caps = all_on();
        let _ = ok(
            "subgroupShuffleUp",
            ShaderStageSet::VERTEX,
            None,
            NO_ENABLE,
            &caps,
        );
        assert_eq!(
            caps.asked(),
            [
                "feature:SUBGROUP",
                "feature:SUBGROUP.SHUFFLE_RELATIVE",
                "feature:SUBGROUP_VERTEX"
            ]
        );
        let off = all_on().with("feature:SUBGROUP_VERTEX", CapabilityLevel::S1);
        assert_eq!(
            reason("subgroupAdd", ShaderStageSet::VERTEX, None, NO_ENABLE, &off),
            "language item not supported by device: subgroupAdd: SUBGROUP_VERTEX=S1"
        );
        assert_eq!(
            ok("subgroupAdd", c, None, NO_ENABLE, &off),
            BuiltinAcceptance::Accepted
        );
        let caps = all_on();
        assert_eq!(
            ok("subgroupBarrier", c, None, NO_ENABLE, &caps),
            BuiltinAcceptance::RequiresUniformControlFlow
        );
        assert_eq!(
            caps.asked(),
            [
                "feature:SUBGROUP",
                "feature:SUBGROUP_BARRIER",
                "feature:SUBGROUP.BASIC"
            ]
        );
        assert_eq!(
            reason(
                "subgroupBarrier",
                ShaderStageSet::VERTEX,
                None,
                NO_ENABLE,
                &all_on()
            ),
            "language rule not satisfied: subgroupBarrier: stage"
        );
        for word in QUAD {
            assert_eq!(
                ok(word, ShaderStageSet::MESH, None, NO_ENABLE, &all_on()),
                BuiltinAcceptance::Accepted
            );
            assert_eq!(
                reason(word, ShaderStageSet::VERTEX, None, NO_ENABLE, &all_on()),
                format!("language rule not satisfied: {word}: stage")
            );
        }
        for stage in [
            ShaderStageSet::FRAGMENT,
            ShaderStageSet::RAY_GENERATION,
            ShaderStageSet::ANY_HIT,
            ShaderStageSet::CLOSEST_HIT,
            ShaderStageSet::MISS,
        ] {
            let caps = all_on();
            assert_eq!(
                reason("subgroupAll", stage, None, NO_ENABLE, &caps),
                "language rule not satisfied: subgroupAll: stage"
            );
            assert!(caps.asked().is_empty());
        }
    }

    // TASK-1624: 協調行列とレイの語。
    #[test]
    fn cooperative_and_ray_words() {
        let coop = "enable wgpu_cooperative_matrix;";
        let caps = all_on();
        assert_eq!(
            ok(
                "coopMultiplyAdd",
                ShaderStageSet::COMPUTE,
                None,
                coop,
                &caps
            ),
            BuiltinAcceptance::RequiresUniformControlFlow
        );
        assert_eq!(caps.asked(), ["feature:EXPERIMENTAL_COOPERATIVE_MATRIX"]);
        for stage in [
            ShaderStageSet::TASK,
            ShaderStageSet::MESH,
            ShaderStageSet::FRAGMENT,
        ] {
            assert_eq!(
                reason("coopMultiplyAdd", stage, None, coop, &all_on()),
                "language rule not satisfied: coopMultiplyAdd: stage"
            );
        }
        for word in ["coopLoadT", "coopStoreT"] {
            assert_eq!(
                reason(word, ShaderStageSet::COMPUTE, None, coop, &all_on()),
                format!("language item not accepted: {word}")
            );
        }
        let ray = "enable wgpu_ray_query, wgpu_ray_query_vertex_return, wgpu_ray_tracing_pipeline;";
        for word in RAY_QUERY.iter().chain(RAY_VERTEX).chain(RAY_TRACE) {
            for stage in ALL_STAGES {
                assert_eq!(
                    ok(word, stage, None, ray, &all_on()),
                    BuiltinAcceptance::Accepted
                );
            }
        }
        let caps = all_on();
        let _ = ok(
            "getCandidateHitVertexPositions",
            ShaderStageSet::COMPUTE,
            None,
            ray,
            &caps,
        );
        assert_eq!(
            caps.asked(),
            [
                "feature:EXPERIMENTAL_RAY_QUERY",
                "feature:EXPERIMENTAL_RAY_HIT_VERTEX_RETURN"
            ]
        );
    }

    // TASK-1624: 能力を要る全部の語は、全機能が Unsupported なら正しい入力でも拒む。
    #[test]
    fn unsupported_everywhere_rejects_every_needing_word() {
        let all_decl = concat!(
            "enable wgpu_cooperative_matrix, wgpu_ray_query, ",
            "wgpu_ray_query_vertex_return, wgpu_ray_tracing_pipeline;"
        );
        let c = ShaderStageSet::COMPUTE;
        let mut cases: Vec<(&str, Option<BuiltinOperand>)> = Vec::new();
        for w in ATOMIC_MIN_MAX.iter().chain(ATOMIC_OTHER) {
            cases.push((w, Some(atomic(WgslScalar::I64, RW, false))));
        }
        for w in ATOMIC_FLOAT {
            cases.push((w, Some(atomic(WgslScalar::F32, RW, false))));
        }
        for w in TEXTURE_ATOMIC_WIDE.iter().chain(TEXTURE_ATOMIC_NARROW) {
            cases.push((
                w,
                Some(texture(
                    TextureFormat::R32Uint,
                    StorageTextureAccess::Atomic,
                )),
            ));
        }
        for w in SUBGROUP_VOTE_WORDS
            .iter()
            .chain(SUBGROUP_ARITHMETIC_WORDS)
            .chain(SUBGROUP_BALLOT_WORDS)
            .chain(SUBGROUP_SHUFFLE_WORDS)
            .chain(SUBGROUP_SHUFFLE_RELATIVE_WORDS)
            .chain(SUBGROUP_BARRIER_WORDS)
            .chain(QUAD)
            .chain(COOPERATIVE_MULTIPLY_ADD)
            .chain(RAY_QUERY)
            .chain(RAY_VERTEX)
            .chain(RAY_TRACE)
        {
            cases.push((w, None));
        }
        assert_eq!(cases.len(), 2 + 6 + 3 + 6 + 21 + 4 + 1 + 10);
        let caps = Recorder::new(CapabilityLevel::Unsupported);
        for (word, operand) in cases {
            let message = reason(word, c, operand, all_decl, &caps);
            let prefix = format!("language item not supported by device: {word}: ");
            assert!(message.starts_with(&prefix), "{word}: {message}");
        }
    }

    // TASK-1624: 宣言・ステージ・引数が外れるときは先の規則の文言が返り、問合せはしない。
    #[test]
    fn rules_precede_capability_query() {
        let caps = all_off();
        assert_eq!(
            reason(
                "coopMultiplyAdd",
                ShaderStageSet::FRAGMENT,
                None,
                NO_ENABLE,
                &caps
            ),
            "language rule not satisfied: coopMultiplyAdd: enable wgpu_cooperative_matrix"
        );
        assert_eq!(
            reason(
                "atomicAdd",
                ShaderStageSet::COMPUTE,
                Some(atomic(WgslScalar::Bool, RW, false)),
                NO_ENABLE,
                &caps
            ),
            "language rule not satisfied: atomicAdd: operand"
        );
        assert_eq!(
            reason(
                "subgroupAll",
                ShaderStageSet::FRAGMENT,
                None,
                NO_ENABLE,
                &caps
            ),
            "language rule not satisfied: subgroupAll: stage"
        );
        let e = BuiltinCall::new("traceRay", ShaderStageSet::MISS).in_const_expression();
        assert_eq!(
            check_with(e, &EnabledExtensions::default(), &caps),
            Err("language rule not satisfied: traceRay: const expression".to_string())
        );
        assert!(caps.asked().is_empty());
    }

    // TASK-1624: 一様な制御流を要る語は、能力と宣言がそろっても Accepted を返さない。
    #[test]
    fn uniform_words_never_accepted() {
        let all_decl = "enable wgpu_cooperative_matrix;";
        for (word, source) in [
            ("coopMultiplyAdd", all_decl),
            ("subgroupBarrier", NO_ENABLE),
            ("workgroupBarrier", NO_ENABLE),
        ] {
            assert_eq!(
                ok(word, ShaderStageSet::COMPUTE, None, source, &all_on()),
                BuiltinAcceptance::RequiresUniformControlFlow
            );
        }
    }

    // TASK-1624: 型の関数。
    #[test]
    fn type_functions() {
        let loc = DiagnosticLocation::new(1, 2, 3, 4);
        let at = |r: Result<(), ContractError>| reject_reason(r.unwrap_err());
        // atomic<T>
        let caps = all_off();
        assert!(check_atomic_type(WgslScalar::U32, RW, None, &caps).is_ok());
        assert!(check_atomic_type(WgslScalar::I32, AddressSpace::Workgroup, None, &caps).is_ok());
        assert!(caps.asked().is_empty());
        assert_eq!(
            at(check_atomic_type(WgslScalar::I64, RW, Some(loc), &caps)),
            concat!(
                "1:2: language item not supported by device: atomic<i64>: ",
                "SHADER_INT64_ATOMIC_MIN_MAX=S0, SHADER_INT64_ATOMIC_ALL_OPS=S0"
            )
        );
        assert_eq!(
            at(check_atomic_type(WgslScalar::F32, RW, None, &caps)),
            "language item not supported by device: atomic<f32>: SHADER_FLOAT32_ATOMIC=S0"
        );
        assert_eq!(
            at(check_atomic_type(
                WgslScalar::F32,
                AddressSpace::Workgroup,
                None,
                &caps
            )),
            "language rule not satisfied: atomic<f32>: address space"
        );
        assert_eq!(
            at(check_atomic_type(WgslScalar::F16, RW, None, &caps)),
            "language rule not satisfied: atomic<f16>: operand"
        );
        assert_eq!(
            at(check_atomic_type(
                WgslScalar::U32,
                AddressSpace::Storage(AccessMode::Read),
                None,
                &caps
            )),
            "language rule not satisfied: atomic<u32>: access mode"
        );
        assert!(check_atomic_type(WgslScalar::U64, RW, None, &all_on()).is_ok());
        // レイの構造体
        let rq = enabled("enable wgpu_ray_query;");
        let rt = enabled("enable wgpu_ray_tracing_pipeline;");
        assert!(check_ray_struct_type("RayDesc", &rq, None, &all_on()).is_ok());
        assert!(check_ray_struct_type("RayIntersection", &rt, None, &all_on()).is_ok());
        assert_eq!(
            at(check_ray_struct_type(
                "RayDesc",
                &EnabledExtensions::default(),
                None,
                &all_on()
            )),
            "language rule not satisfied: RayDesc: enable wgpu_ray_query or wgpu_ray_tracing_pipeline"
        );
        assert_eq!(
            at(check_ray_struct_type("RayDesc", &rq, None, &all_off())),
            concat!(
                "language item not supported by device: RayDesc: ",
                "EXPERIMENTAL_RAY_QUERY=S0, EXPERIMENTAL_RAY_TRACING_PIPELINES=S0"
            )
        );
        assert_eq!(
            at(check_ray_struct_type("Ray", &rq, Some(loc), &all_on())),
            "1:2: language item not recognized: Ray"
        );
        // 協調行列
        let cm = enabled("enable wgpu_cooperative_matrix;");
        let s8 = CooperativeMatrixSize::Size8x8;
        let s16 = CooperativeMatrixSize::Size16x16;
        let shapes = [(s8, WgslScalar::F16), (s16, WgslScalar::F32)];
        assert!(
            check_cooperative_matrix_type(s8, WgslScalar::F16, &shapes, &cm, None, &all_on())
                .is_ok()
        );
        assert!(
            check_cooperative_matrix_type(s16, WgslScalar::F32, &shapes, &cm, None, &all_on())
                .is_ok()
        );
        assert_eq!(
            at(check_cooperative_matrix_type(
                s8,
                WgslScalar::F32,
                &shapes,
                &cm,
                None,
                &all_on()
            )),
            "language rule not satisfied: coop_mat8x8<f32>: matrix shape"
        );
        assert_eq!(
            at(check_cooperative_matrix_type(
                s16,
                WgslScalar::F16,
                &[],
                &cm,
                None,
                &all_on()
            )),
            "language rule not satisfied: coop_mat16x16<f16>: matrix shape"
        );
        assert_eq!(
            at(check_cooperative_matrix_type(
                s8,
                WgslScalar::I32,
                &shapes,
                &cm,
                None,
                &all_on()
            )),
            "language rule not satisfied: coop_mat8x8<i32>: operand"
        );
        assert_eq!(
            at(check_cooperative_matrix_type(
                s8,
                WgslScalar::F16,
                &shapes,
                &EnabledExtensions::default(),
                None,
                &all_on()
            )),
            "language rule not satisfied: coop_mat8x8<f16>: enable wgpu_cooperative_matrix"
        );
        assert_eq!(
            at(check_cooperative_matrix_type(
                s8,
                WgslScalar::F16,
                &shapes,
                &cm,
                None,
                &all_off()
            )),
            concat!(
                "language item not supported by device: coop_mat8x8<f16>: ",
                "EXPERIMENTAL_COOPERATIVE_MATRIX=S0"
            )
        );
    }
}
