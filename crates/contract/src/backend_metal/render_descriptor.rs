//! 描画のパイプラインの記述子を、Metal を呼ぶ前に照らして作成の計画にする（TASK-849 のポインタ）。
//!
//! 呼び出し元は `MetalDevice` の `create_render_pipeline_with_descriptor`。Objective-C の型を持たず、device に触らない。

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use fandhe_silicon_core::graphics::{
    ColorTargetState, ColorWrites, MultisampleState, PixelFormat, PrimitiveState,
    RenderPipelineDescriptor, ShaderEntry, ShaderEntryStage, ShaderModuleSource,
    check_color_target_formats, check_pipeline_outputs, select_shader_entry,
};
use fandhe_silicon_core::texture::TextureUsage;
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_key::TEXTURE_FORMAT_ROWS;

use super::{
    DRAW_VERTEX_SLOT, check_render_inputs, texture_format_floor, texture_format_min_family,
};

/// 色の添え物の最大数。どの Apple GPU family でも 8。
const MAX_COLOR_ATTACHMENTS: u32 = 8;

/// 記述子から作る作成の計画。`new_render_pipeline` に渡す値を持つ。
#[derive(Debug)]
pub(super) struct RenderDescriptorPlan<'a> {
    /// 頂点の段の入力。
    pub(super) vs: PipelineInput<'a>,
    /// フラグメントの段の入力。
    pub(super) fs: PipelineInput<'a>,
    /// 表に置く配置。描画が必ず使う頂点バッファの slot だけを持つ。
    pub(super) layout: BindingLayout,
    /// 色の添え物 0 の形式。
    pub(super) color_format: PixelFormat,
}

/// 記述子を照らして作成の計画を返す。Metal を呼ばず、状態を変えない。
///
/// 順は、core の検査（出力の有無・色の出力の数と面・入口の名前の NUL）、整数の形式のブレンド、
/// 描画先にできる形式か、受ける値、2 つの段の入力。最初に当たった 1 件を返す。
/// `attachment_level` は、描画先にできない形式のエラーの `actual` に入れる段階を引く。
pub(super) fn render_descriptor_plan<'a>(
    op: &'static str,
    desc: &RenderPipelineDescriptor<'a>,
    own_device_id: u64,
    apple_family: Option<u8>,
    attachment_level: impl Fn(TextureFormat) -> CapabilityLevel,
) -> Result<RenderDescriptorPlan<'a>, ContractError> {
    let unsupported = || ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    };
    let targets = desc.color_targets();

    check_pipeline_outputs(desc.fragment.as_ref(), desc.depth_stencil.as_ref())?;
    check_color_target_formats(targets, MAX_COLOR_ATTACHMENTS)?;
    check_entry_name(desc.vertex.entry_point, ShaderEntryStage::Vertex)?;
    if let Some(fragment) = &desc.fragment {
        check_entry_name(fragment.entry_point, ShaderEntryStage::Fragment)?;
    }

    if targets
        .iter()
        .flatten()
        .any(|t| t.blend.is_some() && is_integer_format(t.format))
    {
        return Err(ContractError::InvalidArgument(
            "color target format is not blendable".to_string(),
        ));
    }

    for target in targets.iter().flatten() {
        if !renderable(target.format, apple_family) {
            let feature = TEXTURE_FORMAT_ROWS
                .iter()
                .flat_map(|row| row.keys)
                .find(|key| key.format == target.format)
                .ok_or_else(unsupported)?
                .key;
            return Err(ContractError::CapabilityInsufficient {
                feature,
                required: CapabilityLevel::S2,
                actual: attachment_level(target.format),
            });
        }
    }

    // 別の device の配置は、ほかの受けない値より先に返す。
    if desc
        .layout
        .is_some_and(|l| l.__backend_device_id() != own_device_id)
    {
        return Err(ContractError::DeviceMismatch);
    }
    let fragment = desc.fragment.as_ref().ok_or_else(unsupported)?;
    let [Some(target)] = targets else {
        return Err(unsupported());
    };
    let color_format = accepted_color_format(target).ok_or_else(unsupported)?;
    if desc.label.is_some()
        || !desc.vertex.buffers.is_empty()
        || desc.depth_stencil.is_some()
        || desc.multiview_mask.is_some()
        || desc.cache.is_some()
        || desc.primitive != PrimitiveState::default()
        || desc.multisample != MultisampleState::default()
    {
        return Err(unsupported());
    }
    let layout = desc.layout.ok_or_else(unsupported)?;
    if layout.bind_group_layouts().iter().any(Option::is_some) || layout.immediate_size() != 0 {
        return Err(unsupported());
    }

    let (Some(vs_entry), Some(fs_entry)) = (desc.vertex.entry_point, fragment.entry_point) else {
        return Err(unsupported());
    };
    let vs = stage_input(&desc.vertex.module, vs_entry).ok_or_else(unsupported)?;
    let fs = stage_input(&fragment.module, fs_entry).ok_or_else(unsupported)?;
    let layout = BindingLayout::new(vec![DRAW_VERTEX_SLOT]);
    check_render_inputs(op, &vs, &fs, &layout.slots)?;
    Ok(RenderDescriptorPlan {
        vs,
        fs,
        layout,
        color_format,
    })
}

/// 入口の名前が指定されていれば、core の名前の検査を通す。
fn check_entry_name(name: Option<&str>, stage: ShaderEntryStage) -> Result<(), ContractError> {
    if let Some(name) = name {
        select_shader_entry("msl", &[ShaderEntry::new(name, stage)], stage, Some(name))?;
    }
    Ok(())
}

/// 整数の形式（名前が `Uint`・`Sint` で終わる値）か。
fn is_integer_format(format: TextureFormat) -> bool {
    use TextureFormat as F;
    matches!(
        format,
        F::R8Uint
            | F::R8Sint
            | F::R16Uint
            | F::R16Sint
            | F::R32Uint
            | F::R32Sint
            | F::R64Uint
            | F::Rg8Uint
            | F::Rg8Sint
            | F::Rg16Uint
            | F::Rg16Sint
            | F::Rg32Uint
            | F::Rg32Sint
            | F::Rgba8Uint
            | F::Rgba8Sint
            | F::Rgba16Uint
            | F::Rgba16Sint
            | F::Rgba32Uint
            | F::Rgba32Sint
            | F::Rgb10a2Uint
    )
}

/// 形式が、捕捉した世代の device で描画先にできるか。テクスチャの作成と同じ表を引く。
fn renderable(format: TextureFormat, apple_family: Option<u8>) -> bool {
    texture_format_floor(format)
        .is_some_and(|(usage, _, _)| usage.contains(TextureUsage::RENDER_ATTACHMENT))
        && apple_family.is_some_and(|family| family >= texture_format_min_family(format))
}

/// 受ける色の出力（ブレンドなし・全チャネル書き込み・3 形式）なら、その画素の形式を返す。
fn accepted_color_format(target: &ColorTargetState) -> Option<PixelFormat> {
    if target.blend.is_some() || target.write_mask != ColorWrites::ALL {
        return None;
    }
    match target.format {
        TextureFormat::Rgba8Unorm => Some(PixelFormat::Rgba8Unorm),
        TextureFormat::Bgra8Unorm => Some(PixelFormat::Bgra8Unorm),
        TextureFormat::Rgba32Float => Some(PixelFormat::Rgba32Float),
        _ => None,
    }
}

/// 記述子の成果物と入口の名前を、作成の入力にする。知らない variant は `None`。
fn stage_input<'a>(
    module: &ShaderModuleSource<'a>,
    entry_point: &'a str,
) -> Option<PipelineInput<'a>> {
    use PipelineInput as P;
    use ShaderModuleSource as S;
    Some(match module.clone() {
        S::Msl { source } => P::Msl {
            source,
            entry_point,
        },
        S::SpirV { words } => P::SpirV { words, entry_point },
        S::CudaC { source } => P::CudaC {
            source,
            entry_point,
        },
        S::Ptx { source } => P::Ptx {
            source,
            entry_point,
        },
        S::Dxil { bytes } => P::Dxil { bytes, entry_point },
        S::Wgsl { source } => P::Wgsl {
            source,
            entry_point,
        },
        S::MslSpecialized {
            source,
            function_constants,
        } => P::MslSpecialized {
            source,
            entry_point,
            function_constants,
        },
        S::MslWithOptions { source, math_mode } => P::MslWithOptions {
            source,
            entry_point,
            math_mode,
        },
        S::MslSpecializedWithOptions {
            source,
            function_constants,
            math_mode,
            float_functions,
        } => P::MslSpecializedWithOptions {
            source,
            entry_point,
            function_constants,
            math_mode,
            float_functions,
        },
        S::CudaCWithOptions { source, options } => P::CudaCWithOptions {
            source,
            entry_point,
            options,
        },
        S::WgslWithOptions { source, options } => P::WgslWithOptions {
            source,
            entry_point,
            options,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend_metal::check_draw_layout;
    use fandhe_silicon_core::binding::{
        BindGroupLayout, BindGroupLayoutDescriptor, PipelineLayout, PipelineLayoutDescriptor,
    };
    use fandhe_silicon_core::graphics::{
        BlendState, CompareFunction, DepthBiasState, DepthStencilState, FragmentState,
        StencilState, VertexState, ViewMask,
    };
    use fandhe_silicon_core::pipeline_cache::PipelineCacheHandle;
    use fandhe_silicon_core::texture_format_key::{
        TEXFORMAT_ASTC_B4X4_UNORM, TEXFORMAT_R8_SNORM, TEXFORMAT_R16_SNORM, TEXFORMAT_R16_UNORM,
        TEXFORMAT_RG16_SNORM, TEXFORMAT_RG16_UNORM, TEXFORMAT_RGBA16_SNORM, TEXFORMAT_RGBA16_UNORM,
    };

    const OP: &str = "create_render_pipeline_with_descriptor";
    const DEVICE: u64 = 7;
    const FAMILY: Option<u8> = Some(9);
    const MSL: ShaderModuleSource<'static> = ShaderModuleSource::Msl { source: "" };

    fn layout_of(device_id: u64, immediate_size: u32) -> PipelineLayout {
        PipelineLayout::__backend_new(
            device_id,
            &PipelineLayoutDescriptor::new(&[], immediate_size),
        )
    }

    fn desc<'a>(
        layout: &'a PipelineLayout,
        targets: &'a [Option<ColorTargetState>],
    ) -> RenderPipelineDescriptor<'a> {
        let mut vertex = VertexState::new(MSL);
        vertex.entry_point = Some("vs");
        let mut fragment = FragmentState::new(MSL);
        fragment.entry_point = Some("fs");
        fragment.targets = targets;
        let mut d = RenderPipelineDescriptor::new(vertex);
        d.fragment = Some(fragment);
        d.layout = Some(layout);
        d
    }

    fn run<'a>(
        d: &RenderPipelineDescriptor<'a>,
        family: Option<u8>,
    ) -> Result<RenderDescriptorPlan<'a>, ContractError> {
        render_descriptor_plan(OP, d, DEVICE, family, |_| CapabilityLevel::Unsupported)
    }

    /// 形式 1 つの色の出力で、正しい記述子を流した結果の拒否。
    fn run_format(format: TextureFormat) -> Result<PixelFormat, ContractError> {
        let layout = layout_of(DEVICE, 0);
        let targets = [Some(ColorTargetState::new(format))];
        run(&desc(&layout, &targets), FAMILY).map(|p| p.color_format)
    }

    fn depth_state() -> DepthStencilState {
        DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::Less),
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        }
    }

    fn unsupported() -> ContractError {
        ContractError::Unsupported {
            op: OP,
            backend: BackendKind::Metal,
        }
    }

    /// 正しい記述子の 1 欄だけを `change` で変えた結果の拒否。
    fn rejected(change: impl FnOnce(&mut RenderPipelineDescriptor<'_>)) -> Option<ContractError> {
        let layout = layout_of(DEVICE, 0);
        let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
        let mut d = desc(&layout, &targets);
        change(&mut d);
        run(&d, FAMILY).err()
    }

    #[test]
    fn three_color_formats_are_planned() {
        for (format, expected) in [
            (TextureFormat::Rgba8Unorm, PixelFormat::Rgba8Unorm),
            (TextureFormat::Bgra8Unorm, PixelFormat::Bgra8Unorm),
            (TextureFormat::Rgba32Float, PixelFormat::Rgba32Float),
        ] {
            let layout = layout_of(DEVICE, 0);
            let targets = [Some(ColorTargetState::new(format))];
            let plan = run(&desc(&layout, &targets), FAMILY).unwrap();
            assert_eq!(plan.color_format, expected);
            assert!(matches!(
                plan.vs,
                PipelineInput::Msl {
                    source: "",
                    entry_point: "vs"
                }
            ));
            assert!(matches!(
                plan.fs,
                PipelineInput::Msl {
                    source: "",
                    entry_point: "fs"
                }
            ));
            assert_eq!(check_draw_layout("draw", &plan.layout.slots, &[]), Ok(()));
        }
    }

    #[test]
    fn msl_variants_are_accepted() {
        use fandhe_silicon_core::execution::{MslFloatFunctions, MslMathMode};
        let source = "";
        let math_mode = MslMathMode::Safe;
        for module in [
            MSL,
            ShaderModuleSource::MslSpecialized {
                source,
                function_constants: &[],
            },
            ShaderModuleSource::MslWithOptions { source, math_mode },
            ShaderModuleSource::MslSpecializedWithOptions {
                source,
                function_constants: &[],
                math_mode,
                float_functions: MslFloatFunctions::Fast,
            },
        ] {
            let error = rejected(|d| d.vertex.module = module.clone());
            assert_eq!(error, None, "{module:?}");
        }
    }

    #[test]
    fn non_msl_modules_return_the_same_error_as_the_existing_entry_points() {
        let msl = PipelineInput::Msl {
            source: "",
            entry_point: "vs",
        };
        for module in [
            ShaderModuleSource::SpirV { words: &[] },
            ShaderModuleSource::CudaC { source: "" },
            ShaderModuleSource::Ptx { source: "" },
            ShaderModuleSource::Dxil { bytes: &[] },
            ShaderModuleSource::Wgsl { source: "" },
            ShaderModuleSource::WgslWithOptions {
                source: "",
                options: Default::default(),
            },
            ShaderModuleSource::CudaCWithOptions {
                source: "",
                options: Default::default(),
            },
        ] {
            let other = stage_input(&module, "vs").unwrap();
            let expected = check_render_inputs(OP, &other, &msl, &[0]).err();
            assert_eq!(rejected(|d| d.vertex.module = module.clone()), expected);

            let other = stage_input(&module, "fs").unwrap();
            let expected = check_render_inputs(OP, &msl, &other, &[0]).err();
            let actual = rejected(|d| {
                d.fragment.as_mut().unwrap().module = module.clone();
            });
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn formats_that_cannot_be_attachments_report_the_format_key() {
        use fandhe_silicon_core::texture_format::{AstcBlock, AstcChannel};
        for (format, key) in [
            (TextureFormat::R8Snorm, TEXFORMAT_R8_SNORM),
            (TextureFormat::R16Unorm, TEXFORMAT_R16_UNORM),
            (TextureFormat::R16Snorm, TEXFORMAT_R16_SNORM),
            (TextureFormat::Rg16Unorm, TEXFORMAT_RG16_UNORM),
            (TextureFormat::Rg16Snorm, TEXFORMAT_RG16_SNORM),
            (TextureFormat::Rgba16Unorm, TEXFORMAT_RGBA16_UNORM),
            (TextureFormat::Rgba16Snorm, TEXFORMAT_RGBA16_SNORM),
            (
                TextureFormat::Astc {
                    block: AstcBlock::B4x4,
                    channel: AstcChannel::Unorm,
                },
                TEXFORMAT_ASTC_B4X4_UNORM,
            ),
        ] {
            assert!(
                matches!(
                    run_format(format),
                    Err(ContractError::CapabilityInsufficient { feature, .. }) if feature == key
                ),
                "{format:?}"
            );
        }
    }

    #[test]
    fn every_color_format_is_planned_unsupported_or_insufficient() {
        for &format in TextureFormat::all() {
            if !format.has_color_aspect() {
                continue;
            }
            let got = run_format(format);
            if matches!(
                format,
                TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm | TextureFormat::Rgba32Float
            ) {
                assert!(got.is_ok(), "{format:?}");
            } else if renderable(format, FAMILY) {
                assert_eq!(got, Err(unsupported()), "{format:?}");
            } else {
                let key = TEXTURE_FORMAT_ROWS
                    .iter()
                    .flat_map(|row| row.keys)
                    .find(|k| k.format == format)
                    .map(|k| k.key);
                assert!(
                    matches!(
                        got,
                        Err(ContractError::CapabilityInsufficient { feature, .. })
                            if Some(feature) == key
                    ),
                    "{format:?}"
                );
            }
        }
    }

    #[test]
    fn a_format_without_a_color_aspect_is_an_invalid_argument() {
        assert!(matches!(
            run_format(TextureFormat::Depth32Float),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn blending_an_integer_format_is_an_invalid_argument() {
        for &format in TextureFormat::all() {
            let name = format!("{format:?}");
            let integer = name.ends_with("Uint") || name.ends_with("Sint");
            assert_eq!(is_integer_format(format), integer, "{format:?}");
            if !integer {
                continue;
            }
            let layout = layout_of(DEVICE, 0);
            let mut target = ColorTargetState::new(format);
            target.blend = Some(BlendState::REPLACE);
            let targets = [Some(target)];
            assert!(
                matches!(
                    run(&desc(&layout, &targets), FAMILY),
                    Err(ContractError::InvalidArgument(_))
                ),
                "{format:?}"
            );
        }
    }

    #[test]
    fn color_target_count_must_be_one() {
        let layout = layout_of(DEVICE, 0);
        let target = Some(ColorTargetState::new(TextureFormat::Rgba8Unorm));
        let nine = vec![target.clone(); 9];
        assert!(matches!(
            run(&desc(&layout, &nine), FAMILY),
            Err(ContractError::InvalidArgument(_))
        ));
        let two = [target.clone(), target];
        for targets in [&[][..], &two[..], &[None][..]] {
            assert_eq!(
                run(&desc(&layout, targets), FAMILY).err(),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn a_missing_fragment_stage_is_rejected() {
        assert!(matches!(
            rejected(|d| d.fragment = None),
            Some(ContractError::InvalidArgument(_))
        ));
        assert_eq!(
            rejected(|d| {
                d.fragment = None;
                d.depth_stencil = Some(depth_state());
            }),
            Some(unsupported())
        );
    }

    #[test]
    fn other_values_are_unsupported() {
        let cache = PipelineCacheHandle::__backend_new(DEVICE, ());
        let changes: [&dyn Fn(&mut RenderPipelineDescriptor<'_>); 4] = [
            &|d| d.primitive.unclipped_depth = true,
            &|d| d.multisample.count = 4,
            &|d| {
                d.depth_stencil = Some(depth_state());
            },
            &|d| d.vertex.buffers = &[None],
        ];
        for change in changes {
            assert_eq!(rejected(|d| change(d)), Some(unsupported()));
        }
        assert_eq!(
            rejected(|d| d.multiview_mask = Some(ViewMask::from_bits(3))),
            Some(unsupported())
        );
        let layout = layout_of(DEVICE, 0);
        let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
        let mut d = desc(&layout, &targets);
        d.cache = Some(&cache);
        assert_eq!(run(&d, FAMILY).err(), Some(unsupported()));

        let mut masked = ColorTargetState::new(TextureFormat::Rgba8Unorm);
        masked.write_mask = ColorWrites::RED;
        let targets = [Some(masked)];
        assert_eq!(
            run(&desc(&layout, &targets), FAMILY).err(),
            Some(unsupported())
        );
    }

    #[test]
    fn the_layout_must_belong_to_the_device_and_have_no_bindings() {
        let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
        let other = layout_of(DEVICE + 1, 0);
        assert_eq!(
            run(&desc(&other, &targets), FAMILY).err(),
            Some(ContractError::DeviceMismatch)
        );
        let mut labelled = desc(&other, &targets);
        labelled.label = Some("name");
        assert_eq!(
            run(&labelled, FAMILY).err(),
            Some(ContractError::DeviceMismatch)
        );
        let group = BindGroupLayout::__backend_new(DEVICE, &BindGroupLayoutDescriptor::new(&[]));
        let groups = [Some(&group)];
        let with_group =
            PipelineLayout::__backend_new(DEVICE, &PipelineLayoutDescriptor::new(&groups, 0));
        for layout in [with_group, layout_of(DEVICE, 4)] {
            assert_eq!(
                run(&desc(&layout, &targets), FAMILY).err(),
                Some(unsupported())
            );
        }
    }

    #[test]
    fn a_nul_in_an_entry_point_name_is_an_invalid_argument() {
        assert!(matches!(
            rejected(|d| d.vertex.entry_point = Some("v\0s")),
            Some(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            rejected(|d| d.fragment.as_mut().unwrap().entry_point = Some("f\0s")),
            Some(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn missing_or_unaccepted_values_are_errors() {
        assert!(rejected(|d| d.layout = None).is_some());
        assert!(rejected(|d| d.vertex.entry_point = None).is_some());
        assert!(rejected(|d| d.fragment.as_mut().unwrap().entry_point = None).is_some());
        assert!(rejected(|d| d.label = Some("name")).is_some());

        let layout = layout_of(DEVICE, 0);
        let mut blended = ColorTargetState::new(TextureFormat::Rgba8Unorm);
        blended.blend = Some(BlendState::REPLACE);
        let targets = [Some(blended)];
        assert!(run(&desc(&layout, &targets), FAMILY).is_err());

        let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
        assert!(run(&desc(&layout, &targets), None).is_err());
    }
}
