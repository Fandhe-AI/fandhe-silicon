//! Vulkan の背後実装の compute の口と、compute パイプラインの作成（TASK-790 のポインタ）。
//!
//! 入力の分類・`BindingLayout` の照合・作成に使う大きさ・下位の失敗の写しを、device に触らない関数で持つ。
//! `create_pipeline` は計画の照らしの後、生成の門が開くビルド（この crate の単体試験のビルド）で、固定の語の列と入口名を
//! 持ち、カーネルの使う番号が `slots` に全部ある入力だけを下位の作成へ進める。ほかの入力とほかのビルドには
//! `Unsupported` を返す。
//! 作った物は device の表が持ち、device の `Drop` が破棄する。
//! 表の 1 件は、`slots` の写し・カーネルの事実・記述子セットの空きの管理も持ち、投入はここからセットを取る。
//! 下位の呼び出しは `PipelineCalls` の裏に置き、順と失敗の後の状態は device に触らない試験で確かめる。

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::sync::PoisonError;

use ash::vk;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};

use super::dispatch::{BindingWrite, DispatchTarget, KernelFacts};
use super::{BACKEND, VulkanDevice};

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_pipeline";

/// pipeline layout に持たせる push constant の範囲のバイト数。
const PUSH_CONSTANT_CAPACITY: u32 = 128;

/// 1 つのパイプラインの記述子 pool が持つ記述子セットの数（`maxSets`）。
pub(super) const DESC_SET_POOL_CAPACITY: u32 = 4;

/// compute パイプラインの生成の門。真になるのはこの crate の単体試験のビルドだけ。
/// 偽のビルドの `create_pipeline` は、パイプライン生成の下位の API を呼ばない。
pub(super) const PIPELINE_CREATION_ENABLED: bool = cfg!(test);

/// 門が通す 3 つの語の列の 1 つ。`Shader` だけを宣言し、storage buffer も push constant も使わず、何もしない compute の入口を持つ。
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
struct AdmittedKernel {
    words: &'static [u32],
    entry_point: &'static CStr,
    facts: KernelFacts,
}

/// 門が通すカーネルの表。
static ADMITTED_KERNELS: [AdmittedKernel; 3] = [
    AdmittedKernel {
        words: &ADMITTED_WORDS,
        entry_point: ADMITTED_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[],
            constant_bytes: 0,
            local_size: [1, 1, 1],
            threadgroup_memory_bytes: 0,
            writes_by_x_only: false,
        },
    },
    AdmittedKernel {
        words: &SCALE_ADD_WORDS,
        entry_point: MAIN_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 8,
            local_size: [4, 1, 1],
            threadgroup_memory_bytes: 0,
            writes_by_x_only: true,
        },
    },
    AdmittedKernel {
        words: &INCREMENT_WORDS,
        entry_point: MAIN_ENTRY_POINT,
        facts: KernelFacts {
            storage_slots: &[0, 1],
            constant_bytes: 0,
            local_size: [1, 1, 1],
            threadgroup_memory_bytes: 0,
            writes_by_x_only: true,
        },
    },
];

/// 語の列と入口名が完全に一致する表の行。
fn admitted_kernel(words: &[u32], entry_point: &CStr) -> Option<&'static AdmittedKernel> {
    ADMITTED_KERNELS
        .iter()
        .find(|kernel| kernel.words == words && kernel.entry_point == entry_point)
}

/// 下位の作成へ進めてよい表の行。門が開いていて、語の列と入口名が 1 行と完全に一致し、その行の番号が全部
/// `slots` にあるときだけ返す。
///
/// 下位の呼び出しの `// SAFETY:` はこの照らしに依る。緩めると、safe な口から未検証の語の列や、layout に無い番号を
/// 使うカーネルがドライバーへ届く。
fn gate_admits(
    enabled: bool,
    words: &[u32],
    entry_point: &CStr,
    slots: &[u32],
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
fn classify_pipeline_input<'a>(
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

/// `slots` を渡された順のまま binding の番号の列にする。重複は、最初に現れた重複の番号を載せて拒む。
fn binding_numbers(layout: &BindingLayout) -> Result<Vec<u32>, ContractError> {
    let mut seen = BTreeSet::new();
    if let Some(slot) = layout.slots.iter().find(|slot| !seen.insert(**slot)) {
        return Err(ContractError::InvalidArgument(format!(
            "duplicate slot in binding layout: {slot}"
        )));
    }
    Ok(layout.slots.clone())
}

/// binding の数を照らして返す。`limit` を超えるなら `InvalidArgument`。
fn checked_binding_count(count: usize, limit: u32) -> Result<u32, ContractError> {
    match u32::try_from(count) {
        Ok(n) if n <= limit => Ok(n),
        _ => Err(ContractError::InvalidArgument(format!(
            "binding layout has {count} slots, which exceeds the limit of {limit} storage buffers"
        ))),
    }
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
fn entry_point_name(entry_point: &str) -> Result<CString, ContractError> {
    CString::new(entry_point).map_err(|_| {
        ContractError::InvalidArgument("entry point must not contain a NUL byte".to_string())
    })
}

/// 照らし終えた作成の内容。語の列の中身と入口名の有無は確かめていない。
struct PipelinePlan<'a> {
    words: &'a [u32],
    /// set 0 の binding の番号。`slots` の順のまま。
    bindings: Vec<u32>,
    entry_point: CString,
    pool_size: vk::DescriptorPoolSize,
}

/// 入力の種類、`slots` の重複、`slots` の数、入口名の NUL の順に照らし、通ったときだけ計画を返す。
///
/// `limit` は束縛できる storage buffer の数の上限。
fn plan_pipeline<'a>(
    input: &PipelineInput<'a>,
    layout: &BindingLayout,
    limit: u32,
    enabled: bool,
) -> Result<PipelinePlan<'a>, ContractError> {
    let (words, entry_point) = classify_pipeline_input(input, enabled)?;
    let bindings = binding_numbers(layout)?;
    let pool_size = descriptor_pool_size(checked_binding_count(bindings.len(), limit)?)?;
    Ok(PipelinePlan {
        words,
        bindings,
        entry_point: entry_point_name(entry_point)?,
        pool_size,
    })
}

/// 作成で失敗しうる下位の呼び出しの種類。
#[derive(Debug, Clone, Copy)]
enum PipelineCall {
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
fn pipeline_failure(call: PipelineCall, result: vk::Result, generation: u64) -> ContractError {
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

/// set 0 の layout の binding の列。各番号に storage buffer を 1 個、compute の段に置く。順は `numbers` のまま。
fn set_layout_bindings(numbers: &[u32]) -> Vec<vk::DescriptorSetLayoutBinding<'static>> {
    numbers
        .iter()
        .map(|&binding| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(binding)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        })
        .collect()
}

/// 下位の呼び出し。実物は `VulkanPipelineCalls`、試験は記録するだけの値。
trait PipelineCalls {
    fn create_shader_module(&self, words: &[u32]) -> Result<vk::ShaderModule, vk::Result>;
    fn destroy_shader_module(&self, module: vk::ShaderModule);
    fn create_descriptor_set_layout(
        &self,
        bindings: &[u32],
    ) -> Result<vk::DescriptorSetLayout, vk::Result>;
    fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout);
    fn create_pipeline_layout(
        &self,
        set_layout: vk::DescriptorSetLayout,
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
    ) -> Result<vk::DescriptorPool, vk::Result>;
    fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool);
}

/// 開いている device への下位の呼び出し。
struct VulkanPipelineCalls<'a> {
    device: &'a ash::Device,
}

impl PipelineCalls for VulkanPipelineCalls<'_> {
    fn create_shader_module(&self, words: &[u32]) -> Result<vk::ShaderModule, vk::Result> {
        let info = vk::ShaderModuleCreateInfo::default().code(words);
        // SAFETY: `device` は開いている device。`info` は呼び出しの間だけ生きる局所の値で、`pNext` は無い。
        // 語の列は `ADMITTED_KERNELS` の行のどれかだけ（`create_pipeline` が `gate_admits` で照らす）。
        unsafe { self.device.create_shader_module(&info, None) }
    }

    fn destroy_shader_module(&self, module: vk::ShaderModule) {
        // SAFETY: `module` は同じ開いている device が作った作りかけの値で、1 回だけ渡す。パイプラインの作成は
        // 戻っていて、この module を使う呼び出しも投入も残っていない。
        unsafe { self.device.destroy_shader_module(module, None) }
    }

    fn create_descriptor_set_layout(
        &self,
        bindings: &[u32],
    ) -> Result<vk::DescriptorSetLayout, vk::Result> {
        let bindings = set_layout_bindings(bindings);
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: `device` は開いている device。`info` と binding の列は呼び出しの間だけ生きる局所の値で、`pNext` は
        // 無い。binding の番号は重ならず、数は物理 device から読んだ上限以下（`plan_pipeline` が照らす）。
        unsafe { self.device.create_descriptor_set_layout(&info, None) }
    }

    fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout) {
        // SAFETY: `set_layout` は同じ device が作り、作りかけの値か表から外した値で、1 回だけ渡す。使う投入は残って
        // いない（表の物は `leak` のときは渡さない）。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_descriptor_set_layout(set_layout, None) }
    }

    fn create_pipeline_layout(
        &self,
        set_layout: vk::DescriptorSetLayout,
    ) -> Result<vk::PipelineLayout, vk::Result> {
        let set_layouts = [set_layout];
        let ranges = [push_constant_range()];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&ranges);
        // SAFETY: `device` は開いている device で、`set_layout` は同じ device が直前に作った生きている値。`info` と
        // 配列は呼び出しの間だけ生きる局所の値で、`pNext` は無い。push constant の 128 バイトは、Vulkan が全 device に
        // 求める `maxPushConstantsSize` の下限以下。
        unsafe { self.device.create_pipeline_layout(&info, None) }
    }

    fn destroy_pipeline_layout(&self, layout: vk::PipelineLayout) {
        // SAFETY: `layout` は同じ device が作り、作りかけの値か表から外した値で、1 回だけ渡す。使う投入は残って
        // いない（表の物は `leak` のときは渡さない）。`Native` が device を破棄する前に呼ぶ。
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
        // 入口名は呼び出しの間だけ生きる値で、`pNext` は無い。`module` の語の列と入口名は `ADMITTED_KERNELS` の同じ
        // 1 行と一致し、入口の storage buffer の番号は全部 `slots` にあって layout が持つ（`gate_admits` と
        // `set_layout_bindings`）。push constant は layout の offset 0 からの 128 バイトに収まる。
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
        // SAFETY: `pipeline` は同じ device が作り、作りかけの値か表から外した値で、1 回だけ渡す。使う投入は残って
        // いない（表の物は `leak` のときは渡さない）。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_pipeline(pipeline, None) }
    }

    fn create_descriptor_pool(
        &self,
        size: vk::DescriptorPoolSize,
    ) -> Result<vk::DescriptorPool, vk::Result> {
        let sizes = [size];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(DESC_SET_POOL_CAPACITY)
            .pool_sizes(&sizes);
        // SAFETY: `device` は開いている device。`info` と大きさの列は呼び出しの間だけ生きる局所の値で、`pNext` は
        // 無い。セットの数と記述子の数はどちらも 1 以上。
        unsafe { self.device.create_descriptor_pool(&info, None) }
    }

    fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool) {
        // SAFETY: `pool` は同じ device が作り、表から外した値で、1 回だけ渡す。この pool のセットを使う投入は残って
        // いない（`leak` のときは渡さない）。`Native` が device を破棄する前に呼ぶ。
        unsafe { self.device.destroy_descriptor_pool(pool, None) }
    }
}

/// 記述子セットの確保と書き込みの呼び出し。
trait DescriptorSetCalls {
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
        // SAFETY: `device` は開いている device で、`pool` と `set_layout` はパイプラインの表の同じ 1 件の生きている値。
        // `pool` の外部同期は、呼ぶ側が握るパイプラインの表の錠が担う。1 つの pool から確保するのは
        // `DESC_SET_POOL_CAPACITY` 個まで（`DescriptorSets::take` が照らす）。`info` と配列は呼び出しの間だけ生きる局所の値。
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
        // 前の dispatch にも使われていない（`DescriptorSets::take` が照らす）。外部同期は表の錠が担う。番号は set layout に
        // ある（記録の時点の照らし）。バッファは呼ぶ側がバッファの表の錠を握る間の生きているバッファで `STORAGE` の用途を
        // 持つ。offset は長さより小さく整列の倍数、range は 1 以上の残りの長さで、`maxStorageBufferRange` 以下
        // （`max_buffer_bytes` がその値以下）。配列は呼び出しの間だけ生きる局所の値。
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
    }
}

/// 確保した記述子セット 1 つと、最後に使った投入の通し番号。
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

    /// 投入が通った後に、使ったセットへ投入の通し番号を付ける。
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

/// 1 つのパイプラインが持ち続ける物。shader module は持たない。
struct PipelineObjects {
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    /// binding の番号。作成に渡した `slots` の順のまま。
    slots: Vec<u32>,
    facts: &'static KernelFacts,
    sets: DescriptorSets,
}

/// 1 回の投入の中で取ったセット。ハンドルの値は別の pool どうしで重なりうるので、パイプラインの識別子ごとに分ける。
pub(super) type TakenSets = BTreeMap<u64, Vec<vk::DescriptorSet>>;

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

/// device が持つ compute パイプラインの表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct PipelineTable {
    last_id: u64,
    map: BTreeMap<u64, PipelineObjects>,
}

impl PipelineTable {
    /// 識別子のパイプラインの `slots` の写しと事実。表に無ければ `None`。
    pub(super) fn dispatch_info(&self, id: u64) -> Option<(Vec<u32>, &'static KernelFacts)> {
        self.map
            .get(&id)
            .map(|objects| (objects.slots.clone(), objects.facts))
    }

    /// 識別子のパイプラインで、終わっていない投入が使うセットの数。表に無ければ 0。
    pub(super) fn unfinished_sets(&self, id: u64, unfinished: impl Fn(u64) -> bool) -> usize {
        self.map
            .get(&id)
            .map_or(0, |objects| objects.sets.unfinished_count(unfinished))
    }

    /// パイプライン `id` のセットを 1 つ取って `writes` を書き、投入先を返す。取ったセットは `taken` に控える。
    ///
    /// 失敗の後も、確保したセットは使っていないものとして表に残る。
    pub(super) fn take_target(
        &mut self,
        device: &ash::Device,
        id: u64,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &mut TakenSets,
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<DispatchTarget, TakeTargetError> {
        let calls = VulkanPipelineCalls { device };
        self.take_target_with(&calls, id, writes, taken, unfinished)
    }

    fn take_target_with(
        &mut self,
        calls: &impl DescriptorSetCalls,
        id: u64,
        writes: &[BindingWrite<vk::Buffer>],
        taken: &mut TakenSets,
        unfinished: impl Fn(u64) -> bool,
    ) -> Result<DispatchTarget, TakeTargetError> {
        let objects = self
            .map
            .get_mut(&id)
            .ok_or(TakeTargetError::UnknownPipeline)?;
        let used = taken.entry(id).or_default();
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

    /// 投入が通った後に、`taken` のセットへ投入の通し番号を付ける。
    pub(super) fn mark_submitted(&mut self, taken: &TakenSets, sequence: u64) {
        for (id, used) in taken {
            if let Some(objects) = self.map.get_mut(id) {
                objects.sets.mark_submitted(used, sequence);
            }
        }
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
        .create_descriptor_set_layout(&plan.bindings)
        .map_err(|result| (PipelineCall::DescriptorSetLayout, result))?;
    let layout = match calls.create_pipeline_layout(set_layout) {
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
fn create_objects(
    calls: &impl PipelineCalls,
    plan: &PipelinePlan<'_>,
    facts: &'static KernelFacts,
) -> Result<PipelineObjects, (PipelineCall, vk::Result)> {
    let module = calls
        .create_shader_module(plan.words)
        .map_err(|result| (PipelineCall::ShaderModule, result))?;
    let created = create_from_module(calls, plan, module);
    calls.destroy_shader_module(module);
    let (set_layout, layout, pipeline) = created?;
    match calls.create_descriptor_pool(plan.pool_size) {
        Ok(pool) => Ok(PipelineObjects {
            pipeline,
            layout,
            set_layout,
            pool,
            slots: plan.bindings.clone(),
            facts,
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

/// パイプラインを作り、表に入れて識別子を返す。識別子が尽きていたら下位を呼ばない。失敗の後は表も `last_id` も変えない。
fn create_and_register(
    calls: &impl PipelineCalls,
    table: &mut PipelineTable,
    plan: &PipelinePlan<'_>,
    facts: &'static KernelFacts,
    generation: u64,
) -> Result<u64, ContractError> {
    let id = table
        .last_id
        .checked_add(1)
        .ok_or_else(|| ContractError::BackendFailure {
            op: OP,
            backend: BACKEND,
            detail: "pipeline id space is exhausted".to_string(),
        })?;
    let objects = create_objects(calls, plan, facts)
        .map_err(|(call, result)| pipeline_failure(call, result, generation))?;
    table.last_id = id;
    table.map.insert(id, objects);
    Ok(id)
}

/// device の破棄で、表に残る物を全部破棄する。`leak` のときは破棄せずに手放す。
pub(super) fn release_on_drop(device: &ash::Device, table: &mut PipelineTable, leak: bool) {
    release_all(&VulkanPipelineCalls { device }, table, leak);
}

fn release_all(calls: &impl PipelineCalls, table: &mut PipelineTable, leak: bool) {
    for objects in std::mem::take(&mut table.map).into_values() {
        if !leak {
            calls.destroy_descriptor_pool(objects.pool);
            calls.destroy_pipeline(objects.pipeline);
            calls.destroy_pipeline_layout(objects.layout);
            calls.destroy_descriptor_set_layout(objects.set_layout);
        }
    }
}

impl ComputeOps for VulkanDevice {
    /// ロスト、入力の種類、`slots` の重複、`slots` の数、入口名の NUL、生成の門の順に照らし、全部を通れば
    /// パイプラインを作る。
    ///
    /// ロストの後は `DeviceLost`。門が通すのは、この crate の単体試験のビルドで、固定の語の列と入口名を持ち、
    /// カーネルの使う番号が `slots` に全部ある入力だけ。ほかは `Unsupported` で、パイプライン生成の下位の API を
    /// 呼ばない。下位の失敗は呼び出しごとの値へ写し、表を変えない。
    /// 先頭のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.check_not_lost()?;
        let plan = plan_pipeline(
            &input,
            layout,
            self.max_compute_storage_buffers,
            PIPELINE_CREATION_ENABLED,
        )?;
        let Some(kernel) = gate_admits(
            PIPELINE_CREATION_ENABLED,
            plan.words,
            &plan.entry_point,
            &plan.bindings,
        ) else {
            return Err(super::unsupported(OP));
        };
        let facts = &kernel.facts;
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
            let result = create_and_register(&calls, &mut table, &plan, facts, generation);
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
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use ash::vk::Handle;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::execution::{
        CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };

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

    fn plan_error(
        input: &PipelineInput<'_>,
        slots: &[u32],
        limit: u32,
        enabled: bool,
    ) -> ContractError {
        match plan_pipeline(input, &BindingLayout::new(slots.to_vec()), limit, enabled) {
            Ok(_) => panic!("{input:?} with {slots:?} is accepted"),
            Err(error) => error,
        }
    }

    /// `SpirV` のほかの 9 種の入力と、拒否の理由の variant の部分（`None` は `Unsupported`）。
    pub(super) fn non_spirv_inputs<'a>(
        constants: &'a [FunctionConstant],
        bytes: &'a [u8],
    ) -> [(PipelineInput<'a>, Option<&'static str>); 9] {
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
        for slots in [&[][..], &[7], &[4, 0, 1], &[u32::MAX]] {
            let layout = BindingLayout::new(slots.to_vec());
            let plan = match plan_pipeline(&spirv("main"), &layout, 8, false) {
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
        assert!(plan_pipeline(&spirv("main"), &at_limit, 3, true).is_ok());
        assert_eq!(
            plan_error(&spirv("main"), &[0, 1, 2, 3], 3, true),
            invalid("binding layout has 4 slots, which exceeds the limit of 3 storage buffers")
        );
        let empty = BindingLayout::new(Vec::new());
        assert!(plan_pipeline(&spirv("main"), &empty, 0, true).is_ok());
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
    }

    #[test]
    fn gate_admits_only_the_fixed_words_and_entry_point() {
        let admits = |enabled, words: &[u32], entry_point: &CStr| {
            gate_admits(enabled, words, entry_point, &[]).is_some()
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
        for row in &ADMITTED_KERNELS {
            for slots in [&[0, 1][..], &[1, 0], &[3, 1, 2, 0]] {
                let admitted = gate_admits(true, row.words, row.entry_point, slots);
                assert!(admitted.is_some_and(|kernel| std::ptr::eq(kernel, row)));
            }
        }
    }

    #[test]
    fn gate_rejects_any_difference_from_every_row() {
        let slots = [0, 1];
        for row in &ADMITTED_KERNELS {
            let admits = |enabled, words: &[u32], entry_point: &CStr| {
                gate_admits(enabled, words, entry_point, &slots).is_some()
            };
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
            for other in &ADMITTED_KERNELS {
                if other.entry_point != row.entry_point {
                    assert!(!admits(true, row.words, other.entry_point));
                }
            }
        }
    }

    #[test]
    fn gate_requires_every_slot_the_kernel_uses() {
        for row in &ADMITTED_KERNELS {
            for slots in [&[][..], &[0], &[1], &[2, 3]] {
                let admitted = gate_admits(true, row.words, row.entry_point, slots);
                assert_eq!(admitted.is_some(), row.facts.storage_slots.is_empty());
            }
        }
    }

    #[test]
    fn admitted_constants_fit_the_push_constant_range() {
        for row in &ADMITTED_KERNELS {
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
    struct Recorder {
        events: RefCell<Vec<Event>>,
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
        ) -> Result<vk::DescriptorSetLayout, vk::Result> {
            self.create(Kind::SetLayout)
        }
        fn destroy_descriptor_set_layout(&self, set_layout: vk::DescriptorSetLayout) {
            self.destroy(Kind::SetLayout, set_layout);
        }
        fn create_pipeline_layout(
            &self,
            _set_layout: vk::DescriptorSetLayout,
        ) -> Result<vk::PipelineLayout, vk::Result> {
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
        ) -> Result<vk::DescriptorPool, vk::Result> {
            self.create(Kind::Pool)
        }
        fn destroy_descriptor_pool(&self, pool: vk::DescriptorPool) {
            self.destroy(Kind::Pool, pool);
        }
    }

    fn register(
        calls: &Recorder,
        table: &mut PipelineTable,
        generation: u64,
    ) -> Result<u64, ContractError> {
        let layout = BindingLayout::new(vec![0, 1]);
        let input = spirv("main");
        let plan = match plan_pipeline(&input, &layout, 8, true) {
            Ok(plan) => plan,
            Err(error) => panic!("{error}"),
        };
        create_and_register(calls, table, &plan, &ADMITTED_KERNELS[0].facts, generation)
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
        assert_eq!(table.last_id, 2);
        assert_eq!(table.map.len(), 2);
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
                assert_eq!(table.last_id, 0);
                assert!(table.map.is_empty());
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
        assert!(table.map.is_empty());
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
        assert!(table.map.is_empty());
    }

    #[test]
    fn set_layout_bindings_keep_the_given_order() {
        let bindings = set_layout_bindings(&[4, 0, 1]);
        let numbers: Vec<u32> = bindings.iter().map(|b| b.binding).collect();
        assert_eq!(numbers, [4, 0, 1]);
        for binding in &bindings {
            assert!(binding.descriptor_type == vk::DescriptorType::STORAGE_BUFFER);
            assert_eq!(binding.descriptor_count, 1);
            assert!(binding.stage_flags == vk::ShaderStageFlags::COMPUTE);
        }
        assert!(set_layout_bindings(&[]).is_empty());
    }

    #[test]
    fn admitted_kernel_table_holds_the_fixed_facts() {
        assert_eq!(ADMITTED_KERNELS.len(), 3);
        let kernel = admitted_kernel(&ADMITTED_WORDS, c"k").expect("the fixed kernel");
        assert!(kernel.facts.storage_slots.is_empty());
        assert_eq!(kernel.facts.constant_bytes, 0);
        assert_eq!(kernel.facts.local_size, [1, 1, 1]);
        assert_eq!(kernel.facts.threadgroup_memory_bytes, 0);
        assert!(!kernel.facts.writes_by_x_only);
        assert!(admitted_kernel(&ADMITTED_WORDS, c"main").is_none());
        assert!(admitted_kernel(&ADMITTED_WORDS[..33], c"k").is_none());
        let scale_add = admitted_kernel(&SCALE_ADD_WORDS, c"main").expect("the fixed kernel");
        assert_eq!(scale_add.facts.storage_slots, [0, 1]);
        assert_eq!(scale_add.facts.constant_bytes, 8);
        assert_eq!(scale_add.facts.local_size, [4, 1, 1]);
        assert_eq!(scale_add.facts.threadgroup_memory_bytes, 0);
        assert!(scale_add.facts.writes_by_x_only);
        let increment = admitted_kernel(&INCREMENT_WORDS, c"main").expect("the fixed kernel");
        assert_eq!(increment.facts.storage_slots, [0, 1]);
        assert_eq!(increment.facts.constant_bytes, 0);
        assert_eq!(increment.facts.local_size, [1, 1, 1]);
        assert_eq!(increment.facts.threadgroup_memory_bytes, 0);
        assert!(increment.facts.writes_by_x_only);
    }

    #[test]
    fn a_registered_pipeline_keeps_its_slots_and_facts() {
        let calls = Recorder::default();
        let mut table = PipelineTable::default();
        assert_eq!(register(&calls, &mut table, 1), Ok(1));
        let (slots, facts) = table.dispatch_info(1).expect("the registered pipeline");
        assert_eq!(slots, [0, 1]);
        assert!(std::ptr::eq(facts, &ADMITTED_KERNELS[0].facts));
        assert!(table.dispatch_info(2).is_none());
        assert_eq!(table.unfinished_sets(1, |_| true), 0);
        assert_eq!(table.unfinished_sets(2, |_| true), 0);
    }

    /// 確保と書き込みを記録する。確保した値は 1 からの連番。
    #[derive(Default)]
    struct SetRecorder {
        made: Cell<u64>,
        writes: RefCell<Vec<(u64, usize)>>,
        fail: Cell<Option<vk::Result>>,
    }

    impl DescriptorSetCalls for SetRecorder {
        fn allocate_set(
            &self,
            _pool: vk::DescriptorPool,
            _set_layout: vk::DescriptorSetLayout,
        ) -> Result<vk::DescriptorSet, vk::Result> {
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

    /// 表の口で投入先を 1 つ取る。
    fn target(
        table: &mut PipelineTable,
        calls: &SetRecorder,
        id: u64,
        taken: &mut TakenSets,
        unfinished: &[u64],
    ) -> Result<DispatchTarget, TakeTargetError> {
        table.take_target_with(calls, id, &one_write(), taken, |sequence| {
            unfinished.contains(&sequence)
        })
    }

    #[test]
    fn a_dispatch_target_pairs_the_pipeline_with_the_taken_set() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut taken = TakenSets::new();
        let found = target(&mut table, &calls, 1, &mut taken, &[]).expect("a free set");
        assert_eq!(found.layout, vk::PipelineLayout::from_raw(3));
        assert_eq!(found.pipeline, vk::Pipeline::from_raw(4));
        assert_eq!(found.set, vk::DescriptorSet::from_raw(1));
        assert_eq!(
            taken,
            TakenSets::from([(1, vec![vk::DescriptorSet::from_raw(1)])])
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
        let mut taken = TakenSets::new();
        assert!(target(&mut table, &first, 1, &mut taken, &[]).is_ok());
        assert!(target(&mut table, &second, 2, &mut taken, &[]).is_ok());
        table.mark_submitted(&TakenSets::from([(1, taken[&1].clone())]), 10);
        assert_eq!(table.unfinished_sets(1, |_| true), 1);
        assert_eq!(table.unfinished_sets(2, |_| true), 0);
        // 次の投入では、2 つ目のパイプラインは確保してある同じ値のセットを使い回す。
        let mut next = TakenSets::new();
        let reused = target(&mut table, &second, 2, &mut next, &[10]).expect("a free set");
        assert_eq!(reused.set, vk::DescriptorSet::from_raw(1));
        assert_eq!(second.made.get(), 1);
    }

    #[test]
    fn a_dispatch_target_needs_a_known_pipeline_and_a_free_set() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut taken = TakenSets::new();
        assert_eq!(
            target(&mut table, &calls, 2, &mut taken, &[]),
            Err(TakeTargetError::UnknownPipeline)
        );
        for _ in 0..4 {
            assert!(target(&mut table, &calls, 1, &mut taken, &[]).is_ok());
        }
        assert_eq!(
            target(&mut table, &calls, 1, &mut taken, &[]),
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
        assert_eq!(
            target(&mut table, &calls, 1, &mut taken, &[]),
            Err(TakeTargetError::Allocation(vk::Result::ERROR_DEVICE_LOST))
        );
        table.mark_submitted(&taken, 10);
        assert_eq!(table.unfinished_sets(1, |_| true), 0);
        calls.fail.set(None);
        assert!(target(&mut table, &calls, 1, &mut taken, &[]).is_ok());
    }

    #[test]
    fn a_submitted_set_is_not_taken_until_its_submission_finishes() {
        let mut table = PipelineTable::default();
        assert_eq!(register(&Recorder::default(), &mut table, 1), Ok(1));
        let calls = SetRecorder::default();
        let mut first = TakenSets::new();
        let used = target(&mut table, &calls, 1, &mut first, &[]).expect("a free set");
        table.mark_submitted(&first, 10);
        let while_running =
            target(&mut table, &calls, 1, &mut TakenSets::new(), &[10]).expect("a new set");
        assert_ne!(while_running.set, used.set);
        let after = target(&mut table, &calls, 1, &mut TakenSets::new(), &[]).expect("a free set");
        assert_eq!(after.set, used.set);
        assert_eq!(calls.made.get(), 2);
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
mod pipeline_device_tests {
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

    fn create(d: &VulkanDevice, slots: &[u32]) -> Result<PipelineHandle, ContractError> {
        d.create_pipeline(admitted(), &BindingLayout::new(slots.to_vec()))
    }

    /// パイプラインの表の件数と、最後に払い出した識別子。
    fn table_state(d: &VulkanDevice) -> (usize, u64) {
        let table = d.pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        (table.map.len(), table.last_id)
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
        assert_eq!(table_state(&d), before);
        drop(d);
    }
}
