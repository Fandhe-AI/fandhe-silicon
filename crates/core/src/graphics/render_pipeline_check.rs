//! 描画と mesh のパイプラインの記述子のうち、device に触れずに決まる値を照らす関数（TASK-2260）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。成果物の中身は読まず、入口の一覧は呼び出し側が渡す。

use crate::error::ContractError;
use crate::graphics::{ColorTargetState, DepthStencilState, FragmentState};
use crate::texture_format::TextureFormat;

/// シェーダーの入口の段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShaderEntryStage {
    /// 頂点。
    Vertex,
    /// フラグメント。
    Fragment,
    /// compute。
    Compute,
    /// task。
    Task,
    /// mesh。
    Mesh,
    /// レイの生成。
    RayGeneration,
    /// any hit。
    AnyHit,
    /// closest hit。
    ClosestHit,
    /// miss。
    Miss,
}

impl ShaderEntryStage {
    /// 診断の句に載せる英語の名前。
    fn name(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Compute => "compute",
            Self::Task => "task",
            Self::Mesh => "mesh",
            Self::RayGeneration => "ray_generation",
            Self::AnyHit => "any_hit",
            Self::ClosestHit => "closest_hit",
            Self::Miss => "miss",
        }
    }
}

/// 成果物が持つ入口 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShaderEntry<'a> {
    /// 入口の名前。
    pub name: &'a str,
    /// 入口の段。
    pub stage: ShaderEntryStage,
}

impl<'a> ShaderEntry<'a> {
    /// 名前と段の組を作る。
    #[must_use]
    pub fn new(name: &'a str, stage: ShaderEntryStage) -> Self {
        Self { name, stage }
    }
}

/// 入口の一覧から、求める段の入口を 1 つ選ぶ。
///
/// - `entry_point` が `Some` なら段と名前の組で引き、`None` ならその段の入口がちょうど 1 つのときだけ選ぶ。
/// - 名前に NUL があれば `InvalidArgument`。
/// - 選べなければ `ArtifactRejected`。`kind` は渡した値で、`reason` に渡した名前は載せない。
///
/// ```
/// use fandhe_silicon_core::graphics::{ShaderEntry, ShaderEntryStage, select_shader_entry};
/// let entries = [ShaderEntry::new("main", ShaderEntryStage::Vertex)];
/// let found = select_shader_entry("msl", &entries, ShaderEntryStage::Vertex, None).unwrap();
/// assert_eq!(found.name, "main");
/// assert!(select_shader_entry("msl", &entries, ShaderEntryStage::Fragment, None).is_err());
/// ```
pub fn select_shader_entry<'a>(
    kind: &'static str,
    entries: &[ShaderEntry<'a>],
    stage: ShaderEntryStage,
    entry_point: Option<&str>,
) -> Result<ShaderEntry<'a>, ContractError> {
    let rejected = |reason: String| ContractError::ArtifactRejected { kind, reason };
    let Some(name) = entry_point else {
        let mut in_stage = entries.iter().filter(|e| e.stage == stage);
        let stage = stage.name();
        return match (in_stage.next(), in_stage.next()) {
            (Some(entry), None) => {
                check_entry_point_name(entry.name)?;
                Ok(*entry)
            }
            (None, _) => Err(rejected(format!(
                "no entry point was found for stage {stage}"
            ))),
            (Some(_), Some(_)) => Err(rejected(format!(
                "multiple entry points were found for stage {stage}, but no entry point was specified"
            ))),
        };
    };
    check_entry_point_name(name)?;
    if let Some(entry) = entries.iter().find(|e| e.stage == stage && e.name == name) {
        return Ok(*entry);
    }
    Err(rejected(match entries.iter().find(|e| e.name == name) {
        Some(other) => format!(
            "entry point not found: declared for stage {}, not {}",
            other.stage.name(),
            stage.name()
        ),
        None => "entry point not found".to_string(),
    }))
}

/// 入口の名前に NUL があれば `InvalidArgument`。名前の指定と自動選択の両方の経路で使う。
fn check_entry_point_name(name: &str) -> Result<(), ContractError> {
    if name.contains('\0') {
        return Err(ContractError::InvalidArgument(
            "entry point name contains NUL".to_string(),
        ));
    }
    Ok(())
}

/// 色の出力の並びの長さと形式を照らす。
///
/// - 先に長さ（`None` の枠を含む）を `max_color_attachments` に照らし、次に 0 番から形式を照らす。
/// - 長さが上限を超えるか、色の面を持たない形式があれば `InvalidArgument`。
/// - 形式が描画先にできるかと、ブレンドの能力は照らさない。
pub fn check_color_target_formats(
    targets: &[Option<ColorTargetState>],
    max_color_attachments: u32,
) -> Result<(), ContractError> {
    if !u32::try_from(targets.len()).is_ok_and(|n| n <= max_color_attachments) {
        return Err(ContractError::InvalidArgument(format!(
            "too many color targets: {} > {max_color_attachments}",
            targets.len()
        )));
    }
    for (slot, target) in targets.iter().enumerate() {
        if let Some(target) = target
            && !target.format.has_color_aspect()
        {
            return Err(ContractError::InvalidArgument(format!(
                "color target {slot} has no color aspect: {:?}",
                target.format
            )));
        }
    }
    Ok(())
}

/// パイプラインの色の出力の形式の並びが、描画パスの色の並びと一致するかを照らす。
///
/// 長さ（末尾の `None` も数える）を先に、次に 0 番から枠ごとに照らし、最初の食い違いを
/// `InvalidArgument` で返す。`None` の枠は `None` の枠とだけ一致する。
pub fn check_color_formats_match(
    pipeline: &[Option<TextureFormat>],
    pass: &[Option<TextureFormat>],
) -> Result<(), ContractError> {
    if pipeline.len() != pass.len() {
        return Err(ContractError::InvalidArgument(format!(
            "color target count mismatch: pipeline has {}, render pass has {}",
            pipeline.len(),
            pass.len()
        )));
    }
    match pipeline
        .iter()
        .zip(pass)
        .enumerate()
        .find(|(_, (a, b))| a != b)
    {
        Some((slot, (a, b))) => Err(ContractError::InvalidArgument(format!(
            "color target {slot} mismatch: pipeline has {a:?}, render pass has {b:?}"
        ))),
        None => Ok(()),
    }
}

/// フラグメントの段も深度・ステンシルの状態も無い記述子を `InvalidArgument` で拒む。
pub fn check_pipeline_outputs(
    fragment: Option<&FragmentState<'_>>,
    depth_stencil: Option<&DepthStencilState>,
) -> Result<(), ContractError> {
    if fragment.is_none() && depth_stencil.is_none() {
        return Err(ContractError::InvalidArgument(
            "pipeline has neither a fragment state nor a depth stencil state".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{DepthBiasState, ShaderModuleSource, StencilState};
    use ShaderEntryStage as S;
    use TextureFormat as F;

    fn rejected(reason: &str) -> Result<ShaderEntry<'static>, ContractError> {
        Err(ContractError::ArtifactRejected {
            kind: "msl",
            reason: reason.to_string(),
        })
    }

    fn invalid(message: &str) -> Result<(), ContractError> {
        Err(ContractError::InvalidArgument(message.to_string()))
    }

    const ENTRIES: [ShaderEntry<'static>; 4] = [
        ShaderEntry {
            name: "main",
            stage: S::Vertex,
        },
        ShaderEntry {
            name: "main",
            stage: S::Fragment,
        },
        ShaderEntry {
            name: "a",
            stage: S::Compute,
        },
        ShaderEntry {
            name: "b",
            stage: S::Compute,
        },
    ];

    fn select(stage: S, name: Option<&str>) -> Result<ShaderEntry<'static>, ContractError> {
        select_shader_entry("msl", &ENTRIES, stage, name)
    }

    #[test]
    fn named_entry_is_matched_by_stage_and_name() {
        assert_eq!(select(S::Fragment, Some("main")), Ok(ENTRIES[1]));
        assert_eq!(select(S::Vertex, Some("main")), Ok(ENTRIES[0]));
        assert_eq!(select(S::Compute, Some("b")), Ok(ENTRIES[3]));
    }

    #[test]
    fn missing_name_and_wrong_stage_are_rejected() {
        let not_found = rejected("entry point not found");
        assert_eq!(select(S::Vertex, Some("zzz")), not_found);
        assert_eq!(select(S::Vertex, Some("")), not_found);
        // 宣言が複数あるときは、一覧の最初の段を載せる。
        assert_eq!(
            select(S::Mesh, Some("main")),
            rejected("entry point not found: declared for stage vertex, not mesh")
        );
    }

    #[test]
    fn unnamed_entry_needs_exactly_one_in_stage() {
        assert_eq!(select(S::Vertex, None), Ok(ENTRIES[0]));
        assert_eq!(
            select(S::Task, None),
            rejected("no entry point was found for stage task")
        );
        assert_eq!(
            select(S::Compute, None),
            rejected(
                "multiple entry points were found for stage compute, but no entry point was specified"
            )
        );
    }

    #[test]
    fn kind_is_carried_as_passed() {
        assert!(matches!(
            select_shader_entry("spirv", &[], S::Vertex, None),
            Err(ContractError::ArtifactRejected { kind: "spirv", .. })
        ));
    }

    #[test]
    fn nul_in_name_is_checked_before_the_list() {
        let expected = Err(ContractError::InvalidArgument(
            "entry point name contains NUL".to_string(),
        ));
        assert_eq!(select(S::Vertex, Some("main\0")), expected);
        assert_eq!(
            select_shader_entry("msl", &[], S::Vertex, Some("\0")),
            expected
        );
    }

    #[test]
    fn nul_in_auto_selected_name_is_rejected() {
        let entries = [ShaderEntry::new("main\0", S::Vertex)];
        assert_eq!(
            select_shader_entry("msl", &entries, S::Vertex, None),
            Err(ContractError::InvalidArgument(
                "entry point name contains NUL".to_string(),
            ))
        );
    }

    #[test]
    fn stage_names_appear_in_reasons() {
        let names = [
            (S::Vertex, "vertex"),
            (S::Fragment, "fragment"),
            (S::Compute, "compute"),
            (S::Task, "task"),
            (S::Mesh, "mesh"),
            (S::RayGeneration, "ray_generation"),
            (S::AnyHit, "any_hit"),
            (S::ClosestHit, "closest_hit"),
            (S::Miss, "miss"),
        ];
        for (stage, name) in names {
            assert_eq!(
                select_shader_entry("msl", &[], stage, None),
                rejected(&format!("no entry point was found for stage {name}"))
            );
        }
    }

    #[test]
    fn color_target_count_respects_the_limit() {
        let t = Some(ColorTargetState::new(F::Rgba8Unorm));
        let two = [t.clone(), None];
        assert_eq!(check_color_target_formats(&[], 0), Ok(()));
        assert_eq!(check_color_target_formats(&two, 2), Ok(()));
        assert_eq!(
            check_color_target_formats(&two, 1),
            invalid("too many color targets: 2 > 1")
        );
        assert_eq!(
            check_color_target_formats(&[None], 0),
            invalid("too many color targets: 1 > 0")
        );
        assert_eq!(check_color_target_formats(&[None, None], 2), Ok(()));
    }

    #[test]
    fn color_target_format_needs_a_color_aspect() {
        for format in [F::Depth32Float, F::Stencil8, F::NV12] {
            let targets = [
                Some(ColorTargetState::new(F::Rgba8Unorm)),
                Some(ColorTargetState::new(format)),
            ];
            assert_eq!(
                check_color_target_formats(&targets, 8),
                invalid(&format!("color target 1 has no color aspect: {format:?}"))
            );
            // 長さと形式の両方が誤りなら、長さが先。
            assert_eq!(
                check_color_target_formats(&targets, 1),
                invalid("too many color targets: 2 > 1")
            );
        }
    }

    #[test]
    fn color_formats_must_match_slot_by_slot() {
        let a = Some(F::Rgba8Unorm);
        let b = Some(F::Bgra8Unorm);
        assert_eq!(check_color_formats_match(&[], &[]), Ok(()));
        assert_eq!(check_color_formats_match(&[a, None], &[a, None]), Ok(()));
        assert_eq!(
            check_color_formats_match(&[a], &[a, None]),
            invalid("color target count mismatch: pipeline has 1, render pass has 2")
        );
        assert_eq!(
            check_color_formats_match(&[a, None], &[a]),
            invalid("color target count mismatch: pipeline has 2, render pass has 1")
        );
        let cases = [
            ([a, a], [a, b], 1, a, b),
            ([a, None], [a, b], 1, None, b),
            ([a, b], [a, None], 1, b, None),
            ([a, b], [b, a], 0, a, b),
        ];
        for (pipeline, pass, slot, left, right) in cases {
            assert_eq!(
                check_color_formats_match(&pipeline, &pass),
                invalid(&format!(
                    "color target {slot} mismatch: pipeline has {left:?}, render pass has {right:?}"
                ))
            );
        }
    }

    #[test]
    fn pipeline_needs_fragment_or_depth_stencil() {
        let fragment = FragmentState::new(ShaderModuleSource::Wgsl { source: "" });
        let depth = DepthStencilState {
            format: F::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: None,
            stencil: StencilState::default(),
            bias: DepthBiasState::default(),
        };
        assert_eq!(
            check_pipeline_outputs(None, None),
            invalid("pipeline has neither a fragment state nor a depth stencil state")
        );
        assert_eq!(check_pipeline_outputs(Some(&fragment), None), Ok(()));
        assert_eq!(check_pipeline_outputs(None, Some(&depth)), Ok(()));
        assert_eq!(
            check_pipeline_outputs(Some(&fragment), Some(&depth)),
            Ok(())
        );
    }
}
