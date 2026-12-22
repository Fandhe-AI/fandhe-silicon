//! Vulkan の背後実装の compute の口と、compute パイプラインの作成の計画（TASK-790 のポインタ）。
//!
//! 入力の分類・`BindingLayout` の照合・作成に使う大きさ・下位の失敗の写しを、device に触らない関数で持つ。
//! `create_pipeline` は計画の照らしまでを行い、生成の門が閉じているのでパイプライン生成の下位の API を呼ばない。

use std::collections::BTreeSet;
use std::ffi::CString;

use ash::vk;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, PipelineHandle, PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};

use super::{BACKEND, VulkanDevice};

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_pipeline";

/// pipeline layout に持たせる push constant の範囲のバイト数。
const PUSH_CONSTANT_CAPACITY: u32 = 128;

/// 1 つのパイプラインの記述子 pool が持つ記述子セットの数（`maxSets`）。
const DESC_SET_POOL_CAPACITY: u32 = 4;

/// compute パイプラインの生成の門。偽の間、`create_pipeline` はパイプライン生成の下位の API を呼ばない。
pub(super) const PIPELINE_CREATION_ENABLED: bool = false;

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

impl ComputeOps for VulkanDevice {
    /// ロスト、入力の種類、`slots` の重複、`slots` の数、入口名の NUL、生成の門の順に照らす。
    ///
    /// ロストの後は `DeviceLost`、照らしを通った入力は `Unsupported`。パイプライン生成の下位の API を呼ばない。
    /// 先頭のロストの確認は、未回収の投入の fence の状態を下位の API で取得し、ロストを観測すれば device をロストへ移すことがある。
    fn create_pipeline(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.check_not_lost()?;
        plan_pipeline(
            &input,
            layout,
            self.max_compute_storage_buffers,
            PIPELINE_CREATION_ENABLED,
        )?;
        Err(super::unsupported(OP))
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
    fn non_spirv_inputs<'a>(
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
}
