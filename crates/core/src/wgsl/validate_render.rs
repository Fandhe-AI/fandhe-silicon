//! 描画の入口点 1 つ分の検証の入口と、検証済みの結果の型（TASK-2975）。
//!
//! 照らす順は compute の検証と同じで、共通の部分は `validate_compute` にある。
//! 失敗と `Debug` に、入口点の名前やソースの断片を載せない。

use super::check::CheckedModule;
use super::override_expressions::resolve_render_override_expressions;
use super::program::EntryProgram;
use super::render_entry::{RenderEntry, RenderStage, resolve_render_entry_located};
use super::validate::ValidationFailure;
use super::validate_compute::{BindingRule, WgslBinding, validate_selected_entry};
use crate::capability::{BackendKind, Capabilities};
use crate::execution::PipelineConstant;

/// 検証を通った描画の入口点（頂点かフラグメント）。
///
/// 外から構造体式では作れない。[`validate_render_stage`] が返す。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::wgsl::ValidatedRenderStage;
/// let _ = ValidatedRenderStage {};
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct ValidatedRenderStage {
    entry: RenderEntry,
    program: EntryProgram,
}

impl ValidatedRenderStage {
    /// 入口点の名前（ソースの関数名）。
    pub fn entry_point(&self) -> &str {
        self.entry.name()
    }

    /// 入口点の段。
    pub fn stage(&self) -> RenderStage {
        self.entry.stage()
    }

    /// 変換の材料。
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "read only by unit tests in this crate")
    )]
    pub(super) fn program(&self) -> &EntryProgram {
        &self.program
    }
}

impl std::fmt::Debug for ValidatedRenderStage {
    /// 名前を出さない（段だけ）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidatedRenderStage")
            .field("stage", &self.stage())
            .finish_non_exhaustive()
    }
}

/// 信頼しない WGSL のソースを、描画の入口点 1 つ分だけ検証する。
///
/// 照らす順は [`validate_compute`](super::validate_compute) と同じで、`@workgroup_size` の上限だけが無い。
/// `entry_point` が `None` のときは、その段の入口点がちょうど 1 つのときだけ選ぶ
/// （[`resolve_render_entry`](super::resolve_render_entry) と同じ）。
/// 最初の 1 件で止め、誤りの種類は次のとおり。
/// 名前に NUL があれば `InvalidArgument`。`stage` が mesh、または `backend` が CUDA なら、
/// 入口点を選べた直後に診断の無い `Unsupported`。ほかの拒否は `ArtifactRejected`。
/// 入口点から届く `@group`・`@binding` つきの `var` は、`bindings` の集合に入っていなければならない。
/// 集合の並びと重複は結果に効かず、届かない `var` と集合だけにある組は拒否しない。
///
/// ```
/// use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// use fandhe_silicon_core::wgsl::{RenderStage, validate_render_stage};
/// # struct Open;
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: u64::MAX,
/// #     max_dispatch_dims: [u32::MAX; 3],
/// #     max_texture_size: u32::MAX,
/// # };
/// # impl Capabilities for Open {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel { CapabilityLevel::S2 }
/// #     fn limits(&self) -> &LimitsTable { &LIMITS }
/// # }
/// let source = "@vertex fn v() -> @builtin(position) vec4<f32> { return vec4<f32>(); }";
/// let run = |stage| {
///     validate_render_stage(source, stage, None, &[], &[], &Open, BackendKind::Vulkan)
/// };
/// assert_eq!(run(RenderStage::Vertex).unwrap().entry_point(), "v");
/// assert!(run(RenderStage::Fragment).is_err());
/// ```
pub fn validate_render_stage<C: Capabilities + ?Sized>(
    source: &str,
    stage: RenderStage,
    entry_point: Option<&str>,
    bindings: &[WgslBinding],
    constants: &[PipelineConstant<'_>],
    capabilities: &C,
    backend: BackendKind,
) -> Result<ValidatedRenderStage, ValidationFailure> {
    let select = |module: &CheckedModule| {
        let entry = resolve_render_entry_located(module, stage, entry_point)?;
        if stage == RenderStage::Mesh || backend == BackendKind::Cuda {
            return Err(ValidationFailure::unsupported("create_pipeline", backend));
        }
        let evaluation = resolve_render_override_expressions(module, &entry, constants)
            .map_err(|e| ValidationFailure::rejection(e, None))?;
        let declaration = entry.declaration();
        Ok((entry, declaration, evaluation))
    };
    let (entry, checked) = validate_selected_entry(
        source,
        entry_point,
        select,
        BindingRule::Set(bindings),
        capabilities,
    )?;
    Ok(ValidatedRenderStage {
        entry,
        program: checked.program,
    })
}

#[cfg(test)]
mod tests {
    use super::super::ast::Declaration;
    use super::*;
    use crate::capability::{CapabilityLevel, FeatureId, LimitsTable};
    use crate::execution::{FunctionConstantValue, PipelineConstantKey};
    use crate::wgsl::OverrideValue;

    struct Open;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: u64::MAX,
        max_dispatch_dims: [u32::MAX; 3],
        max_texture_size: u32::MAX,
    };

    impl Capabilities for Open {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    /// 宣言の添字の並びを、ソースの名前の並びにする。
    fn names<'m>(program: &'m EntryProgram, declarations: &[u32]) -> Vec<&'m str> {
        let (unit, source, _) = program.module.parts();
        declarations
            .iter()
            .filter_map(|&d| unit.declarations.get(d as usize))
            .filter_map(|d| match d {
                Declaration::Function(f) => f.name.text(source),
                Declaration::Variable(v) => v.name.text(source),
                _ => None,
            })
            .collect()
    }

    // TASK-2975: 変換の材料は、選んだ入口点から届くものだけを持つ。
    #[test]
    fn program_holds_what_the_selected_entry_reaches() {
        let source = "override a: f32;\noverride b: f32;\n\
            @group(0) @binding(0) var<uniform> u: vec4<f32>;\n\
            @group(0) @binding(1) var<uniform> w: vec4<f32>;\n\
            fn helper() -> vec4<f32> { return w * b; }\n\
            @fragment fn other() -> @location(0) vec4<f32> { return u * a; }\n\
            @fragment fn picked() -> @location(0) vec4<f32> { return helper(); }";
        let constants = [PipelineConstant {
            key: PipelineConstantKey::Name("b"),
            value: FunctionConstantValue::F32(2.0),
        }];
        let done = validate_render_stage(
            source,
            RenderStage::Fragment,
            Some("picked"),
            &[WgslBinding::new(0, 1)],
            &constants,
            &Open,
            BackendKind::Metal,
        )
        .unwrap();
        let program = done.program();
        assert_eq!(names(program, &[program.entry]), ["picked"]);
        assert_eq!(names(program, &program.functions), ["helper", "picked"]);
        assert_eq!(names(program, &program.variables), ["w"]);
        let values: Vec<_> = program
            .evaluation
            .overrides()
            .iter()
            .map(|(index, value)| (index.get(), *value))
            .collect();
        assert!(matches!(values[..], [(1, OverrideValue::F32(v))] if v == 2.0));
    }
}
