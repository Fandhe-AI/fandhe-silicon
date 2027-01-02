//! Vulkan の描画パイプラインの生成（TASK-871 のポインタ。説明は `docs/vulkan-render-pipeline.md`）。
//!
//! 入力の照らし・作成に使う値・下位の失敗の写しは、device にも下位の API にも触らない関数で持つ。
//! 照らしの後、生成の門が開くビルド（この crate の単体試験のビルド）で、固定の語の列と入口名の組だけを下位の作成へ進める。
//! ほかの入力とほかのビルドには `Unsupported` を返す。
//! 作った物は、compute と識別子の源を共有する device の表（`PipelineTable`）が持ち、device の `Drop` が破棄する。

use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::sync::PoisonError;

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::DepthFormat;

use super::compute::{
    BindingLimits, DescriptorSetCalls, PIPELINE_CREATION_ENABLED, PipelineCalls, PipelineOrigin,
    PipelineTable, TakeTargetError, VulkanPipelineCalls, binding_numbers, check_binding_numbers,
    checked_binding_count, classify_pipeline_input, entry_point_name,
};
use super::dispatch::{BindingWrite, DispatchTarget};
use super::{BACKEND, InFlightUses, VulkanDevice};

/// pipeline layout に持たせる頂点の段の push constant の範囲のバイト数。
pub(super) const RENDER_PUSH_CONSTANT_CAPACITY: u32 = 64;

/// 1 つの描画パイプラインの記述子 pool が持つ記述子セットの数（`maxSets`）。
pub(super) const RENDER_DESC_SET_CAPACITY: u32 = 32;

/// 門が通す頂点の語の列。束縛 0 の `vec4` の列を頂点の番号で読んで、定数の 4×4 の行列を掛けて位置に書く。
/// storage buffer は番号 0 の 1 個（読むだけ）、定数は 64 バイト。
const ADMITTED_VERTEX_WORDS: [u32; 312] = [
    0x07230203, 0x00010600, 0x0008000b, 0x00000024, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0009000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000d, 0x00000013, 0x0000001a,
    0x0000001c, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d, 0x00000000,
    0x00060005, 0x0000000b, 0x505f6c67, 0x65567265, 0x78657472, 0x00000000, 0x00060006, 0x0000000b,
    0x00000000, 0x505f6c67, 0x7469736f, 0x006e6f69, 0x00070006, 0x0000000b, 0x00000001, 0x505f6c67,
    0x746e696f, 0x657a6953, 0x00000000, 0x00070006, 0x0000000b, 0x00000002, 0x435f6c67, 0x4470696c,
    0x61747369, 0x0065636e, 0x00070006, 0x0000000b, 0x00000003, 0x435f6c67, 0x446c6c75, 0x61747369,
    0x0065636e, 0x00030005, 0x0000000d, 0x00000000, 0x00050005, 0x00000011, 0x6e617254, 0x726f6673,
    0x0000006d, 0x00050006, 0x00000011, 0x00000000, 0x7274616d, 0x00007869, 0x00030005, 0x00000013,
    0x00000000, 0x00050005, 0x00000018, 0x74726556, 0x73656369, 0x00000000, 0x00060006, 0x00000018,
    0x00000000, 0x69736f70, 0x6e6f6974, 0x00000073, 0x00030005, 0x0000001a, 0x00000000, 0x00060005,
    0x0000001c, 0x565f6c67, 0x65747265, 0x646e4978, 0x00007865, 0x00030047, 0x0000000b, 0x00000002,
    0x00050048, 0x0000000b, 0x00000000, 0x0000000b, 0x00000000, 0x00050048, 0x0000000b, 0x00000001,
    0x0000000b, 0x00000001, 0x00050048, 0x0000000b, 0x00000002, 0x0000000b, 0x00000003, 0x00050048,
    0x0000000b, 0x00000003, 0x0000000b, 0x00000004, 0x00030047, 0x00000011, 0x00000002, 0x00040048,
    0x00000011, 0x00000000, 0x00000005, 0x00050048, 0x00000011, 0x00000000, 0x00000007, 0x00000010,
    0x00050048, 0x00000011, 0x00000000, 0x00000023, 0x00000000, 0x00040047, 0x00000017, 0x00000006,
    0x00000010, 0x00030047, 0x00000018, 0x00000002, 0x00040048, 0x00000018, 0x00000000, 0x00000018,
    0x00050048, 0x00000018, 0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x0000001a, 0x00000018,
    0x00040047, 0x0000001a, 0x00000021, 0x00000000, 0x00040047, 0x0000001a, 0x00000022, 0x00000000,
    0x00040047, 0x0000001c, 0x0000000b, 0x0000002a, 0x00020013, 0x00000002, 0x00030021, 0x00000003,
    0x00000002, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000004,
    0x00040015, 0x00000008, 0x00000020, 0x00000000, 0x0004002b, 0x00000008, 0x00000009, 0x00000001,
    0x0004001c, 0x0000000a, 0x00000006, 0x00000009, 0x0006001e, 0x0000000b, 0x00000007, 0x00000006,
    0x0000000a, 0x0000000a, 0x00040020, 0x0000000c, 0x00000003, 0x0000000b, 0x0004003b, 0x0000000c,
    0x0000000d, 0x00000003, 0x00040015, 0x0000000e, 0x00000020, 0x00000001, 0x0004002b, 0x0000000e,
    0x0000000f, 0x00000000, 0x00040018, 0x00000010, 0x00000007, 0x00000004, 0x0003001e, 0x00000011,
    0x00000010, 0x00040020, 0x00000012, 0x00000009, 0x00000011, 0x0004003b, 0x00000012, 0x00000013,
    0x00000009, 0x00040020, 0x00000014, 0x00000009, 0x00000010, 0x0003001d, 0x00000017, 0x00000007,
    0x0003001e, 0x00000018, 0x00000017, 0x00040020, 0x00000019, 0x0000000c, 0x00000018, 0x0004003b,
    0x00000019, 0x0000001a, 0x0000000c, 0x00040020, 0x0000001b, 0x00000001, 0x0000000e, 0x0004003b,
    0x0000001b, 0x0000001c, 0x00000001, 0x00040020, 0x0000001e, 0x0000000c, 0x00000007, 0x00040020,
    0x00000022, 0x00000003, 0x00000007, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003,
    0x000200f8, 0x00000005, 0x00050041, 0x00000014, 0x00000015, 0x00000013, 0x0000000f, 0x0004003d,
    0x00000010, 0x00000016, 0x00000015, 0x0004003d, 0x0000000e, 0x0000001d, 0x0000001c, 0x00060041,
    0x0000001e, 0x0000001f, 0x0000001a, 0x0000000f, 0x0000001d, 0x0004003d, 0x00000007, 0x00000020,
    0x0000001f, 0x00050091, 0x00000007, 0x00000021, 0x00000016, 0x00000020, 0x00050041, 0x00000022,
    0x00000023, 0x0000000d, 0x0000000f, 0x0003003e, 0x00000023, 0x00000021, 0x000100fd, 0x00010038,
];

/// 門が通すフラグメントの語の列。location 0 に固定の色を書く。storage buffer も定数も使わない。
const ADMITTED_FRAGMENT_WORDS: [u32; 91] = [
    0x07230203, 0x00010600, 0x0008000b, 0x0000000e, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0006000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000, 0x00000009, 0x00030010, 0x00000004,
    0x00000007, 0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d, 0x00000000,
    0x00040005, 0x00000009, 0x6f6c6f63, 0x00000072, 0x00040047, 0x00000009, 0x0000001e, 0x00000000,
    0x00020013, 0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020,
    0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00040020, 0x00000008, 0x00000003, 0x00000007,
    0x0004003b, 0x00000008, 0x00000009, 0x00000003, 0x0004002b, 0x00000006, 0x0000000a, 0x3f800000,
    0x0004002b, 0x00000006, 0x0000000b, 0x3f000000, 0x0004002b, 0x00000006, 0x0000000c, 0x3e800000,
    0x0007002c, 0x00000007, 0x0000000d, 0x0000000a, 0x0000000b, 0x0000000c, 0x0000000a, 0x00050036,
    0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005, 0x0003003e, 0x00000009,
    0x0000000d, 0x000100fd, 0x00010038,
];

/// 門が通す、定数を使わない頂点の語の列。束縛 0 の `vec4` の列を頂点の番号で読んで、そのまま位置に書く。
const ADMITTED_PLAIN_VERTEX_WORDS: [u32; 248] = [
    0x07230203, 0x00010600, 0x0008000b, 0x0000001c, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0008000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000d, 0x00000013, 0x00000015,
    0x00030003, 0x00000002, 0x000001c2, 0x00040005, 0x00000004, 0x6e69616d, 0x00000000, 0x00060005,
    0x0000000b, 0x505f6c67, 0x65567265, 0x78657472, 0x00000000, 0x00060006, 0x0000000b, 0x00000000,
    0x505f6c67, 0x7469736f, 0x006e6f69, 0x00070006, 0x0000000b, 0x00000001, 0x505f6c67, 0x746e696f,
    0x657a6953, 0x00000000, 0x00070006, 0x0000000b, 0x00000002, 0x435f6c67, 0x4470696c, 0x61747369,
    0x0065636e, 0x00070006, 0x0000000b, 0x00000003, 0x435f6c67, 0x446c6c75, 0x61747369, 0x0065636e,
    0x00030005, 0x0000000d, 0x00000000, 0x00050005, 0x00000011, 0x74726556, 0x73656369, 0x00000000,
    0x00060006, 0x00000011, 0x00000000, 0x69736f70, 0x6e6f6974, 0x00000073, 0x00030005, 0x00000013,
    0x00000000, 0x00060005, 0x00000015, 0x565f6c67, 0x65747265, 0x646e4978, 0x00007865, 0x00030047,
    0x0000000b, 0x00000002, 0x00050048, 0x0000000b, 0x00000000, 0x0000000b, 0x00000000, 0x00050048,
    0x0000000b, 0x00000001, 0x0000000b, 0x00000001, 0x00050048, 0x0000000b, 0x00000002, 0x0000000b,
    0x00000003, 0x00050048, 0x0000000b, 0x00000003, 0x0000000b, 0x00000004, 0x00040047, 0x00000010,
    0x00000006, 0x00000010, 0x00030047, 0x00000011, 0x00000002, 0x00040048, 0x00000011, 0x00000000,
    0x00000018, 0x00050048, 0x00000011, 0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x00000013,
    0x00000018, 0x00040047, 0x00000013, 0x00000021, 0x00000000, 0x00040047, 0x00000013, 0x00000022,
    0x00000000, 0x00040047, 0x00000015, 0x0000000b, 0x0000002a, 0x00020013, 0x00000002, 0x00030021,
    0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006,
    0x00000004, 0x00040015, 0x00000008, 0x00000020, 0x00000000, 0x0004002b, 0x00000008, 0x00000009,
    0x00000001, 0x0004001c, 0x0000000a, 0x00000006, 0x00000009, 0x0006001e, 0x0000000b, 0x00000007,
    0x00000006, 0x0000000a, 0x0000000a, 0x00040020, 0x0000000c, 0x00000003, 0x0000000b, 0x0004003b,
    0x0000000c, 0x0000000d, 0x00000003, 0x00040015, 0x0000000e, 0x00000020, 0x00000001, 0x0004002b,
    0x0000000e, 0x0000000f, 0x00000000, 0x0003001d, 0x00000010, 0x00000007, 0x0003001e, 0x00000011,
    0x00000010, 0x00040020, 0x00000012, 0x0000000c, 0x00000011, 0x0004003b, 0x00000012, 0x00000013,
    0x0000000c, 0x00040020, 0x00000014, 0x00000001, 0x0000000e, 0x0004003b, 0x00000014, 0x00000015,
    0x00000001, 0x00040020, 0x00000017, 0x0000000c, 0x00000007, 0x00040020, 0x0000001a, 0x00000003,
    0x00000007, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005,
    0x0004003d, 0x0000000e, 0x00000016, 0x00000015, 0x00060041, 0x00000017, 0x00000018, 0x00000013,
    0x0000000f, 0x00000016, 0x0004003d, 0x00000007, 0x00000019, 0x00000018, 0x00050041, 0x0000001a,
    0x0000001b, 0x0000000d, 0x0000000f, 0x0003003e, 0x0000001b, 0x00000019, 0x000100fd, 0x00010038,
];

/// 門の表の語の列の入口名。
const ADMITTED_ENTRY_POINT: &CStr = c"main";

/// 門が通す組の、頂点の段が使う資源。フラグメントの段は何も使わない。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct RenderFacts {
    /// 頂点の段が読む storage buffer の番号。
    storage_slots: &'static [u32],
    /// 頂点の段の push constant のバイト数。offset 0 から。0 なら使わない。
    pub(super) constant_bytes: u32,
    /// 頂点の段が、番号 0 の storage buffer から 1 頂点について読むバイト数。
    /// シェーダーは頂点の番号の範囲を照らさないので、描画の記録はこの値で頂点の数を照らす。
    pub(super) vertex_stride: u64,
}

/// 試験が、番号 0 の storage buffer だけを持つ事実を組み立てる。
#[cfg(test)]
pub(super) fn test_facts(constant_bytes: u32, vertex_stride: u64) -> RenderFacts {
    RenderFacts {
        storage_slots: &[0],
        constant_bytes,
        vertex_stride,
    }
}

/// 門が通す組 1 件の、2 つの段の語の列と入口名、使う資源。
struct AdmittedRenderPipeline {
    vertex_words: &'static [u32],
    vertex_entry_point: &'static CStr,
    fragment_words: &'static [u32],
    fragment_entry_point: &'static CStr,
    facts: RenderFacts,
}

/// 門が通す組の表。1 行目は頂点の位置に push constant の行列を掛け、2 行目は位置をそのまま出す（定数を使わない）。
static ADMITTED_RENDER_PIPELINES: [AdmittedRenderPipeline; 2] = [
    AdmittedRenderPipeline {
        vertex_words: &ADMITTED_VERTEX_WORDS,
        vertex_entry_point: ADMITTED_ENTRY_POINT,
        fragment_words: &ADMITTED_FRAGMENT_WORDS,
        fragment_entry_point: ADMITTED_ENTRY_POINT,
        facts: RenderFacts {
            storage_slots: &[0],
            constant_bytes: 64,
            vertex_stride: 16,
        },
    },
    AdmittedRenderPipeline {
        vertex_words: &ADMITTED_PLAIN_VERTEX_WORDS,
        vertex_entry_point: ADMITTED_ENTRY_POINT,
        fragment_words: &ADMITTED_FRAGMENT_WORDS,
        fragment_entry_point: ADMITTED_ENTRY_POINT,
        facts: RenderFacts {
            storage_slots: &[0],
            constant_bytes: 0,
            vertex_stride: 16,
        },
    },
];

/// 2 つの段の語の列と入口名が全部一致する表の行。
fn admitted_render_pipeline(
    plan: &RenderPipelinePlan<'_>,
) -> Option<&'static AdmittedRenderPipeline> {
    ADMITTED_RENDER_PIPELINES.iter().find(|row| {
        row.vertex_words == plan.vertex_words
            && row.vertex_entry_point == plan.vertex_entry_point.as_c_str()
            && row.fragment_words == plan.fragment_words
            && row.fragment_entry_point == plan.fragment_entry_point.as_c_str()
    })
}

/// 下位の作成へ進めてよい表の行。門が開いていて、計画が 1 行と完全に一致し、その行の番号が全部 `slots` にあるときだけ返す。
///
/// 下位の呼び出しの `// SAFETY:` はこの照らしに依る。緩めると、safe な口から未検証の語の列がドライバーへ届く。
fn gate_admits(
    enabled: bool,
    plan: &RenderPipelinePlan<'_>,
) -> Option<&'static AdmittedRenderPipeline> {
    if !enabled {
        return None;
    }
    admitted_render_pipeline(plan).filter(|row| {
        row.facts
            .storage_slots
            .iter()
            .all(|slot| plan.bindings.contains(slot))
    })
}

/// 入力を渡す段。エラーの文に段の名前を載せるために使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenderStage {
    Vertex,
    Fragment,
}

impl RenderStage {
    /// エラーの文に載せる段の名前。
    fn name(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
        }
    }

    /// compute と分け合う部品のエラーを、描画の口のエラーに写す。
    ///
    /// `Unsupported` は `op` に替え、`ArtifactRejected` の理由と `InvalidArgument` の文は頭に段の名前を付ける。
    /// ほかの値はそのまま返す。
    fn map_error(self, op: &'static str, error: ContractError) -> ContractError {
        let stage = self.name();
        match error {
            ContractError::Unsupported { backend, .. } => {
                ContractError::Unsupported { op, backend }
            }
            ContractError::ArtifactRejected { kind, reason } => ContractError::ArtifactRejected {
                kind,
                reason: format!("{stage} stage: {reason}"),
            },
            ContractError::InvalidArgument(message) => {
                ContractError::InvalidArgument(format!("{stage} stage: {message}"))
            }
            other => other,
        }
    }
}

/// 記述子 pool の大きさ。storage buffer が `RENDER_DESC_SET_CAPACITY × count` 個。
fn descriptor_pool_size(count: u32) -> Result<vk::DescriptorPoolSize, ContractError> {
    let descriptor_count = RENDER_DESC_SET_CAPACITY.checked_mul(count).ok_or_else(|| {
        ContractError::InvalidArgument("descriptor pool size overflows u32".to_string())
    })?;
    Ok(vk::DescriptorPoolSize {
        ty: vk::DescriptorType::STORAGE_BUFFER,
        descriptor_count,
    })
}

/// pipeline layout に持たせる push constant の範囲。
fn push_constant_range() -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::VERTEX,
        offset: 0,
        size: RENDER_PUSH_CONSTANT_CAPACITY,
    }
}

/// パイプラインに宣言する深度の形式。深度なしは `UNDEFINED`、写せない形式は `Unsupported`。
fn depth_attachment_format(
    op: &'static str,
    depth: Option<DepthFormat>,
) -> Result<vk::Format, ContractError> {
    match depth {
        None => Ok(vk::Format::UNDEFINED),
        Some(DepthFormat::Depth32Float) => Ok(vk::Format::D32_SFLOAT),
        Some(_) => Err(super::unsupported(op)),
    }
}

/// 照らし終えた作成の内容。語の列の中身と入口名の有無は確かめていない。
struct RenderPipelinePlan<'a> {
    vertex_words: &'a [u32],
    fragment_words: &'a [u32],
    vertex_entry_point: CString,
    fragment_entry_point: CString,
    /// set 0 の binding の番号。`slots` の順のまま。
    bindings: Vec<u32>,
    pool_size: vk::DescriptorPoolSize,
    depth_format: vk::Format,
}

/// 入力を照らし、通ったときだけ計画を返す。
///
/// 照らす順は、頂点の種類、フラグメントの種類、`slots` の重複、数、番号の大きさ、番号 0 の有無、pool の大きさ、
/// 頂点の入口名の NUL、フラグメントの入口名の NUL、深度の形式。段の名前は、片方の段に属するエラーにだけ付く。
fn plan_render_pipeline<'a>(
    op: &'static str,
    vertex: &PipelineInput<'a>,
    fragment: &PipelineInput<'a>,
    layout: &BindingLayout,
    depth: Option<DepthFormat>,
    limits: BindingLimits,
    enabled: bool,
) -> Result<RenderPipelinePlan<'a>, ContractError> {
    let (vertex_words, vertex_entry_point) = classify_pipeline_input(vertex, enabled)
        .map_err(|error| RenderStage::Vertex.map_error(op, error))?;
    let (fragment_words, fragment_entry_point) = classify_pipeline_input(fragment, enabled)
        .map_err(|error| RenderStage::Fragment.map_error(op, error))?;
    let bindings = binding_numbers(layout)?;
    let count = checked_binding_count(bindings.len(), limits.storage_buffers)?;
    check_binding_numbers(&bindings, limits.descriptors_per_set)?;
    if !bindings.contains(&0) {
        return Err(ContractError::InvalidArgument(
            "binding layout must contain slot 0 for the vertex buffer".to_string(),
        ));
    }
    let pool_size = descriptor_pool_size(count)?;
    let vertex_entry_point = entry_point_name(vertex_entry_point)
        .map_err(|error| RenderStage::Vertex.map_error(op, error))?;
    let fragment_entry_point = entry_point_name(fragment_entry_point)
        .map_err(|error| RenderStage::Fragment.map_error(op, error))?;
    Ok(RenderPipelinePlan {
        vertex_words,
        fragment_words,
        vertex_entry_point,
        fragment_entry_point,
        bindings,
        pool_size,
        depth_format: depth_attachment_format(op, depth)?,
    })
}

/// 照らしに使う、device が捕捉した値と門の値。
struct CreationContext<'a> {
    limits: BindingLimits,
    /// 実効の版が 1.3 以上か。
    version_supported: bool,
    /// `Profile::Graphics` で作った device か。`dynamicRendering` を有効にした device だけが真。
    graphics_profile: bool,
    /// 形式を深度の描画先に使えるか。
    supports_depth: &'a dyn Fn(vk::Format) -> bool,
    enabled: bool,
}

/// ロスト、`plan_render_pipeline` の照らし、実効の版、device の profile、深度の形式の順に照らし、通ったときだけ計画を返す。
///
/// 版・profile・深度の形式が足りないときは `Unsupported`。`not_lost` は入力を見る前に 1 回だけ呼ぶ。
fn checked_plan<'a>(
    op: &'static str,
    vertex: &PipelineInput<'a>,
    fragment: &PipelineInput<'a>,
    layout: &BindingLayout,
    depth: Option<DepthFormat>,
    context: &CreationContext<'_>,
    not_lost: impl FnOnce() -> Result<(), ContractError>,
) -> Result<RenderPipelinePlan<'a>, ContractError> {
    not_lost()?;
    let plan = plan_render_pipeline(
        op,
        vertex,
        fragment,
        layout,
        depth,
        context.limits,
        context.enabled,
    )?;
    let depth_supported =
        plan.depth_format == vk::Format::UNDEFINED || (context.supports_depth)(plan.depth_format);
    if !context.version_supported || !context.graphics_profile || !depth_supported {
        return Err(super::unsupported(op));
    }
    Ok(plan)
}

impl VulkanDevice {
    /// 描画パイプラインの作成の 2 つの口の本体。`op` は呼ばれた操作の名前。
    ///
    /// `checked_plan` の後に生成の門を照らし、通ればパイプラインを作って表に入れる。門が拒む入力は `Unsupported` で、
    /// パイプラインの作成の下位の API を呼ばない。下位の失敗は呼び出しごとの値へ写し、表を変えない。
    pub(super) fn make_render_pipeline(
        &self,
        op: &'static str,
        vertex: &PipelineInput<'_>,
        fragment: &PipelineInput<'_>,
        layout: &BindingLayout,
        depth: Option<DepthFormat>,
    ) -> Result<PipelineHandle, ContractError> {
        let context = CreationContext {
            limits: BindingLimits {
                storage_buffers: self.max_compute_storage_buffers,
                descriptors_per_set: self.max_per_set_descriptors,
            },
            version_supported: self.graphics.version_supported,
            graphics_profile: self.graphics.enabled,
            supports_depth: &|format| {
                self.capabilities
                    .and_then(|captured| captured.formats)
                    .is_some_and(|formats| formats.supports_depth_stencil_attachment(format))
            },
            enabled: PIPELINE_CREATION_ENABLED,
        };
        let plan = checked_plan(op, vertex, fragment, layout, depth, &context, || {
            self.check_not_lost()
        })?;
        let Some(admitted) = gate_admits(PIPELINE_CREATION_ENABLED, &plan) else {
            return Err(super::unsupported(op));
        };
        let origin = PipelineOrigin::Caller;
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::DeviceUnavailable(format!(
                "{op}: device is not open"
            )));
        };
        let calls = VulkanPipelineCalls { device };
        let result = {
            let mut table = self
                .pipelines
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let generation = self.current_generation();
            let facts = &admitted.facts;
            let result =
                create_and_register(&calls, &mut table, op, &plan, facts, origin, generation);
            if matches!(result, Err(ContractError::DeviceLost { .. })) {
                self.note_loss(vk::Result::ERROR_DEVICE_LOST);
            }
            result
        };
        // 成功のときは呼ばない。表に残る登録を持ったまま失敗を返さないため。
        if matches!(result, Err(ContractError::DeviceLost { .. })) {
            self.settle_observed_loss()?;
        }
        Ok(PipelineHandle::__backend_new(result?, self.id))
    }
}

/// 作成で失敗しうる下位の呼び出しの種類。
#[derive(Debug, Clone, Copy)]
enum RenderPipelineCall {
    ShaderModule(RenderStage),
    DescriptorSetLayout,
    PipelineLayout,
    GraphicsPipelines,
    DescriptorPool,
}

impl RenderPipelineCall {
    /// 失敗の値に載せる呼び出しの名前。
    fn name(self) -> &'static str {
        match self {
            Self::ShaderModule(_) => "create_shader_module",
            Self::DescriptorSetLayout => "create_descriptor_set_layout",
            Self::PipelineLayout => "create_pipeline_layout",
            Self::GraphicsPipelines => "create_graphics_pipelines",
            Self::DescriptorPool => "create_descriptor_pool",
        }
    }
}

/// 下位の失敗を契約のエラーへ写す。値を返すだけで、device の状態は変えない。
fn render_pipeline_failure(
    call: RenderPipelineCall,
    result: vk::Result,
    generation: u64,
) -> ContractError {
    let op = call.name();
    let detail = format!("{op}: {result:?}");
    let backend_failure = |detail| ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail,
    };
    match result {
        vk::Result::ERROR_DEVICE_LOST => ContractError::DeviceLost { generation },
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            backend_failure(detail)
        }
        _ => match call {
            RenderPipelineCall::ShaderModule(stage) => stage.map_error(
                op,
                ContractError::ArtifactRejected {
                    kind: "spir-v",
                    reason: detail,
                },
            ),
            RenderPipelineCall::GraphicsPipelines => ContractError::ArtifactRejected {
                kind: "render-pipeline",
                reason: detail,
            },
            RenderPipelineCall::DescriptorSetLayout
            | RenderPipelineCall::PipelineLayout
            | RenderPipelineCall::DescriptorPool => backend_failure(detail),
        },
    }
}

/// set 0 の layout と pipeline layout を持つ、描画パイプライン 1 つの作成の入力。
struct GraphicsPipelineSpec<'a> {
    vertex: vk::ShaderModule,
    vertex_entry_point: &'a CStr,
    fragment: vk::ShaderModule,
    fragment_entry_point: &'a CStr,
    layout: vk::PipelineLayout,
    depth_format: vk::Format,
}

/// 色の描画先の形式。
pub(super) static COLOR_FORMATS: [vk::Format; 1] = [vk::Format::R8G8B8A8_UNORM];

/// 描画の記録で決める状態。ほかは作成の時点で固定する。
static DYNAMIC_STATES: [vk::DynamicState; 5] = [
    vk::DynamicState::VIEWPORT,
    vk::DynamicState::SCISSOR,
    vk::DynamicState::DEPTH_TEST_ENABLE,
    vk::DynamicState::DEPTH_WRITE_ENABLE,
    vk::DynamicState::DEPTH_COMPARE_OP,
];

/// 描画先の形式の宣言。色は 1 つ。深度なしは `UNDEFINED`、ステンシルは宣言しない。
fn rendering_info(depth_format: vk::Format) -> vk::PipelineRenderingCreateInfo<'static> {
    vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&COLOR_FORMATS)
        .depth_attachment_format(depth_format)
}

/// 三角形のリスト。
fn input_assembly_state() -> vk::PipelineInputAssemblyStateCreateInfo<'static> {
    vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST)
}

/// viewport と scissor が 1 個ずつ。値は描画の記録で決める。
fn viewport_state() -> vk::PipelineViewportStateCreateInfo<'static> {
    vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1)
}

/// 塗りつぶし、カリングなし、前面は反時計回り、線の幅 1.0。
fn rasterization_state() -> vk::PipelineRasterizationStateCreateInfo<'static> {
    vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0)
}

/// 1 サンプル。
fn multisample_state() -> vk::PipelineMultisampleStateCreateInfo<'static> {
    vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1)
}

/// ブレンドなしで、RGBA の 4 成分を書く。
fn color_blend_attachment() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(false)
        .color_write_mask(vk::ColorComponentFlags::RGBA)
}

/// 描画パイプラインの作成だけが使う下位の呼び出し。
trait RenderPipelineCalls: PipelineCalls {
    fn create_graphics_pipeline(
        &self,
        spec: &GraphicsPipelineSpec<'_>,
    ) -> Result<vk::Pipeline, vk::Result>;
}

impl RenderPipelineCalls for VulkanPipelineCalls<'_> {
    fn create_graphics_pipeline(
        &self,
        spec: &GraphicsPipelineSpec<'_>,
    ) -> Result<vk::Pipeline, vk::Result> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(spec.vertex)
                .name(spec.vertex_entry_point),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(spec.fragment)
                .name(spec.fragment_entry_point),
        ];
        // 頂点の入力は無い。頂点は storage buffer から読む。
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = input_assembly_state();
        let viewport = viewport_state();
        let rasterization = rasterization_state();
        let multisample = multisample_state();
        // 深度の 3 つの値は dynamic。深度の範囲の検査とステンシルは使わない。
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default();
        let blend_attachments = [color_blend_attachment()];
        let color_blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&DYNAMIC_STATES);
        let mut rendering = rendering_info(spec.depth_format);
        let infos = [vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&rasterization)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&color_blend)
            .dynamic_state(&dynamic)
            .layout(spec.layout)
            .push_next(&mut rendering)];
        // SAFETY:
        // - `device` は開いている device で、2 つの module と `layout` は同じ device が作った生きている値。
        // - `infos` とそれが指す状態・段・入口名・`rendering` は、呼び出しの間生きている値。`pNext` は `rendering` の
        //   1 つだけで、render pass は null。
        // - render pass が null の作成と深度の 3 つの dynamic state は、実効の版が 1.3 以上で `dynamicRendering` を有効にして
        //   作った device だけに渡す（`checked_plan` が版と `Profile::Graphics` を照らし、`open_device` は `Profile::Graphics` の
        //   device を、版が足りて機能を有効にできるときだけ作る）。
        // - 2 つの module の語の列と入口名は `ADMITTED_RENDER_PIPELINES` の同じ 1 行と一致する（`gate_admits`）。どの行も、
        //   使う資源は頂点の段の set 0・番号 0 の storage buffer 1 個（`NonWritable`）と、行の `constant_bytes` が 0 でないときの
        //   offset 0 からの push constant（64 バイト）だけで、どちらも layout が頂点の段に持つ（`gate_admits` が `slots` を
        //   照らす。範囲は `push_constant_range`）。
        // - 色の形式 `R8G8B8A8_UNORM` は全 device が色の描画先に使える。深度の形式は `UNDEFINED` か、この device の形式特性で
        //   深度の描画先に使えると照らしたもの（`checked_plan`）。
        // - 線の幅は 1.0、サンプルは 1 で、ほかに device の機能を要る状態は無い。
        let created = unsafe {
            self.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &infos, None)
        };
        match created {
            Ok(pipelines) => pipelines
                .into_iter()
                .next()
                .ok_or(vk::Result::ERROR_UNKNOWN),
            // 失敗のときの列は読まない。1 件だけ渡したので、有効なパイプラインは無い。
            Err((_, result)) => Err(result),
        }
    }
}

/// 1 つの描画パイプラインが持ち続ける物。shader module は持たない。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct RenderPipelineObjects {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// 宣言した深度の形式。深度なしは `UNDEFINED`。
    depth_format: vk::Format,
    /// binding の番号。作成に渡した `slots` の順のまま。
    slots: Vec<u32>,
    facts: &'static RenderFacts,
    /// 中身の出どころ。
    origin: PipelineOrigin,
    /// 記述子セットの管理。1 つのセットは、番号 0 に頂点バッファ 1 つの全体を持つ。
    sets: Vec<DrawSlot>,
}

/// 描画の記述子セット 1 つ。
struct DrawSlot {
    set: vk::DescriptorSet,
    /// 書いてある頂点バッファの識別子。書いていなければ `None`。識別子は device の中で使い回さない。
    buffer: Option<u64>,
    /// 使った投入の通し番号の組。
    uses: InFlightUses,
}

impl RenderPipelineObjects {
    /// 頂点バッファ `buffer`（`write` はその全体）を番号 0 に持つセットを取り、描画の投入先を返す。
    ///
    /// 持っているセットがあれば書かずに返す（終わっていない投入が使っていてもよい）。無ければ、使っていないか使った投入が終わり、
    /// `keep`（同じ投入が使う頂点バッファ）のどれも持たないセットに書き、それも無ければ `RENDER_DESC_SET_CAPACITY` まで
    /// 確保して書く。どれもできなければ `NoFreeSet`。確保の失敗はセットを変えない。
    pub(super) fn take_target(
        &mut self,
        calls: &impl DescriptorSetCalls,
        buffer: u64,
        write: BindingWrite<vk::Buffer>,
        keep: &BTreeSet<u64>,
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<DispatchTarget, TakeTargetError> {
        let (pipeline, layout) = (self.pipeline, self.layout);
        let target = |set| DispatchTarget {
            pipeline,
            layout,
            set,
        };
        if let Some(slot) = self
            .sets
            .iter_mut()
            .find(|slot| slot.buffer == Some(buffer))
        {
            // 同じセットは終わる前にも使い回すので、終わった番号は投入のたびにここで外す。
            slot.uses.forget_finished(&unfinished);
            return Ok(target(slot.set));
        }
        let free = self.sets.iter().position(|slot| {
            !slot.uses.in_use(&unfinished) && !slot.buffer.is_some_and(|held| keep.contains(&held))
        });
        let index = match free {
            Some(index) => index,
            None => {
                if u32::try_from(self.sets.len()).map_or(true, |n| n >= RENDER_DESC_SET_CAPACITY) {
                    return Err(TakeTargetError::NoFreeSet);
                }
                let set = calls
                    .allocate_set(self.pool, self.set_layout)
                    .map_err(TakeTargetError::Allocation)?;
                self.sets.push(DrawSlot {
                    set,
                    buffer: None,
                    uses: InFlightUses::default(),
                });
                self.sets.len() - 1
            }
        };
        let slot = &mut self.sets[index];
        calls.write_set(slot.set, &[write]);
        slot.buffer = Some(buffer);
        // 書き直すのはどの投入も使っていないセットだけなので、前の番号は要らない。
        slot.uses = InFlightUses::default();
        Ok(target(slot.set))
    }

    /// 番号を払い出した後に、頂点バッファ `buffer` を持つセットへ投入の通し番号を足す。終わった番号は、投入の前の
    /// `take_target` が外す。
    pub(super) fn mark_submitted(&mut self, buffer: u64, sequence: u64) {
        for slot in &mut self.sets {
            if slot.buffer == Some(buffer) {
                slot.uses.add(sequence, |_| true);
            }
        }
    }

    /// 終わっていない投入が使うセットの頂点バッファの識別子。
    pub(super) fn unfinished_buffers(&self, unfinished: impl Fn(u64) -> bool) -> BTreeSet<u64> {
        self.sets
            .iter()
            .filter(|slot| slot.uses.in_use(&unfinished))
            .filter_map(|slot| slot.buffer)
            .collect()
    }

    /// 描画の記録が照らす値。深度の形式（深度なしは `UNDEFINED`）、`slots` の写し、頂点の段が使う資源。
    pub(super) fn draw_facts(&self) -> (vk::Format, Vec<u32>, &'static RenderFacts) {
        (self.depth_format, self.slots.clone(), self.facts)
    }

    /// 作ったのと逆の順に破棄する。使う投入が残っていないときに、表から外した値で呼ぶ。
    pub(super) fn release(self, calls: &impl PipelineCalls) {
        calls.destroy_descriptor_pool(self.pool);
        calls.destroy_pipeline(self.pipeline);
        calls.destroy_pipeline_layout(self.layout);
        calls.destroy_descriptor_set_layout(self.set_layout);
    }
}

/// 失敗した呼び出しと結果コード。
type CreationFailure = (RenderPipelineCall, vk::Result);

/// 2 つの shader module から set layout・pipeline layout・パイプラインを順に作る。失敗したら、ここで作った物を逆の順に
/// 破棄してから返す。module は破棄しない。
fn create_from_modules(
    calls: &impl RenderPipelineCalls,
    plan: &RenderPipelinePlan<'_>,
    vertex: vk::ShaderModule,
    fragment: vk::ShaderModule,
) -> Result<(vk::DescriptorSetLayout, vk::PipelineLayout, vk::Pipeline), CreationFailure> {
    let set_layout = calls
        .create_descriptor_set_layout(&plan.bindings, vk::ShaderStageFlags::VERTEX)
        .map_err(|result| (RenderPipelineCall::DescriptorSetLayout, result))?;
    let layout = match calls.create_pipeline_layout(set_layout, push_constant_range()) {
        Ok(layout) => layout,
        Err(result) => {
            calls.destroy_descriptor_set_layout(set_layout);
            return Err((RenderPipelineCall::PipelineLayout, result));
        }
    };
    let spec = GraphicsPipelineSpec {
        vertex,
        vertex_entry_point: &plan.vertex_entry_point,
        fragment,
        fragment_entry_point: &plan.fragment_entry_point,
        layout,
        depth_format: plan.depth_format,
    };
    match calls.create_graphics_pipeline(&spec) {
        Ok(pipeline) => Ok((set_layout, layout, pipeline)),
        Err(result) => {
            calls.destroy_pipeline_layout(layout);
            calls.destroy_descriptor_set_layout(set_layout);
            Err((RenderPipelineCall::GraphicsPipelines, result))
        }
    }
}

/// 計画の内容から物を作る。2 つの shader module は成否によらず pool の前に破棄する。失敗の後に作った物は残らない。
fn create_objects(
    calls: &impl RenderPipelineCalls,
    plan: &RenderPipelinePlan<'_>,
    facts: &'static RenderFacts,
    origin: PipelineOrigin,
) -> Result<RenderPipelineObjects, CreationFailure> {
    let module_failure =
        |stage| move |result: vk::Result| (RenderPipelineCall::ShaderModule(stage), result);
    let vertex = calls
        .create_shader_module(plan.vertex_words)
        .map_err(module_failure(RenderStage::Vertex))?;
    let fragment = calls
        .create_shader_module(plan.fragment_words)
        .map_err(|result| {
            calls.destroy_shader_module(vertex);
            module_failure(RenderStage::Fragment)(result)
        })?;
    let created = create_from_modules(calls, plan, vertex, fragment);
    calls.destroy_shader_module(fragment);
    calls.destroy_shader_module(vertex);
    let (set_layout, layout, pipeline) = created?;
    match calls.create_descriptor_pool(plan.pool_size, RENDER_DESC_SET_CAPACITY) {
        Ok(pool) => Ok(RenderPipelineObjects {
            pipeline,
            layout,
            set_layout,
            pool,
            depth_format: plan.depth_format,
            slots: plan.bindings.clone(),
            facts,
            origin,
            sets: Vec::new(),
        }),
        Err(result) => {
            calls.destroy_pipeline(pipeline);
            calls.destroy_pipeline_layout(layout);
            calls.destroy_descriptor_set_layout(set_layout);
            Err((RenderPipelineCall::DescriptorPool, result))
        }
    }
}

/// パイプラインを作り、描画の表に入れて識別子を返す。識別子が尽きていたら下位を呼ばない。失敗の後は表も次の識別子も変えない。
fn create_and_register(
    calls: &impl RenderPipelineCalls,
    table: &mut PipelineTable,
    op: &'static str,
    plan: &RenderPipelinePlan<'_>,
    facts: &'static RenderFacts,
    origin: PipelineOrigin,
    generation: u64,
) -> Result<u64, ContractError> {
    let id = table.next_id(op)?;
    let objects = create_objects(calls, plan, facts, origin)
        .map_err(|(call, result)| render_pipeline_failure(call, result, generation))?;
    table.insert_render(id, objects);
    Ok(id)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use ash::vk::Handle;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::execution::{
        CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };
    use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

    use super::super::compute::{release_all, tests as compute_tests};
    use super::*;

    const MARK: &str = "secret_marker_source";
    const VERTEX_WORDS: [u32; 2] = [0x0723_0203, 1];
    const FRAGMENT_WORDS: [u32; 2] = [0x0723_0203, 2];
    const OPS: [&str; 2] = [
        "create_render_pipeline",
        "create_render_pipeline_with_depth",
    ];
    const OP: &str = OPS[0];
    const NO_SLOT_ZERO: &str = "binding layout must contain slot 0 for the vertex buffer";

    fn spirv<'a>(words: &'a [u32], entry_point: &'a str) -> PipelineInput<'a> {
        PipelineInput::SpirV { words, entry_point }
    }

    fn vertex() -> PipelineInput<'static> {
        spirv(&VERTEX_WORDS, "vs_main")
    }

    fn fragment() -> PipelineInput<'static> {
        spirv(&FRAGMENT_WORDS, "fs_main")
    }

    fn msl() -> PipelineInput<'static> {
        PipelineInput::Msl {
            source: MARK,
            entry_point: MARK,
        }
    }

    fn wgsl() -> PipelineInput<'static> {
        PipelineInput::Wgsl {
            source: MARK,
            entry_point: MARK,
        }
    }

    /// `SpirV` のほかの 11 種の入力と、拒否の理由の variant の部分（`None` は `Unsupported`）。
    fn non_spirv_inputs<'a>(
        constants: &'a [FunctionConstant],
        bytes: &'a [u8],
    ) -> [(PipelineInput<'a>, Option<&'static str>); 11] {
        [
            (msl(), Some("Msl")),
            (
                PipelineInput::CudaC {
                    source: MARK,
                    entry_point: MARK,
                },
                Some("CudaC"),
            ),
            (
                PipelineInput::Ptx {
                    source: MARK,
                    entry_point: MARK,
                },
                Some("Ptx"),
            ),
            (
                PipelineInput::Dxil {
                    bytes,
                    entry_point: MARK,
                },
                Some("Dxil"),
            ),
            (
                PipelineInput::Metallib {
                    bytes,
                    entry_point: MARK,
                },
                Some("Metallib"),
            ),
            (wgsl(), None),
            (
                PipelineInput::WgslWithOptions {
                    source: MARK,
                    entry_point: MARK,
                    options: WgslOptions::new(),
                },
                None,
            ),
            (
                PipelineInput::MslSpecialized {
                    source: MARK,
                    entry_point: MARK,
                    function_constants: constants,
                },
                Some("MslSpecialized"),
            ),
            (
                PipelineInput::MslWithOptions {
                    source: MARK,
                    entry_point: MARK,
                    math_mode: MslMathMode::Safe,
                },
                Some("MslWithOptions"),
            ),
            (
                PipelineInput::MslSpecializedWithOptions {
                    source: MARK,
                    entry_point: MARK,
                    function_constants: constants,
                    math_mode: MslMathMode::Safe,
                    float_functions: MslFloatFunctions::Precise,
                },
                Some("MslSpecializedWithOptions is Metal-only and"),
            ),
            (
                PipelineInput::CudaCWithOptions {
                    source: MARK,
                    entry_point: MARK,
                    options: CudaCOptions::new(),
                },
                Some("CudaCWithOptions"),
            ),
        ]
    }

    fn invalid(message: &str) -> ContractError {
        ContractError::InvalidArgument(message.to_string())
    }

    /// 門が閉じた値で MSL を渡した段の拒否の値。
    fn rejected_msl(stage: &str) -> ContractError {
        ContractError::ArtifactRejected {
            kind: "unsupported-input",
            reason: format!(
                "{stage} stage: pipeline input Msl is not accepted by the Vulkan backend; it accepts no inputs"
            ),
        }
    }

    fn limits(storage_buffers: u32, descriptors_per_set: u32) -> BindingLimits {
        BindingLimits {
            storage_buffers,
            descriptors_per_set,
        }
    }

    /// どの照らしにも当たらない上限。
    fn wide() -> BindingLimits {
        limits(u32::MAX, u32::MAX)
    }

    fn plan_error(
        vertex: &PipelineInput<'_>,
        fragment: &PipelineInput<'_>,
        slots: &[u32],
        limits: BindingLimits,
    ) -> ContractError {
        let layout = BindingLayout::new(slots.to_vec());
        match plan_render_pipeline(OP, vertex, fragment, &layout, None, limits, false) {
            Ok(_) => panic!("{vertex:?} {fragment:?} {slots:?} is accepted"),
            Err(error) => error,
        }
    }

    fn assert_accepted(slots: &[u32], limits: BindingLimits) {
        let layout = BindingLayout::new(slots.to_vec());
        let result = plan_render_pipeline(OP, &vertex(), &fragment(), &layout, None, limits, false);
        assert!(result.is_ok(), "{slots:?}: {:?}", result.err());
    }

    #[test]
    fn every_other_input_is_rejected_with_the_stage_name() {
        let constants = [FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(4),
        }];
        let bytes = [0x44_u8];
        let layout = BindingLayout::new(vec![0]);
        for (op, (enabled, tail)) in OPS.into_iter().flat_map(|op| {
            [
                (false, "it accepts no inputs"),
                (true, "accepted inputs are SpirV"),
            ]
            .map(|gate| (op, gate))
        }) {
            for stage in [RenderStage::Vertex, RenderStage::Fragment] {
                for (input, variant) in non_spirv_inputs(&constants, &bytes) {
                    let expected = match variant {
                        None => ContractError::Unsupported {
                            op,
                            backend: BackendKind::Vulkan,
                        },
                        Some(variant) => ContractError::ArtifactRejected {
                            kind: "unsupported-input",
                            reason: format!(
                                "{} stage: pipeline input {variant} is not accepted by the Vulkan backend; {tail}",
                                stage.name()
                            ),
                        },
                    };
                    let good = vertex();
                    let (vs, fs) = match stage {
                        RenderStage::Vertex => (&input, &good),
                        RenderStage::Fragment => (&good, &input),
                    };
                    let error =
                        plan_render_pipeline(op, vs, fs, &layout, None, wide(), enabled).err();
                    assert!(!format!("{error:?}").contains(MARK), "{error:?}");
                    assert_eq!(error, Some(expected), "{input:?} {enabled}");
                }
            }
        }
    }

    #[test]
    fn the_vertex_stage_error_wins_when_both_stages_are_bad() {
        assert_eq!(
            plan_error(&msl(), &wgsl(), &[0], wide()),
            rejected_msl("vertex")
        );
        assert_eq!(
            plan_error(&wgsl(), &msl(), &[0], wide()),
            ContractError::Unsupported {
                op: OP,
                backend: BackendKind::Vulkan,
            }
        );
    }

    #[test]
    fn accepted_inputs_become_a_plan_in_the_given_order() {
        let (vs, fs) = (vertex(), fragment());
        for slots in [&[0][..], &[4, 0, 1]] {
            for (depth, depth_format) in [
                (None, vk::Format::UNDEFINED),
                (Some(DepthFormat::Depth32Float), vk::Format::D32_SFLOAT),
            ] {
                let layout = BindingLayout::new(slots.to_vec());
                let plan = match plan_render_pipeline(OP, &vs, &fs, &layout, depth, wide(), false) {
                    Ok(plan) => plan,
                    Err(error) => panic!("{slots:?}: {error}"),
                };
                assert_eq!(plan.vertex_words, &VERTEX_WORDS[..]);
                assert_eq!(plan.fragment_words, &FRAGMENT_WORDS[..]);
                assert_eq!(plan.vertex_entry_point.as_bytes(), b"vs_main");
                assert_eq!(plan.fragment_entry_point.as_bytes(), b"fs_main");
                assert_eq!(plan.bindings, slots);
                assert!(plan.pool_size.ty == vk::DescriptorType::STORAGE_BUFFER);
                assert_eq!(plan.pool_size.descriptor_count, 32 * slots.len() as u32);
                assert!(plan.depth_format == depth_format);
            }
        }
    }

    #[test]
    fn layouts_without_slot_zero_are_rejected() {
        for (slots, limits) in [(&[][..], wide()), (&[1], wide()), (&[], limits(0, 0))] {
            assert_eq!(
                plan_error(&vertex(), &fragment(), slots, limits),
                invalid(NO_SLOT_ZERO),
                "{slots:?}"
            );
        }
    }

    #[test]
    fn duplicate_slots_and_too_many_slots_are_rejected() {
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[0, 1, 1], wide()),
            invalid("duplicate slot in binding layout: 1")
        );
        assert_accepted(&[0, 1], limits(2, u32::MAX));
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[0, 1, 2], limits(2, u32::MAX)),
            invalid("binding layout has 3 slots, which exceeds the limit of 2 storage buffers")
        );
    }

    #[test]
    fn binding_numbers_are_bounded() {
        assert_accepted(&[0, 30], wide());
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[0, 31], wide()),
            invalid("slot 31 exceeds the largest binding number 30")
        );
        assert_accepted(&[0, 4], limits(8, 5));
        for (slots, device_limit, slot) in [(&[0, 5][..], 5, 5), (&[0], 0, 0)] {
            assert_eq!(
                plan_error(&vertex(), &fragment(), slots, limits(8, device_limit)),
                invalid(&format!(
                    "slot {slot} is not below the device limit of {device_limit} descriptors per set"
                ))
            );
        }
    }

    #[test]
    fn entry_points_with_nul_are_rejected_with_the_stage_name() {
        for name in ["\0secret_marker", "secret\0marker", "secret_marker\0"] {
            let bad = spirv(&VERTEX_WORDS, name);
            for (vs, fs, stage) in [(&bad, &fragment(), "vertex"), (&vertex(), &bad, "fragment")] {
                let error = plan_error(vs, fs, &[0], wide());
                assert!(!format!("{error:?}").contains("marker"), "{error:?}");
                assert_eq!(
                    error,
                    invalid(&format!(
                        "{stage} stage: entry point must not contain a NUL byte"
                    ))
                );
            }
        }
    }

    #[test]
    fn the_earlier_of_two_errors_is_returned() {
        let nul_vertex = spirv(&VERTEX_WORDS, "a\0");
        let nul_fragment = spirv(&FRAGMENT_WORDS, "b\0");
        assert_eq!(
            plan_error(&vertex(), &msl(), &[0, 0], wide()),
            rejected_msl("fragment")
        );
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[0, 0], limits(1, u32::MAX)),
            invalid("duplicate slot in binding layout: 0")
        );
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[0, 31], limits(1, u32::MAX)),
            invalid("binding layout has 2 slots, which exceeds the limit of 1 storage buffers")
        );
        assert_eq!(
            plan_error(&vertex(), &fragment(), &[31], wide()),
            invalid("slot 31 exceeds the largest binding number 30")
        );
        assert_eq!(
            plan_error(&nul_vertex, &fragment(), &[1], wide()),
            invalid(NO_SLOT_ZERO)
        );
        assert_eq!(
            plan_error(&nul_vertex, &nul_fragment, &[0], wide()),
            invalid("vertex stage: entry point must not contain a NUL byte")
        );
    }

    #[test]
    fn descriptor_pool_size_holds_every_set_and_rejects_overflow() {
        let largest = u32::MAX / 32;
        for count in [1, 3, largest] {
            let size = match descriptor_pool_size(count) {
                Ok(size) => size,
                Err(error) => panic!("{count}: {error}"),
            };
            assert!(size.ty == vk::DescriptorType::STORAGE_BUFFER);
            assert_eq!(size.descriptor_count, 32 * count);
        }
        assert_eq!(
            descriptor_pool_size(largest + 1).err(),
            Some(invalid("descriptor pool size overflows u32"))
        );
    }

    fn context(version_supported: bool) -> CreationContext<'static> {
        CreationContext {
            limits: wide(),
            version_supported,
            graphics_profile: true,
            supports_depth: &|_| true,
            enabled: false,
        }
    }

    fn checked_error(
        op: &'static str,
        vertex: &PipelineInput<'_>,
        fragment: &PipelineInput<'_>,
        slots: &[u32],
        version_supported: bool,
        lost: Result<(), ContractError>,
    ) -> Option<ContractError> {
        let layout = BindingLayout::new(slots.to_vec());
        let context = context(version_supported);
        checked_plan(op, vertex, fragment, &layout, None, &context, || lost).err()
    }

    #[test]
    fn the_loss_check_comes_first() {
        let lost = ContractError::DeviceLost { generation: 7 };
        for (vs, slots, version_supported) in [
            (vertex(), &[0][..], true),
            (msl(), &[0], true),
            (vertex(), &[0, 0], true),
            (vertex(), &[0], false),
        ] {
            assert_eq!(
                checked_error(
                    OP,
                    &vs,
                    &fragment(),
                    slots,
                    version_supported,
                    Err(lost.clone())
                ),
                Some(lost.clone()),
                "{vs:?} {slots:?} {version_supported}"
            );
        }
    }

    #[test]
    fn the_version_is_checked_after_the_plan() {
        let nul_vertex = spirv(&VERTEX_WORDS, "a\0");
        for op in OPS {
            let unsupported = ContractError::Unsupported {
                op,
                backend: BackendKind::Vulkan,
            };
            for (vs, slots, expected) in [
                (vertex(), &[0][..], unsupported.clone()),
                (msl(), &[0], rejected_msl("vertex")),
                (
                    vertex(),
                    &[0, 0],
                    invalid("duplicate slot in binding layout: 0"),
                ),
                (vertex(), &[1], invalid(NO_SLOT_ZERO)),
            ] {
                assert_eq!(
                    checked_error(op, &vs, &fragment(), slots, false, Ok(())),
                    Some(expected),
                    "{op} {slots:?}"
                );
            }
            assert_eq!(
                checked_error(op, &nul_vertex, &fragment(), &[0], false, Ok(())),
                Some(invalid(
                    "vertex stage: entry point must not contain a NUL byte"
                ))
            );
        }
    }

    #[test]
    fn a_passing_request_returns_the_plan_after_one_loss_check() {
        let (vs, fs) = (vertex(), fragment());
        let layout = BindingLayout::new(vec![0]);
        let mut calls = 0;
        let plan = checked_plan(OP, &vs, &fs, &layout, None, &context(true), || {
            calls += 1;
            Ok(())
        });
        match plan {
            Ok(plan) => assert_eq!(plan.bindings, [0]),
            Err(error) => panic!("{error}"),
        }
        assert_eq!(calls, 1);
    }

    #[test]
    fn push_constants_belong_to_the_vertex_stage() {
        let range = push_constant_range();
        assert!(range.stage_flags == vk::ShaderStageFlags::VERTEX);
        assert_eq!((range.offset, range.size), (0, 64));
    }

    #[test]
    fn depth_formats_are_mapped_to_attachment_formats() {
        for (depth, format) in [
            (None, vk::Format::UNDEFINED),
            (Some(DepthFormat::Depth32Float), vk::Format::D32_SFLOAT),
        ] {
            assert!(
                depth_attachment_format(OP, depth) == Ok(format),
                "{depth:?}"
            );
        }
    }

    #[test]
    fn lower_level_failures_are_mapped_for_every_call() {
        use RenderPipelineCall as Call;
        let calls = [
            (
                Call::ShaderModule(RenderStage::Vertex),
                "create_shader_module",
            ),
            (
                Call::ShaderModule(RenderStage::Fragment),
                "create_shader_module",
            ),
            (Call::DescriptorSetLayout, "create_descriptor_set_layout"),
            (Call::PipelineLayout, "create_pipeline_layout"),
            (Call::GraphicsPipelines, "create_graphics_pipelines"),
            (Call::DescriptorPool, "create_descriptor_pool"),
        ];
        for (call, op) in calls {
            assert_eq!(
                render_pipeline_failure(call, vk::Result::ERROR_DEVICE_LOST, 9),
                ContractError::DeviceLost { generation: 9 }
            );
            for result in [
                vk::Result::ERROR_OUT_OF_HOST_MEMORY,
                vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
            ] {
                assert_eq!(
                    render_pipeline_failure(call, result, 9),
                    ContractError::BackendFailure {
                        op,
                        backend: BackendKind::Vulkan,
                        detail: format!("{op}: {result:?}"),
                    }
                );
            }
            let detail = format!("{op}: {:?}", vk::Result::ERROR_UNKNOWN);
            let expected = match call {
                Call::ShaderModule(stage) => ContractError::ArtifactRejected {
                    kind: "spir-v",
                    reason: format!("{} stage: {detail}", stage.name()),
                },
                Call::GraphicsPipelines => ContractError::ArtifactRejected {
                    kind: "render-pipeline",
                    reason: detail,
                },
                Call::DescriptorSetLayout | Call::PipelineLayout | Call::DescriptorPool => {
                    ContractError::BackendFailure {
                        op,
                        backend: BackendKind::Vulkan,
                        detail,
                    }
                }
            };
            assert_eq!(
                render_pipeline_failure(call, vk::Result::ERROR_UNKNOWN, 9),
                expected
            );
        }
    }

    #[test]
    fn devices_without_graphics_or_the_depth_format_are_unsupported() {
        let only_other = |format| format != vk::Format::D32_SFLOAT;
        let layout = BindingLayout::new(vec![0]);
        for (graphics_profile, supports_depth, depth, accepted) in [
            (true, true, None, true),
            (true, true, Some(DepthFormat::Depth32Float), true),
            (true, false, None, true),
            (true, false, Some(DepthFormat::Depth32Float), false),
            (false, true, None, false),
            (false, true, Some(DepthFormat::Depth32Float), false),
        ] {
            let context = CreationContext {
                graphics_profile,
                supports_depth: if supports_depth {
                    &|_| true
                } else {
                    &only_other
                },
                ..context(true)
            };
            let error = checked_plan(OP, &vertex(), &fragment(), &layout, depth, &context, || {
                Ok(())
            })
            .err();
            let expected = (!accepted).then_some(ContractError::Unsupported {
                op: OP,
                backend: BackendKind::Vulkan,
            });
            assert_eq!(
                error, expected,
                "{graphics_profile} {supports_depth} {depth:?}"
            );
        }
    }

    /// 固定の組の計画。
    fn admitted_plan(slots: &[u32], depth: Option<DepthFormat>) -> RenderPipelinePlan<'static> {
        let layout = BindingLayout::new(slots.to_vec());
        let vs = spirv(&ADMITTED_VERTEX_WORDS, "main");
        let fs = spirv(&ADMITTED_FRAGMENT_WORDS, "main");
        match plan_render_pipeline(OP, &vs, &fs, &layout, depth, wide(), true) {
            Ok(plan) => plan,
            Err(error) => panic!("{slots:?}: {error}"),
        }
    }

    #[test]
    fn gate_returns_the_fixed_row_only_when_open_and_slot_zero_is_present() {
        for slots in [&[0][..], &[0, 1], &[4, 0, 1]] {
            let plan = admitted_plan(slots, None);
            assert!(
                gate_admits(true, &plan)
                    .is_some_and(|row| std::ptr::eq(row, &ADMITTED_RENDER_PIPELINES[0])),
                "{slots:?}"
            );
            assert!(gate_admits(false, &plan).is_none(), "{slots:?}");
        }
        let mut plan = admitted_plan(&[0], None);
        plan.bindings = vec![1];
        assert!(gate_admits(true, &plan).is_none());
    }

    #[test]
    fn gate_rejects_any_difference_from_the_fixed_words_and_names() {
        let rejects = |change: &dyn Fn(&mut RenderPipelinePlan<'static>)| {
            let mut plan = admitted_plan(&[0], None);
            change(&mut plan);
            gate_admits(true, &plan).is_none()
        };
        /// `words` と 1 語だけ違う列の全部と、1 語短い列・長い列。
        fn variants(words: &[u32]) -> Vec<Vec<u32>> {
            let mut all: Vec<Vec<u32>> = (0..words.len())
                .map(|index| {
                    let mut changed = words.to_vec();
                    changed[index] ^= 1;
                    changed
                })
                .collect();
            all.push(words[..words.len() - 1].to_vec());
            all.push([words, &[0]].concat());
            all
        }
        for words in variants(&ADMITTED_VERTEX_WORDS) {
            let mut plan = admitted_plan(&[0], None);
            plan.vertex_words = &words;
            assert!(gate_admits(true, &plan).is_none());
        }
        for words in variants(&ADMITTED_FRAGMENT_WORDS) {
            let mut plan = admitted_plan(&[0], None);
            plan.fragment_words = &words;
            assert!(gate_admits(true, &plan).is_none());
        }
        assert!(rejects(&|plan| std::mem::swap(
            &mut plan.vertex_words,
            &mut plan.fragment_words
        )));
        assert!(rejects(&|plan| plan.fragment_words = &ADMITTED_VERTEX_WORDS));
        assert!(rejects(&|plan| plan.vertex_words = &ADMITTED_FRAGMENT_WORDS));
        for name in [c"", c"Main", c"main2"] {
            assert!(rejects(&|plan| plan.vertex_entry_point = name.into()));
            assert!(rejects(&|plan| plan.fragment_entry_point = name.into()));
        }
    }

    #[test]
    fn gate_returns_the_constant_free_row_for_its_words() {
        let mut plan = admitted_plan(&[0], None);
        plan.vertex_words = &ADMITTED_PLAIN_VERTEX_WORDS;
        assert!(
            gate_admits(true, &plan)
                .is_some_and(|row| std::ptr::eq(row, &ADMITTED_RENDER_PIPELINES[1]))
        );
        assert!(gate_admits(false, &plan).is_none());
        for index in 0..ADMITTED_PLAIN_VERTEX_WORDS.len() {
            let mut changed = ADMITTED_PLAIN_VERTEX_WORDS.to_vec();
            changed[index] ^= 1;
            let mut plan = admitted_plan(&[0], None);
            plan.vertex_words = &changed;
            assert!(gate_admits(true, &plan).is_none(), "{index}");
        }
    }

    /// 語の列の命令を（命令の番号, オペランド）の列にする。
    fn instructions(words: &[u32]) -> Vec<(u32, &[u32])> {
        let mut rest = &words[5..];
        let mut all = Vec::new();
        while let Some(&head) = rest.first() {
            let count = usize::try_from(head >> 16).expect("word count");
            assert!(count > 0 && count <= rest.len(), "malformed instruction");
            all.push((head & 0xffff, &rest[1..count]));
            rest = &rest[count..];
        }
        all
    }

    /// 表の事実が、頂点の段の語の列の配列の刻みと push constant の有無に合う。
    #[test]
    fn row_facts_match_the_vertex_words() {
        const OP_DECORATE: u32 = 71;
        const OP_VARIABLE: u32 = 59;
        const ARRAY_STRIDE: u32 = 6;
        const PUSH_CONSTANT: u32 = 9;
        for (index, row) in ADMITTED_RENDER_PIPELINES.iter().enumerate() {
            let all = instructions(row.vertex_words);
            let strides: Vec<u64> = all
                .iter()
                .filter_map(|&(opcode, operands)| match (opcode, operands) {
                    (OP_DECORATE, &[_, ARRAY_STRIDE, stride]) => Some(u64::from(stride)),
                    _ => None,
                })
                .collect();
            assert_eq!(strides, [row.facts.vertex_stride], "row {index}");
            let pushes = all.iter().any(|&(opcode, operands)| {
                opcode == OP_VARIABLE && operands.get(2) == Some(&PUSH_CONSTANT)
            });
            assert_eq!(pushes, row.facts.constant_bytes != 0, "row {index}");
        }
    }

    #[test]
    fn admitted_resources_fit_the_layout() {
        for row in &ADMITTED_RENDER_PIPELINES {
            assert_eq!(row.facts.storage_slots, [0]);
            assert!(row.facts.constant_bytes <= RENDER_PUSH_CONSTANT_CAPACITY);
            // 頂点の段は番号 0 を `vec4` の配列として読む。
            assert_eq!(row.facts.vertex_stride, 16);
        }
        assert_eq!(
            ADMITTED_RENDER_PIPELINES
                .each_ref()
                .map(|row| row.facts.constant_bytes),
            [RENDER_PUSH_CONSTANT_CAPACITY, 0]
        );
    }

    // REND-4, REND-5
    #[test]
    fn rendering_formats_and_dynamic_states_are_fixed() {
        for (depth, format) in [
            (None, vk::Format::UNDEFINED),
            (Some(DepthFormat::Depth32Float), vk::Format::D32_SFLOAT),
        ] {
            let info = rendering_info(admitted_plan(&[0], depth).depth_format);
            assert_eq!(info.color_attachment_count, 1);
            assert_eq!(info.p_color_attachment_formats, COLOR_FORMATS.as_ptr());
            assert!(info.depth_attachment_format == format);
            assert!(info.stencil_attachment_format == vk::Format::UNDEFINED);
            assert_eq!(info.view_mask, 0);
        }
        assert!(COLOR_FORMATS == [vk::Format::R8G8B8A8_UNORM]);
        assert!(
            DYNAMIC_STATES
                == [
                    vk::DynamicState::VIEWPORT,
                    vk::DynamicState::SCISSOR,
                    vk::DynamicState::DEPTH_TEST_ENABLE,
                    vk::DynamicState::DEPTH_WRITE_ENABLE,
                    vk::DynamicState::DEPTH_COMPARE_OP,
                ]
        );
    }

    #[test]
    fn fixed_states_hold_the_listed_values() {
        let assembly = input_assembly_state();
        assert!(assembly.topology == vk::PrimitiveTopology::TRIANGLE_LIST);
        assert_eq!(assembly.primitive_restart_enable, vk::FALSE);
        let viewport = viewport_state();
        assert_eq!((viewport.viewport_count, viewport.scissor_count), (1, 1));
        let raster = rasterization_state();
        assert!(raster.polygon_mode == vk::PolygonMode::FILL);
        assert!(raster.cull_mode == vk::CullModeFlags::NONE);
        assert!(raster.front_face == vk::FrontFace::COUNTER_CLOCKWISE);
        assert_eq!(raster.line_width, 1.0);
        for disabled in [
            raster.depth_clamp_enable,
            raster.rasterizer_discard_enable,
            raster.depth_bias_enable,
        ] {
            assert_eq!(disabled, vk::FALSE);
        }
        assert!(multisample_state().rasterization_samples == vk::SampleCountFlags::TYPE_1);
        let blend = color_blend_attachment();
        assert_eq!(blend.blend_enable, vk::FALSE);
        assert!(blend.color_write_mask == vk::ColorComponentFlags::RGBA);
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        ShaderModule,
        SetLayout,
        PipelineLayout,
        Pipeline,
        Pool,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Event {
        Create(Kind),
        Destroy(Kind, u64),
    }
    use Event::{Create, Destroy};

    /// 呼ばれた順に記録し、`fail` 番目（0 から）の作成に結果コードを差し込む。作った値は 1 からの連番。
    #[derive(Default)]
    struct Recorder {
        events: RefCell<Vec<Event>>,
        made: Cell<u64>,
        fail: Cell<Option<(usize, vk::Result)>>,
        /// 段、push constant の範囲（段・offset・大きさ）、深度の形式、セットの数。渡された順。
        passed: RefCell<Vec<i64>>,
        /// module を作る順に渡された語の列の長さ、パイプラインに渡された 2 つの module と layout。
        inputs: RefCell<Vec<u64>>,
    }

    impl Recorder {
        fn create<T: Handle>(&self, kind: Kind) -> Result<T, vk::Result> {
            let index = self
                .events
                .borrow()
                .iter()
                .filter(|event| matches!(event, Create(_)))
                .count();
            self.events.borrow_mut().push(Create(kind));
            match self.fail.get() {
                Some((failing, result)) if failing == index => Err(result),
                _ => {
                    self.made.set(self.made.get() + 1);
                    Ok(T::from_raw(self.made.get()))
                }
            }
        }

        fn destroy(&self, kind: Kind, handle: impl Handle) {
            self.events
                .borrow_mut()
                .push(Destroy(kind, handle.as_raw()));
        }
    }

    impl PipelineCalls for Recorder {
        fn create_shader_module(&self, words: &[u32]) -> Result<vk::ShaderModule, vk::Result> {
            self.inputs.borrow_mut().push(words.len() as u64);
            self.create(Kind::ShaderModule)
        }
        fn destroy_shader_module(&self, module: vk::ShaderModule) {
            self.destroy(Kind::ShaderModule, module);
        }
        fn create_descriptor_set_layout(
            &self,
            _bindings: &[u32],
            stage: vk::ShaderStageFlags,
        ) -> Result<vk::DescriptorSetLayout, vk::Result> {
            self.passed.borrow_mut().push(stage.as_raw().into());
            self.create(Kind::SetLayout)
        }
        fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout) {
            self.destroy(Kind::SetLayout, set_layout);
        }
        fn create_pipeline_layout(
            &self,
            _set_layout: vk::DescriptorSetLayout,
            range: vk::PushConstantRange,
        ) -> Result<vk::PipelineLayout, vk::Result> {
            self.passed.borrow_mut().extend([
                i64::from(range.stage_flags.as_raw()),
                range.offset.into(),
                range.size.into(),
            ]);
            self.create(Kind::PipelineLayout)
        }
        fn destroy_pipeline_layout(&self, layout: vk::PipelineLayout) {
            self.destroy(Kind::PipelineLayout, layout);
        }
        fn create_compute_pipeline(
            &self,
            _module: vk::ShaderModule,
            _entry_point: &CStr,
            _layout: vk::PipelineLayout,
        ) -> Result<vk::Pipeline, vk::Result> {
            panic!("a render pipeline must not call create_compute_pipeline");
        }
        fn destroy_pipeline(&self, pipeline: vk::Pipeline) {
            self.destroy(Kind::Pipeline, pipeline);
        }
        fn create_descriptor_pool(
            &self,
            _size: vk::DescriptorPoolSize,
            max_sets: u32,
        ) -> Result<vk::DescriptorPool, vk::Result> {
            self.passed.borrow_mut().push(max_sets.into());
            self.create(Kind::Pool)
        }
        fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool) {
            self.destroy(Kind::Pool, pool);
        }
    }

    impl RenderPipelineCalls for Recorder {
        fn create_graphics_pipeline(
            &self,
            spec: &GraphicsPipelineSpec<'_>,
        ) -> Result<vk::Pipeline, vk::Result> {
            assert_eq!(spec.vertex_entry_point, c"main");
            assert_eq!(spec.fragment_entry_point, c"main");
            self.passed
                .borrow_mut()
                .push(spec.depth_format.as_raw().into());
            self.inputs.borrow_mut().extend([
                spec.vertex.as_raw(),
                spec.fragment.as_raw(),
                spec.layout.as_raw(),
            ]);
            self.create(Kind::Pipeline)
        }
    }

    fn register(
        calls: &Recorder,
        table: &mut PipelineTable,
        depth: Option<DepthFormat>,
        generation: u64,
    ) -> Result<u64, ContractError> {
        create_and_register(
            calls,
            table,
            OP,
            &admitted_plan(&[0, 1], depth),
            &ADMITTED_RENDER_PIPELINES[0].facts,
            PipelineOrigin::Caller,
            generation,
        )
    }

    /// 成功の呼び出しの列。作った値は頂点・フラグメントの module、set layout、pipeline layout、pipeline、pool の順に 1〜6。
    const SUCCESS_EVENTS: [Event; 8] = [
        Create(Kind::ShaderModule),
        Create(Kind::ShaderModule),
        Create(Kind::SetLayout),
        Create(Kind::PipelineLayout),
        Create(Kind::Pipeline),
        Destroy(Kind::ShaderModule, 2),
        Destroy(Kind::ShaderModule, 1),
        Create(Kind::Pool),
    ];

    // REND-4, REND-5
    #[test]
    fn creation_runs_in_order_with_the_render_values() {
        let vertex = i64::from(vk::ShaderStageFlags::VERTEX.as_raw());
        for (depth, format) in [
            (None, vk::Format::UNDEFINED),
            (Some(DepthFormat::Depth32Float), vk::Format::D32_SFLOAT),
        ] {
            let calls = Recorder::default();
            let mut table = PipelineTable::default();
            assert_eq!(register(&calls, &mut table, depth, 1), Ok(1));
            assert_eq!(calls.events.take(), SUCCESS_EVENTS);
            assert_eq!(
                calls.passed.take(),
                [vertex, vertex, 0, 64, format.as_raw().into(), 32]
            );
            assert_eq!(calls.inputs.take(), [312, 91, 1, 2, 4]);
            let entry = table.render.get(&1).expect("the registered pipeline");
            assert!(entry.depth_format == format);
            assert_eq!(entry.slots, [0, 1]);
            assert!(std::ptr::eq(
                entry.facts,
                &ADMITTED_RENDER_PIPELINES[0].facts
            ));
            assert_eq!(entry.origin, PipelineOrigin::Caller);
            let (depth_format, slots, facts) = table.draw_info(1).expect("the draw values");
            assert!(depth_format == format);
            assert_eq!(slots, [0, 1]);
            assert!(std::ptr::eq(facts, entry.facts));
        }
    }

    #[test]
    fn each_failed_creation_destroys_what_was_made() {
        use RenderPipelineCall as Call;
        let modules = [
            Destroy(Kind::ShaderModule, 2),
            Destroy(Kind::ShaderModule, 1),
        ];
        let cases: [(Call, Vec<Event>); 6] = [
            (Call::ShaderModule(RenderStage::Vertex), vec![]),
            (
                Call::ShaderModule(RenderStage::Fragment),
                vec![Destroy(Kind::ShaderModule, 1)],
            ),
            (Call::DescriptorSetLayout, modules.to_vec()),
            (
                Call::PipelineLayout,
                [&[Destroy(Kind::SetLayout, 3)], &modules[..]].concat(),
            ),
            (
                Call::GraphicsPipelines,
                [
                    &[
                        Destroy(Kind::PipelineLayout, 4),
                        Destroy(Kind::SetLayout, 3),
                    ],
                    &modules[..],
                ]
                .concat(),
            ),
            (
                Call::DescriptorPool,
                vec![
                    Destroy(Kind::Pipeline, 5),
                    Destroy(Kind::PipelineLayout, 4),
                    Destroy(Kind::SetLayout, 3),
                ],
            ),
        ];
        for (index, (call, destroyed)) in cases.into_iter().enumerate() {
            for result in [vk::Result::ERROR_UNKNOWN, vk::Result::ERROR_DEVICE_LOST] {
                let calls = Recorder::default();
                calls.fail.set(Some((index, result)));
                let mut table = PipelineTable::default();
                assert_eq!(
                    register(&calls, &mut table, None, 7),
                    Err(render_pipeline_failure(call, result, 7)),
                    "{call:?}"
                );
                let made = SUCCESS_EVENTS
                    .into_iter()
                    .take(if index == 5 { 8 } else { index + 1 });
                let expected: Vec<Event> = made.chain(destroyed.iter().copied()).collect();
                assert_eq!(calls.events.take(), expected, "{call:?}");
                assert!(table.render.is_empty());
                assert_eq!(table.next_id(OP), Ok(1));
                calls.fail.set(None);
                assert_eq!(register(&calls, &mut table, None, 7), Ok(1), "{call:?}");
            }
        }
    }

    #[test]
    fn exhausted_ids_call_nothing() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, None, 1), Ok(1));
        let objects = table.render.remove(&1).expect("the registered pipeline");
        table.insert_render(u64::MAX, objects);
        calls.events.take();
        assert_eq!(
            register(&calls, &mut table, None, 1),
            Err(ContractError::BackendFailure {
                op: OP,
                backend: BackendKind::Vulkan,
                detail: "pipeline id space is exhausted".to_string(),
            })
        );
        assert_eq!(calls.events.take(), []);
        assert_eq!(table.render.len(), 1);
    }

    #[test]
    fn compute_and_render_pipelines_share_one_id_sequence() {
        let render = Recorder::default();
        let compute = compute_tests::Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(compute_tests::register(&compute, &mut table, 1), Ok(1));
        assert_eq!(register(&render, &mut table, None, 1), Ok(2));
        assert_eq!(compute_tests::register(&compute, &mut table, 1), Ok(3));
        assert_eq!(register(&render, &mut table, None, 1), Ok(4));
        assert!(table.render.keys().eq(&[2, 4]));
        for (id, is_compute) in [(1, true), (2, false), (3, true), (4, false)] {
            assert_eq!(table.dispatch_info(id).is_some(), is_compute, "{id}");
        }
    }

    #[test]
    fn release_destroys_each_render_object_once_unless_leaking() {
        let mut table = PipelineTable::default();
        let calls = Recorder::default();
        assert_eq!(register(&calls, &mut table, None, 1), Ok(1));
        calls.events.take();
        release_all(&calls, &mut table, false);
        assert_eq!(
            calls.events.take(),
            [
                Destroy(Kind::Pool, 6),
                Destroy(Kind::Pipeline, 5),
                Destroy(Kind::PipelineLayout, 4),
                Destroy(Kind::SetLayout, 3),
            ]
        );
        release_all(&calls, &mut table, false);
        assert_eq!(calls.events.take(), []);

        assert_eq!(register(&calls, &mut table, None, 1), Ok(2));
        calls.events.take();
        release_all(&calls, &mut table, true);
        assert_eq!(calls.events.take(), []);
        assert!(table.render.is_empty());
    }

    /// セットの確保と書き込みを記録する。確保した値は 1 からの連番で、書いたバッファは生の値で控える。
    #[derive(Default)]
    struct SetRecorder {
        made: Cell<u64>,
        writes: RefCell<Vec<(u64, u64)>>,
        fail: Cell<Option<vk::Result>>,
    }

    impl DescriptorSetCalls for SetRecorder {
        fn allocate_set(
            &self,
            pool: vk::DescriptorPool,
            set_layout: vk::DescriptorSetLayout,
        ) -> Result<vk::DescriptorSet, vk::Result> {
            assert_eq!((pool.as_raw(), set_layout.as_raw()), (6, 3));
            if let Some(result) = self.fail.get() {
                return Err(result);
            }
            self.made.set(self.made.get() + 1);
            Ok(vk::DescriptorSet::from_raw(self.made.get()))
        }

        fn write_set(&self, set: vk::DescriptorSet, writes: &[BindingWrite<vk::Buffer>]) {
            assert_eq!((writes.len(), writes[0].slot, writes[0].offset), (1, 0, 0));
            let write = (set.as_raw(), writes[0].buffer.as_raw());
            self.writes.borrow_mut().push(write);
        }
    }

    /// `buffer` の投入先を取り、セットの値を返す。
    fn take(
        table: &mut PipelineTable,
        calls: &SetRecorder,
        buffer: u64,
        keep: &[u64],
        unfinished: &[u64],
    ) -> Result<u64, TakeTargetError> {
        let write = BindingWrite {
            slot: 0,
            buffer: vk::Buffer::from_raw(buffer),
            offset: 0,
            range: 48,
        };
        let keep = keep.iter().copied().collect();
        let objects = table.render.get_mut(&1).expect("registered");
        let target =
            objects.take_target(calls, buffer, write, &keep, |s| unfinished.contains(&s))?;
        assert_eq!((target.pipeline.as_raw(), target.layout.as_raw()), (5, 4));
        Ok(target.set.as_raw())
    }

    fn registered() -> PipelineTable {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, None, 1), Ok(1));
        table
    }

    /// 投入が使っているセットは書き直さない。同じバッファの描画だけが、終わる前のセットを使い回す。
    #[test]
    fn a_set_in_use_is_reused_only_for_its_own_buffer() {
        let mut table = registered();
        let calls = SetRecorder::default();
        assert_eq!(take(&mut table, &calls, 40, &[40], &[]), Ok(1));
        let mark = |table: &mut PipelineTable, buffer, sequence| {
            let objects = table.render.get_mut(&1).expect("registered");
            objects.mark_submitted(buffer, sequence);
        };
        mark(&mut table, 40, 7);
        assert_eq!(take(&mut table, &calls, 40, &[40], &[7]), Ok(1));
        assert_eq!(calls.writes.take(), [(1, 40)]);
        // 別のバッファは、使っているセットではなく新しいセットに書く。
        assert_eq!(take(&mut table, &calls, 41, &[41], &[7]), Ok(2));
        // 投入が終わったセットは書き直す。同じ投入が使うバッファのセットは残す。
        assert_eq!(take(&mut table, &calls, 42, &[41, 42], &[]), Ok(1));
        assert_eq!(calls.writes.take(), [(2, 41), (1, 42)]);
        mark(&mut table, 42, 8);
        let held = |unfinished: &[u64]| {
            table.render[&1].unfinished_buffers(|sequence| unfinished.contains(&sequence))
        };
        assert_eq!(held(&[8]), BTreeSet::from([42]));
        assert_eq!(held(&[]), BTreeSet::new());
        assert_eq!(calls.made.get(), 2);
    }

    /// 同じセットを使い回した投入は、後の番号が終わっていても前の番号が終わるまで使用中で、終わった番号は次に取るときに外れる。
    #[test]
    fn a_shared_set_stays_in_use_until_every_submission_finishes() {
        let mut table = registered();
        let calls = SetRecorder::default();
        assert_eq!(take(&mut table, &calls, 40, &[40], &[]), Ok(1));
        let mark = |table: &mut PipelineTable, sequence| {
            let objects = table.render.get_mut(&1).expect("registered");
            objects.mark_submitted(40, sequence);
        };
        mark(&mut table, 7);
        mark(&mut table, 8);
        let held = |table: &PipelineTable, unfinished: u64| {
            table.render[&1].unfinished_buffers(|sequence| sequence == unfinished)
        };
        assert_eq!(held(&table, 7), BTreeSet::from([40]));
        // 7 が終わらない間は、別のバッファを同じセットに書かない。
        assert_eq!(take(&mut table, &calls, 41, &[41], &[7]), Ok(2));
        for sequence in 9..100 {
            assert_eq!(take(&mut table, &calls, 40, &[40], &[sequence - 1]), Ok(1));
            mark(&mut table, sequence);
        }
        assert_eq!(table.render[&1].sets[0].uses.sequences, [98, 99]);
    }

    #[test]
    fn draw_sets_are_allocated_up_to_the_capacity() {
        let mut table = registered();
        let calls = SetRecorder::default();
        calls.fail.set(Some(vk::Result::ERROR_OUT_OF_POOL_MEMORY));
        assert_eq!(
            take(&mut table, &calls, 1, &[1], &[]),
            Err(TakeTargetError::Allocation(
                vk::Result::ERROR_OUT_OF_POOL_MEMORY
            ))
        );
        assert!(calls.writes.take().is_empty());
        calls.fail.set(None);
        let capacity = u64::from(RENDER_DESC_SET_CAPACITY);
        let keep: Vec<u64> = (1..=capacity + 1).collect();
        for buffer in 1..=capacity {
            assert_eq!(take(&mut table, &calls, buffer, &keep, &[]), Ok(buffer));
        }
        assert_eq!(
            take(&mut table, &calls, capacity + 1, &keep, &[]),
            Err(TakeTargetError::NoFreeSet)
        );
        // 持っているバッファは、上限に達した後でも取れる。
        assert_eq!(take(&mut table, &calls, 2, &keep, &[]), Ok(2));
    }
}

/// 本物の device で描画パイプラインの生成を通す試験（TASK-871 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 下位の作成へ進める入力は、門が通す固定の語の列と入口名だけにする。
#[cfg(test)]
pub(super) mod render_pipeline_device_tests {
    use std::collections::BTreeSet;

    use fandhe_silicon_core::capability::BackendKind;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::error::DeviceLostReason;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::graphics::GraphicsOps;

    use super::super::compute::pipeline_device_tests::{create, table_state};
    use super::super::open_device;
    use super::*;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn stage(words: &'static [u32]) -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words,
            entry_point: ADMITTED_ENTRY_POINT
                .to_str()
                .expect("the entry point is UTF-8"),
        }
    }

    /// `depth` の有無で 2 つの口のどちらかを呼ぶ。
    fn create_render(
        d: &VulkanDevice,
        slots: &[u32],
        depth: Option<DepthFormat>,
    ) -> Result<PipelineHandle, ContractError> {
        let vs = stage(&ADMITTED_VERTEX_WORDS);
        let fs = stage(&ADMITTED_FRAGMENT_WORDS);
        let layout = BindingLayout::new(slots.to_vec());
        match depth {
            None => d.create_render_pipeline(vs, fs, &layout),
            Some(format) => d.create_render_pipeline_with_depth(vs, fs, &layout, format),
        }
    }

    /// 描画の記録の試験が使うパイプライン。`plain` は定数を使わない組で `slots` は `[0]`、ほかは `[0, 1]`。
    pub(in super::super) fn admitted_render(
        d: &VulkanDevice,
        plain: bool,
        depth: Option<DepthFormat>,
    ) -> PipelineHandle {
        let slots: &[u32] = if plain { &[0] } else { &[0, 1] };
        admitted_render_with_slots(d, plain, slots, depth)
    }

    /// `admitted_render` の、`BindingLayout` の `slots` を渡す版。
    pub(in super::super) fn admitted_render_with_slots(
        d: &VulkanDevice,
        plain: bool,
        slots: &[u32],
        depth: Option<DepthFormat>,
    ) -> PipelineHandle {
        let words: &'static [u32] = if plain {
            &ADMITTED_PLAIN_VERTEX_WORDS
        } else {
            &ADMITTED_VERTEX_WORDS
        };
        let (vs, fs) = (stage(words), stage(&ADMITTED_FRAGMENT_WORDS));
        let layout = BindingLayout::new(slots.to_vec());
        match depth {
            None => d.create_render_pipeline(vs, fs, &layout),
            Some(format) => d.create_render_pipeline_with_depth(vs, fs, &layout, format),
        }
        .expect("create the render pipeline")
    }

    /// 描画の表の件数と、次に払い出す識別子。
    fn render_state(d: &VulkanDevice) -> (usize, u64) {
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        let next = table.next_id("create_render_pipeline").expect("next_id");
        (table.render.len(), next)
    }

    // REND-4, REND-5
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn both_entry_points_return_handles() {
        let d = open();
        let mut ids = BTreeSet::new();
        let cases = [
            (None, vk::Format::UNDEFINED),
            (Some(DepthFormat::Depth32Float), vk::Format::D32_SFLOAT),
        ];
        for (depth, format) in cases {
            for slots in [&[0][..], &[0, 1]] {
                let handle = match create_render(&d, slots, depth) {
                    Ok(handle) => handle,
                    Err(error) => panic!("{depth:?} {slots:?}: {error}"),
                };
                assert!(ids.insert(handle.__backend_id()), "{depth:?} {slots:?}");
                assert_eq!(handle.__backend_device_id(), d.id, "{depth:?} {slots:?}");
                let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
                let objects = table
                    .render
                    .get(&handle.__backend_id())
                    .expect("the pipeline is in the render table");
                assert!(objects.depth_format == format, "{depth:?} {slots:?}");
                assert_eq!(objects.slots, slots, "{depth:?}");
                assert_eq!(objects.origin, PipelineOrigin::Caller, "{slots:?}");
            }
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_constant_free_pair_creates_a_pipeline() {
        let d = open();
        let handle = d
            .create_render_pipeline(
                stage(&ADMITTED_PLAIN_VERTEX_WORDS),
                stage(&ADMITTED_FRAGMENT_WORDS),
                &BindingLayout::new(vec![0]),
            )
            .expect("create_render_pipeline");
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        let objects = table
            .render
            .get(&handle.__backend_id())
            .expect("the pipeline is in the render table");
        assert!(std::ptr::eq(
            objects.facts,
            &ADMITTED_RENDER_PIPELINES[1].facts
        ));
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn render_and_compute_pipelines_share_one_id_sequence() {
        let d = open();
        let mut ids = Vec::new();
        let mut render_ids = Vec::new();
        for _ in 0..2 {
            let compute = match create(&d, &[0]) {
                Ok(handle) => handle,
                Err(error) => panic!("compute: {error}"),
            };
            ids.push(compute.__backend_id());
            let render = match create_render(&d, &[0], None) {
                Ok(handle) => handle,
                Err(error) => panic!("render: {error}"),
            };
            ids.push(render.__backend_id());
            render_ids.push(render.__backend_id());
        }
        assert_eq!(ids, [1, 2, 3, 4]);
        assert_eq!(table_state(&d), (2, 4));
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(table.render.len(), 2);
        for id in render_ids {
            assert!(table.dispatch_info(id).is_none(), "{id}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn render_pipelines_are_released_with_the_device() {
        let d = open();
        for index in 0..32 {
            assert!(create_render(&d, &[0], None).is_ok(), "{index}");
        }
        assert_eq!(render_state(&d).0, 32);
        drop(d);

        let d = open();
        assert!(create_render(&d, &[0], None).is_ok());
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn creation_after_the_loss_leaves_the_tables_unchanged() {
        let d = open();
        assert!(create_render(&d, &[0], None).is_ok());
        let before = render_state(&d);
        assert_eq!(
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        for depth in [None, Some(DepthFormat::Depth32Float)] {
            assert_eq!(
                create_render(&d, &[0], depth).map(|_| ()),
                Err(ContractError::DeviceLost {
                    generation: d.generation()
                })
            );
        }
        assert_eq!(render_state(&d), before);
        drop(d);
    }
}
