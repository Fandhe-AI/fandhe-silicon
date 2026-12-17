//! 組み込み関数の名前と使われ方の組を受理表に照らす入口（TASK-1624）。feature `wgsl` の裏。
//!
//! 入力は語・届くステージ・引数の種別・定数式の文脈の組。名前解決も型検査もせず、
//! 状態・ファイル・背後実装に触れない純粋関数で、panic しない。

use super::acceptance::{
    AddressSpace, Rule, WgslScalar, not_accepted, not_recognized, rule_violation,
};
use crate::binding::ShaderStageSet;
use crate::compile_diagnostic::DiagnosticLocation;
use crate::error::ContractError;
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
        }
    }
}

/// 要る引数の種別。
#[derive(Clone, Copy)]
enum OperandKind {
    NotAllowed,
    ScalarF32,
    WorkgroupPointer,
}

/// 表の 1 行。語の並びが同じ規則を共有する。`outcome` が `None` の語はどの組でも拒む。
struct Row {
    names: &'static [&'static str],
    in_const: bool,
    stages: StageKind,
    operand: OperandKind,
    outcome: Option<BuiltinAcceptance>,
}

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

/// 組み込み関数の呼び出しを受理表に照らし、受理か拒否を返す。
///
/// 照らす順は、表に無い名前、どの組でも拒む語、定数式の文脈、ステージ、引数の種別と数値型、
/// アドレス空間。最初に外れた 1 件だけを返す。ステージは `stages` の含む段の全部が許されるときだけ通り、
/// 空の集合ではステージの規則を当てない。
///
/// 引数の型の組・個数・オーバーロードは見ない。通ったことは型が正しいことを意味しない。
/// `requires` の宣言は見ない。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
///
/// # Examples
///
/// ```
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// use fandhe_silicon_core::wgsl::{BuiltinAcceptance, BuiltinCall, check_builtin_function};
///
/// let call = BuiltinCall::new("sin", ShaderStageSet::VERTEX);
/// assert_eq!(check_builtin_function(&call).unwrap(), BuiltinAcceptance::Accepted);
/// ```
///
/// ```
/// use fandhe_silicon_core::binding::ShaderStageSet;
/// use fandhe_silicon_core::compile_diagnostic::DiagnosticLocation;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::wgsl::{BuiltinCall, check_builtin_function};
///
/// let call = BuiltinCall::new("textureSample", ShaderStageSet::COMPUTE)
///     .at(DiagnosticLocation::new(3, 5, 20, 13));
/// match check_builtin_function(&call) {
///     Err(ContractError::ArtifactRejected { kind, reason }) => {
///         assert_eq!(kind, "wgsl");
///         assert_eq!(reason, "3:5: language rule not satisfied: textureSample: stage");
///     }
///     other => panic!("{other:?}"),
/// }
/// ```
pub fn check_builtin_function(call: &BuiltinCall<'_>) -> Result<BuiltinAcceptance, ContractError> {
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
    if !row.stages.allowed().contains(call.stages) {
        return Err(rule_violation(word, Rule::Stage, location));
    }
    match (row.operand, call.operand) {
        (OperandKind::NotAllowed, None) => {}
        (OperandKind::ScalarF32, Some(BuiltinOperand::Scalar(WgslScalar::F32))) => {}
        (OperandKind::WorkgroupPointer, Some(BuiltinOperand::Pointer { space })) => {
            if space != AddressSpace::Workgroup {
                return Err(rule_violation(word, Rule::AddressSpace, location));
            }
        }
        _ => return Err(rule_violation(word, Rule::Operand, location)),
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::REJECTION_KIND;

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
        check_builtin_function(&call).map_err(|e| match e {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, REJECTION_KIND);
                assert_eq!(kind, "wgsl");
                reason
            }
            other => panic!("{other:?}"),
        })
    }

    fn call(name: &str, stages: ShaderStageSet) -> BuiltinCall<'_> {
        BuiltinCall::new(name, stages)
    }

    // TASK-1624: 語は群ごとの数のとおりで、全体で重ならない。
    #[test]
    fn table_has_no_duplicate_words() {
        let groups: [(&[&str], usize); 10] = [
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
        ];
        let mut all: Vec<&str> = Vec::new();
        for (names, count) in groups {
            assert_eq!(names.len(), count);
            all.extend_from_slice(names);
        }
        let total = all.len();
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
}
