//! Vulkan の描画パイプラインの生成の照らしと計画（TASK-871 のポインタ）。
//!
//! 入力の照らし・作成に使う値・下位の失敗の写しを、device にも下位の API にも触らない関数で持つ。
//! `VulkanDevice` のメソッドだけが、ロストの確認で fence の状態を取得する。

use std::ffi::CString;

use ash::vk;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::DepthFormat;

use super::compute::{
    BindingLimits, PIPELINE_CREATION_ENABLED, binding_numbers, check_binding_numbers,
    checked_binding_count, classify_pipeline_input, entry_point_name,
};
use super::{BACKEND, VulkanDevice};

/// pipeline layout に持たせる頂点の段の push constant の範囲のバイト数。
const RENDER_PUSH_CONSTANT_CAPACITY: u32 = 64;

/// 1 つの描画パイプラインの記述子 pool が持つ記述子セットの数（`maxSets`）。
const RENDER_DESC_SET_CAPACITY: u32 = 32;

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
struct CreationContext {
    limits: BindingLimits,
    /// 実効の版が 1.3 以上か。
    version_supported: bool,
    enabled: bool,
}

/// ロスト、`plan_render_pipeline` の照らし、実効の版の順に照らし、通ったときだけ計画を返す。
///
/// 版が足りないときは `Unsupported`。`not_lost` は入力を見る前に 1 回だけ呼ぶ。
fn checked_plan<'a>(
    op: &'static str,
    vertex: &PipelineInput<'a>,
    fragment: &PipelineInput<'a>,
    layout: &BindingLayout,
    depth: Option<DepthFormat>,
    context: &CreationContext,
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
    if !context.version_supported {
        return Err(super::unsupported(op));
    }
    Ok(plan)
}

impl VulkanDevice {
    /// 描画パイプラインの作成の 2 つの口の本体。`op` は呼ばれた操作の名前。
    ///
    /// 照らしを通った入力は `Unsupported`。下位の作成の API は呼ばない。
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
            enabled: PIPELINE_CREATION_ENABLED,
        };
        checked_plan(op, vertex, fragment, layout, depth, &context, || {
            self.check_not_lost()
        })?;
        Err(super::unsupported(op))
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

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::execution::{
        CudaCOptions, FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
    };
    use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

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

    /// `SpirV` のほかの 10 種の入力と、拒否の理由の variant の部分（`None` は `Unsupported`）。
    fn non_spirv_inputs<'a>(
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

    fn context(version_supported: bool) -> CreationContext {
        CreationContext {
            limits: wide(),
            version_supported,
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
}
