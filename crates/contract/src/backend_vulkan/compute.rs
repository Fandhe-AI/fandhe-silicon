//! Vulkan の背後実装の compute の口と、compute パイプラインの作成（TASK-790 のポインタ）。
//!
//! 入力の分類・`BindingLayout` の照合・作成に使う大きさ・下位の失敗の写しを、device に触らない関数で持つ。
//! `create_pipeline` は計画の照らしの後、生成の門が開くビルド（この crate の単体試験のビルド）で、固定の語の列と入口名を
//! 持ち、カーネルの使う番号が `slots` に全部あり、版と `LocalSize` が device に収まる入力だけを下位の作成へ進める。ほかの入力とほかのビルドには
//! `Unsupported` を返す。
//! 作った物は device の表が持ち、device の `Drop` が破棄する。feature `hot-reload` のビルドでは、差し替え（`pipeline_replace`）で
//! 使わなくなった物を、使う記録先と投入が無くなってから先に破棄する。
//! 表の 1 件は、`slots` の写し・カーネルの事実・記述子セットの空きの管理も持ち、投入はここからセットを取る。
//! 下位の呼び出しは `PipelineCalls` の裏に置き、順と失敗の後の状態は device に触らない試験で確かめる。
//! 描画パイプラインの作成（`render_pipeline`）は、この下位の呼び出しと、識別子の払い出し・破棄を共有する。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::sync::PoisonError;

#[cfg(feature = "hot-reload")]
use crate::pipeline_artifacts::{ArtifactUses, HandedOver};

use ash::vk;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
#[cfg(feature = "hot-reload")]
use fandhe_silicon_core::error::CompletionStateEx;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, CacheKey, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::hash::sha256_u64;
use fandhe_silicon_core::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};

use super::dispatch::{BindingWrite, DispatchTarget, KernelFacts, WriteAxes};
#[cfg(feature = "graphics")]
use super::render_pipeline::{RenderFacts, RenderPipelineObjects};
use super::{BACKEND, VulkanDevice, WorkgroupLimits, api_version_at_least_1_3};

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_pipeline";

/// pipeline layout に持たせる push constant の範囲のバイト数。
const PUSH_CONSTANT_CAPACITY: u32 = 128;

/// 1 つのパイプラインの記述子 pool が持つ記述子セットの数（`maxSets`）。
pub(super) const DESC_SET_POOL_CAPACITY: u32 = 4;

/// compute パイプラインの生成の門。真になるのはこの crate の単体試験のビルドだけ。
/// 偽のビルドの `create_pipeline` は、パイプライン生成の下位の API を呼ばない。
pub(super) const PIPELINE_CREATION_ENABLED: bool = cfg!(test);

/// パイプラインの中身の出どころ。作る口が device の表に 1 つずつ書き、書いた後は変えない。
///
/// 公開の引数からは選べない。種類を足すときは、その種類を作る口を足す変更で一緒に足す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PipelineOrigin {
    /// 公開の作る口に渡された入力。
    Caller,
}

/// 製品のビルドで、投入の時に走らせてよい出どころの一覧。空なので、どの出どころも走らせない。
pub(super) const PRODUCT_RUNNABLE_ORIGINS: &[PipelineOrigin] = &[];

/// 記録が使うパイプラインの出どころを、走らせてよい出どころの一覧に照らす。device に触らない。
///
/// 一覧に無い出どころと、出どころを引けないパイプラインは `Unsupported`（`op` は `submit`）。
pub(super) fn check_pipeline_origins<K: Copy>(
    pipelines: impl IntoIterator<Item = K>,
    origin_of: impl Fn(K) -> Option<PipelineOrigin>,
    runnable: &[PipelineOrigin],
) -> Result<(), ContractError> {
    for id in pipelines {
        if !origin_of(id).is_some_and(|origin| runnable.contains(&origin)) {
            return Err(super::unsupported("submit"));
        }
    }
    Ok(())
}

/// `ADMITTED_KERNELS` の 3 つの語の列の 1 つ。`Shader` だけを宣言し、storage buffer も push constant も使わず、何もしない compute の入口を持つ。
const ADMITTED_WORDS: [u32; 34] = [
    0x0723_0203, // magic
    0x0001_0000, // version 1.0
    0,           // generator
    5,           // id bound
    0,           // schema
    0x0002_0011, // OpCapability
    1,           // Shader
    0x0003_000E, // OpMemoryModel
    0,           // Logical
    1,           // GLSL450
    0x0004_000F, // OpEntryPoint
    5,           // GLCompute
    3,           // %3
    0x0000_006B, // "k"
    0x0006_0010, // OpExecutionMode
    3,           // %3
    17,          // LocalSize
    1,
    1,
    1,
    0x0002_0013, // OpTypeVoid
    1,           // %1
    0x0003_0021, // OpTypeFunction
    2,           // %2
    1,           // returns %1
    0x0005_0036, // OpFunction
    1,           // result type %1
    3,           // result %3
    0,           // control none
    2,           // function type %2
    0x0002_00F8, // OpLabel
    4,           // %4
    0x0001_00FD, // OpReturn
    0x0001_0038, // OpFunctionEnd
];

/// `ADMITTED_WORDS` の compute の入口名。
const ADMITTED_ENTRY_POINT: &CStr = c"k";

/// `SCALE_ADD_WORDS`・`INCREMENT_WORDS` の compute の入口名。
const MAIN_ENTRY_POINT: &CStr = c"main";

/// 束縛 0 の各要素に定数を掛けて足し、束縛 1 へ書く compute の入口を持つ。
/// storage buffer は番号 0・1、定数は 8 バイト（乗数、加数の順）、`LocalSize` は `[4, 1, 1]`。
/// 添字が両方の束縛の要素の数より小さいときだけ読み書きする。
const SCALE_ADD_WORDS: [u32; 414] = [
    0x07230203, 0x00010000, 0x0008000b, 0x0000003e, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0006000f, 0x00000005, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000b, 0x00060010, 0x00000004,
    0x00000011, 0x00000004, 0x00000001, 0x00000001, 0x00030003, 0x00000002, 0x000001c2, 0x00040005,
    0x00000004, 0x6e69616d, 0x00000000, 0x00030005, 0x00000008, 0x00000069, 0x00080005, 0x0000000b,
    0x475f6c67, 0x61626f6c, 0x766e496c, 0x7461636f, 0x496e6f69, 0x00000044, 0x00030005, 0x00000013,
    0x00637253, 0x00040006, 0x00000013, 0x00000000, 0x00637273, 0x00030005, 0x00000015, 0x00000000,
    0x00030005, 0x0000001f, 0x00747344, 0x00040006, 0x0000001f, 0x00000000, 0x00747364, 0x00030005,
    0x00000021, 0x00000000, 0x00030005, 0x0000002f, 0x00006350, 0x00040006, 0x0000002f, 0x00000000,
    0x006c756d, 0x00040006, 0x0000002f, 0x00000001, 0x00646461, 0x00030005, 0x00000031, 0x00006370,
    0x00040047, 0x0000000b, 0x0000000b, 0x0000001c, 0x00040047, 0x00000012, 0x00000006, 0x00000004,
    0x00030047, 0x00000013, 0x00000003, 0x00040048, 0x00000013, 0x00000000, 0x00000018, 0x00050048,
    0x00000013, 0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x00000015, 0x00000018, 0x00040047,
    0x00000015, 0x00000021, 0x00000000, 0x00040047, 0x00000015, 0x00000022, 0x00000000, 0x00040047,
    0x0000001e, 0x00000006, 0x00000004, 0x00030047, 0x0000001f, 0x00000003, 0x00050048, 0x0000001f,
    0x00000000, 0x00000023, 0x00000000, 0x00040047, 0x00000021, 0x00000021, 0x00000001, 0x00040047,
    0x00000021, 0x00000022, 0x00000000, 0x00030047, 0x0000002f, 0x00000002, 0x00050048, 0x0000002f,
    0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x0000002f, 0x00000001, 0x00000023, 0x00000004,
    0x00040047, 0x0000003d, 0x0000000b, 0x00000019, 0x00020013, 0x00000002, 0x00030021, 0x00000003,
    0x00000002, 0x00040015, 0x00000006, 0x00000020, 0x00000000, 0x00040020, 0x00000007, 0x00000007,
    0x00000006, 0x00040017, 0x00000009, 0x00000006, 0x00000003, 0x00040020, 0x0000000a, 0x00000001,
    0x00000009, 0x0004003b, 0x0000000a, 0x0000000b, 0x00000001, 0x0004002b, 0x00000006, 0x0000000c,
    0x00000000, 0x00040020, 0x0000000d, 0x00000001, 0x00000006, 0x00020014, 0x00000010, 0x0003001d,
    0x00000012, 0x00000006, 0x0003001e, 0x00000013, 0x00000012, 0x00040020, 0x00000014, 0x00000002,
    0x00000013, 0x0004003b, 0x00000014, 0x00000015, 0x00000002, 0x00040015, 0x00000017, 0x00000020,
    0x00000001, 0x0003001d, 0x0000001e, 0x00000006, 0x0003001e, 0x0000001f, 0x0000001e, 0x00040020,
    0x00000020, 0x00000002, 0x0000001f, 0x0004003b, 0x00000020, 0x00000021, 0x00000002, 0x0004002b,
    0x00000017, 0x00000029, 0x00000000, 0x00040020, 0x0000002c, 0x00000002, 0x00000006, 0x0004001e,
    0x0000002f, 0x00000006, 0x00000006, 0x00040020, 0x00000030, 0x00000009, 0x0000002f, 0x0004003b,
    0x00000030, 0x00000031, 0x00000009, 0x00040020, 0x00000032, 0x00000009, 0x00000006, 0x0004002b,
    0x00000017, 0x00000036, 0x00000001, 0x0004002b, 0x00000006, 0x0000003b, 0x00000004, 0x0004002b,
    0x00000006, 0x0000003c, 0x00000001, 0x0006002c, 0x00000009, 0x0000003d, 0x0000003b, 0x0000003c,
    0x0000003c, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005,
    0x0004003b, 0x00000007, 0x00000008, 0x00000007, 0x00050041, 0x0000000d, 0x0000000e, 0x0000000b,
    0x0000000c, 0x0004003d, 0x00000006, 0x0000000f, 0x0000000e, 0x0003003e, 0x00000008, 0x0000000f,
    0x0004003d, 0x00000006, 0x00000011, 0x00000008, 0x00050044, 0x00000006, 0x00000016, 0x00000015,
    0x00000000, 0x0004007c, 0x00000017, 0x00000018, 0x00000016, 0x0004007c, 0x00000006, 0x00000019,
    0x00000018, 0x000500b0, 0x00000010, 0x0000001a, 0x00000011, 0x00000019, 0x000300f7, 0x0000001c,
    0x00000000, 0x000400fa, 0x0000001a, 0x0000001b, 0x0000001c, 0x000200f8, 0x0000001b, 0x0004003d,
    0x00000006, 0x0000001d, 0x00000008, 0x00050044, 0x00000006, 0x00000022, 0x00000021, 0x00000000,
    0x0004007c, 0x00000017, 0x00000023, 0x00000022, 0x0004007c, 0x00000006, 0x00000024, 0x00000023,
    0x000500b0, 0x00000010, 0x00000025, 0x0000001d, 0x00000024, 0x000200f9, 0x0000001c, 0x000200f8,
    0x0000001c, 0x000700f5, 0x00000010, 0x00000026, 0x0000001a, 0x00000005, 0x00000025, 0x0000001b,
    0x000300f7, 0x00000028, 0x00000000, 0x000400fa, 0x00000026, 0x00000027, 0x00000028, 0x000200f8,
    0x00000027, 0x0004003d, 0x00000006, 0x0000002a, 0x00000008, 0x0004003d, 0x00000006, 0x0000002b,
    0x00000008, 0x00060041, 0x0000002c, 0x0000002d, 0x00000015, 0x00000029, 0x0000002b, 0x0004003d,
    0x00000006, 0x0000002e, 0x0000002d, 0x00050041, 0x00000032, 0x00000033, 0x00000031, 0x00000029,
    0x0004003d, 0x00000006, 0x00000034, 0x00000033, 0x00050084, 0x00000006, 0x00000035, 0x0000002e,
    0x00000034, 0x00050041, 0x00000032, 0x00000037, 0x00000031, 0x00000036, 0x0004003d, 0x00000006,
    0x00000038, 0x00000037, 0x00050080, 0x00000006, 0x00000039, 0x00000035, 0x00000038, 0x00060041,
    0x0000002c, 0x0000003a, 0x00000021, 0x00000029, 0x0000002a, 0x0003003e, 0x0000003a, 0x00000039,
    0x000200f9, 0x00000028, 0x000200f8, 0x00000028, 0x000100fd, 0x00010038,
];

/// 束縛 0 の各要素に 1 を足して、束縛 1 へ書く compute の入口を持つ。
/// storage buffer は番号 0・1、定数なし、`LocalSize` は `[1, 1, 1]`。
/// 添字が両方の束縛の要素の数より小さいときだけ読み書きする。
const INCREMENT_WORDS: [u32; 340] = [
    0x07230203, 0x00010000, 0x0008000b, 0x00000033, 0x00000000, 0x00020011, 0x00000001, 0x0006000b,
    0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e, 0x00000000, 0x00000001,
    0x0006000f, 0x00000005, 0x00000004, 0x6e69616d, 0x00000000, 0x0000000b, 0x00060010, 0x00000004,
    0x00000011, 0x00000001, 0x00000001, 0x00000001, 0x00030003, 0x00000002, 0x000001c2, 0x00040005,
    0x00000004, 0x6e69616d, 0x00000000, 0x00030005, 0x00000008, 0x00000069, 0x00080005, 0x0000000b,
    0x475f6c67, 0x61626f6c, 0x766e496c, 0x7461636f, 0x496e6f69, 0x00000044, 0x00030005, 0x00000013,
    0x00637253, 0x00040006, 0x00000013, 0x00000000, 0x00637273, 0x00030005, 0x00000015, 0x00000000,
    0x00030005, 0x0000001f, 0x00747344, 0x00040006, 0x0000001f, 0x00000000, 0x00747364, 0x00030005,
    0x00000021, 0x00000000, 0x00040047, 0x0000000b, 0x0000000b, 0x0000001c, 0x00040047, 0x00000012,
    0x00000006, 0x00000004, 0x00030047, 0x00000013, 0x00000003, 0x00040048, 0x00000013, 0x00000000,
    0x00000018, 0x00050048, 0x00000013, 0x00000000, 0x00000023, 0x00000000, 0x00030047, 0x00000015,
    0x00000018, 0x00040047, 0x00000015, 0x00000021, 0x00000000, 0x00040047, 0x00000015, 0x00000022,
    0x00000000, 0x00040047, 0x0000001e, 0x00000006, 0x00000004, 0x00030047, 0x0000001f, 0x00000003,
    0x00050048, 0x0000001f, 0x00000000, 0x00000023, 0x00000000, 0x00040047, 0x00000021, 0x00000021,
    0x00000001, 0x00040047, 0x00000021, 0x00000022, 0x00000000, 0x00040047, 0x00000032, 0x0000000b,
    0x00000019, 0x00020013, 0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00040015, 0x00000006,
    0x00000020, 0x00000000, 0x00040020, 0x00000007, 0x00000007, 0x00000006, 0x00040017, 0x00000009,
    0x00000006, 0x00000003, 0x00040020, 0x0000000a, 0x00000001, 0x00000009, 0x0004003b, 0x0000000a,
    0x0000000b, 0x00000001, 0x0004002b, 0x00000006, 0x0000000c, 0x00000000, 0x00040020, 0x0000000d,
    0x00000001, 0x00000006, 0x00020014, 0x00000010, 0x0003001d, 0x00000012, 0x00000006, 0x0003001e,
    0x00000013, 0x00000012, 0x00040020, 0x00000014, 0x00000002, 0x00000013, 0x0004003b, 0x00000014,
    0x00000015, 0x00000002, 0x00040015, 0x00000017, 0x00000020, 0x00000001, 0x0003001d, 0x0000001e,
    0x00000006, 0x0003001e, 0x0000001f, 0x0000001e, 0x00040020, 0x00000020, 0x00000002, 0x0000001f,
    0x0004003b, 0x00000020, 0x00000021, 0x00000002, 0x0004002b, 0x00000017, 0x00000029, 0x00000000,
    0x00040020, 0x0000002c, 0x00000002, 0x00000006, 0x0004002b, 0x00000006, 0x0000002f, 0x00000001,
    0x0006002c, 0x00000009, 0x00000032, 0x0000002f, 0x0000002f, 0x0000002f, 0x00050036, 0x00000002,
    0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005, 0x0004003b, 0x00000007, 0x00000008,
    0x00000007, 0x00050041, 0x0000000d, 0x0000000e, 0x0000000b, 0x0000000c, 0x0004003d, 0x00000006,
    0x0000000f, 0x0000000e, 0x0003003e, 0x00000008, 0x0000000f, 0x0004003d, 0x00000006, 0x00000011,
    0x00000008, 0x00050044, 0x00000006, 0x00000016, 0x00000015, 0x00000000, 0x0004007c, 0x00000017,
    0x00000018, 0x00000016, 0x0004007c, 0x00000006, 0x00000019, 0x00000018, 0x000500b0, 0x00000010,
    0x0000001a, 0x00000011, 0x00000019, 0x000300f7, 0x0000001c, 0x00000000, 0x000400fa, 0x0000001a,
    0x0000001b, 0x0000001c, 0x000200f8, 0x0000001b, 0x0004003d, 0x00000006, 0x0000001d, 0x00000008,
    0x00050044, 0x00000006, 0x00000022, 0x00000021, 0x00000000, 0x0004007c, 0x00000017, 0x00000023,
    0x00000022, 0x0004007c, 0x00000006, 0x00000024, 0x00000023, 0x000500b0, 0x00000010, 0x00000025,
    0x0000001d, 0x00000024, 0x000200f9, 0x0000001c, 0x000200f8, 0x0000001c, 0x000700f5, 0x00000010,
    0x00000026, 0x0000001a, 0x00000005, 0x00000025, 0x0000001b, 0x000300f7, 0x00000028, 0x00000000,
    0x000400fa, 0x00000026, 0x00000027, 0x00000028, 0x000200f8, 0x00000027, 0x0004003d, 0x00000006,
    0x0000002a, 0x00000008, 0x0004003d, 0x00000006, 0x0000002b, 0x00000008, 0x00060041, 0x0000002c,
    0x0000002d, 0x00000015, 0x00000029, 0x0000002b, 0x0004003d, 0x00000006, 0x0000002e, 0x0000002d,
    0x00050080, 0x00000006, 0x00000030, 0x0000002e, 0x0000002f, 0x00060041, 0x0000002c, 0x00000031,
    0x00000021, 0x00000029, 0x0000002a, 0x0003003e, 0x00000031, 0x00000030, 0x000200f9, 0x00000028,
    0x000200f8, 0x00000028, 0x000100fd, 0x00010038,
];

/// 門が通すカーネル 1 件の語の列・入口名・事実。
pub(super) struct AdmittedKernel {
    pub(super) words: &'static [u32],
    pub(super) entry_point: &'static CStr,
    pub(super) facts: KernelFacts,
    /// 真なら、実効の版が 1.3 未満の device へ渡さない（語の列が SPIR-V 1.6）。
    pub(super) requires_api_1_3: bool,
}

/// 門がカーネルの版と `LocalSize` を照らす device の値。
#[derive(Debug, Clone, Copy)]
pub(super) struct KernelLimits {
    /// 実効の版。
    pub(super) api_version: u32,
    pub(super) workgroup: WorkgroupLimits,
}

/// 行の要る版が実効の版以下で、`LocalSize` の各軸と 3 軸の積が device の上限に収まるかを返す。device に触らない。
fn kernel_fits(kernel: &AdmittedKernel, limits: &KernelLimits) -> bool {
    let size = kernel.facts.local_size;
    (!kernel.requires_api_1_3 || api_version_at_least_1_3(limits.api_version))
        && size
            .iter()
            .zip(limits.workgroup.size)
            .all(|(&axis, max)| axis <= max)
        && size
            .iter()
            .try_fold(1_u32, |total, &axis| total.checked_mul(axis))
            .is_some_and(|total| total <= limits.workgroup.invocations)
}

/// 門が通すカーネルの表。単体試験のビルドの門は `test_kernels` の行も見る（`admitted_rows`）。
static ADMITTED_KERNELS: [AdmittedKernel; 3] = [
    AdmittedKernel {
        words: &ADMITTED_WORDS,
        entry_point: ADMITTED_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[],
            constant_bytes: 0,
            local_size: [1, 1, 1],
            threadgroup_memory_bytes: 0,
            write_axes: WriteAxes::Unchecked,
            required_bytes: None,
            access: None,
        },
        requires_api_1_3: false,
    },
    AdmittedKernel {
        words: &SCALE_ADD_WORDS,
        entry_point: MAIN_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 8,
            local_size: [4, 1, 1],
            threadgroup_memory_bytes: 0,
            write_axes: WriteAxes::X,
            required_bytes: None,
            access: None,
        },
        requires_api_1_3: false,
    },
    AdmittedKernel {
        words: &INCREMENT_WORDS,
        entry_point: MAIN_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 0,
            local_size: [1, 1, 1],
            threadgroup_memory_bytes: 0,
            write_axes: WriteAxes::X,
            required_bytes: None,
            access: None,
        },
        requires_api_1_3: false,
    },
];

/// 門が通してよい行の全部。
fn admitted_rows() -> impl Iterator<Item = &'static AdmittedKernel> {
    let rows = ADMITTED_KERNELS.iter();
    #[cfg(test)]
    let rows = rows.chain(&super::test_kernels::TEST_KERNELS);
    rows
}

/// 語の列と入口名が完全に一致する表の行。
fn admitted_kernel(words: &[u32], entry_point: &CStr) -> Option<&'static AdmittedKernel> {
    admitted_rows().find(|kernel| kernel.words == words && kernel.entry_point == entry_point)
}

/// 下位の作成へ進めてよい表の行。門が開いていて、語の列と入口名が 1 行と完全に一致し、その行の番号が全部
/// `slots` にあり、版と `LocalSize` が device に収まる（`kernel_fits`）ときだけ返す。
///
/// 下位の呼び出しの `// SAFETY:` はこの照らしに依る。緩めると、safe な口から未検証の語の列、layout に無い番号を
/// 使うカーネル、device が受けない版や大きさがドライバーへ届く。
fn gate_admits(
    enabled: bool,
    words: &[u32],
    entry_point: &CStr,
    slots: &[u32],
    limits: &KernelLimits,
) -> Option<&'static AdmittedKernel> {
    if !enabled {
        return None;
    }
    admitted_kernel(words, entry_point).filter(|kernel| {
        kernel
            .facts
            .storage_slots
            .iter()
            .all(|slot| slots.contains(slot))
            && kernel_fits(kernel, limits)
    })
}

/// 受け付ける入力の種類。`enabled` が偽なら空、真なら `SpirV` だけ。
pub(super) fn accepted_inputs(enabled: bool) -> PipelineInputKinds {
    if enabled {
        PipelineInputKinds::new().with(PipelineInputKind::SpirV)
    } else {
        PipelineInputKinds::new()
    }
}

/// compute の 1 段に束縛できる storage buffer の数の上限。物理 device の 3 つの上限の最小。
pub(super) fn storage_buffer_limit(limits: &vk::PhysicalDeviceLimits) -> u32 {
    limits
        .max_per_stage_descriptor_storage_buffers
        .min(limits.max_descriptor_set_storage_buffers)
        .min(limits.max_per_stage_resources)
}

/// 入力を分類し、`SpirV` の語の列と入口名を返す。`device` にも下位の API にも触らない。
///
/// - `SpirV` は `enabled` の値によらず通る。`enabled` は拒否の理由の末尾にだけ使う。
/// - `Wgsl` と知らない variant は `Unsupported`。
/// - ほかは `ArtifactRejected { kind: "unsupported-input" }`。理由にソース・語の列・入口名を載せない。
pub(super) fn classify_pipeline_input<'a>(
    input: &PipelineInput<'a>,
    enabled: bool,
) -> Result<(&'a [u32], &'a str), ContractError> {
    let unsupported = ContractError::Unsupported {
        op: OP,
        backend: BACKEND,
    };
    let note = match input {
        PipelineInput::SpirV { words, entry_point } => return Ok((words, entry_point)),
        PipelineInput::Wgsl { .. } => return Err(unsupported),
        PipelineInput::Msl { .. }
        | PipelineInput::CudaC { .. }
        | PipelineInput::CudaCWithOptions { .. }
        | PipelineInput::Ptx { .. }
        | PipelineInput::Dxil { .. }
        | PipelineInput::Metallib { .. }
        | PipelineInput::MslSpecialized { .. }
        | PipelineInput::MslWithOptions { .. } => "",
        PipelineInput::MslSpecializedWithOptions { .. } => " is Metal-only and",
        _ => return Err(unsupported),
    };
    let variant = input.kind();
    let accepted = accepted_inputs(enabled);
    let tail = if accepted.is_empty() {
        "it accepts no inputs".to_string()
    } else {
        let names: Vec<String> = accepted.iter().map(|k| format!("{k:?}")).collect();
        format!("accepted inputs are {}", names.join(", "))
    };
    Err(ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason: format!(
            "pipeline input {variant:?}{note} is not accepted by the Vulkan backend; {tail}"
        ),
    })
}

/// `pipeline_cache_key` のキーを組み立てる（TASK-519 のポインタ）。device にも Vulkan の API にも触らない。
///
/// `SpirV` で `Some` を返し、ほかの入力は `None`。語の列は渡されたまま使い、SPIR-V として正しいかは見ない。
/// キーが返ることは、その入力が作成で受け付けられることを意味しない。
///
/// `source_hash` は各語の `to_le_bytes` を語の順につないだ列の `sha256_u64`、`compiler_id` は
/// `"vulkan-driver"`、`target` は `"spirv"`、`options_hash` は `options` を渡した順に改行でつないだ文字列の
/// `sha256_u64`、`bounds_checked` は引数の値、`specialization_hash` は `entry=<入口名>` の `sha256_u64`。
/// `compiler_version` と `driver_version`（`Some`）は、`driver_version` を `0x` と 8 桁の 16 進にした文字列の
/// `sha256_u64` で、同じ値。
fn vulkan_cache_key(
    input: &PipelineInput<'_>,
    bounds_checked: bool,
    driver_version: u32,
    options: &[&str],
) -> Option<CacheKey> {
    let PipelineInput::SpirV { words, entry_point } = input else {
        return None;
    };
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let driver = sha256_u64(format!("0x{driver_version:08x}").as_bytes());
    Some(CacheKey {
        source_hash: sha256_u64(&bytes),
        compiler_id: "vulkan-driver",
        compiler_version: driver,
        target: "spirv",
        options_hash: sha256_u64(options.join("\n").as_bytes()),
        bounds_checked,
        specialization_hash: sha256_u64(format!("entry={entry_point}").as_bytes()),
        driver_version: Some(driver),
    })
}

/// `slots` を渡された順のまま binding の番号の列にする。重複は、最初に現れた重複の番号を載せて拒む。
pub(super) fn binding_numbers(layout: &BindingLayout) -> Result<Vec<u32>, ContractError> {
    let mut seen = BTreeSet::new();
    if let Some(slot) = layout.slots.iter().find(|slot| !seen.insert(**slot)) {
        return Err(ContractError::InvalidArgument(format!(
            "duplicate slot in binding layout: {slot}"
        )));
    }
    Ok(layout.slots.clone())
}

/// binding の数を照らして返す。`limit` を超えるなら `InvalidArgument`。
pub(super) fn checked_binding_count(count: usize, limit: u32) -> Result<u32, ContractError> {
    match u32::try_from(count) {
        Ok(n) if n <= limit => Ok(n),
        _ => Err(ContractError::InvalidArgument(format!(
            "binding layout has {count} slots, which exceeds the limit of {limit} storage buffers"
        ))),
    }
}

/// 束縛できる番号の最大。device の値によらない。
const MAX_BINDING_NUMBER: u32 = 30;

/// 計画が `slots` を照らす device の 2 つの上限。`open_device` が捕捉した値を渡す。
#[derive(Debug, Clone, Copy)]
pub(super) struct BindingLimits {
    /// 束縛できる storage buffer の数の上限。
    pub(super) storage_buffers: u32,
    /// `maxPerSetDescriptors`。番号はこの値より小さい。読まなかった device では 0 で、どの番号も通らない。
    pub(super) descriptors_per_set: u32,
}

/// binding の番号の大きさを `bindings` の順に照らし、最初に外れた番号を載せて拒む。
///
/// 番号の飛びは拒まない。1 つの番号では `MAX_BINDING_NUMBER` を先に照らす。
pub(super) fn check_binding_numbers(
    bindings: &[u32],
    descriptors_per_set: u32,
) -> Result<(), ContractError> {
    for &slot in bindings {
        if slot > MAX_BINDING_NUMBER {
            return Err(ContractError::InvalidArgument(format!(
                "slot {slot} exceeds the largest binding number {MAX_BINDING_NUMBER}"
            )));
        }
        if slot >= descriptors_per_set {
            return Err(ContractError::InvalidArgument(format!(
                "slot {slot} is not below the device limit of {descriptors_per_set} descriptors per set"
            )));
        }
    }
    Ok(())
}

/// 記述子 pool の大きさ。storage buffer が `DESC_SET_POOL_CAPACITY × count` 個で、`count` が 0 なら 1 個。
fn descriptor_pool_size(count: u32) -> Result<vk::DescriptorPoolSize, ContractError> {
    let descriptor_count = if count == 0 {
        1
    } else {
        DESC_SET_POOL_CAPACITY.checked_mul(count).ok_or_else(|| {
            ContractError::InvalidArgument("descriptor pool size overflows u32".to_string())
        })?
    };
    Ok(vk::DescriptorPoolSize {
        ty: vk::DescriptorType::STORAGE_BUFFER,
        descriptor_count,
    })
}

/// pipeline layout に持たせる push constant の範囲。
fn push_constant_range() -> vk::PushConstantRange {
    vk::PushConstantRange {
        stage_flags: vk::ShaderStageFlags::COMPUTE,
        offset: 0,
        size: PUSH_CONSTANT_CAPACITY,
    }
}

/// 入口名を C の文字列にする。NUL を含むなら `InvalidArgument`。
pub(super) fn entry_point_name(entry_point: &str) -> Result<CString, ContractError> {
    CString::new(entry_point).map_err(|_| {
        ContractError::InvalidArgument("entry point must not contain a NUL byte".to_string())
    })
}

/// 照らし終えた作成の内容。語の列の中身と入口名の有無は確かめていない。
pub(super) struct PipelinePlan<'a> {
    words: &'a [u32],
    /// set 0 の binding の番号。`slots` の順のまま。
    bindings: Vec<u32>,
    entry_point: CString,
    pool_size: vk::DescriptorPoolSize,
}

/// 入力の種類、`slots` の重複、`slots` の数、番号の大きさ、入口名の NUL の順に照らし、通ったときだけ計画を返す。
fn plan_pipeline<'a>(
    input: &PipelineInput<'a>,
    layout: &BindingLayout,
    limits: BindingLimits,
    enabled: bool,
) -> Result<PipelinePlan<'a>, ContractError> {
    let (words, entry_point) = classify_pipeline_input(input, enabled)?;
    let bindings = binding_numbers(layout)?;
    let count = checked_binding_count(bindings.len(), limits.storage_buffers)?;
    check_binding_numbers(&bindings, limits.descriptors_per_set)?;
    let pool_size = descriptor_pool_size(count)?;
    Ok(PipelinePlan {
        words,
        bindings,
        entry_point: entry_point_name(entry_point)?,
        pool_size,
    })
}

/// 作成で失敗しうる下位の呼び出しの種類。
#[derive(Debug, Clone, Copy)]
pub(super) enum PipelineCall {
    ShaderModule,
    DescriptorSetLayout,
    PipelineLayout,
    ComputePipelines,
    DescriptorPool,
}

impl PipelineCall {
    /// 失敗の値に載せる呼び出しの名前。
    fn name(self) -> &'static str {
        match self {
            Self::ShaderModule => "create_shader_module",
            Self::DescriptorSetLayout => "create_descriptor_set_layout",
            Self::PipelineLayout => "create_pipeline_layout",
            Self::ComputePipelines => "create_compute_pipelines",
            Self::DescriptorPool => "create_descriptor_pool",
        }
    }
}

/// 下位の失敗を契約のエラーへ写す。値を返すだけで、device の状態は変えない。
pub(super) fn pipeline_failure(
    call: PipelineCall,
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
            PipelineCall::ShaderModule => ContractError::ArtifactRejected {
                kind: "spir-v",
                reason: detail,
            },
            PipelineCall::ComputePipelines => ContractError::ArtifactRejected {
                kind: "compute-pipeline",
                reason: detail,
            },
            PipelineCall::DescriptorSetLayout
            | PipelineCall::PipelineLayout
            | PipelineCall::DescriptorPool => backend_failure(detail),
        },
    }
}

/// set 0 の layout の binding の列。各番号に storage buffer を 1 個、`stage` の段に置く。順は `numbers` のまま。
fn set_layout_bindings(
    numbers: &[u32],
    stage: vk::ShaderStageFlags,
) -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    numbers
        .iter()
        .map(|&binding| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(binding)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(stage)
        })
        .collect()
}

/// compute と描画のパイプラインの作成が共に使う下位の呼び出し。実物は `VulkanPipelineCalls`、試験は記録するだけの値。
pub(super) trait PipelineCalls {
    fn create_shader_module(&self, words: &[u32]) -> Result<vk::ShaderModule, vk::Result>;
    fn destroy_shader_module(&self, module: vk::ShaderModule);
    fn create_descriptor_set_layout(
        &self,
        bindings: &[u32],
        stage: vk::ShaderStageFlags,
    ) -> Result<vk::DescriptorSetLayout, vk::Result>;
    fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout);
    fn create_pipeline_layout(
        &self,
        set_layout: vk::DescriptorSetLayout,
        push_constants: vk::PushConstantRange,
    ) -> Result<vk::PipelineLayout, vk::Result>;
    fn destroy_pipeline_layout(&self, layout: vk::PipelineLayout);
    fn create_compute_pipeline(
        &self,
        module: vk::ShaderModule,
        entry_point: &CStr,
        layout: vk::PipelineLayout,
    ) -> Result<vk::Pipeline, vk::Result>;
    fn destroy_pipeline(&self, pipeline: vk::Pipeline);
    fn create_descriptor_pool(
        &self,
        size: vk::DescriptorPoolSize,
        max_sets: u32,
    ) -> Result<vk::DescriptorPool, vk::Result>;
    fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool);
}

/// 開いている device への下位の呼び出し。
pub(super) struct VulkanPipelineCalls<'a> {
    pub(super) device: &'a ash::Device,
}

impl PipelineCalls for VulkanPipelineCalls<'_> {
    fn create_shader_module(&self, words: &[u32]) -> Result<vk::ShaderModule, vk::Result> {
        let info = vk::ShaderModuleCreateInfo::default().code(words);
        // SAFETY: `device` は開いている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無い。
        // 語の列はこの crate の定数だけで、`admitted_rows` の行（`admit_pipeline` が `gate_admits` で照らす）か、描画の
        // `ADMITTED_RENDER_PIPELINES` の行（`make_render_pipeline` が同じ形の門で照らす）のどれか。SPIR-V の版は、表の行が
        // 1.0 か 1.6、描画が 1.6。1.6 は Vulkan 1.3 が受ける版で、1.6 の表の行は `kernel_fits` が、描画は描画の口が、
        // 実効の版が 1.3 以上のときだけここへ進める。
        unsafe { self.device.create_shader_module(&info, None) }
    }

    fn destroy_shader_module(&self, module: vk::ShaderModule) {
        // SAFETY: `module` は同じ開いている device が作った作りかけの値で、1 回だけ渡す。この module を使う
        // パイプラインの作成は、呼ぶ前か戻った後で、使っている呼び出しも投入も無い。
        unsafe { self.device.destroy_shader_module(module, None) }
    }

    fn create_descriptor_set_layout(
        &self,
        bindings: &[u32],
        stage: vk::ShaderStageFlags,
    ) -> Result<vk::DescriptorSetLayout, vk::Result> {
        let bindings = set_layout_bindings(bindings, stage);
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: `device` は開いている device。`info` と binding の列は呼び出しの間だけ生きる局所の値で、`pNext` は
        // 無い。binding の番号は重ならず、数は物理 device から読んだ上限以下で、上限は段によらない（`plan_pipeline` と
        // `plan_render_pipeline` が照らす）。段は compute か頂点の 1 つ。
        unsafe { self.device.create_descriptor_set_layout(&info, None) }
    }

    fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout) {
        // SAFETY: `set_layout` は同じ device が作った値で、1 回だけ渡す。渡すのは、次のどれかで、`Native` が
        // device を破棄する前に呼ぶ。
        // - どの投入にも渡していない値（作成の途中の失敗と、表に入れなかった物）。
        // - 動作中の回収（`release_finished`）が返した、置き換え済みの物。使った投入の全部の fence の完了を確かめた後に渡す。
        // - device の `Drop`（`release_all`）が渡す、compute と描画の残りの全部。fence の完了を確かめていない投入が使った物も
        //   含む。渡すのは `vkDeviceWaitIdle` の戻り値が成功か `ERROR_DEVICE_LOST` のときで、ほかの失敗が続けば
        //   渡さない（`leak`）。待たないのは、残る投入が無いとき（全部の fence が、完了か `ERROR_DEVICE_LOST` を返した後）だけ。
        unsafe { self.device.destroy_descriptor_set_layout(set_layout, None) }
    }

    fn create_pipeline_layout(
        &self,
        set_layout: vk::DescriptorSetLayout,
        push_constants: vk::PushConstantRange,
    ) -> Result<vk::PipelineLayout, vk::Result> {
        let set_layouts = [set_layout];
        let ranges = [push_constants];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&ranges);
        // SAFETY: `device` は開いている device で、`set_layout` は同じ device が直前に作った生きている値。`info` と
        // 配列は呼び出しの間だけ生きる局所の値で、`pNext` は無い。push constant の範囲は 1 つで、offset 0 から compute は
        // 128、描画は 64 バイト。どちらも 4 の倍数で、Vulkan が全 device に求める `maxPushConstantsSize` の下限 128 以下。
        unsafe { self.device.create_pipeline_layout(&info, None) }
    }

    fn destroy_pipeline_layout(&self, layout: vk::PipelineLayout) {
        // SAFETY: `layout` は同じ device が作った値で、1 回だけ渡す。渡してよい根拠は、同じ中身の set layout と同じ
        // （`destroy_descriptor_set_layout` の 3 つの場合）。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_pipeline_layout(layout, None) }
    }

    fn create_compute_pipeline(
        &self,
        module: vk::ShaderModule,
        entry_point: &CStr,
        layout: vk::PipelineLayout,
    ) -> Result<vk::Pipeline, vk::Result> {
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(module)
            .name(entry_point);
        let infos = [vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(layout)];
        // SAFETY: `device` は開いている device で、`module` と `layout` は同じ device が作った生きている値。`infos` と
        // 入口名は呼び出しの間だけ生きる値で、`pNext` は無い。`module` の語の列と入口名は `admitted_rows` の同じ
        // 1 行と一致し、入口の storage buffer の番号は全部 `slots` にあって layout が持つ（`gate_admits` と
        // `set_layout_bindings`）。`LocalSize` は device の上限に収まる（`kernel_fits`）。push constant は layout の
        // offset 0 からの 128 バイトに収まる。
        let created = unsafe {
            self.device
                .create_compute_pipelines(vk::PipelineCache::null(), &infos, None)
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

    fn destroy_pipeline(&self, pipeline: vk::Pipeline) {
        // SAFETY: `pipeline` は同じ device が作った値で、1 回だけ渡す。渡してよい根拠は、同じ中身の set layout と同じ
        // （`destroy_descriptor_set_layout` の 3 つの場合）。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_pipeline(pipeline, None) }
    }

    fn create_descriptor_pool(
        &self,
        size: vk::DescriptorPoolSize,
        max_sets: u32,
    ) -> Result<vk::DescriptorPool, vk::Result> {
        let sizes = [size];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(max_sets)
            .pool_sizes(&sizes);
        // SAFETY: `device` は開いている device。`info` と大きさの列は呼び出しの間だけ生きる局所の値で、`pNext` は
        // 無い。セットの数と記述子の数はどちらも 1 以上（compute と描画の `descriptor_pool_size` と、2 つのセットの数の定数）。
        unsafe { self.device.create_descriptor_pool(&info, None) }
    }

    fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool) {
        // SAFETY: `pool` は同じ device が作った値で、1 回だけ渡す。渡してよい根拠は、同じ中身の set layout と同じ
        // （`destroy_descriptor_set_layout` の 3 つの場合）で、この pool のセットを使う投入も同じ投入。表の物は、表の錠を
        // 握る間か、`&mut` で表を持つ `Drop` の中で渡すので、確保と重ならない。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_descriptor_pool(pool, None) }
    }
}

/// compute と描画の記述子セットの確保と書き込みの呼び出し。
pub(super) trait DescriptorSetCalls {
    fn allocate_set(
        &self,
        pool: vk::DescriptorPool,
        set_layout: vk::DescriptorSetLayout,
    ) -> Result<vk::DescriptorSet, vk::Result>;
    fn write_set(&self, set: vk::DescriptorSet, writes: &[BindingWrite<vk::Buffer>]);
}

impl DescriptorSetCalls for VulkanPipelineCalls<'_> {
    fn allocate_set(
        &self,
        pool: vk::DescriptorPool,
        set_layout: vk::DescriptorSetLayout,
    ) -> Result<vk::DescriptorSet, vk::Result> {
        let set_layouts = [set_layout];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&set_layouts);
        // SAFETY: `device` は開いている device で、`pool` と `set_layout` はパイプラインの表が持つ同じ 1 件の中身の生きている値。
        // `pool` の外部同期は、呼ぶ側が握るパイプラインの表の錠が担う。1 つの pool から確保するのは、作成に渡した `maxSets` 個まで
        // （compute は `DescriptorSets::take` が `DESC_SET_POOL_CAPACITY`、描画は `RenderPipelineObjects::take_target` が
        // `RENDER_DESC_SET_CAPACITY` に照らす）。`info` と配列は呼び出しの間だけ生きる局所の値。
        let sets = unsafe { self.device.allocate_descriptor_sets(&info) }?;
        sets.into_iter().next().ok_or(vk::Result::ERROR_UNKNOWN)
    }

    fn write_set(&self, set: vk::DescriptorSet, writes: &[BindingWrite<vk::Buffer>]) {
        let buffers: Vec<[vk::DescriptorBufferInfo; 1]> = writes
            .iter()
            .map(|write| {
                [vk::DescriptorBufferInfo::default()
                    .buffer(write.buffer)
                    .offset(write.offset)
                    .range(write.range)]
            })
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = writes
            .iter()
            .zip(&buffers)
            .map(|(write, info)| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(write.slot)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(info)
            })
            .collect();
        // SAFETY: `set` はこの device のパイプラインの表の pool から確保した値で、終わっていない投入にも、同じ投入の
        // 前の dispatch・描画にも使われていない（`DescriptorSets::take`・`RenderPipelineObjects::take_target` が照らす）。
        // 外部同期は表の錠が担う。番号は set layout にある（compute は記録の時点の照らし、描画は番号 0 だけで、生成の門が照らす）。
        // バッファは呼ぶ側がバッファの表の錠を握る間の生きているバッファで `STORAGE` の用途を持つ。
        // offset は長さより小さく整列の倍数、range は offset から末尾までの長さか、それより短い 1 以上の長さ
        // （compute の触る範囲を持つ行。`binding_writes` が照らす）で、`maxStorageBufferRange` 以下
        // （`max_buffer_bytes` がその値以下）。配列は呼び出しの間だけ生きる局所の値。
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
    }
}

/// 確保した記述子セット 1 つと、最後に使った投入の通し番号。
///
/// 使った投入が終わったセットだけを取り直すので、終わっていない投入は多くても 1 つで、番号 1 つで足りる。
struct DescriptorSlot {
    set: vk::DescriptorSet,
    last_submission: Option<u64>,
}

/// 1 つのパイプラインの記述子セットの空きの管理。
#[derive(Default)]
struct DescriptorSets {
    slots: Vec<DescriptorSlot>,
}

impl DescriptorSets {
    /// 使えるセットを 1 つ取り、`writes` が空でなければ書く。
    ///
    /// 使っていないか、使った投入が終わり、`taken`（同じ投入の中で取ったセット）に無いものを先に使い、無ければ
    /// `DESC_SET_POOL_CAPACITY` まで確保する。それも無ければ `Ok(None)`。確保の失敗は表を変えずに結果コードを返す。
    fn take(
        &mut self,
        calls: &impl DescriptorSetCalls,
        pool: vk::DescriptorPool,
        set_layout: vk::DescriptorSetLayout,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &[vk::DescriptorSet],
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<Option<vk::DescriptorSet>, vk::Result> {
        let reusable = self.slots.iter().find(|slot| {
            !slot.last_submission.is_some_and(&unfinished) && !taken.contains(&slot.set)
        });
        let set = match reusable {
            Some(slot) => slot.set,
            None => {
                if u32::try_from(self.slots.len()).map_or(true, |n| n >= DESC_SET_POOL_CAPACITY) {
                    return Ok(None);
                }
                let set = calls.allocate_set(pool, set_layout)?;
                self.slots.push(DescriptorSlot {
                    set,
                    last_submission: None,
                });
                set
            }
        };
        if !writes.is_empty() {
            calls.write_set(set, writes);
        }
        Ok(Some(set))
    }

    /// 番号を払い出した後に、使ったセットへ投入の通し番号を付ける。
    fn mark_submitted(&mut self, used: &[vk::DescriptorSet], sequence: u64) {
        for slot in &mut self.slots {
            if used.contains(&slot.set) {
                slot.last_submission = Some(sequence);
            }
        }
    }

    /// 終わっていない投入が使うセットの数。
    fn unfinished_count(&self, unfinished: impl Fn(u64) -> bool) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.last_submission.is_some_and(&unfinished))
            .count()
    }
}

/// 1 つのパイプラインの 1 回分の中身。shader module は持たない。
///
/// 生のハンドルを持つだけで `Drop` は無い。捨てる所は必ず `destroy_objects` に渡す。
pub(super) struct PipelineObjects {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// binding の番号。作成に渡した `slots` の順のまま。
    slots: Vec<u32>,
    facts: &'static KernelFacts,
    /// 中身の出どころ。投入の時の照らしが読む。
    origin: PipelineOrigin,
    sets: DescriptorSets,
}

/// dispatch が走らせる中身の鍵。記録・取ったセットの控え・上限の数え・出どころの照らしが、同じ鍵で引く。
///
/// feature `hot-reload` のビルドでは、差し替えのたびに変わる成果物の番号。
#[cfg(feature = "hot-reload")]
pub(super) type RunKey = fandhe_silicon_core::execution::ArtifactNumber;

/// dispatch が走らせる中身の鍵。中身が替わらないので、パイプラインの識別子。
#[cfg(not(feature = "hot-reload"))]
pub(super) type RunKey = u64;

/// compute のパイプラインの中身。feature `hot-reload` のビルドでは、差し替えた後の物も、使い終えるまで台帳が持つ。
#[cfg(feature = "hot-reload")]
type ComputeMap = ArtifactUses<PipelineObjects>;
#[cfg(not(feature = "hot-reload"))]
type ComputeMap = BTreeMap<u64, PipelineObjects>;

/// 1 回の投入の中で取ったセット。ハンドルの値は別の pool どうしで重なりうるので、中身の鍵ごとに分ける。
pub(super) type TakenSets = BTreeMap<RunKey, Vec<vk::DescriptorSet>>;

/// dispatch 1 件の投入先を取れなかった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TakeTargetError {
    /// 表に無いパイプライン。
    UnknownPipeline,
    /// 使えるセットが無く、これ以上確保しない。
    NoFreeSet,
    /// セットの確保の失敗。
    Allocation(vk::Result),
}

/// device が持つパイプラインの表。識別子は 1 から払い出し、再利用しない。
///
/// compute と描画は別の表で、識別子の源は 1 つ。描画の識別子を compute の口に渡しても、compute の表に当たらない。
#[derive(Default)]
pub(super) struct PipelineTable {
    last_id: u64,
    map: ComputeMap,
    /// 描画パイプラインの表。
    #[cfg(feature = "graphics")]
    pub(super) render: BTreeMap<u64, RenderPipelineObjects>,
}

impl PipelineTable {
    /// 次に払い出す識別子。尽きていたら `op` を載せた `BackendFailure`。表は変えない。
    pub(super) fn next_id(&self, op: &'static str) -> Result<u64, ContractError> {
        self.last_id
            .checked_add(1)
            .ok_or_else(|| ContractError::BackendFailure {
                op,
                backend: BACKEND,
                detail: "pipeline id space is exhausted".to_string(),
            })
    }

    /// `next_id` が返した `id` で描画パイプラインを表に入れる。
    #[cfg(feature = "graphics")]
    pub(super) fn insert_render(&mut self, id: u64, objects: RenderPipelineObjects) {
        self.last_id = id;
        self.render.insert(id, objects);
    }

    /// 識別子の描画パイプラインの、描画の記録が照らす値。表に無ければ `None`。
    #[cfg(feature = "graphics")]
    pub(super) fn draw_info(
        &self,
        id: u64,
    ) -> Option<(vk::Format, Vec<u32>, &'static RenderFacts)> {
        self.render.get(&id).map(RenderPipelineObjects::draw_facts)
    }

    /// 識別子のパイプラインのいまの中身の、鍵・`slots` の写し・事実。表に無ければ `None`。
    pub(super) fn dispatch_info(
        &self,
        id: u64,
    ) -> Option<(RunKey, Vec<u32>, &'static KernelFacts)> {
        self.current(id)
            .map(|(key, objects)| (key, objects.slots.clone(), objects.facts))
    }

    /// 鍵の中身の出どころ。表に無ければ `None`。
    pub(super) fn origin_of(&self, key: RunKey) -> Option<PipelineOrigin> {
        self.objects(key).map(|objects| objects.origin)
    }

    /// 鍵の中身で、終わっていない投入が使うセットの数。表に無ければ 0。
    pub(super) fn unfinished_sets(&self, key: RunKey, unfinished: impl Fn(u64) -> bool) -> usize {
        self.objects(key)
            .map_or(0, |objects| objects.sets.unfinished_count(unfinished))
    }

    /// 鍵 `key` の中身のセットを 1 つ取って `writes` を書き、投入先を返す。取ったセットは `taken` に控える。
    ///
    /// 失敗の後も、確保したセットは使っていないものとして表に残る。
    pub(super) fn take_target(
        &mut self,
        device: &ash::Device,
        key: RunKey,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &mut TakenSets,
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<DispatchTarget, TakeTargetError> {
        let calls = VulkanPipelineCalls { device };
        self.take_target_with(&calls, key, writes, taken, unfinished)
    }

    fn take_target_with(
        &mut self,
        calls: &impl DescriptorSetCalls,
        key: RunKey,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &mut TakenSets,
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<DispatchTarget, TakeTargetError> {
        let objects = self
            .objects_mut(key)
            .ok_or(TakeTargetError::UnknownPipeline)?;
        let used = taken.entry(key).or_default();
        let set = objects
            .sets
            .take(
                calls,
                objects.pool,
                objects.set_layout,
                writes,
                used,
                unfinished,
            )
            .map_err(TakeTargetError::Allocation)?
            .ok_or(TakeTargetError::NoFreeSet)?;
        used.push(set);
        Ok(DispatchTarget {
            pipeline: objects.pipeline,
            layout: objects.layout,
            set,
        })
    }

    /// 番号を払い出した後に、`taken` のセットへ投入の通し番号を付ける。
    pub(super) fn mark_submitted(&mut self, taken: &TakenSets, sequence: u64) {
        for (&key, used) in taken {
            if let Some(objects) = self.objects_mut(key) {
                objects.sets.mark_submitted(used, sequence);
            }
        }
    }
}

/// `map` の型の違いを、この impl と次の impl に閉じる。こちらは台帳で、差し替えた後の中身も番号で引ける。
#[cfg(feature = "hot-reload")]
impl PipelineTable {
    fn current(&self, id: u64) -> Option<(RunKey, &PipelineObjects)> {
        self.map.current(id)
    }

    fn objects(&self, key: RunKey) -> Option<&PipelineObjects> {
        self.map.get(key)
    }

    fn objects_mut(&mut self, key: RunKey) -> Option<&mut PipelineObjects> {
        self.map.get_mut(key)
    }

    /// 最初の中身を入れる。入らなければ、渡した物をそのまま返す。
    fn insert(&mut self, id: u64, objects: PipelineObjects) -> Result<(), PipelineObjects> {
        self.map.insert(id, objects).map(drop)
    }

    /// 全部の中身を取り出す。`leak` なら、返さずに手放す。
    fn take_all(&mut self, leak: bool) -> Vec<PipelineObjects> {
        self.map.release_all(!leak)
    }

    /// 記録先 `encoder` が鍵 `key` の中身を使うと覚える。`id` のいまの中身が `key` でなければ、何も覚えずに偽。
    pub(super) fn record(&mut self, encoder: u64, id: u64, key: RunKey) -> bool {
        self.current(id).is_some_and(|(current, _)| current == key)
            && self.map.record(encoder, id).is_some()
    }

    /// 記録先 `encoders` が使う中身を、1 回の投入の分に付け替える。`vkQueueSubmit` より前に呼ぶ。
    pub(super) fn hand_over(&mut self, encoders: &[u64]) -> Result<HandedOver, ContractError> {
        self.map.hand_over(BACKEND, encoders)
    }

    /// 付け替えた分を、投入の通し番号と結ぶ。表に入った投入だけを渡す。
    pub(super) fn issued(&mut self, handed: HandedOver, sequence: u64) {
        self.map.issued(handed, sequence);
    }

    /// 付け替えた後に、完了を確かめていない投入があるか。
    pub(super) fn has_unconfirmed(&self) -> bool {
        self.map.unconfirmed() > 0
    }

    /// いまの中身を置き換える。表に無いか、番号が尽きていれば、渡した物をそのまま返す。
    pub(super) fn replace(
        &mut self,
        id: u64,
        objects: PipelineObjects,
    ) -> Result<(), PipelineObjects> {
        self.map.replace(id, objects).map(drop)
    }

    /// 置き換えられ、まだ破棄していない中身の数。
    pub(super) fn pending(&self) -> u64 {
        self.map.pending()
    }

    /// 閉じた記録先と完了した投入の分を外し、置き換えられて使う側の無くなった中身を破棄する。
    ///
    /// `state_of` は通し番号の投入の状態。全部の仕事が終わったと確かめた番号にだけ `Complete` と答える。
    pub(super) fn release_finished(
        &mut self,
        calls: &impl PipelineCalls,
        closed: Vec<u64>,
        state_of: impl Fn(u64) -> CompletionStateEx,
    ) {
        self.map.settle(closed, state_of);
        for objects in self.map.take_released() {
            destroy_objects(calls, objects);
        }
    }
}

/// 付け替えの印。中身が替わらないビルドでは、付け替える物が無い。
#[cfg(not(feature = "hot-reload"))]
pub(super) struct HandedOver;

#[cfg(not(feature = "hot-reload"))]
impl PipelineTable {
    fn current(&self, id: u64) -> Option<(RunKey, &PipelineObjects)> {
        self.map.get(&id).map(|objects| (id, objects))
    }

    fn objects(&self, key: RunKey) -> Option<&PipelineObjects> {
        self.map.get(&key)
    }

    fn objects_mut(&mut self, key: RunKey) -> Option<&mut PipelineObjects> {
        self.map.get_mut(&key)
    }

    fn insert(&mut self, id: u64, objects: PipelineObjects) -> Result<(), PipelineObjects> {
        self.map.insert(id, objects);
        Ok(())
    }

    fn take_all(&mut self, leak: bool) -> Vec<PipelineObjects> {
        let all = std::mem::take(&mut self.map).into_values();
        if leak { Vec::new() } else { all.collect() }
    }

    pub(super) fn record(&mut self, _encoder: u64, id: u64, key: RunKey) -> bool {
        id == key
    }

    pub(super) fn hand_over(&mut self, _encoders: &[u64]) -> Result<HandedOver, ContractError> {
        Ok(HandedOver)
    }

    pub(super) fn issued(&mut self, _handed: HandedOver, _sequence: u64) {}

    pub(super) fn has_unconfirmed(&self) -> bool {
        false
    }
}

/// shader module から set layout・pipeline layout・パイプラインを順に作る。失敗したら、ここで作った物を逆の順に
/// 破棄してから、失敗した呼び出しと結果コードを返す。`module` は破棄しない。
fn create_from_module(
    calls: &impl PipelineCalls,
    plan: &PipelinePlan<'_>,
    module: vk::ShaderModule,
) -> Result<(vk::DescriptorSetLayout, vk::PipelineLayout, vk::Pipeline), (PipelineCall, vk::Result)>
{
    let set_layout = calls
        .create_descriptor_set_layout(&plan.bindings, vk::ShaderStageFlags::COMPUTE)
        .map_err(|result| (PipelineCall::DescriptorSetLayout, result))?;
    let layout = match calls.create_pipeline_layout(set_layout, push_constant_range()) {
        Ok(layout) => layout,
        Err(result) => {
            calls.destroy_descriptor_set_layout(set_layout);
            return Err((PipelineCall::PipelineLayout, result));
        }
    };
    match calls.create_compute_pipeline(module, &plan.entry_point, layout) {
        Ok(pipeline) => Ok((set_layout, layout, pipeline)),
        Err(result) => {
            calls.destroy_pipeline_layout(layout);
            calls.destroy_descriptor_set_layout(set_layout);
            Err((PipelineCall::ComputePipelines, result))
        }
    }
}

/// 計画の内容から物を作る。shader module は成否によらず pool の前に破棄する。失敗の後に作った物は残らない。
pub(super) fn create_objects(
    calls: &impl PipelineCalls,
    plan: &PipelinePlan<'_>,
    facts: &'static KernelFacts,
    origin: PipelineOrigin,
) -> Result<PipelineObjects, (PipelineCall, vk::Result)> {
    let module = calls
        .create_shader_module(plan.words)
        .map_err(|result| (PipelineCall::ShaderModule, result))?;
    let created = create_from_module(calls, plan, module);
    calls.destroy_shader_module(module);
    let (set_layout, layout, pipeline) = created?;
    match calls.create_descriptor_pool(plan.pool_size, DESC_SET_POOL_CAPACITY) {
        Ok(pool) => Ok(PipelineObjects {
            pipeline,
            layout,
            set_layout,
            pool,
            slots: plan.bindings.clone(),
            facts,
            origin,
            sets: DescriptorSets::default(),
        }),
        Err(result) => {
            calls.destroy_pipeline(pipeline);
            calls.destroy_pipeline_layout(layout);
            calls.destroy_descriptor_set_layout(set_layout);
            Err((PipelineCall::DescriptorPool, result))
        }
    }
}

/// 1 件の中身を破棄する。渡してよい物は、`destroy_descriptor_set_layout` の SAFETY の 3 つの場合だけ。
pub(super) fn destroy_objects(calls: &impl PipelineCalls, objects: PipelineObjects) {
    calls.destroy_descriptor_pool(objects.pool);
    calls.destroy_pipeline(objects.pipeline);
    calls.destroy_pipeline_layout(objects.layout);
    calls.destroy_descriptor_set_layout(objects.set_layout);
}

/// 表が中身を受け取らなかったときの値。
pub(super) fn not_stored(op: &'static str) -> ContractError {
    ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "the pipeline artifact cannot be stored".to_string(),
    }
}

/// パイプラインを作り、表に入れて識別子を返す。識別子が尽きていたら下位を呼ばない。失敗の後は表も `last_id` も変えない。
fn create_and_register(
    calls: &impl PipelineCalls,
    table: &mut PipelineTable,
    plan: &PipelinePlan<'_>,
    facts: &'static KernelFacts,
    origin: PipelineOrigin,
    generation: u64,
) -> Result<u64, ContractError> {
    let id = table.next_id(OP)?;
    let objects = create_objects(calls, plan, facts, origin)
        .map_err(|(call, result)| pipeline_failure(call, result, generation))?;
    if let Err(objects) = table.insert(id, objects) {
        destroy_objects(calls, objects);
        return Err(not_stored(OP));
    }
    table.last_id = id;
    Ok(id)
}

/// device の破棄で、表に残る物を全部破棄する。`leak` のときは破棄せずに手放す。
pub(super) fn release_on_drop(device: &ash::Device, table: &mut PipelineTable, leak: bool) {
    release_all(&VulkanPipelineCalls { device }, table, leak);
}

pub(super) fn release_all(calls: &impl PipelineCalls, table: &mut PipelineTable, leak: bool) {
    for objects in table.take_all(leak) {
        destroy_objects(calls, objects);
    }
    #[cfg(feature = "graphics")]
    for objects in std::mem::take(&mut table.render).into_values() {
        if !leak {
            objects.release(calls);
        }
    }
}

impl VulkanDevice {
    /// 入力の種類、`slots` の重複、`slots` の数、番号の大きさ、入口名の NUL、生成の門の順に照らし、計画とカーネルの事実を返す。
    ///
    /// 作成と差し替えが共に通る唯一の門。門の断りは `Unsupported`（`op` は `create_pipeline`）。下位の API を呼ばない。
    pub(super) fn admit_pipeline<'a>(
        &self,
        input: &PipelineInput<'a>,
        layout: &BindingLayout,
    ) -> Result<(PipelinePlan<'a>, &'static KernelFacts), ContractError> {
        let plan = plan_pipeline(
            input,
            layout,
            BindingLimits {
                storage_buffers: self.max_compute_storage_buffers,
                descriptors_per_set: self.max_per_set_descriptors,
            },
            PIPELINE_CREATION_ENABLED,
        )?;
        let limits = KernelLimits {
            api_version: self
                .capabilities
                .map_or(vk::API_VERSION_1_0, |captured| captured.api_version),
            workgroup: self.workgroup_limits,
        };
        let Some(kernel) = gate_admits(
            PIPELINE_CREATION_ENABLED,
            plan.words,
            &plan.entry_point,
            &plan.bindings,
            &limits,
        ) else {
            return Err(super::unsupported(OP));
        };
        Ok((plan, &kernel.facts))
    }
}

impl ComputeOps for VulkanDevice {
    /// `SpirV` の入力でキーを返し、ほかの入力は `None`（欄は `vulkan_cache_key`）。driver の版は device の作成で
    /// 読んで保持した値を使う。`vulkan_cache_key` へ渡すオプションの列は空。
    ///
    /// パイプラインを作らず、生成の門もロストも照らさず、下位の API を呼ばない。キーが返ることは、その入力が
    /// `create_pipeline` で受け付けられることを意味しない。
    fn pipeline_cache_key(
        &self,
        input: &PipelineInput<'_>,
        bounds_checked: bool,
    ) -> Option<CacheKey> {
        vulkan_cache_key(input, bounds_checked, self.driver_version, &[])
    }

    /// 入れ物のある指定は、作らずに `Unsupported`。無ければ `create_pipeline` と同じ（TASK-506）。
    fn create_pipeline_reported(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        options: &fandhe_silicon_core::pipeline_cache::PipelineCreationOptions<'_>,
    ) -> Result<
        (
            PipelineHandle,
            fandhe_silicon_core::pipeline_cache::CreationReport,
        ),
        ContractError,
    > {
        crate::no_pipeline_cache::NoPipelineCache(BACKEND)
            .create_pipeline(self, input, layout, options)
    }

    /// ロスト、入力の種類、`slots` の重複、`slots` の数、番号の大きさ、入口名の NUL、生成の門の順に照らし、
    /// 全部を通ればパイプラインを作る。
    ///
    /// ロストの後は `DeviceLost`。門が通すのは、この crate の単体試験のビルドで、固定の語の列と入口名を持ち、
    /// カーネルの使う番号が `slots` に全部あり、版と `LocalSize` が device に収まる入力だけ。ほかは `Unsupported` で、パイプライン生成の下位の API を
    /// 呼ばない。下位の失敗は呼び出しごとの値へ写し、表を変えない。
    /// 先頭のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.check_not_lost()?;
        let (plan, facts) = self.admit_pipeline(&input, layout)?;
        let origin = PipelineOrigin::Caller;
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::DeviceUnavailable(
                "create_pipeline: device is not open".to_string(),
            ));
        };
        let calls = VulkanPipelineCalls { device };
        let result = {
            let mut table = self
                .pipelines
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let generation = self.current_generation();
            let result = create_and_register(&calls, &mut table, &plan, facts, origin, generation);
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

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        Err(super::unsupported("compute_pipeline_extension_values"))
    }

    /// 共有メモリの上限の宣言は使えない。ロストの照らしの後、引数を読まずに `CapabilityInsufficient` を返す。
    fn create_pipeline_with_group_memory(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _requirements: &[fandhe_silicon_core::capability_requirement::Requirement],
        _max_dynamic_bytes: u64,
    ) -> Result<PipelineHandle, ContractError> {
        self.check_not_lost()?;
        fandhe_silicon_core::launch_attributes::check_group_memory_opt_in(self)?;
        Err(super::unsupported("create_pipeline_with_group_memory"))
    }

    /// subgroup の幅の指定は使えない。ロストの照らしの後、ほかの引数を読まずに `CapabilityInsufficient` を返す。
    fn create_pipeline_with_subgroup_size(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
        _requirements: &[fandhe_silicon_core::capability_requirement::Requirement],
        _subgroup_size: u32,
    ) -> Result<PipelineHandle, ContractError> {
        self.check_not_lost()?;
        fandhe_silicon_core::launch_attributes::check_subgroup_size_control(self)?;
        Err(super::unsupported("create_pipeline_with_subgroup_size"))
    }

    /// 最大のスレッド数を返す口は無い。ロストの照らしの後、引数を読まずに `Unsupported` を返す。
    fn pipeline_max_threads(&self, _: &PipelineHandle) -> Result<u32, ContractError> {
        self.check_not_lost()?;
        Err(super::unsupported("pipeline_max_threads"))
    }

    /// 作成の時に表へ置いた `slots` の写しから `BindingLayout` を返す（TASK-778）。
    ///
    /// 照らす順は、ロスト（`DeviceLost`）、別の device（`DeviceMismatch`）、表に無い（`InvalidArgument`）。
    /// ロストは記録済みの状態だけを読み（`lost_generation` と同じ）、投入の状態を取りに行かない。下位の API は呼ばない。
    fn pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError> {
        super::lost_result(self.lost.is_lost(), self.current_generation())?;
        if pipeline.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        self.pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .dispatch_info(pipeline.__backend_id())
            .map(|(_, slots, _)| BindingLayout::new(slots))
            .ok_or_else(|| {
                ContractError::InvalidArgument(
                    "pipeline_binding_layout: unknown pipeline".to_string(),
                )
            })
    }

    /// `Default` は指定の無い作成と同じ。ほかはロストの照らしの後、下位の API の前に `Unsupported`。
    #[cfg(feature = "shader-validation")]
    fn create_pipeline_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        validation: fandhe_silicon_core::execution::PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        crate::no_pipeline_shader_validation::refuse_shader_validation(
            BACKEND,
            "create_pipeline_with_validation",
            validation,
            || self.check_not_lost(),
        )?;
        self.create_pipeline(input, layout)
    }

    /// `Default` は指定の無い作成と同じ。ほかはロストの照らしの後、下位の API の前に `Unsupported`。
    #[cfg(feature = "shader-validation")]
    fn create_pipeline_checked_with_validation(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[fandhe_silicon_core::execution::OperandSpec<'_>],
        validation: fandhe_silicon_core::execution::PipelineShaderValidation,
    ) -> Result<PipelineHandle, ContractError> {
        crate::no_pipeline_shader_validation::refuse_shader_validation(
            BACKEND,
            "create_pipeline_checked_with_validation",
            validation,
            || self.check_not_lost(),
        )?;
        self.create_pipeline_checked(input, layout, declared)
    }

    /// 中身を差し替える。生成の門が閉じたビルドでは、ロストの照らしの後、引数を読まずに `Unsupported` を返す。
    /// 照らす順と失敗の後の状態は `replace_pipeline_with` のとおり。
    #[cfg(feature = "hot-reload")]
    fn replace_pipeline(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
    ) -> Result<(), ContractError> {
        self.replace_pipeline_with("replace_pipeline", pipeline, input, None)
    }

    /// 宣言をいまの配置に照らしてから差し替える。ほかは `replace_pipeline` と同じ。
    #[cfg(feature = "hot-reload")]
    fn replace_pipeline_checked(
        &self,
        pipeline: &mut PipelineHandle,
        input: PipelineInput<'_>,
        declared: &[fandhe_silicon_core::execution::OperandSpec<'_>],
    ) -> Result<(), ContractError> {
        self.replace_pipeline_with("replace_pipeline_checked", pipeline, input, Some(declared))
    }

    /// 置き換えられ、まだ破棄していない中身の数。生成の門が閉じたビルドでは `None`。回収は呼ばない。
    #[cfg(feature = "hot-reload")]
    fn pending_pipeline_release_count(&self) -> Option<u64> {
        PIPELINE_CREATION_ENABLED.then(|| {
            self.pipelines
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending()
        })
    }
}

#[cfg(test)]
impl PipelineTable {
    /// compute の表が持つ中身の数。識別子から引けるかによらず、置き換えられて残る物も数える。
    fn len(&self) -> usize {
        #[cfg(feature = "hot-reload")]
        return self.map.held();
        #[cfg(not(feature = "hot-reload"))]
        return self.map.len();
    }
}

/// 互いに違う中身の鍵を `N` 個作る。記録を直に組む試験が使う。
#[cfg(test)]
pub(super) fn run_keys<const N: usize>() -> [RunKey; N] {
    #[cfg(feature = "hot-reload")]
    return crate::pipeline_artifacts::artifact_numbers();
    #[cfg(not(feature = "hot-reload"))]
    return std::array::from_fn(|index| index as u64 + 1);
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::{Cell, RefCell};

    use ash::vk::Handle;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::execution::{
        CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };
    use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

    use super::*;

    const MARK: &str = "secret_marker_source";
    const WORDS: [u32; 2] = [0x0723_0203, 0xDEAD_BEEF];

    fn spirv(entry_point: &str) -> PipelineInput<'_> {
        PipelineInput::SpirV {
            words: &WORDS,
            entry_point,
        }
    }

    fn msl() -> PipelineInput<'static> {
        PipelineInput::Msl {
            source: MARK,
            entry_point: MARK,
        }
    }

    fn unsupported() -> ContractError {
        ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Vulkan,
        }
    }

    fn invalid(message: &str) -> ContractError {
        ContractError::InvalidArgument(message.to_string())
    }

    /// 数の上限だけを指定する。device の番号の上限は 30 の照らしより先に当たらない値。
    fn count_limit(storage_buffers: u32) -> BindingLimits {
        BindingLimits {
            storage_buffers,
            descriptors_per_set: u32::MAX,
        }
    }

    /// device の番号の上限だけを指定する。数の上限は当たらない値。
    fn number_limit(descriptors_per_set: u32) -> BindingLimits {
        BindingLimits {
            storage_buffers: u32::MAX,
            descriptors_per_set,
        }
    }

    fn plan_error_with(
        input: &PipelineInput<'_>,
        slots: &[u32],
        limits: BindingLimits,
        enabled: bool,
    ) -> ContractError {
        match plan_pipeline(input, &BindingLayout::new(slots.to_vec()), limits, enabled) {
            Ok(_) => panic!("{input:?} with {slots:?} is accepted"),
            Err(error) => error,
        }
    }

    fn plan_error(
        input: &PipelineInput<'_>,
        slots: &[u32],
        limit: u32,
        enabled: bool,
    ) -> ContractError {
        plan_error_with(input, slots, count_limit(limit), enabled)
    }

    /// カーネルが束縛の外に触れないことを、行がどう守るか。`access` の有無は、表の別の欄で固定する。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum LengthGuard {
        /// storage buffer を使わない。
        BindsNothing,
        /// カーネルが `OpArrayLength` で自分で長さを照らす。
        KernelChecks,
        /// 記録の時点に `required_bytes` で照らす。
        GateChecks,
        /// 記録の時点の照らしと、カーネル自身の照らしの両方。
        Both,
    }

    /// SPIR-V の語の列にある `OpArrayLength` の命令の数。
    fn array_length_count(words: &[u32]) -> usize {
        const OP_ARRAY_LENGTH: u32 = 68;
        let mut rest = words.get(5..).unwrap_or_default();
        let mut count = 0;
        while let Some(&head) = rest.first() {
            count += usize::from(head & 0xffff == OP_ARRAY_LENGTH);
            let len = usize::try_from(head >> 16).expect("fits in usize").max(1);
            rest = rest.get(len..).unwrap_or_default();
        }
        count
    }

    const OP_TYPE_STRUCT: u32 = 30;
    const OP_TYPE_POINTER: u32 = 32;
    const OP_VARIABLE: u32 = 59;
    const OP_DECORATE: u32 = 71;
    const OP_MEMBER_DECORATE: u32 = 72;
    const ALIASED: u32 = 20;
    const NON_WRITABLE: u32 = 24;
    const BINDING: u32 = 33;

    /// SPIR-V の語の列の命令を、(opcode, 後ろの語) の列にする。
    fn instructions(words: &[u32]) -> impl Iterator<Item = (u32, &[u32])> {
        let mut rest = words.get(5..).unwrap_or_default();
        std::iter::from_fn(move || {
            let head = *rest.first()?;
            let len = usize::try_from(head >> 16).expect("fits in usize").max(1);
            let operands = rest.get(1..len).unwrap_or_default();
            rest = rest.get(len..).unwrap_or_default();
            Some((head & 0xffff, operands))
        })
    }

    /// `Binding` の飾りを持つ (変数, 番号) の列。
    fn bound_variables(words: &[u32]) -> Vec<(u32, u32)> {
        instructions(words)
            .filter_map(|(opcode, operands)| match (opcode, operands) {
                (OP_DECORATE, &[target, BINDING, slot]) => Some((target, slot)),
                _ => None,
            })
            .collect()
    }

    /// 番号のうち、その番号の変数の全部が `accepts` を満たすもの。
    fn bindings_where(words: &[u32], accepts: impl Fn(u32) -> bool) -> BTreeSet<u32> {
        let bound = bound_variables(words);
        bound
            .iter()
            .map(|&(_, slot)| slot)
            .filter(|slot| {
                bound
                    .iter()
                    .filter(|(_, other)| other == slot)
                    .all(|&(target, _)| accepts(target))
            })
            .collect()
    }

    /// `target` に飾り `decoration` が付いているか。
    fn decorated(words: &[u32], target: u32, decoration: u32) -> bool {
        instructions(words).any(|(opcode, operands)| {
            opcode == OP_DECORATE && operands == [target, decoration].as_slice()
        })
    }

    /// 変数が `NonWritable` か。変数の飾りか、指す block の member の全部の飾り。辿れなければ偽。
    fn non_writable(words: &[u32], variable: u32) -> bool {
        if decorated(words, variable, NON_WRITABLE) {
            return true;
        }
        let pointer = instructions(words).find_map(|(opcode, operands)| match operands {
            &[pointer, result, ..] if opcode == OP_VARIABLE && result == variable => Some(pointer),
            _ => None,
        });
        let pointee = instructions(words).find_map(|(opcode, operands)| match operands {
            &[result, _, pointee] if opcode == OP_TYPE_POINTER && Some(result) == pointer => {
                Some(pointee)
            }
            _ => None,
        });
        let block = instructions(words).find_map(|(opcode, operands)| match operands {
            [result, members @ ..] if opcode == OP_TYPE_STRUCT && Some(*result) == pointee => {
                Some((*result, members.len()))
            }
            _ => None,
        });
        block.is_some_and(|(block, members)| {
            members > 0
                && (0..members).all(|member| {
                    instructions(words).any(|(opcode, operands)| {
                        opcode == OP_MEMBER_DECORATE
                            && matches!(operands, &[of, at, NON_WRITABLE]
                                if of == block && usize::try_from(at) == Ok(member))
                    })
                })
        })
    }

    /// 触る範囲を持つ行の語の列と番号が、満たさない条件の 1 つ目。
    fn ranged_row_problem(
        words: &[u32],
        storage_slots: &[u32],
        written_slots: &[u32],
    ) -> Option<&'static str> {
        // `OpDecorationGroup`・`OpGroupDecorate`・`OpGroupMemberDecorate`。下の読み取りは辿らない。
        if instructions(words).any(|(opcode, _)| (73..=75).contains(&opcode)) {
            return Some("group decoration");
        }
        let slots: BTreeSet<u32> = storage_slots.iter().copied().collect();
        if bindings_where(words, |_| true) != slots {
            return Some("binding set");
        }
        if bindings_where(words, |variable| decorated(words, variable, ALIASED)) != slots {
            return Some("not aliased");
        }
        if !written_slots.iter().all(|slot| slots.contains(slot)) {
            return Some("written slot");
        }
        let read_only = bindings_where(words, |variable| non_writable(words, variable));
        if slots
            .iter()
            .any(|slot| !written_slots.contains(slot) && !read_only.contains(slot))
        {
            return Some("writable");
        }
        None
    }

    /// 触る範囲を持つ行は、番号の集合、`Aliased`、読むだけの番号の `NonWritable` が、行の事実と合う。
    #[test]
    fn every_row_with_ranges_declares_its_buffers_as_checked() {
        for row in admitted_rows() {
            let Some(access) = row.facts.access else {
                continue;
            };
            let problem =
                ranged_row_problem(row.words, row.facts.storage_slots, access.written_slots);
            assert_eq!(problem, None);
        }
    }

    /// 上の試験が使う読み取りは、条件を欠いた語の列を落とす。
    #[test]
    fn the_ranged_row_reading_rejects_each_missing_condition() {
        fn module(parts: &[&[(u32, &[u32])]]) -> Vec<u32> {
            let mut words = vec![0_u32; 5];
            for &(opcode, operands) in parts.iter().copied().flatten() {
                let len = u32::try_from(operands.len() + 1).expect("short");
                words.push(len << 16 | opcode);
                words.extend_from_slice(operands);
            }
            words
        }
        // 番号 0 の変数 10 と番号 1 の変数 11。block 100 は member が 2 つ。
        let base: &[(u32, &[u32])] = &[
            (OP_DECORATE, &[10, BINDING, 0]),
            (OP_DECORATE, &[11, BINDING, 1]),
            (OP_DECORATE, &[10, ALIASED]),
            (OP_DECORATE, &[11, ALIASED]),
            (OP_TYPE_STRUCT, &[100, 50, 50]),
            (OP_TYPE_POINTER, &[200, 12, 100]),
            (OP_VARIABLE, &[200, 10, 12]),
        ];
        let read_only: &[(u32, &[u32])] = &[(OP_DECORATE, &[10, NON_WRITABLE])];
        let check = |parts: &[&[(u32, &[u32])]]| ranged_row_problem(&module(parts), &[0, 1], &[1]);
        assert_eq!(check(&[base, read_only]), None);
        assert_eq!(check(&[base]), Some("writable"));
        let first: &[(u32, &[u32])] = &[(OP_MEMBER_DECORATE, &[100, 0, NON_WRITABLE])];
        let second: &[(u32, &[u32])] = &[(OP_MEMBER_DECORATE, &[100, 1, NON_WRITABLE])];
        assert_eq!(check(&[base, first, second]), None);
        assert_eq!(check(&[base, first]), Some("writable"));
        assert_eq!(check(&[base, second]), Some("writable"));
        // 番号 0 の変数が 2 つあり、片方だけが読むだけ。
        let twin: &[(u32, &[u32])] = &[
            (OP_DECORATE, &[13, BINDING, 0]),
            (OP_DECORATE, &[13, ALIASED]),
        ];
        assert_eq!(check(&[base, read_only, twin]), Some("writable"));
        let unaliased: &[(u32, &[u32])] = &[(OP_DECORATE, &[13, BINDING, 0])];
        assert_eq!(check(&[base, read_only, unaliased]), Some("not aliased"));
        let extra: &[(u32, &[u32])] = &[
            (OP_DECORATE, &[14, BINDING, 2]),
            (OP_DECORATE, &[14, ALIASED]),
            (OP_DECORATE, &[14, NON_WRITABLE]),
        ];
        assert_eq!(check(&[base, read_only, extra]), Some("binding set"));
        let words = module(&[base, read_only]);
        assert_eq!(
            ranged_row_problem(&words, &[0, 1, 2], &[1]),
            Some("binding set")
        );
        assert_eq!(
            ranged_row_problem(&words, &[0, 1], &[1, 5]),
            Some("written slot")
        );
        for opcode in [73, 74, 75] {
            let group: &[(u32, &[u32])] = &[(opcode, &[300, 10])];
            assert_eq!(check(&[base, read_only, group]), Some("group decoration"));
        }
        // 実物の行の語の列は `Aliased` を持たない。
        assert_eq!(
            ranged_row_problem(&INCREMENT_WORDS, &[0, 1], &[0, 1]),
            Some("not aliased")
        );
    }

    /// `write_axes` の照らしが番号のバッファの重なりを見ない行は、番号が 1 つ以下（`cmd_dispatch` の `// SAFETY:`
    /// が依る）。触る範囲を持つ行は、範囲で照らすので除く。
    #[test]
    fn rows_without_a_write_axis_check_bind_at_most_one_buffer() {
        for row in admitted_rows() {
            if row.facts.write_axes == WriteAxes::Unchecked && row.facts.access.is_none() {
                assert!(row.facts.storage_slots.len() <= 1);
            }
        }
    }

    /// 門の表の全部の行が、`cmd_dispatch` の `// SAFETY:` が依る守り方のどれかに当たることを、行の名前の表で固定する。
    /// 行を足すと、この表に足すまで失敗する。
    #[test]
    fn every_admitted_row_has_a_named_length_guard() {
        use super::super::test_kernels::TEST_KERNELS;
        use LengthGuard::{BindsNothing, Both, GateChecks, KernelChecks};
        // 3 つ目の欄は、行が `access` を持つか。
        let table: [(&str, &[u32], bool, LengthGuard); 9] = [
            ("no-op", &ADMITTED_WORDS, false, BindsNothing),
            ("scale-add", &SCALE_ADD_WORDS, false, KernelChecks),
            ("increment", &INCREMENT_WORDS, false, KernelChecks),
            ("gemm", TEST_KERNELS[0].words, false, GateChecks),
            ("topk", TEST_KERNELS[1].words, false, GateChecks),
            ("relu", TEST_KERNELS[2].words, false, GateChecks),
            ("add", TEST_KERNELS[3].words, false, Both),
            ("batch-scores", TEST_KERNELS[4].words, false, Both),
            ("batch-topk", TEST_KERNELS[5].words, false, Both),
        ];
        assert_eq!(admitted_rows().count(), table.len());
        for (row, (name, words, ranged, guard)) in admitted_rows().zip(table) {
            assert_eq!(row.words, words, "{name}");
            assert_eq!(row.facts.access.is_some(), ranged, "{name}");
            let slots = row.facts.storage_slots.len();
            let (required, kernel_checks) = match guard {
                BindsNothing => {
                    assert_eq!(slots, 0, "{name}");
                    (false, false)
                }
                KernelChecks => (false, true),
                GateChecks => (true, false),
                Both => (true, true),
            };
            assert_eq!(row.facts.required_bytes.is_some(), required, "{name}");
            if kernel_checks {
                assert!(slots > 0, "{name}");
                assert!(array_length_count(row.words) >= slots, "{name}");
            }
        }
    }

    /// `SpirV` のほかの 10 種の入力と、拒否の理由の variant の部分（`None` は `Unsupported`）。
    pub(super) fn non_spirv_inputs<'a>(
        constants: &'a [FunctionConstant],
        bytes: &'a [u8],
    ) -> [(PipelineInput<'a>, Option<&'static str>); 10] {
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
            (
                PipelineInput::Wgsl {
                    source: MARK,
                    entry_point: MARK,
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

    /// 期待の値は、製品の組み立てを呼ばずに、材料のバイト列を試験の中に直に書いて求める。
    #[test]
    fn cache_key_fields_for_a_spirv_input() {
        let words = [0x0403_0201_u32, 0x0807_0605];
        let input = PipelineInput::SpirV {
            words: &words,
            entry_point: "main",
        };
        let driver = sha256_u64(b"0x00001a2b");
        for bounds_checked in [false, true] {
            assert_eq!(
                vulkan_cache_key(&input, bounds_checked, 0x1a2b, &[]),
                Some(CacheKey {
                    source_hash: sha256_u64(&[1, 2, 3, 4, 5, 6, 7, 8]),
                    compiler_id: "vulkan-driver",
                    compiler_version: driver,
                    target: "spirv",
                    options_hash: sha256_u64(b""),
                    bounds_checked,
                    specialization_hash: sha256_u64(b"entry=main"),
                    driver_version: Some(driver),
                })
            );
        }
        let joined = vulkan_cache_key(&input, false, 0x1a2b, &["a", "b"]).expect("a key");
        assert_eq!(joined.options_hash, sha256_u64(b"a\nb"));
    }

    #[test]
    fn changing_one_cache_key_material_changes_only_its_field() {
        const OTHER_WORDS: [u32; 2] = [0x0723_0203, 0xDEAD_BEF0];
        let key = |input: &PipelineInput<'_>, bounds_checked, version, options: &[&str]| {
            vulkan_cache_key(input, bounds_checked, version, options).expect("a key")
        };
        let base = key(&spirv("main"), false, 1, &[]);

        let words = PipelineInput::SpirV {
            words: &OTHER_WORDS,
            entry_point: "main",
        };
        let changed = key(&words, false, 1, &[]);
        assert_ne!(changed.source_hash, base.source_hash);
        assert_eq!(
            changed,
            CacheKey {
                source_hash: changed.source_hash,
                ..base
            }
        );

        let changed = key(&spirv("main"), false, 2, &[]);
        assert_ne!(changed.compiler_version, base.compiler_version);
        assert_ne!(changed.driver_version, base.driver_version);
        assert_eq!(
            changed,
            CacheKey {
                compiler_version: changed.compiler_version,
                driver_version: changed.driver_version,
                ..base
            }
        );

        let changed = key(&spirv("main"), false, 1, &["-x"]);
        assert_ne!(changed.options_hash, base.options_hash);
        assert_eq!(
            changed,
            CacheKey {
                options_hash: changed.options_hash,
                ..base
            }
        );

        let changed = key(&spirv("main"), true, 1, &[]);
        assert_eq!(
            changed,
            CacheKey {
                bounds_checked: true,
                ..base
            }
        );

        let changed = key(&spirv("other"), false, 1, &[]);
        assert_ne!(changed.specialization_hash, base.specialization_hash);
        assert_eq!(
            changed,
            CacheKey {
                specialization_hash: changed.specialization_hash,
                ..base
            }
        );
    }

    #[test]
    fn the_same_input_gives_the_same_cache_key() {
        let first = vulkan_cache_key(&spirv("main"), true, 7, &[]);
        assert!(first.is_some());
        assert_eq!(first, vulkan_cache_key(&spirv("main"), true, 7, &[]));
    }

    #[test]
    fn inputs_other_than_spirv_have_no_cache_key() {
        let constants = [FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(4),
        }];
        let bytes = [0x44_u8];
        let with_options = PipelineInput::WgslWithOptions {
            source: MARK,
            entry_point: MARK,
            options: WgslOptions::new(),
        };
        let others = non_spirv_inputs(&constants, &bytes).map(|(input, _)| input);
        for input in others.into_iter().chain([with_options]) {
            for bounds_checked in [false, true] {
                assert_eq!(
                    vulkan_cache_key(&input, bounds_checked, 1, &[]),
                    None,
                    "{:?}",
                    input.kind()
                );
            }
        }
    }

    #[test]
    fn every_input_variant_is_classified_with_and_without_the_gate() {
        for enabled in [false, true] {
            assert_eq!(
                classify_pipeline_input(&spirv("main"), enabled),
                Ok((&WORDS[..], "main"))
            );
        }
        let constants = [FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(4),
        }];
        let bytes = [0x44_u8];
        for (enabled, tail) in [
            (false, "it accepts no inputs"),
            (true, "accepted inputs are SpirV"),
        ] {
            for (input, variant) in non_spirv_inputs(&constants, &bytes) {
                let expected = match variant {
                    None => unsupported(),
                    Some(variant) => ContractError::ArtifactRejected {
                        kind: "unsupported-input",
                        reason: format!(
                            "pipeline input {variant} is not accepted by the Vulkan backend; {tail}"
                        ),
                    },
                };
                let actual = classify_pipeline_input(&input, enabled);
                assert_eq!(actual, Err(expected), "{input:?} {enabled}");
                assert!(!format!("{actual:?}").contains(MARK), "{actual:?}");
            }
        }
    }

    #[test]
    fn storage_buffer_limit_is_the_smallest_of_the_three_limits() {
        for values in [[3, 8, 9], [8, 3, 9], [8, 9, 3]] {
            let limits = vk::PhysicalDeviceLimits {
                max_per_stage_descriptor_storage_buffers: values[0],
                max_descriptor_set_storage_buffers: values[1],
                max_per_stage_resources: values[2],
                ..Default::default()
            };
            assert_eq!(storage_buffer_limit(&limits), 3, "{values:?}");
        }
    }

    #[test]
    fn accepted_inputs_follow_the_gate_value() {
        assert_eq!(accepted_inputs(false), PipelineInputKinds::new());
        assert_eq!(
            accepted_inputs(true),
            PipelineInputKinds::new().with(PipelineInputKind::SpirV)
        );
    }

    #[test]
    fn slots_become_bindings_in_the_given_order() {
        for slots in [&[][..], &[7], &[4, 0, 1], &[30]] {
            let layout = BindingLayout::new(slots.to_vec());
            let plan = match plan_pipeline(&spirv("main"), &layout, count_limit(8), false) {
                Ok(plan) => plan,
                Err(error) => panic!("{slots:?}: {error}"),
            };
            assert_eq!(plan.words, &WORDS[..]);
            assert_eq!(plan.bindings, slots);
            assert_eq!(plan.entry_point.as_bytes(), b"main");
            assert!(plan.pool_size.ty == vk::DescriptorType::STORAGE_BUFFER);
            let expected = (4 * slots.len() as u32).max(1);
            assert_eq!(plan.pool_size.descriptor_count, expected, "{slots:?}");
        }
    }

    #[test]
    fn duplicate_slots_report_the_first_repeated_number() {
        assert_eq!(
            plan_error(&spirv("main"), &[3, 5, 5, 3], 8, true),
            invalid("duplicate slot in binding layout: 5")
        );
    }

    #[test]
    fn slot_count_is_limited() {
        let at_limit = BindingLayout::new(vec![0, 1, 2]);
        assert!(plan_pipeline(&spirv("main"), &at_limit, count_limit(3), true).is_ok());
        assert_eq!(
            plan_error(&spirv("main"), &[0, 1, 2, 3], 3, true),
            invalid("binding layout has 4 slots, which exceeds the limit of 3 storage buffers")
        );
        let empty = BindingLayout::new(Vec::new());
        assert!(plan_pipeline(&spirv("main"), &empty, count_limit(0), true).is_ok());
    }

    fn planned_bindings(slots: &[u32], limits: BindingLimits) -> Vec<u32> {
        match plan_pipeline(
            &spirv("main"),
            &BindingLayout::new(slots.to_vec()),
            limits,
            true,
        ) {
            Ok(plan) => plan.bindings,
            Err(error) => panic!("{slots:?}: {error}"),
        }
    }

    #[test]
    fn binding_numbers_above_thirty_are_rejected() {
        let limits = number_limit(u32::MAX);
        for slots in [&[30][..], &[0, 2, 5, 30], &[30, 0]] {
            assert_eq!(planned_bindings(slots, limits), slots);
        }
        for (slots, first) in [
            (&[31][..], 31),
            (&[u32::MAX], u32::MAX),
            (&[0, 40, 31], 40),
            (&[31, 40], 31),
        ] {
            assert_eq!(
                plan_error_with(&spirv("main"), slots, limits, true),
                invalid(&format!(
                    "slot {first} exceeds the largest binding number 30"
                )),
                "{slots:?}"
            );
        }
    }

    #[test]
    fn binding_numbers_stay_below_the_device_limit() {
        let limits = number_limit(8);
        assert_eq!(planned_bindings(&[7, 0], limits), [7, 0]);
        for (slots, first) in [(&[8][..], 8), (&[30], 30), (&[1, 9, 31], 9)] {
            assert_eq!(
                plan_error_with(&spirv("main"), slots, limits, true),
                invalid(&format!(
                    "slot {first} is not below the device limit of 8 descriptors per set"
                )),
                "{slots:?}"
            );
        }
        // 1 つの番号が両方から外れるときと、30 を超える番号が並びで先にあるときは、30 の拒否を返す。
        for slots in [&[31][..], &[31, 9]] {
            assert_eq!(
                plan_error_with(&spirv("main"), slots, limits, true),
                invalid("slot 31 exceeds the largest binding number 30"),
                "{slots:?}"
            );
        }
    }

    /// 上限を読まなかった device（値は 0）では、空の `slots` だけが通る。
    #[test]
    fn a_device_limit_of_zero_admits_only_empty_slots() {
        let limits = number_limit(0);
        assert_eq!(planned_bindings(&[], limits), [0_u32; 0]);
        assert_eq!(
            plan_error_with(&spirv("main"), &[0], limits, true),
            invalid("slot 0 is not below the device limit of 0 descriptors per set")
        );
    }

    #[test]
    fn entry_point_with_nul_is_rejected() {
        for entry_point in ["\0main", "ma\0in", "main\0"] {
            assert_eq!(
                plan_error(&spirv(entry_point), &[0], 8, true),
                invalid("entry point must not contain a NUL byte"),
                "{entry_point:?}"
            );
        }
    }

    #[test]
    fn checks_run_in_a_fixed_order() {
        assert_eq!(
            plan_error(&msl(), &[0, 0], 8, false),
            classify_pipeline_input(&msl(), false).unwrap_err()
        );
        assert_eq!(
            plan_error(&spirv("main"), &[0, 0], 1, true),
            invalid("duplicate slot in binding layout: 0")
        );
        assert_eq!(
            plan_error(&spirv("ma\0in"), &[0, 1], 1, true),
            invalid("binding layout has 2 slots, which exceeds the limit of 1 storage buffers")
        );
        assert_eq!(
            plan_error(&spirv("main"), &[31, 31], 8, true),
            invalid("duplicate slot in binding layout: 31")
        );
        assert_eq!(
            plan_error(&spirv("main"), &[31, 0], 1, true),
            invalid("binding layout has 2 slots, which exceeds the limit of 1 storage buffers")
        );
        assert_eq!(
            plan_error(&spirv("ma\0in"), &[31], 8, true),
            invalid("slot 31 exceeds the largest binding number 30")
        );
    }

    /// どの行も版と大きさで断られない device の値。
    pub(in super::super) fn roomy() -> KernelLimits {
        KernelLimits {
            api_version: vk::API_VERSION_1_3,
            workgroup: WorkgroupLimits {
                invocations: u32::MAX,
                size: [u32::MAX; 3],
            },
        }
    }

    /// 作成と差し替えの本体と同じ順（計画、門、作成）を、偽の資源で通す。
    pub(in super::super) fn create_through_the_gate(
        calls: &Recorder,
        input: &PipelineInput<'_>,
        slots: Vec<u32>,
        limits: &KernelLimits,
    ) -> Result<PipelineObjects, ContractError> {
        let plan = plan_pipeline(input, &BindingLayout::new(slots), count_limit(8), true)?;
        let kernel = gate_admits(true, plan.words, &plan.entry_point, &plan.bindings, limits)
            .ok_or_else(|| super::super::unsupported(OP))?;
        create_objects(calls, &plan, &kernel.facts, PipelineOrigin::Caller)
            .map_err(|(call, result)| pipeline_failure(call, result, 1))
    }

    #[test]
    fn the_rows_without_a_version_requirement_pass_at_version_1_0_and_their_own_local_size() {
        for row in &ADMITTED_KERNELS {
            let size = row.facts.local_size;
            let limits = KernelLimits {
                api_version: vk::API_VERSION_1_0,
                workgroup: WorkgroupLimits {
                    invocations: size.iter().product(),
                    size,
                },
            };
            let admitted = gate_admits(true, row.words, row.entry_point, &[0, 1], &limits);
            assert!(admitted.is_some_and(|kernel| std::ptr::eq(kernel, row)));
        }
    }

    #[test]
    fn gate_admits_only_the_fixed_words_and_entry_point() {
        let admits = |enabled, words: &[u32], entry_point: &CStr| {
            gate_admits(enabled, words, entry_point, &[], &roomy()).is_some()
        };
        assert!(admits(true, &ADMITTED_WORDS, c"k"));
        assert!(!admits(false, &ADMITTED_WORDS, c"k"));
        assert!(!admits(true, &ADMITTED_WORDS, c"main"));
        assert!(!admits(true, &ADMITTED_WORDS, c""));
        assert!(!admits(true, &[], c"k"));
        assert!(!admits(true, &ADMITTED_WORDS[..33], c"k"));
        let mut longer = ADMITTED_WORDS.to_vec();
        longer.push(0);
        assert!(!admits(true, &longer, c"k"));
        for index in 0..ADMITTED_WORDS.len() {
            let mut words = ADMITTED_WORDS;
            words[index] ^= 1;
            assert!(!admits(true, &words, c"k"), "{index}");
        }
    }

    #[test]
    fn gate_returns_the_matching_row_when_slots_cover_it() {
        for row in admitted_rows() {
            let exact = row.facts.storage_slots.to_vec();
            let reversed: Vec<u32> = exact.iter().rev().copied().collect();
            let extra: Vec<u32> = reversed.iter().copied().chain([3, 4]).collect();
            for slots in [&exact, &reversed, &extra] {
                let admitted = gate_admits(true, row.words, row.entry_point, slots, &roomy());
                assert!(admitted.is_some_and(|kernel| std::ptr::eq(kernel, row)));
            }
        }
    }

    #[test]
    fn gate_rejects_any_difference_from_every_row() {
        for row in admitted_rows() {
            let slots = row.facts.storage_slots;
            let admits = |enabled, words: &[u32], entry_point: &CStr| {
                gate_admits(enabled, words, entry_point, slots, &roomy()).is_some()
            };
            assert!(admits(true, row.words, row.entry_point));
            assert!(!admits(false, row.words, row.entry_point));
            let mut longer = row.words.to_vec();
            longer.push(0);
            assert!(!admits(true, &longer, row.entry_point));
            assert!(!admits(
                true,
                &row.words[..row.words.len() - 1],
                row.entry_point
            ));
            for index in 0..row.words.len() {
                let mut words = row.words.to_vec();
                words[index] ^= 1;
                assert!(!admits(true, &words, row.entry_point), "{index}");
            }
            assert!(!admits(true, row.words, c""));
            for other in admitted_rows() {
                if other.entry_point != row.entry_point {
                    assert!(!admits(true, row.words, other.entry_point));
                }
            }
        }
    }

    #[test]
    fn gate_requires_every_slot_the_kernel_uses() {
        for row in admitted_rows() {
            for slots in [&[][..], &[0], &[1], &[2, 3]] {
                let admitted = gate_admits(true, row.words, row.entry_point, slots, &roomy());
                assert_eq!(admitted.is_some(), row.facts.storage_slots.is_empty());
            }
        }
    }

    #[test]
    fn admitted_constants_fit_the_push_constant_range() {
        for row in admitted_rows() {
            let bytes = row.facts.constant_bytes;
            assert!(u32::try_from(bytes).is_ok_and(|n| n <= PUSH_CONSTANT_CAPACITY));
            assert_eq!(bytes % 4, 0);
        }
    }

    // COMP-24
    #[test]
    fn push_constant_range_and_descriptor_pool_sizes() {
        let range = push_constant_range();
        assert!(range.stage_flags == vk::ShaderStageFlags::COMPUTE);
        assert_eq!(range.offset, 0);
        assert_eq!(range.size, 128);
        assert_eq!(DESC_SET_POOL_CAPACITY, 4);
        for (count, expected) in [(0, 1), (1, 4), (3, 12)] {
            let size = descriptor_pool_size(count).unwrap();
            assert!(size.ty == vk::DescriptorType::STORAGE_BUFFER);
            assert_eq!(size.descriptor_count, expected, "{count}");
        }
    }

    #[test]
    fn descriptor_pool_size_overflow_is_rejected() {
        let largest = u32::MAX / 4;
        assert_eq!(
            descriptor_pool_size(largest).unwrap().descriptor_count,
            largest * 4
        );
        assert_eq!(
            descriptor_pool_size(largest + 1).err(),
            Some(invalid("descriptor pool size overflows u32"))
        );
    }

    #[test]
    fn driver_failures_are_mapped_per_call() {
        let calls = [
            (
                PipelineCall::ShaderModule,
                "create_shader_module",
                Some("spir-v"),
            ),
            (
                PipelineCall::DescriptorSetLayout,
                "create_descriptor_set_layout",
                None,
            ),
            (PipelineCall::PipelineLayout, "create_pipeline_layout", None),
            (
                PipelineCall::ComputePipelines,
                "create_compute_pipelines",
                Some("compute-pipeline"),
            ),
            (PipelineCall::DescriptorPool, "create_descriptor_pool", None),
        ];
        for (call, name, artifact_kind) in calls {
            let failure = |detail: &str| ContractError::BackendFailure {
                op: name,
                backend: BackendKind::Vulkan,
                detail: format!("{name}: {detail}"),
            };
            assert_eq!(
                pipeline_failure(call, vk::Result::ERROR_DEVICE_LOST, 9),
                ContractError::DeviceLost { generation: 9 }
            );
            assert_eq!(
                pipeline_failure(call, vk::Result::ERROR_OUT_OF_HOST_MEMORY, 9),
                failure("ERROR_OUT_OF_HOST_MEMORY")
            );
            assert_eq!(
                pipeline_failure(call, vk::Result::ERROR_OUT_OF_DEVICE_MEMORY, 9),
                failure("ERROR_OUT_OF_DEVICE_MEMORY")
            );
            let other = match artifact_kind {
                Some(kind) => ContractError::ArtifactRejected {
                    kind,
                    reason: format!("{name}: ERROR_UNKNOWN"),
                },
                None => failure("ERROR_UNKNOWN"),
            };
            assert_eq!(pipeline_failure(call, vk::Result::ERROR_UNKNOWN, 9), other);
        }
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

    /// 呼ばれた下位の呼び出しを順に記録し、1 種類の作成に結果コードを差し込む。作った値は 1 からの連番。
    #[derive(Default)]
    pub(in super::super) struct Recorder {
        events: RefCell<Vec<Event>>,
        /// 段、push constant の範囲（段・offset・大きさ）、セットの数。渡された順。
        passed: RefCell<Vec<u32>>,
        made: Cell<u64>,
        fail: Cell<Option<(Kind, vk::Result)>>,
    }

    impl Recorder {
        fn create<T: Handle>(&self, kind: Kind) -> Result<T, vk::Result> {
            self.events.borrow_mut().push(Event::Create(kind));
            match self.fail.get() {
                Some((failing, result)) if failing == kind => Err(result),
                _ => {
                    self.made.set(self.made.get() + 1);
                    Ok(T::from_raw(self.made.get()))
                }
            }
        }

        fn destroy(&self, kind: Kind, handle: impl Handle) {
            self.events
                .borrow_mut()
                .push(Event::Destroy(kind, handle.as_raw()));
        }

        /// 下位を呼んだ回数。
        pub(in super::super) fn call_count(&self) -> usize {
            self.events.borrow().len()
        }

        fn take(&self) -> Vec<Event> {
            self.events.take()
        }
    }

    impl PipelineCalls for Recorder {
        fn create_shader_module(&self, _words: &[u32]) -> Result<vk::ShaderModule, vk::Result> {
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
            self.passed.borrow_mut().push(stage.as_raw());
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
            self.passed
                .borrow_mut()
                .extend([range.stage_flags.as_raw(), range.offset, range.size]);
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
            self.create(Kind::Pipeline)
        }
        fn destroy_pipeline(&self, pipeline: vk::Pipeline) {
            self.destroy(Kind::Pipeline, pipeline);
        }
        fn create_descriptor_pool(
            &self,
            _size: vk::DescriptorPoolSize,
            max_sets: u32,
        ) -> Result<vk::DescriptorPool, vk::Result> {
            self.passed.borrow_mut().push(max_sets);
            self.create(Kind::Pool)
        }
        fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool) {
            self.destroy(Kind::Pool, pool);
        }
    }

    pub(in super::super) fn register(
        calls: &Recorder,
        table: &mut PipelineTable,
        generation: u64,
    ) -> Result<u64, ContractError> {
        let layout = BindingLayout::new(vec![0, 1]);
        let input = spirv("main");
        let plan = match plan_pipeline(&input, &layout, count_limit(8), true) {
            Ok(plan) => plan,
            Err(error) => panic!("{error}"),
        };
        create_and_register(
            calls,
            table,
            &plan,
            &ADMITTED_KERNELS[0].facts,
            PipelineOrigin::Caller,
            generation,
        )
    }

    /// 成功の呼び出しの列。作った値は module、set layout、pipeline layout、pipeline、pool の順に 1〜5。
    const SUCCESS_EVENTS: [Event; 6] = [
        Event::Create(Kind::ShaderModule),
        Event::Create(Kind::SetLayout),
        Event::Create(Kind::PipelineLayout),
        Event::Create(Kind::Pipeline),
        Event::Destroy(Kind::ShaderModule, 1),
        Event::Create(Kind::Pool),
    ];

    #[test]
    fn creation_runs_in_order_and_ids_start_at_one() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        assert_eq!(calls.take(), SUCCESS_EVENTS);
        assert_eq!(register(&calls, &mut table, 1), Ok(2));
        assert_eq!((table.len(), table.last_id), (2, 2));
    }

    #[test]
    fn creation_passes_the_compute_stage_range_and_set_count() {
        let calls = Recorder::default();
        assert_eq!(register(&calls, &mut PipelineTable::default(), 1), Ok(1));
        let compute = vk::ShaderStageFlags::COMPUTE.as_raw();
        assert_eq!(calls.passed.take(), [compute, compute, 0, 128, 4]);
    }

    #[test]
    fn each_failed_creation_destroys_what_was_made() {
        use Event::{Create, Destroy};
        let cases = [
            (
                Kind::ShaderModule,
                PipelineCall::ShaderModule,
                vec![Create(Kind::ShaderModule)],
            ),
            (
                Kind::SetLayout,
                PipelineCall::DescriptorSetLayout,
                vec![
                    Create(Kind::ShaderModule),
                    Create(Kind::SetLayout),
                    Destroy(Kind::ShaderModule, 1),
                ],
            ),
            (
                Kind::PipelineLayout,
                PipelineCall::PipelineLayout,
                vec![
                    Create(Kind::ShaderModule),
                    Create(Kind::SetLayout),
                    Create(Kind::PipelineLayout),
                    Destroy(Kind::SetLayout, 2),
                    Destroy(Kind::ShaderModule, 1),
                ],
            ),
            (
                Kind::Pipeline,
                PipelineCall::ComputePipelines,
                vec![
                    Create(Kind::ShaderModule),
                    Create(Kind::SetLayout),
                    Create(Kind::PipelineLayout),
                    Create(Kind::Pipeline),
                    Destroy(Kind::PipelineLayout, 3),
                    Destroy(Kind::SetLayout, 2),
                    Destroy(Kind::ShaderModule, 1),
                ],
            ),
            (
                Kind::Pool,
                PipelineCall::DescriptorPool,
                [
                    &SUCCESS_EVENTS[..],
                    &[
                        Destroy(Kind::Pipeline, 4),
                        Destroy(Kind::PipelineLayout, 3),
                        Destroy(Kind::SetLayout, 2),
                    ],
                ]
                .concat(),
            ),
        ];
        for (kind, call, events) in cases {
            for result in [vk::Result::ERROR_UNKNOWN, vk::Result::ERROR_DEVICE_LOST] {
                let calls = Recorder::default();
                calls.fail.set(Some((kind, result)));
                let mut table = PipelineTable::default();
                assert_eq!(
                    register(&calls, &mut table, 7),
                    Err(pipeline_failure(call, result, 7)),
                    "{kind:?}"
                );
                assert_eq!(calls.take(), events, "{kind:?}");
                assert_eq!((table.len(), table.last_id), (0, 0));
                calls.fail.set(None);
                assert_eq!(register(&calls, &mut table, 7), Ok(1), "{kind:?}");
            }
        }
    }

    #[test]
    fn exhausted_ids_call_nothing() {
        let calls = Recorder::default();
        let mut table = PipelineTable {
            last_id: u64::MAX,
            ..PipelineTable::default()
        };
        assert_eq!(
            register(&calls, &mut table, 1),
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                backend: BackendKind::Vulkan,
                detail: "pipeline id space is exhausted".to_string(),
            })
        );
        assert_eq!(calls.take(), []);
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn release_destroys_each_object_once_unless_leaking() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        calls.take();
        release_all(&calls, &mut table, false);
        assert_eq!(
            calls.take(),
            [
                Event::Destroy(Kind::Pool, 5),
                Event::Destroy(Kind::Pipeline, 4),
                Event::Destroy(Kind::PipelineLayout, 3),
                Event::Destroy(Kind::SetLayout, 2),
            ]
        );
        release_all(&calls, &mut table, false);
        assert_eq!(calls.take(), []);

        assert_eq!(register(&calls, &mut table, 1), Ok(2));
        calls.take();
        release_all(&calls, &mut table, true);
        assert_eq!(calls.take(), []);
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn set_layout_bindings_keep_the_given_order() {
        let bindings = set_layout_bindings(&[4, 0, 1], vk::ShaderStageFlags::COMPUTE);
        let numbers: Vec<u32> = bindings.iter().map(|b| b.binding).collect();
        assert_eq!(numbers, [4, 0, 1]);
        for binding in &bindings {
            assert!(binding.descriptor_type == vk::DescriptorType::STORAGE_BUFFER);
            assert_eq!(binding.descriptor_count, 1);
            assert!(binding.stage_flags == vk::ShaderStageFlags::COMPUTE);
        }
        assert!(set_layout_bindings(&[], vk::ShaderStageFlags::COMPUTE).is_empty());
    }

    #[test]
    fn admitted_kernel_table_holds_the_fixed_facts() {
        assert_eq!(ADMITTED_KERNELS.len(), 3);
        let kernel = admitted_kernel(&ADMITTED_WORDS, c"k").expect("the fixed kernel");
        assert!(kernel.facts.storage_slots.is_empty());
        assert_eq!(kernel.facts.constant_bytes, 0);
        assert_eq!(kernel.facts.local_size, [1, 1, 1]);
        assert_eq!(kernel.facts.threadgroup_memory_bytes, 0);
        assert_eq!(kernel.facts.write_axes, WriteAxes::Unchecked);
        assert!(admitted_kernel(&ADMITTED_WORDS, c"main").is_none());
        assert!(admitted_kernel(&ADMITTED_WORDS[..33], c"k").is_none());
        let scale_add = admitted_kernel(&SCALE_ADD_WORDS, c"main").expect("the fixed kernel");
        assert_eq!(scale_add.facts.storage_slots, [0, 1]);
        assert_eq!(scale_add.facts.constant_bytes, 8);
        assert_eq!(scale_add.facts.local_size, [4, 1, 1]);
        assert_eq!(scale_add.facts.threadgroup_memory_bytes, 0);
        assert_eq!(scale_add.facts.write_axes, WriteAxes::X);
        let increment = admitted_kernel(&INCREMENT_WORDS, c"main").expect("the fixed kernel");
        assert_eq!(increment.facts.storage_slots, [0, 1]);
        assert_eq!(increment.facts.constant_bytes, 0);
        assert_eq!(increment.facts.local_size, [1, 1, 1]);
        assert_eq!(increment.facts.threadgroup_memory_bytes, 0);
        assert_eq!(increment.facts.write_axes, WriteAxes::X);
    }

    #[test]
    fn a_registered_pipeline_keeps_its_slots_and_facts() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        let (key, slots, facts) = table.dispatch_info(1).expect("the registered pipeline");
        assert_eq!(slots, [0, 1]);
        assert!(std::ptr::eq(facts, &ADMITTED_KERNELS[0].facts));
        assert!(table.dispatch_info(2).is_none());
        assert_eq!(table.unfinished_sets(key, |_| true), 0);
        let [_, other] = run_keys();
        assert_eq!(table.unfinished_sets(other, |_| true), 0);
    }

    #[test]
    fn a_registered_pipeline_keeps_its_origin() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        let [_, other] = run_keys();
        assert_eq!(
            table.origin_of(key_of(&table, 1)),
            Some(PipelineOrigin::Caller)
        );
        assert_eq!(table.origin_of(other), None);
    }

    /// 製品のビルドの一覧は空で、表にあるものも無いものも断る。パイプラインの無い投入は通す。
    #[test]
    fn the_product_origin_list_is_empty_and_refuses_every_pipeline() {
        let origin_of = |id| (id == 1).then_some(PipelineOrigin::Caller);
        assert!(PRODUCT_RUNNABLE_ORIGINS.is_empty());
        for id in [1, 2] {
            assert_eq!(
                check_pipeline_origins([id], origin_of, PRODUCT_RUNNABLE_ORIGINS),
                Err(ContractError::Unsupported {
                    op: "submit",
                    backend: BackendKind::Vulkan,
                }),
                "pipeline {id}"
            );
        }
        assert_eq!(
            check_pipeline_origins([], origin_of, PRODUCT_RUNNABLE_ORIGINS),
            Ok(())
        );
    }

    /// 一覧にある出どころだけを通し、1 件でも外れれば位置によらず全体を断る。
    #[test]
    fn one_pipeline_without_a_listed_origin_refuses_all() {
        let origin_of = |id| (id == 1).then_some(PipelineOrigin::Caller);
        for (ids, passes) in [
            (&[1, 1][..], true),
            (&[2][..], false),
            (&[1, 2][..], false),
            (&[2, 1][..], false),
        ] {
            assert_eq!(
                check_pipeline_origins(ids.iter().copied(), origin_of, &[PipelineOrigin::Caller])
                    .is_ok(),
                passes,
                "{ids:?}"
            );
        }
    }

    /// 確保と書き込みを記録する。確保した値は 1 からの連番。
    #[derive(Default)]
    struct SetRecorder {
        made: Cell<u64>,
        /// 確保に渡された pool。
        pools: RefCell<Vec<u64>>,
        writes: RefCell<Vec<(u64, usize)>>,
        fail: Cell<Option<vk::Result>>,
    }

    impl DescriptorSetCalls for SetRecorder {
        fn allocate_set(
            &self,
            pool: vk::DescriptorPool,
            _set_layout: vk::DescriptorSetLayout,
        ) -> Result<vk::DescriptorSet, vk::Result> {
            self.pools.borrow_mut().push(pool.as_raw());
            if let Some(result) = self.fail.get() {
                return Err(result);
            }
            self.made.set(self.made.get() + 1);
            Ok(vk::DescriptorSet::from_raw(self.made.get()))
        }

        fn write_set(&self, set: vk::DescriptorSet, writes: &[BindingWrite<vk::Buffer>]) {
            self.writes.borrow_mut().push((set.as_raw(), writes.len()));
        }
    }

    /// セットを 1 つ取り、値を素の数で返す。
    fn take(
        sets: &mut DescriptorSets,
        calls: &SetRecorder,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &[u64],
        unfinished: &[u64],
    ) -> Result<Option<u64>, vk::Result> {
        let taken: Vec<_> = taken
            .iter()
            .map(|&raw| vk::DescriptorSet::from_raw(raw))
            .collect();
        sets.take(
            calls,
            vk::DescriptorPool::null(),
            vk::DescriptorSetLayout::null(),
            writes,
            &taken,
            |sequence| unfinished.contains(&sequence),
        )
        .map(|set| set.map(Handle::as_raw))
    }

    fn one_write() -> [BindingWrite<vk::Buffer>; 1] {
        [BindingWrite {
            slot: 0,
            buffer: vk::Buffer::null(),
            offset: 0,
            range: 4,
        }]
    }

    #[test]
    fn descriptor_sets_are_allocated_up_to_four_and_reused_after_completion() {
        let calls = SetRecorder::default();
        let mut sets = DescriptorSets::default();
        let writes = one_write();
        let mut taken = Vec::new();
        for expected in 1..=4 {
            assert_eq!(
                take(&mut sets, &calls, &writes, &taken, &[]),
                Ok(Some(expected))
            );
            taken.push(expected);
        }
        // 同じ投入の中では 2 回渡さない。
        assert_eq!(take(&mut sets, &calls, &writes, &taken, &[]), Ok(None));
        assert_eq!(calls.writes.take(), [(1, 1), (2, 1), (3, 1), (4, 1)]);

        for (index, sequence) in [(0, 10), (1, 11), (2, 12), (3, 13)] {
            sets.mark_submitted(&[vk::DescriptorSet::from_raw(taken[index])], sequence);
        }
        assert_eq!(sets.unfinished_count(|s| s > 11), 2);
        // 終わっていない投入のセットは渡さない。
        let all = [10, 11, 12, 13];
        assert_eq!(take(&mut sets, &calls, &writes, &[], &all), Ok(None));
        assert_eq!(calls.writes.take(), []);
        assert_eq!(
            take(&mut sets, &calls, &writes, &[], &[10, 12, 13]),
            Ok(Some(2))
        );
        assert_eq!(take(&mut sets, &calls, &writes, &[], &[]), Ok(Some(1)));
        assert_eq!(calls.made.get(), 4);
    }

    /// 識別子のパイプラインのいまの中身の鍵。
    pub(in super::super) fn key_of(table: &PipelineTable, id: u64) -> RunKey {
        table.dispatch_info(id).expect("the registered pipeline").0
    }

    /// 表の口で投入先を 1 つ取る。
    fn target(
        table: &mut PipelineTable,
        calls: &SetRecorder,
        key: RunKey,
        taken: &mut TakenSets,
        unfinished: &[u64],
    ) -> Result<DispatchTarget, TakeTargetError> {
        table.take_target_with(calls, key, &one_write(), taken, |sequence| {
            unfinished.contains(&sequence)
        })
    }

    #[test]
    fn a_dispatch_target_pairs_the_pipeline_with_the_taken_set() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut taken = TakenSets::new();
        let key = key_of(&table, 1);
        let found = target(&mut table, &calls, key, &mut taken, &[]).expect("a free set");
        assert_eq!(found.layout, vk::PipelineLayout::from_raw(3));
        assert_eq!(found.pipeline, vk::Pipeline::from_raw(4));
        assert_eq!(found.set, vk::DescriptorSet::from_raw(1));
        assert_eq!(
            taken,
            TakenSets::from([(key, vec![vk::DescriptorSet::from_raw(1)])])
        );
    }

    #[test]
    fn equal_set_values_of_two_pipelines_do_not_hide_each_other() {
        let mut table = PipelineTable::default();
        let calls = Recorder::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        assert_eq!(register(&calls, &mut table, 1), Ok(2));
        // 確保する値がどちらも 1 になるように、記録の値を分ける。
        let (first, second) = (SetRecorder::default(), SetRecorder::default());
        let (one, two) = (key_of(&table, 1), key_of(&table, 2));
        let mut taken = TakenSets::new();
        assert!(target(&mut table, &first, one, &mut taken, &[]).is_ok());
        assert!(target(&mut table, &second, two, &mut taken, &[]).is_ok());
        table.mark_submitted(&TakenSets::from([(one, taken[&one].clone())]), 10);
        assert_eq!(table.unfinished_sets(one, |_| true), 1);
        assert_eq!(table.unfinished_sets(two, |_| true), 0);
        // 次の投入では、2 つ目のパイプラインは確保してある同じ値のセットを使い回す。
        let mut next = TakenSets::new();
        let reused = target(&mut table, &second, two, &mut next, &[10]).expect("a free set");
        assert_eq!(reused.set, vk::DescriptorSet::from_raw(1));
        assert_eq!(second.made.get(), 1);
    }

    #[test]
    fn a_dispatch_target_needs_a_known_pipeline_and_a_free_set() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut taken = TakenSets::new();
        let (key, [_, other]) = (key_of(&table, 1), run_keys());
        assert_eq!(
            target(&mut table, &calls, other, &mut taken, &[]),
            Err(TakeTargetError::UnknownPipeline)
        );
        for _ in 0..4 {
            assert!(target(&mut table, &calls, key, &mut taken, &[]).is_ok());
        }
        assert_eq!(
            target(&mut table, &calls, key, &mut taken, &[]),
            Err(TakeTargetError::NoFreeSet)
        );
    }

    #[test]
    fn a_failed_allocation_for_a_target_marks_nothing() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut taken = TakenSets::new();
        calls.fail.set(Some(vk::Result::ERROR_DEVICE_LOST));
        let key = key_of(&table, 1);
        assert_eq!(
            target(&mut table, &calls, key, &mut taken, &[]),
            Err(TakeTargetError::Allocation(vk::Result::ERROR_DEVICE_LOST))
        );
        table.mark_submitted(&taken, 10);
        assert_eq!(table.unfinished_sets(key, |_| true), 0);
        calls.fail.set(None);
        assert!(target(&mut table, &calls, key, &mut taken, &[]).is_ok());
    }

    #[test]
    fn a_submitted_set_is_not_taken_until_its_submission_finishes() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut first = TakenSets::new();
        let key = key_of(&table, 1);
        let used = target(&mut table, &calls, key, &mut first, &[]).expect("a free set");
        table.mark_submitted(&first, 10);
        let while_running =
            target(&mut table, &calls, key, &mut TakenSets::new(), &[10]).expect("a new set");
        assert_ne!(while_running.set, used.set);
        let after =
            target(&mut table, &calls, key, &mut TakenSets::new(), &[]).expect("a free set");
        assert_eq!(after.set, used.set);
        assert_eq!(calls.made.get(), 2);
        // 使い回すセットにも、取るたびに書く。
        assert_eq!(calls.writes.take(), [(1, 1), (2, 1), (1, 1)]);
    }

    #[test]
    fn a_failed_allocation_leaves_the_sets_unchanged() {
        let calls = SetRecorder::default();
        let mut sets = DescriptorSets::default();
        let writes = one_write();
        calls.fail.set(Some(vk::Result::ERROR_OUT_OF_POOL_MEMORY));
        assert_eq!(
            take(&mut sets, &calls, &writes, &[], &[]),
            Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY)
        );
        assert!(sets.slots.is_empty());
        assert_eq!(calls.writes.take(), []);
        calls.fail.set(None);
        assert_eq!(take(&mut sets, &calls, &writes, &[], &[]), Ok(Some(1)));
        assert_eq!(sets.slots.len(), 1);
    }

    #[test]
    fn an_empty_binding_list_is_not_written() {
        let calls = SetRecorder::default();
        let mut sets = DescriptorSets::default();
        assert_eq!(take(&mut sets, &calls, &[], &[], &[]), Ok(Some(1)));
        assert_eq!(calls.writes.take(), []);
    }

    /// 差し替えた中身の、セット・付け替え・破棄を、偽の資源で見る試験（TASK-1773 のポインタ）。
    #[cfg(feature = "hot-reload")]
    pub(in super::super) mod replacement {
        use CompletionStateEx::{Complete, Lost, Pending, RuntimeError, Unknown};

        use super::super::super::pipeline_replace::Unplaced;
        use super::*;

        /// `INCREMENT_WORDS` の id の上限を、使っている id より小さくした語の列。SPIR-V の決まりに外れる。
        const SMALL_BOUND_WORDS: [u32; INCREMENT_WORDS.len()] = {
            let mut words = INCREMENT_WORDS;
            assert!(words[3] > 1, "the id bound");
            words[3] = 1;
            words
        };

        /// `ADMITTED_WORDS` の `OpReturn` を `OpNop` にした語の列。終わりの命令の無いブロックが残り、SPIR-V の決まりに外れる。
        const UNTERMINATED_WORDS: [u32; ADMITTED_WORDS.len()] = {
            let mut words = ADMITTED_WORDS;
            assert!(words[32] == 0x0001_00FD, "OpReturn");
            words[32] = 0x0001_0000;
            words
        };

        /// 正しくない SPIR-V の入力。どれも生成の門が止めると確かめてから返すので、下位の API へ届かない。
        pub(in super::super::super) fn refused_inputs() -> [PipelineInput<'static>; 3] {
            [
                (&SMALL_BOUND_WORDS[..], "main"),
                (&UNTERMINATED_WORDS, "k"),
                (&[0; 4], "main"),
            ]
            .map(|(words, entry_point)| {
                let name = CString::new(entry_point).expect("no NUL");
                for slots in [&[][..], &[0, 1], &[0, 1, 2, 3]] {
                    assert!(
                        gate_admits(true, words, &name, slots, &roomy()).is_none(),
                        "{entry_point}"
                    );
                }
                PipelineInput::SpirV { words, entry_point }
            })
        }

        /// 差し替えの本体と同じ順（計画、門、作成、表への受け渡し）を、偽の資源で通す。
        fn replace_through_the_gate(
            calls: &Recorder,
            table: &mut PipelineTable,
            input: &PipelineInput<'_>,
        ) -> Result<(), ContractError> {
            let (_, slots, _) = table.dispatch_info(1).expect("registered");
            let objects = create_through_the_gate(calls, input, slots, &roomy())?;
            Unplaced::new(calls, objects).place(table, OP, 1)
        }

        /// 正しくない SPIR-V は門が断り、下位を 1 回も呼ばず、表も、記録先が使う中身も変えない。
        #[test]
        fn an_invalid_spirv_is_refused_before_any_call_and_changes_nothing() {
            let (calls, mut table) = bench();
            let key = key_of(&table, 1);
            assert!(table.record(5, 1, key));
            for input in refused_inputs() {
                assert_eq!(
                    replace_through_the_gate(&calls, &mut table, &input),
                    Err(super::super::super::unsupported("create_pipeline"))
                );
                assert_eq!(calls.take(), []);
                assert_eq!((table.len(), table.last_id, table.pending()), (1, 1, 0));
                assert_eq!(key_of(&table, 1), key);
            }
            // 同じ道で、門の表にある語の列は替わる。
            let admitted = PipelineInput::SpirV {
                words: &INCREMENT_WORDS,
                entry_point: "main",
            };
            assert_eq!(
                replace_through_the_gate(&calls, &mut table, &admitted),
                Ok(())
            );
            assert_eq!(
                calls.take(),
                SUCCESS_EVENTS.map(|event| match event {
                    Event::Destroy(kind, _) => Event::Destroy(kind, 6),
                    create => create,
                })
            );
            assert_ne!(key_of(&table, 1), key);
            assert_eq!((table.len(), table.pending()), (2, 1));
        }

        /// `register` が入れた中身と同じ形の、別の中身。
        fn made(calls: &Recorder) -> PipelineObjects {
            let input = spirv("main");
            let layout = BindingLayout::new(vec![0, 1]);
            let Ok(plan) = plan_pipeline(&input, &layout, count_limit(8), true) else {
                panic!("the plan is refused");
            };
            let facts = &ADMITTED_KERNELS[1].facts;
            match create_objects(calls, &plan, facts, PipelineOrigin::Caller) {
                Ok(objects) => objects,
                Err((call, result)) => panic!("{call:?}: {result:?}"),
            }
        }

        /// パイプライン 1 を持つ表。中身のハンドルは 2〜5、差し替えるたびに 5 つずつ進む。
        fn bench() -> (Recorder, PipelineTable) {
            let (calls, mut table) = (Recorder::default(), PipelineTable::default());
            assert_eq!(register(&calls, &mut table, 1), Ok(1));
            calls.take();
            (calls, table)
        }

        fn replace(calls: &Recorder, table: &mut PipelineTable) -> RunKey {
            assert!(table.replace(1, made(calls)).is_ok());
            calls.take();
            key_of(table, 1)
        }

        /// `first` から始まる 5 つのハンドルの中身を、作った順と逆に 1 回ずつ破棄する列。
        fn destroyed(first: u64) -> [Event; 4] {
            [
                Event::Destroy(Kind::Pool, first + 4),
                Event::Destroy(Kind::Pipeline, first + 3),
                Event::Destroy(Kind::PipelineLayout, first + 2),
                Event::Destroy(Kind::SetLayout, first + 1),
            ]
        }

        /// 1 つの投入に差し替えの前後の中身が混ざっても、それぞれの pool から取り、両方のセットに番号を付ける。
        #[test]
        fn a_submission_with_both_contents_takes_and_marks_the_sets_of_each() {
            let (calls, mut table) = bench();
            let old = key_of(&table, 1);
            assert!(table.record(5, 1, old));
            let new = replace(&calls, &mut table);
            assert_ne!(old, new);
            assert!(table.record(5, 1, new));
            let sets = SetRecorder::default();
            let mut taken = TakenSets::new();
            let [first, second] =
                [old, new].map(|key| target(&mut table, &sets, key, &mut taken, &[]).unwrap());
            assert_eq!(*sets.pools.borrow(), [5, 10]);
            assert_eq!(
                [first.pipeline.as_raw(), second.pipeline.as_raw()],
                [4, 9],
                "each dispatch must run its own contents"
            );
            table.mark_submitted(&taken, 10);
            for (key, used) in [(old, first.set), (new, second.set)] {
                assert_eq!(table.unfinished_sets(key, |_| true), 1);
                // 走っている間は、どちらのセットも書き換えに回さない。
                let next = target(&mut table, &sets, key, &mut TakenSets::new(), &[10]).unwrap();
                assert_ne!(next.set, used);
            }
            assert_eq!(table.origin_of(old), Some(PipelineOrigin::Caller));
        }

        /// セットの上限は中身ごとに数える。古い中身が 4 つ使っていても、新しい中身から 4 つ取れる。
        #[test]
        fn the_set_limit_is_counted_for_each_contents() {
            let (calls, mut table) = bench();
            let old = key_of(&table, 1);
            assert!(table.record(5, 1, old));
            let sets = SetRecorder::default();
            let mut taken = TakenSets::new();
            for _ in 0..4 {
                assert!(target(&mut table, &sets, old, &mut taken, &[]).is_ok());
            }
            table.mark_submitted(&taken, 10);
            let new = replace(&calls, &mut table);
            let in_flight = |key| table.unfinished_sets(key, |_| true);
            assert_eq!((in_flight(old), in_flight(new)), (4, 0));
            for _ in 0..4 {
                assert!(target(&mut table, &sets, new, &mut taken, &[10]).is_ok());
            }
            for key in [old, new] {
                assert_eq!(
                    target(&mut table, &sets, key, &mut taken, &[10]),
                    Err(TakeTargetError::NoFreeSet)
                );
            }
        }

        /// 照らした後に中身が替わっていれば、記録を断る。表に無い識別子も断る。
        #[test]
        fn a_record_is_refused_unless_the_checked_contents_are_current() {
            let (calls, mut table) = bench();
            let old = key_of(&table, 1);
            let new = replace(&calls, &mut table);
            assert!(!table.record(5, 1, old));
            assert!(!table.record(5, 2, new));
            // 断った記録先は、古い中身も、いまの中身も使う側に数えない。
            let last = replace(&calls, &mut table);
            table.release_finished(&calls, Vec::new(), |_| panic!("no submission"));
            assert_eq!(calls.take(), [destroyed(1), destroyed(6)].concat());
            assert_eq!((table.pending(), table.len()), (0, 1));
            assert!(table.record(5, 1, last));
        }

        /// 使う側の無い中身は次の回収で、決まった順に 1 回だけ破棄する。いまの中身は破棄しない。
        #[test]
        fn an_unused_contents_is_destroyed_once_in_order() {
            let (calls, mut table) = bench();
            replace(&calls, &mut table);
            assert_eq!(table.pending(), 1);
            table.release_finished(&calls, Vec::new(), |_| panic!("no submission"));
            assert_eq!(calls.take(), destroyed(1));
            assert_eq!(table.pending(), 0);
            table.release_finished(&calls, Vec::new(), |_| panic!("no submission"));
            assert_eq!(calls.take(), []);
            release_all(&calls, &mut table, false);
            assert_eq!(calls.take(), destroyed(6));
        }

        /// 付け替えた投入は、`Complete` の答えの後にだけ中身を手放す。記録先を閉じても手放さない。
        #[test]
        fn a_contents_in_use_is_destroyed_only_after_its_submission_completes() {
            for last in [Pending, Lost, Unknown, RuntimeError, Complete] {
                let (calls, mut table) = bench();
                let old = key_of(&table, 1);
                assert!(table.record(5, 1, old));
                replace(&calls, &mut table);
                table.release_finished(&calls, Vec::new(), |_| Complete);
                assert_eq!(calls.take(), [], "recorded");
                let handed = table.hand_over(&[5]).expect("a number");
                table.issued(handed, 3);
                for state in [Pending, last] {
                    table.release_finished(&calls, vec![5], |sequence| {
                        assert_eq!(sequence, 3);
                        state
                    });
                    let expected = (state == Complete).then(|| destroyed(1));
                    let expected = expected.iter().flatten().copied().collect::<Vec<_>>();
                    assert_eq!(calls.take(), expected, "{state:?}");
                }
                assert_eq!(table.has_unconfirmed(), last != Complete);
                // 完了を確かめていない分は、待った後の破棄で全部返る。
                release_all(&calls, &mut table, false);
                let rest = calls.take();
                assert_eq!(rest.len(), if last == Complete { 4 } else { 8 }, "{last:?}");
            }
        }

        /// 結ばなかった投入の中身は、後の投入が完了しても残り、`leak` の破棄では 1 つも破棄しない。
        #[test]
        fn a_failed_submission_keeps_its_contents_until_the_device_is_dropped() {
            for leak in [false, true] {
                let (calls, mut table) = bench();
                let old = key_of(&table, 1);
                assert!(table.record(5, 1, old));
                drop(table.hand_over(&[5]).expect("a number"));
                let new = replace(&calls, &mut table);
                assert!(table.record(6, 1, new));
                let handed = table.hand_over(&[6]).expect("a number");
                table.issued(handed, 1);
                table.release_finished(&calls, vec![5, 6], |_| Complete);
                assert_eq!(calls.take(), []);
                assert_eq!((table.pending(), table.has_unconfirmed()), (1, true));
                release_all(&calls, &mut table, leak);
                assert_eq!(calls.take().len(), if leak { 0 } else { 8 });
                assert!(!table.has_unconfirmed());
            }
        }

        /// 表へ渡さなかった物は、どの道でも 1 回だけ破棄する。渡した物は破棄しない。
        #[test]
        fn what_is_not_placed_is_destroyed_once() {
            let (calls, mut table) = bench();
            let unplaced = |calls| Unplaced::new(calls, made(calls));
            let first = unplaced(&calls);
            calls.take();
            drop(first);
            assert_eq!(calls.take(), destroyed(6));

            // 表に無い識別子では、表は受け取らない。
            let mut second = unplaced(&calls);
            calls.take();
            assert_eq!(second.place(&mut table, "op", 2), Err(not_stored("op")));
            assert_eq!(calls.take(), []);
            drop(second);
            assert_eq!(calls.take(), destroyed(11));
            assert_eq!(table.pending(), 0);

            let mut third = unplaced(&calls);
            calls.take();
            assert_eq!(third.place(&mut table, "op", 1), Ok(()));
            assert_eq!(third.place(&mut table, "op", 1), Err(not_stored("op")));
            drop(third);
            assert_eq!(calls.take(), []);
            assert_eq!(table.pending(), 1);
        }

        /// 表が最初の中身を受け取らなければ、作った物を破棄し、識別子を進めない。
        #[test]
        fn a_contents_that_cannot_be_registered_is_destroyed() {
            let (calls, mut table) = bench();
            table.last_id = 0;
            assert_eq!(
                register(&calls, &mut table, 1),
                Err(not_stored("create_pipeline"))
            );
            assert_eq!(table.last_id, 0);
            assert_eq!(calls.take()[SUCCESS_EVENTS.len()..], destroyed(6));
        }
    }

    #[test]
    fn gate_is_open_in_the_unit_test_build() {
        assert_eq!(
            accepted_inputs(PIPELINE_CREATION_ENABLED),
            PipelineInputKinds::new().with(PipelineInputKind::SpirV)
        );
    }
}

/// 本物の device でパイプラインの生成を通す試験（TASK-790 のポインタ）。`--ignored` を付けたときだけ走る。
///
/// 下位の作成へ進める入力は、門が通す固定の語の列と入口名だけにする。
#[cfg(test)]
pub(super) mod pipeline_device_tests {
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::CompletionState;
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::execution::{
        CommandQueue, FunctionConstant, FunctionConstantValue, SubmitToken,
    };
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::memory::{BufferUsage, MemoryOps};

    use super::super::open_device;
    use super::tests::non_spirv_inputs;
    use super::*;

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 門が通す固定の入力。
    fn admitted() -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words: &ADMITTED_WORDS,
            entry_point: ADMITTED_ENTRY_POINT
                .to_str()
                .expect("the entry point is UTF-8"),
        }
    }

    pub(in super::super) fn create(
        d: &VulkanDevice,
        slots: &[u32],
    ) -> Result<PipelineHandle, ContractError> {
        d.create_pipeline(admitted(), &BindingLayout::new(slots.to_vec()))
    }

    /// パイプラインの表の件数と、最後に払い出した識別子。
    pub(in super::super) fn table_state(d: &VulkanDevice) -> (usize, u64) {
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        (table.len(), table.last_id)
    }

    /// `poll` を 1 ms 間隔で繰り返し、`Complete` になるまで待つ。10 秒で失敗とする。
    fn poll_until_complete(d: &VulkanDevice, t: &SubmitToken) {
        let start = Instant::now();
        loop {
            let copy =
                SubmitToken::__backend_new(t.generation, t.sequence, t.__backend_device_id());
            match d.poll(copy) {
                CompletionState::Complete => return,
                CompletionState::Pending => {}
                other => panic!("unexpected state: {other:?}"),
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the token did not complete in time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // COMP-21
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn create_pipeline_returns_a_handle() {
        let d = open();
        let mut ids = BTreeSet::new();
        for slots in [&[][..], &[0], &[0, 1, 4]] {
            let handle = match create(&d, slots) {
                Ok(handle) => handle,
                Err(error) => panic!("{slots:?}: {error}"),
            };
            assert!(ids.insert(handle.__backend_id()), "{slots:?}");
            assert_eq!(handle.__backend_device_id(), d.id, "{slots:?}");
        }
        assert_eq!(table_state(&d).0, 3);
    }

    /// 公開の作る口のパイプラインは `Caller` で表に入る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn pipelines_record_where_they_came_from() {
        let d = open();
        for slots in [&[][..], &[0]] {
            let handle = match create(&d, slots) {
                Ok(handle) => handle,
                Err(error) => panic!("{slots:?}: {error}"),
            };
            let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(
                table.origin_of(super::tests::key_of(&table, handle.__backend_id())),
                Some(PipelineOrigin::Caller),
                "{slots:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn accepted_inputs_match_the_kind_check() {
        let d = open();
        let accepted = d.accepted_pipeline_inputs();
        assert_eq!(
            accepted,
            PipelineInputKinds::new().with(PipelineInputKind::SpirV)
        );
        let constants = [FunctionConstant {
            index: 0,
            value: FunctionConstantValue::U32(4),
        }];
        let bytes = [0x44_u8];
        let others = non_spirv_inputs(&constants, &bytes).map(|(input, _)| input);
        for input in others.into_iter().chain([admitted()]) {
            let kind = input.kind();
            let created = d.create_pipeline(input, &BindingLayout::new(vec![0]));
            assert_eq!(accepted.contains(kind), created.is_ok(), "{kind:?}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn pipelines_are_released_with_the_device() {
        const LEN: u64 = 16;
        let d = open();
        for index in 0..64 {
            assert!(create(&d, &[0]).is_ok(), "{index}");
        }
        assert_eq!(table_state(&d).0, 64);
        let usage = BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let src = d.allocate(LEN, usage).expect("allocate");
        let dst = d.allocate(LEN, usage).expect("allocate");
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, LEN),
            Ok(())
        );
        let token = d.submit(encoder, &[]).expect("submit");
        poll_until_complete(&d, &token);
        d.free(src);
        d.free(dst);
        drop(d);

        let d = open();
        assert!(create(&d, &[0]).is_ok());
    }

    // TASK-519 のポインタ。
    /// キーの版の欄は、診断の名前に載る driver の版と同じ値で、キーを読んでも表は変わらない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn pipeline_cache_key_uses_the_held_driver_version() {
        let d = open();
        let name = d.diagnostics().adapter_name;
        let (_, tail) = name
            .split_once("driver_version=")
            .expect("the adapter name carries the driver version");
        let version = tail
            .strip_suffix(')')
            .expect("the adapter name ends with )");
        let expected = sha256_u64(version.as_bytes());

        let key = d.pipeline_cache_key(&admitted(), false).expect("a key");
        assert_eq!(key.compiler_version, expected);
        assert_eq!(key.driver_version, Some(expected));
        assert_eq!(d.pipeline_cache_key(&admitted(), false), Some(key));
        assert_eq!(table_state(&d), (0, 0));
    }

    // TASK-2070 のポインタ。
    /// subgroup の幅の指定は、幅の値にも通らない入力にも依らず、問合せの段階を載せた `CapabilityInsufficient` で、
    /// パイプラインの表も識別子も変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_subgroup_size_leaves_the_table_unchanged() {
        use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel};
        use fandhe_silicon_core::compute_extension::SUBGROUP_SIZE_CONTROL;

        let d = open();
        assert!(create(&d, &[0]).is_ok());
        let before = table_state(&d);
        let bad = || PipelineInput::SpirV {
            words: &[],
            entry_point: "",
        };
        for (input, slots) in [
            (admitted as fn() -> PipelineInput<'static>, vec![0]),
            (bad, vec![0, 0]),
        ] {
            for size in [0, 1, 32, u32::MAX] {
                let layout = BindingLayout::new(slots.clone());
                let made = d.create_pipeline_with_subgroup_size(input(), &layout, &[], size);
                assert_eq!(
                    made.err(),
                    Some(ContractError::CapabilityInsufficient {
                        feature: SUBGROUP_SIZE_CONTROL,
                        required: CapabilityLevel::S1,
                        actual: d.query(SUBGROUP_SIZE_CONTROL),
                    }),
                    "{size}"
                );
                assert_eq!(table_state(&d), before, "{size}");
            }
        }
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn create_pipeline_after_the_loss_leaves_the_table_unchanged() {
        let d = open();
        assert!(create(&d, &[0]).is_ok());
        let before = table_state(&d);
        assert_eq!(
            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        assert_eq!(
            create(&d, &[0]).map(|_| ()),
            Err(ContractError::DeviceLost {
                generation: d.generation()
            })
        );
        assert_eq!(
            d.create_pipeline_with_subgroup_size(admitted(), &BindingLayout::new(vec![0]), &[], 0)
                .map(|_| ()),
            Err(ContractError::DeviceLost {
                generation: d.generation()
            })
        );
        assert_eq!(table_state(&d), before);
        drop(d);
    }
}

/// 本物の device で `create_pipeline_checked` を通す試験（TASK-447 のポインタ）。`--ignored` を付けたときだけ走る。
#[cfg(test)]
mod checked_pipeline_device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::execution::{DType, OperandSpec};

    use super::super::open_device;
    use super::pipeline_device_tests::table_state;
    use super::*;

    const SHAPE: [u64; 1] = [4];
    const STRIDE: [i64; 1] = [1];

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn spec(slot: u32, stride: &[i64]) -> OperandSpec<'_> {
        OperandSpec {
            slot,
            dtype: DType::U32,
            shape: &SHAPE,
            stride,
            alignment: 4,
        }
    }

    /// 門が通す、束縛 0・1 が 32 ビットの符号なし整数のカーネルを、slot 0・1 で作る。
    fn create(
        d: &VulkanDevice,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        let input = PipelineInput::SpirV {
            words: &INCREMENT_WORDS,
            entry_point: MAIN_ENTRY_POINT.to_str().expect("the entry point is UTF-8"),
        };
        d.create_pipeline_checked(input, &BindingLayout::new(vec![0, 1]), declared)
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_matching_declaration_creates_the_pipeline() {
        let d = open();
        let handle = match create(&d, &[spec(0, &STRIDE), spec(1, &STRIDE)]) {
            Ok(handle) => handle,
            Err(error) => panic!("{error}"),
        };
        assert_eq!(handle.__backend_device_id(), d.id);
        assert_eq!(table_state(&d), (1, handle.__backend_id()));
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, slots, _) = table
            .dispatch_info(handle.__backend_id())
            .expect("the pipeline is in the table");
        assert_eq!(slots, [0, 1]);
    }

    /// 門が通す入力でも、宣言の件数か次元数が違えば表に足さず、識別子も払い出さない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_mismatched_declaration_creates_no_pipeline() {
        let d = open();
        let one = [spec(0, &STRIDE)];
        let without_stride = [spec(0, &STRIDE), spec(1, &[])];
        let cases: [(&[OperandSpec<'_>], &str); 3] =
            [(&one, "C1:"), (&[], "C1:"), (&without_stride, "C3:")];
        for (declared, prefix) in cases {
            match create(&d, declared) {
                Err(ContractError::InvalidArgument(message)) => {
                    assert!(message.starts_with(prefix), "{message}");
                }
                other => panic!("expected InvalidArgument, got {other:?}"),
            }
            assert_eq!(table_state(&d), (0, 0));
        }
        assert!(create(&d, &[spec(0, &STRIDE), spec(1, &STRIDE)]).is_ok());
        assert_eq!(table_state(&d), (1, 1));
    }
}

/// `dispatch_ex` から投入と読み戻しまでを device で照らす試験（TASK-791 のポインタ）。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
pub(super) mod dispatch_device_tests {
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::execution::{
        Binding, CommandEncoder, CommandQueue, ConstantBinding, SubmitToken,
    };
    use fandhe_silicon_core::fault::FaultHooks;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MemoryOps};

    use super::super::{GATE_EXPIRY, open_device};
    use super::*;

    pub(in super::super) fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn rw() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn pipeline(d: &VulkanDevice, words: &'static [u32], slots: &[u32]) -> PipelineHandle {
        let input = PipelineInput::SpirV {
            words,
            entry_point: MAIN_ENTRY_POINT.to_str().expect("the entry point is UTF-8"),
        };
        d.create_pipeline(input, &BindingLayout::new(slots.to_vec()))
            .expect("create_pipeline")
    }

    /// slot 0 が元、1 が先、2 が乗数、3 が加数。`LocalSize` は `[4, 1, 1]`。
    fn scale_add(d: &VulkanDevice) -> PipelineHandle {
        pipeline(d, &SCALE_ADD_WORDS, &[0, 1, 2, 3])
    }

    /// slot 0 が元、1 が先。`LocalSize` は `[1, 1, 1]`。
    pub(in super::super) fn increment(d: &VulkanDevice) -> PipelineHandle {
        pipeline(d, &INCREMENT_WORDS, &[0, 1])
    }

    /// `increment` の入力。
    #[cfg(feature = "hot-reload")]
    pub(in super::super) fn increment_input() -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words: &INCREMENT_WORDS,
            entry_point: "main",
        }
    }

    /// `scale_add` の入力。
    #[cfg(feature = "hot-reload")]
    pub(in super::super) fn scale_add_input() -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words: &SCALE_ADD_WORDS,
            entry_point: "main",
        }
    }

    /// 何も書かないカーネルの入力。`LocalSize` は `increment` と同じ。
    #[cfg(feature = "hot-reload")]
    pub(in super::super) fn no_op_input() -> PipelineInput<'static> {
        PipelineInput::SpirV {
            words: &ADMITTED_WORDS,
            entry_point: "k",
        }
    }

    fn bytes_of(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    fn empty(d: &VulkanDevice, elements: usize) -> BufferHandle {
        d.allocate(elements as u64 * 4, rw()).expect("allocate")
    }

    pub(in super::super) fn buffer_of(d: &VulkanDevice, values: &[u32]) -> BufferHandle {
        let buffer = empty(d, values.len());
        assert_eq!(d.upload(&buffer, 0, &bytes_of(values)), Ok(()));
        buffer
    }

    pub(in super::super) fn read(d: &VulkanDevice, buffer: &BufferHandle) -> Vec<u32> {
        d.download_blocking(buffer, 0, buffer.size())
            .expect("download_blocking")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_ne_bytes(*c))
            .collect()
    }

    /// 開いている記録先にある、`p` のいまの中身の dispatch の件数。
    fn dispatches(d: &VulkanDevice, p: &PipelineHandle) -> usize {
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        let key = super::tests::key_of(&table, p.__backend_id());
        d.open.dispatch_count(key)
    }

    /// `first` から 1 ずつ増える `len` 要素。
    pub(in super::super) fn ramp(first: u32, len: usize) -> Vec<u32> {
        (0..len as u32).map(|i| first.wrapping_add(i)).collect()
    }

    pub(in super::super) fn scaled(values: &[u32], mul: u32, add: u32) -> Vec<u32> {
        values
            .iter()
            .map(|v| v.wrapping_mul(mul).wrapping_add(add))
            .collect()
    }

    /// `(slot, バッファ, offset)` を束縛して `dispatch_ex` を呼ぶ。共有メモリは空。
    pub(in super::super) fn record(
        d: &VulkanDevice,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[(u32, &BufferHandle, u64)],
        consts: &[(u32, u32)],
        groups: u32,
        local_size: [u32; 3],
    ) -> Result<(), ContractError> {
        let bindings: Vec<_> = bindings
            .iter()
            .map(|&(slot, buffer, offset)| Binding::new(slot, buffer, offset))
            .collect();
        let bytes: Vec<_> = consts
            .iter()
            .map(|&(slot, value)| (slot, value.to_ne_bytes()))
            .collect();
        let consts: Vec<_> = bytes
            .iter()
            .map(|(slot, bytes)| ConstantBinding::new(*slot, bytes))
            .collect();
        d.dispatch_ex(
            encoder,
            pipeline,
            &bindings,
            &consts,
            [groups, 1, 1],
            local_size,
            &[],
        )
    }

    /// `dst[i] = src[i] * mul + add` を offset 0 で `groups * 4` 要素ぶん積む。
    fn record_scale_add(
        d: &VulkanDevice,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        [src, dst]: [&BufferHandle; 2],
        [mul, add]: [u32; 2],
        groups: u32,
    ) {
        assert_eq!(
            record(
                d,
                encoder,
                pipeline,
                &[(0, src, 0), (1, dst, 0)],
                &[(2, mul), (3, add)],
                groups,
                [4, 1, 1],
            ),
            Ok(())
        );
    }

    pub(in super::super) fn record_increment(
        d: &VulkanDevice,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        [src, dst]: [&BufferHandle; 2],
        groups: u32,
    ) -> Result<(), ContractError> {
        record(
            d,
            encoder,
            pipeline,
            &[(0, src, 0), (1, dst, 0)],
            &[],
            groups,
            [1, 1, 1],
        )
    }

    pub(in super::super) fn wait(d: &VulkanDevice, token: SubmitToken) {
        assert_eq!(
            d.wait_blocking(token, Some(Duration::from_secs(10))),
            Ok(())
        );
    }

    fn submit_and_wait(d: &VulkanDevice, encoder: CommandEncoder) {
        wait(d, d.submit(encoder, &[]).expect("submit"));
    }

    /// 払い出した通し番号の次の値と、投入済みの表の件数。
    fn submission_state(d: &VulkanDevice) -> (u64, usize) {
        let state = d.lock_submit();
        (
            state.submissions.next_sequence,
            state.submissions.pending.len(),
        )
    }

    fn invalid(message: &str) -> Result<(), ContractError> {
        Err(ContractError::InvalidArgument(message.into()))
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dispatch_writes_scaled_values_only_for_the_dispatched_groups() {
        let d = open();
        let p = scale_add(&d);
        for (groups, mul, add) in [(2_u32, 3_u32, 7_u32), (3, 0x1000_0001, 5)] {
            let input = ramp(100, 16);
            let before = ramp(9000, 16);
            let src = buffer_of(&d, &input);
            let dst = buffer_of(&d, &before);
            let mut encoder = d.create_encoder();
            record_scale_add(&d, &mut encoder, &p, [&src, &dst], [mul, add], groups);
            submit_and_wait(&d, encoder);

            let written = groups as usize * 4;
            let mut expected = before.clone();
            expected[..written].copy_from_slice(&scaled(&input[..written], mul, add));
            assert_eq!(read(&d, &dst), expected, "{groups}");
            assert_eq!(read(&d, &src), input, "{groups}");
        }
    }

    // TASK-2061 のポインタ。
    /// 起動の属性を付けた記録の断りは記録先の件数を変えず、共有メモリの上限の宣言の断りはパイプラインの表を変えない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn refused_extension_calls_change_neither_the_record_nor_the_table() {
        use std::sync::mpsc;

        use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel};
        use fandhe_silicon_core::compute_extension::DYNAMIC_SHARED_MEMORY_OPT_IN;
        use fandhe_silicon_core::launch_attributes::LaunchAttributes;

        use super::pipeline_device_tests::table_state;

        let (sender, receiver) = mpsc::channel();
        let body = std::thread::spawn(move || {
            let d = open();
            let p = increment(&d);
            let src = buffer_of(&d, &[1, 2]);
            let dst = buffer_of(&d, &[0, 0]);
            let mut encoder = d.create_encoder();
            assert_eq!(
                record_increment(&d, &mut encoder, &p, [&src, &dst], 2),
                Ok(())
            );
            assert_eq!(dispatches(&d, &p), 1);

            // 属性の無い記録なら通る引数。
            let bindings = [Binding::new(0, &src, 0), Binding::new(1, &dst, 0)];
            let none = LaunchAttributes::new();
            for attributes in [none.with_cluster_size([1, 1, 1]), none.with_cooperative()] {
                assert_eq!(
                    d.dispatch_with_attributes(
                        &mut encoder,
                        &p,
                        &bindings,
                        &[],
                        [2, 1, 1],
                        [1, 1, 1],
                        &[],
                        &attributes,
                    ),
                    Err(ContractError::Unsupported {
                        op: "dispatch_with_attributes",
                        backend: BackendKind::Vulkan,
                    }),
                    "{attributes:?}"
                );
                assert_eq!(dispatches(&d, &p), 1, "{attributes:?}");
            }

            let before = table_state(&d);
            let made = d.create_pipeline_with_group_memory(
                PipelineInput::SpirV {
                    words: &INCREMENT_WORDS,
                    entry_point: "main",
                },
                &BindingLayout::new(vec![0, 1]),
                &[],
                0,
            );
            assert_eq!(
                made.err(),
                Some(ContractError::CapabilityInsufficient {
                    feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
                    required: CapabilityLevel::S1,
                    actual: d.query(DYNAMIC_SHARED_MEMORY_OPT_IN),
                })
            );
            assert_eq!(table_state(&d), before);
            let _ = sender.send(());
        });
        if let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(Duration::from_secs(30))
        {
            panic!("the test body did not end within 30 seconds");
        }
        if let Err(payload) = body.join() {
            std::panic::resume_unwind(payload);
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn bound_offsets_shift_both_buffers_and_keep_the_bytes_before_them() {
        let d = open();
        let p = scale_add(&d);
        // `uint` の境界を保つため、4 バイト以上を単位にする。
        let unit = d.min_storage_buffer_offset_alignment.max(4);
        let unit_elements = usize::try_from(unit / 4).expect("the alignment fits in usize");
        let elements = unit_elements * 4 + 16;
        for (src_units, dst_units, mul, add) in [(1_usize, 2_usize, 3_u32, 1_u32), (2, 1, 5, 9)] {
            let input = ramp(1, elements);
            let before = ramp(700_000, elements);
            let src = buffer_of(&d, &input);
            let dst = buffer_of(&d, &before);
            let mut encoder = d.create_encoder();
            assert_eq!(
                record(
                    &d,
                    &mut encoder,
                    &p,
                    &[
                        (0, &src, unit * src_units as u64),
                        (1, &dst, unit * dst_units as u64),
                    ],
                    &[(2, mul), (3, add)],
                    2,
                    [4, 1, 1],
                ),
                Ok(())
            );
            submit_and_wait(&d, encoder);

            let from = unit_elements * src_units;
            let to = unit_elements * dst_units;
            let mut expected = before.clone();
            expected[to..to + 8].copy_from_slice(&scaled(&input[from..from + 8], mul, add));
            assert_eq!(read(&d, &dst), expected, "{src_units} {dst_units}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn constants_are_joined_by_slot_whatever_the_argument_order() {
        let d = open();
        let p = scale_add(&d);
        for (mul, add) in [(3_u32, 11_u32), (13, 2)] {
            let input = ramp(5, 8);
            let src = buffer_of(&d, &input);
            for consts in [[(2, mul), (3, add)], [(3, add), (2, mul)]] {
                let dst = buffer_of(&d, &[0; 8]);
                let mut encoder = d.create_encoder();
                assert_eq!(
                    record(
                        &d,
                        &mut encoder,
                        &p,
                        &[(0, &src, 0), (1, &dst, 0)],
                        &consts,
                        2,
                        [4, 1, 1],
                    ),
                    Ok(())
                );
                submit_and_wait(&d, encoder);
                assert_eq!(read(&d, &dst), scaled(&input, mul, add), "{consts:?}");
            }
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dispatches_in_one_submission_run_in_recording_order() {
        let d = open();
        let p = scale_add(&d);
        let (first_a, first_b) = (ramp(1, 8), ramp(50, 8));
        for (to_b, to_a) in [([3, 1], [5, 2]), ([7, 4], [2, 9])] {
            let [mul_b, add_b]: [u32; 2] = to_b;
            let [mul_a, add_a]: [u32; 2] = to_a;
            let b_then = scaled(&first_a, mul_b, add_b);
            let a_to_b_first = (scaled(&b_then, mul_a, add_a), b_then);
            let a_then = scaled(&first_b, mul_a, add_a);
            let b_to_a_first = (a_then.clone(), scaled(&a_then, mul_b, add_b));
            assert_ne!(a_to_b_first, b_to_a_first);

            for (forward, expected) in [(true, &a_to_b_first), (false, &b_to_a_first)] {
                let a = buffer_of(&d, &first_a);
                let b = buffer_of(&d, &first_b);
                let mut encoder = d.create_encoder();
                let mut steps = [([&a, &b], to_b), ([&b, &a], to_a)];
                if !forward {
                    steps.reverse();
                }
                for (buffers, constants) in steps {
                    record_scale_add(&d, &mut encoder, &p, buffers, constants, 2);
                }
                submit_and_wait(&d, encoder);
                assert_eq!(&(read(&d, &a), read(&d, &b)), expected, "{forward}");
            }
        }
    }

    /// 2 つの記録先を開いたまま、同じパイプラインの dispatch を 2 件ずつ交互に積む。投入の順と、まとめて投入するかに
    /// 依らず、どの記録先の結果も CPU で求めた値と一致する。2 巡目からは、前の投入が使ったセットを使い回す。
    // BIND-21
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn open_encoders_sharing_one_pipeline_match_the_cpu_values() {
        let d = open();
        let (scale, one) = (scale_add(&d), increment(&d));
        let scale_steps = [[[3, 1], [5, 2]], [[7, 4], [2, 9]]];
        for (first, way) in [(10, "in order"), (2000, "reversed"), (90_000, "together")] {
            // `Some` は記録先ごと・段ごとの乗数と加数。`None` のカーネルは 1 を足す。
            for (p, constants) in [(&scale, Some(scale_steps)), (&one, None)] {
                let inputs = [ramp(first, 8), ramp(first + 700, 8)];
                let lanes = inputs.each_ref().map(|input| {
                    [
                        buffer_of(&d, input),
                        buffer_of(&d, &[0; 8]),
                        buffer_of(&d, &[0; 8]),
                    ]
                });
                let mut encoders = [d.create_encoder(), d.create_encoder()];
                for step in 0..2 {
                    for (lane, encoder) in encoders.iter_mut().enumerate() {
                        let buffers = [&lanes[lane][step], &lanes[lane][step + 1]];
                        match constants {
                            Some(steps) => {
                                record_scale_add(&d, encoder, p, buffers, steps[lane][step], 2);
                            }
                            None => {
                                assert_eq!(record_increment(&d, encoder, p, buffers, 8), Ok(()));
                            }
                        }
                    }
                }
                assert_eq!(dispatches(&d, p), 4, "{way}");

                let [earlier, later] = encoders;
                if way == "together" {
                    let token = d.submit_many(vec![earlier, later], &[], &[]);
                    wait(&d, token.expect("submit_many"));
                } else {
                    let ordered = if way == "reversed" {
                        [later, earlier]
                    } else {
                        [earlier, later]
                    };
                    // 2 つとも投入してから待つ。
                    let tokens = ordered.map(|encoder| d.submit(encoder, &[]).expect("submit"));
                    for token in tokens {
                        wait(&d, token);
                    }
                }

                for (lane, input) in inputs.iter().enumerate() {
                    let [[mul_a, add_a], [mul_b, add_b]] =
                        constants.map_or([[1, 1]; 2], |steps| steps[lane]);
                    let mid = scaled(input, mul_a, add_a);
                    let out = scaled(&mid, mul_b, add_b);
                    let read = lanes[lane].each_ref().map(|buffer| read(&d, buffer));
                    assert_eq!(read, [input.clone(), mid, out], "{way} {lane}");
                }
            }
        }
    }

    /// 4 つの記録先に 1 件ずつ積むと、5 つ目の記録先の記録は断られる。投入せずに 1 つ破棄すると、その分だけ記録が通り、
    /// 破棄した記録先の dispatch は実行されず、残りの結果は CPU で求めた値と一致する。
    // BIND-21
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_an_open_encoder_frees_its_share_of_the_descriptor_sets() {
        let d = open();
        let p = scale_add(&d);
        for first in [30_u32, 8000] {
            let inputs: Vec<_> = (0..5).map(|i| ramp(first + i * 100, 8)).collect();
            let sources: Vec<_> = inputs.iter().map(|input| buffer_of(&d, input)).collect();
            let outputs: Vec<_> = (0..5).map(|_| buffer_of(&d, &[0; 8])).collect();
            let constants = |i: usize| [3 + i as u32, 11 * i as u32];
            let mut encoders: Vec<_> = (0..5).map(|_| d.create_encoder()).collect();
            for (i, encoder) in encoders.iter_mut().take(4).enumerate() {
                record_scale_add(&d, encoder, &p, [&sources[i], &outputs[i]], constants(i), 2);
            }
            let [mul, add] = constants(4);
            assert_eq!(
                record(
                    &d,
                    &mut encoders[4],
                    &p,
                    &[(0, &sources[4], 0), (1, &outputs[4], 0)],
                    &[(2, mul), (3, add)],
                    2,
                    [4, 1, 1],
                ),
                Err(ContractError::CapacityExceeded {
                    op: "dispatch_ex",
                    backend: BACKEND,
                    capacity: 4,
                })
            );
            assert_eq!(dispatches(&d, &p), 4);

            drop(encoders.remove(1));
            assert_eq!(dispatches(&d, &p), 3);
            record_scale_add(
                &d,
                &mut encoders[3],
                &p,
                [&sources[4], &outputs[4]],
                constants(4),
                2,
            );
            let tokens: Vec<_> = encoders
                .into_iter()
                .map(|encoder| d.submit(encoder, &[]).expect("submit"))
                .collect();
            for token in tokens {
                wait(&d, token);
            }
            for (i, input) in inputs.iter().enumerate() {
                let [mul, add] = constants(i);
                let expected = if i == 1 {
                    vec![0; 8]
                } else {
                    scaled(input, mul, add)
                };
                assert_eq!(read(&d, &outputs[i]), expected, "{i}");
                assert_eq!(&read(&d, &sources[i]), input, "{i}");
            }
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn copies_and_dispatches_see_each_others_writes() {
        let d = open();
        let p = scale_add(&d);
        for (first, mul, add) in [(10_u32, 3_u32, 4_u32), (900, 6, 1)] {
            let input = ramp(first, 8);
            let expected = scaled(&input, mul, add);
            let size = 32;

            let staging = buffer_of(&d, &input);
            let src = buffer_of(&d, &[0; 8]);
            let dst = buffer_of(&d, &[0; 8]);
            let out = buffer_of(&d, &[0; 8]);
            let mut encoder = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut encoder, &staging, 0, &src, 0, size),
                Ok(())
            );
            record_scale_add(&d, &mut encoder, &p, [&src, &dst], [mul, add], 2);
            assert_eq!(
                d.copy_buffer_to_buffer(&mut encoder, &dst, 0, &out, 0, size),
                Ok(())
            );
            submit_and_wait(&d, encoder);
            assert_eq!(read(&d, &out), expected, "{first}");

            let dst2 = buffer_of(&d, &[0; 8]);
            let out2 = buffer_of(&d, &[0; 8]);
            let mut dispatching = d.create_encoder();
            record_scale_add(&d, &mut dispatching, &p, [&staging, &dst2], [mul, add], 2);
            let mut copying = d.create_encoder();
            assert_eq!(
                d.copy_buffer_to_buffer(&mut copying, &dst2, 0, &out2, 0, size),
                Ok(())
            );
            let earlier = d.submit(dispatching, &[]).expect("submit");
            let later = d.submit(copying, &[]).expect("submit");
            wait(&d, later);
            wait(&d, earlier);
            assert_eq!(read(&d, &out2), expected, "{first}");
        }
    }

    // COMP-39
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_buffer_freed_before_submit_rejects_the_whole_submission() {
        let d = open();
        let p = increment(&d);
        for freed_slot in [0_u32, 1] {
            let src = buffer_of(&d, &ramp(1, 8));
            let dst = buffer_of(&d, &ramp(20, 8));
            let other_values = ramp(300 + freed_slot, 8);
            let other = buffer_of(&d, &other_values);
            let mut encoder = d.create_encoder();
            assert_eq!(d.clear_buffer(&mut encoder, &other, 0, 32), Ok(()));
            assert_eq!(
                record_increment(&d, &mut encoder, &p, [&src, &dst], 8),
                Ok(())
            );
            let (kept, kept_values) = if freed_slot == 0 {
                d.free(src);
                (dst, ramp(20, 8))
            } else {
                d.free(dst);
                (src, ramp(1, 8))
            };
            let before = submission_state(&d);
            assert_eq!(
                d.submit(encoder, &[]).map(|_| ()),
                invalid(&format!(
                    "a bound buffer was freed before submit (binding slot {freed_slot})"
                ))
            );
            assert_eq!(submission_state(&d), before, "{freed_slot}");
            assert_eq!(read(&d, &other), other_values, "{freed_slot}");
            assert_eq!(read(&d, &kept), kept_values, "{freed_slot}");
        }
    }

    // BIND-32
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_fifth_recorded_dispatch_waits_for_a_free_descriptor_set() {
        let d = open();
        let p = increment(&d);
        for first in [10_u32, 5000] {
            let start = ramp(first, 8);
            let a = buffer_of(&d, &start);
            let b = buffer_of(&d, &[0; 8]);
            for round in 0..9 {
                let mut encoder = d.create_encoder();
                for buffers in [[&a, &b], [&b, &a], [&a, &b], [&b, &a]] {
                    assert_eq!(
                        record_increment(&d, &mut encoder, &p, buffers, 8),
                        Ok(()),
                        "{round}"
                    );
                }
                assert_eq!(
                    record_increment(&d, &mut encoder, &p, [&a, &b], 8),
                    Err(ContractError::CapacityExceeded {
                        op: "dispatch_ex",
                        backend: BACKEND,
                        capacity: 4,
                    }),
                    "{round}"
                );
                assert_eq!(dispatches(&d, &p), 4, "{round}");
                submit_and_wait(&d, encoder);
            }
            // 1 回の投入で `a` は 4 増え、`b` は `a` より 1 小さくなる。
            assert_eq!(read(&d, &a), scaled(&start, 1, 36));
            assert_eq!(read(&d, &b), scaled(&start, 1, 35));
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_dispatches_leave_the_recorded_list_unchanged() {
        let d = open();
        let p = scale_add(&d);
        let align = d.min_storage_buffer_offset_alignment;
        assert!(align > 1, "an unaligned offset needs an alignment above 1");
        let elements = usize::try_from(align.max(4) / 4 * 4).expect("the length fits in usize");
        let len = elements as u64 * 4;
        let input = ramp(1, elements);
        let before = ramp(40_000, elements);
        let src = buffer_of(&d, &input);
        let dst = buffer_of(&d, &before);
        let mut encoder = d.create_encoder();
        record_scale_add(&d, &mut encoder, &p, [&src, &dst], [3, 8], 1);

        let both = [(0, &src, 0), (1, &dst, 0)];
        let consts = [(2, 100_u32), (3, 200_u32)];
        let missing =
            |slot: u32| format!("dispatch_ex: slot {slot} of the binding layout is not provided");
        let local = "dispatch_ex: threads_per_threadgroup does not match the kernel local size";
        let past = |slot: u32| {
            format!("dispatch_ex: binding slot {slot} offset is not less than the buffer length")
        };
        let unaligned = |slot: u32| {
            format!("dispatch_ex: binding slot {slot} offset is not a multiple of {align}")
        };
        // 束縛・定数・`threads_per_threadgroup`・期待の文。
        type Case<'a> = (
            Vec<(u32, &'a BufferHandle, u64)>,
            Vec<(u32, u32)>,
            [u32; 3],
            String,
        );
        let cases: Vec<Case<'_>> = vec![
            (vec![both[0]], consts.to_vec(), [4, 1, 1], missing(1)),
            (both.to_vec(), vec![consts[0]], [4, 1, 1], missing(3)),
            (both.to_vec(), consts.to_vec(), [1, 1, 1], local.into()),
            (both.to_vec(), consts.to_vec(), [4, 2, 1], local.into()),
            (
                vec![(0, &src, len), both[1]],
                consts.to_vec(),
                [4, 1, 1],
                past(0),
            ),
            (
                vec![both[0], (1, &dst, len)],
                consts.to_vec(),
                [4, 1, 1],
                past(1),
            ),
            (
                vec![(0, &src, align / 2), both[1]],
                consts.to_vec(),
                [4, 1, 1],
                unaligned(0),
            ),
            (
                vec![both[0], (1, &dst, align / 2)],
                consts.to_vec(),
                [4, 1, 1],
                unaligned(1),
            ),
        ];
        for (bindings, constants, local_size, message) in cases {
            assert_eq!(
                record(&d, &mut encoder, &p, &bindings, &constants, 1, local_size),
                invalid(&message)
            );
            assert_eq!(dispatches(&d, &p), 1, "{message}");
        }

        let arguments = [Binding::new(0, &src, 0), Binding::new(1, &dst, 0)];
        let (mul, add) = (100_u32.to_ne_bytes(), 200_u32.to_ne_bytes());
        let constants = [ConstantBinding::new(2, &mul), ConstantBinding::new(3, &add)];
        for (memory, total) in [
            (vec![ThreadgroupMemory::new(0, 16)], 16),
            (
                vec![ThreadgroupMemory::new(0, 4), ThreadgroupMemory::new(1, 8)],
                12,
            ),
        ] {
            assert_eq!(
                d.dispatch_ex(
                    &mut encoder,
                    &p,
                    &arguments,
                    &constants,
                    [1, 1, 1],
                    [4, 1, 1],
                    &memory,
                ),
                invalid(&format!(
                    "dispatch_ex: threadgroup memory total {total} bytes does not match the 0 bytes the kernel uses"
                ))
            );
            assert_eq!(dispatches(&d, &p), 1, "{total}");
        }

        submit_and_wait(&d, encoder);
        let mut expected = before.clone();
        expected[..4].copy_from_slice(&scaled(&input[..4], 3, 8));
        assert_eq!(read(&d, &dst), expected);
        assert_eq!(read(&d, &src), input);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_short_dispatch_matches_dispatch_ex() {
        let d = open();
        let p = increment(&d);
        for (first, groups) in [(7_u32, 8_u32), (u32::MAX - 2, 5)] {
            let input = ramp(first, 8);
            let src = buffer_of(&d, &input);
            let short = buffer_of(&d, &[0; 8]);
            let full = buffer_of(&d, &[0; 8]);
            let mut encoder = d.create_encoder();
            assert_eq!(
                d.dispatch(
                    &mut encoder,
                    &p,
                    &[Binding::new(0, &src, 0), Binding::new(1, &short, 0)],
                    [groups, 1, 1],
                ),
                Ok(())
            );
            assert_eq!(
                record_increment(&d, &mut encoder, &p, [&src, &full], groups),
                Ok(())
            );
            submit_and_wait(&d, encoder);

            let mut expected = vec![0; 8];
            let written = groups as usize;
            expected[..written].copy_from_slice(&scaled(&input[..written], 1, 1));
            assert_eq!(read(&d, &short), expected, "{first}");
            assert_eq!(read(&d, &full), expected, "{first}");
        }
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn buffers_freed_while_a_dispatch_is_running_are_kept_until_it_finishes() {
        let d = open();
        let p = increment(&d);
        for first in [100_u32, 7000] {
            let input = ramp(first, 8);
            let src = buffer_of(&d, &input);
            let dst = buffer_of(&d, &[0; 8]);
            let out = buffer_of(&d, &[0; 8]);
            let freed_slots = [d.test_slot_of(&src), d.test_slot_of(&dst)];
            let mut encoder = d.create_encoder();
            assert_eq!(
                record_increment(&d, &mut encoder, &p, [&src, &dst], 8),
                Ok(())
            );
            assert_eq!(
                d.copy_buffer_to_buffer(&mut encoder, &dst, 0, &out, 0, 32),
                Ok(())
            );

            let start = Instant::now();
            assert_eq!(FaultHooks::arm_gate(&d), Ok(()));
            let token = d.submit(encoder, &[]).expect("submit");
            d.free(src);
            d.free(dst);
            assert_eq!(d.pending_release_count(), Some(2));
            assert_eq!(d.poll(token), CompletionState::Pending);

            let fresh_values = [ramp(first + 40, 8), ramp(first + 80, 8)];
            let fresh = [empty(&d, 8), empty(&d, 8)];
            for (buffer, values) in fresh.iter().zip(&fresh_values) {
                let slot = d.test_slot_of(buffer);
                assert!(slot.is_some() && !freed_slots.contains(&slot));
                assert_eq!(d.upload(buffer, 0, &bytes_of(values)), Ok(()));
            }
            assert!(start.elapsed() < GATE_EXPIRY / 2, "the gate expired");
            assert_eq!(FaultHooks::open_gate(&d), Ok(()));
            wait(&d, token);

            assert_eq!(d.pending_release_count(), Some(0));
            assert_eq!(read(&d, &out), scaled(&input, 1, 1), "{first}");
            for (buffer, values) in fresh.iter().zip(&fresh_values) {
                assert_eq!(&read(&d, buffer), values, "{first}");
            }
        }
    }
}
