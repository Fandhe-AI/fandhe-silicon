//! 宣言の型・アドレス空間・テクスチャ型の受理の判定（TASK-1625）。feature `wgsl` の裏。
//!
//! 入力は型の名前や数値型・空間・ステージの組と、`enable` の宣言の集合・能力。
//! 名前解決も型検査もせず、状態・ファイル・背後実装に触れない純粋関数で、panic しない。
//! 能力は、宣言・ステージ・型・アクセスの規則を全部通った後にだけ問い合わせる。

use super::acceptance::{
    AccessMode, AddressSpace, EnabledExtensions, Rule, WgslScalar, capability_insufficient,
    missing_declaration, not_recognized, rule_violation,
};
use super::extensions::{first_satisfied, level_text};
use crate::binding::ShaderStageSet;
use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::satisfies;
use crate::compile_diagnostic::DiagnosticLocation;
use crate::downlevel_key::{DOWNLEVEL_CUBE_ARRAY_TEXTURES, DOWNLEVEL_FRAGMENT_WRITABLE_STORAGE};
use crate::error::ContractError;
use crate::feature_key::{
    FEATURE_BGRA8UNORM_STORAGE, FEATURE_EXPERIMENTAL_MESH_SHADER,
    FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN, FEATURE_EXPERIMENTAL_RAY_QUERY,
    FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES, FEATURE_EXTERNAL_TEXTURE, FEATURE_IMMEDIATES,
    FEATURE_SHADER_F16, FEATURE_SHADER_F64, FEATURE_SHADER_I16, FEATURE_SHADER_INT64,
    FEATURE_TEXTURE_ATOMIC, FEATURE_TEXTURE_FORMAT_16BIT_NORM, FEATURE_TEXTURE_INT64_ATOMIC,
    FEATURE_VERTEX_WRITABLE_STORAGE,
};
use crate::texture::StorageTextureAccess;
use crate::texture_format::TextureFormat;
use crate::texture_format_features::TextureFormatFeature;

const ENABLE_F16: &str = "f16";
const ENABLE_INT16: &str = "wgpu_int16";
const ENABLE_RAY_QUERY: &str = "wgpu_ray_query";
const ENABLE_RAY_TRACING: &str = "wgpu_ray_tracing_pipeline";
const ENABLE_RAY_VERTEX: &str = "wgpu_ray_query_vertex_return";
const ENABLE_MESH: &str = "wgpu_mesh_shader";

/// 書き込める storage を見せるための鍵。頂点・fragment の順。
const WRITE_KEYS: &[(ShaderStageSet, FeatureId)] = &[
    (ShaderStageSet::VERTEX, FEATURE_VERTEX_WRITABLE_STORAGE),
    (
        ShaderStageSet::FRAGMENT,
        DOWNLEVEL_FRAGMENT_WRITABLE_STORAGE,
    ),
];

/// storage texture の形式の綴りと形式。41 個だけ。
static STORAGE_FORMATS: [(&str, TextureFormat); 41] = [
    ("r8unorm", TextureFormat::R8Unorm),
    ("r8snorm", TextureFormat::R8Snorm),
    ("r8uint", TextureFormat::R8Uint),
    ("r8sint", TextureFormat::R8Sint),
    ("r16unorm", TextureFormat::R16Unorm),
    ("r16snorm", TextureFormat::R16Snorm),
    ("r16uint", TextureFormat::R16Uint),
    ("r16sint", TextureFormat::R16Sint),
    ("r16float", TextureFormat::R16Float),
    ("rg8unorm", TextureFormat::Rg8Unorm),
    ("rg8snorm", TextureFormat::Rg8Snorm),
    ("rg8uint", TextureFormat::Rg8Uint),
    ("rg8sint", TextureFormat::Rg8Sint),
    ("r32uint", TextureFormat::R32Uint),
    ("r32sint", TextureFormat::R32Sint),
    ("r32float", TextureFormat::R32Float),
    ("rg16unorm", TextureFormat::Rg16Unorm),
    ("rg16snorm", TextureFormat::Rg16Snorm),
    ("rg16uint", TextureFormat::Rg16Uint),
    ("rg16sint", TextureFormat::Rg16Sint),
    ("rg16float", TextureFormat::Rg16Float),
    ("rgba8unorm", TextureFormat::Rgba8Unorm),
    ("rgba8snorm", TextureFormat::Rgba8Snorm),
    ("rgba8uint", TextureFormat::Rgba8Uint),
    ("rgba8sint", TextureFormat::Rgba8Sint),
    ("rgb10a2uint", TextureFormat::Rgb10a2Uint),
    ("rgb10a2unorm", TextureFormat::Rgb10a2Unorm),
    ("rg11b10ufloat", TextureFormat::Rg11b10Ufloat),
    ("r64uint", TextureFormat::R64Uint),
    ("rg32uint", TextureFormat::Rg32Uint),
    ("rg32sint", TextureFormat::Rg32Sint),
    ("rg32float", TextureFormat::Rg32Float),
    ("rgba16unorm", TextureFormat::Rgba16Unorm),
    ("rgba16snorm", TextureFormat::Rgba16Snorm),
    ("rgba16uint", TextureFormat::Rgba16Uint),
    ("rgba16sint", TextureFormat::Rgba16Sint),
    ("rgba16float", TextureFormat::Rgba16Float),
    ("rgba32uint", TextureFormat::Rgba32Uint),
    ("rgba32sint", TextureFormat::Rgba32Sint),
    ("rgba32float", TextureFormat::Rgba32Float),
    ("bgra8unorm", TextureFormat::Bgra8Unorm),
];

/// storage texture の型の名前。
const STORAGE_TEXTURE_NAMES: [&str; 4] = [
    "texture_storage_1d",
    "texture_storage_2d",
    "texture_storage_2d_array",
    "texture_storage_3d",
];

/// storage ではないテクスチャ型の名前と要る機能。
const PLAIN_TEXTURES: [(&str, Option<FeatureId>); 13] = [
    ("texture_1d", None),
    ("texture_2d", None),
    ("texture_2d_array", None),
    ("texture_3d", None),
    ("texture_cube", None),
    ("texture_multisampled_2d", None),
    ("texture_depth_2d", None),
    ("texture_depth_2d_array", None),
    ("texture_depth_cube", None),
    ("texture_depth_multisampled_2d", None),
    ("texture_cube_array", Some(DOWNLEVEL_CUBE_ARRAY_TEXTURES)),
    (
        "texture_depth_cube_array",
        Some(DOWNLEVEL_CUBE_ARRAY_TEXTURES),
    ),
    ("texture_external", Some(FEATURE_EXTERNAL_TEXTURE)),
];

fn compute_stages() -> ShaderStageSet {
    ShaderStageSet::COMPUTE | ShaderStageSet::TASK | ShaderStageSet::MESH
}

fn task_payload_stages() -> ShaderStageSet {
    ShaderStageSet::TASK | ShaderStageSet::MESH
}

fn ray_payload_stages() -> ShaderStageSet {
    ShaderStageSet::RAY_GENERATION | ShaderStageSet::CLOSEST_HIT | ShaderStageSet::MISS
}

fn incoming_ray_payload_stages() -> ShaderStageSet {
    ShaderStageSet::ANY_HIT | ShaderStageSet::CLOSEST_HIT | ShaderStageSet::MISS
}

/// 宣言のどれか 1 つがあるか。
fn declared_any(enabled: &EnabledExtensions, names: &[&str]) -> bool {
    names.iter().any(|n| enabled.contains(n))
}

/// 書き込みの鍵を、`stages` に含まれる段の分だけ順に照らす。空の `stages` では引かない。
fn write_keys<C: Capabilities + ?Sized>(stages: ShaderStageSet, caps: &C) -> Result<(), String> {
    for (stage, feature) in WRITE_KEYS {
        if stages.contains(*stage) {
            first_satisfied(std::slice::from_ref(feature), caps)?;
        }
    }
    Ok(())
}

/// 数値型の宣言・空間の規則・能力を受理表に照らす。
///
/// 照らす順は、宣言、空間の規則、能力。`f16` は `enable f16`、`i16`・`u16` は `enable wgpu_int16` を要る。
/// `bool` は空間が `Uniform`・`Storage`・`Immediate` のとき、`f16`・`i16`・`u16` は
/// 空間が `Immediate` のとき拒む。`space` は変数の型の中のときだけ渡す。
/// 最初に外れた 1 件だけを返す。能力は、それより前の規則を全部通った後にだけ問い合わせる。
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
/// use fandhe_silicon_core::wgsl::{EnabledExtensions, WgslScalar, check_scalar_type, parse_source};
///
/// let source = "enable f16;";
/// let unit = parse_source(source).unwrap();
/// let enabled = EnabledExtensions::from_unit(&unit, source);
/// assert!(check_scalar_type(WgslScalar::F16, None, &enabled, None, &Caps).is_ok());
/// let none = EnabledExtensions::default();
/// assert!(check_scalar_type(WgslScalar::F16, None, &none, None, &Caps).is_err());
/// ```
pub fn check_scalar_type<C: Capabilities + ?Sized>(
    scalar: WgslScalar,
    space: Option<AddressSpace>,
    enabled: &EnabledExtensions,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let word = scalar.name();
    let (declaration, key): (Option<&'static str>, Option<FeatureId>) = match scalar {
        WgslScalar::F16 => (Some(ENABLE_F16), Some(FEATURE_SHADER_F16)),
        WgslScalar::I16 | WgslScalar::U16 => (Some(ENABLE_INT16), Some(FEATURE_SHADER_I16)),
        WgslScalar::F64 => (None, Some(FEATURE_SHADER_F64)),
        WgslScalar::I64 | WgslScalar::U64 => (None, Some(FEATURE_SHADER_INT64)),
        _ => (None, None),
    };
    if let Some(name) = declaration
        && !enabled.contains(name)
    {
        return Err(missing_declaration(word, &[name], location));
    }
    let space_rejects = match scalar {
        WgslScalar::Bool => matches!(
            space,
            Some(AddressSpace::Uniform | AddressSpace::Storage(_) | AddressSpace::Immediate)
        ),
        WgslScalar::F16 | WgslScalar::I16 | WgslScalar::U16 => {
            matches!(space, Some(AddressSpace::Immediate))
        }
        _ => false,
    };
    if space_rejects {
        return Err(rule_violation(word, Rule::AddressSpace, location));
    }
    if let Some(feature) = key {
        first_satisfied(&[feature], caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    Ok(())
}

/// 不透明な型（サンプラー・加速構造・レイクエリ）の名前を宣言と能力に照らす。
///
/// 名前は `sampler`・`sampler_comparison`・`acceleration_structure`・`ray_query` だけを受ける。
/// 照らす順は、名前、宣言、型の規則、能力。`vertex_return` が真のときは、
/// レイの 2 つに `enable wgpu_ray_query_vertex_return` と対応する機能を加えて要り、
/// サンプラーは `operand` で拒む。`acceleration_structure` は `wgpu_ray_query` か
/// `wgpu_ray_tracing_pipeline` のどれか 1 つの宣言と、対応する機能のどれか 1 つを要る。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
pub fn check_opaque_type<C: Capabilities + ?Sized>(
    name: &str,
    vertex_return: bool,
    enabled: &EnabledExtensions,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let (word, base): (&'static str, &'static str) = match (name, vertex_return) {
        ("sampler", false) => ("sampler", "sampler"),
        ("sampler", true) => ("sampler<vertex_return>", "sampler"),
        ("sampler_comparison", false) => ("sampler_comparison", "sampler_comparison"),
        ("sampler_comparison", true) => ("sampler_comparison<vertex_return>", "sampler_comparison"),
        ("acceleration_structure", false) => ("acceleration_structure", "acceleration_structure"),
        ("acceleration_structure", true) => (
            "acceleration_structure<vertex_return>",
            "acceleration_structure",
        ),
        ("ray_query", false) => ("ray_query", "ray_query"),
        ("ray_query", true) => ("ray_query<vertex_return>", "ray_query"),
        _ => return Err(not_recognized(name, location)),
    };
    let is_ray = base == "acceleration_structure" || base == "ray_query";
    if base == "acceleration_structure"
        && !declared_any(enabled, &[ENABLE_RAY_QUERY, ENABLE_RAY_TRACING])
    {
        return Err(missing_declaration(
            word,
            &[ENABLE_RAY_QUERY, ENABLE_RAY_TRACING],
            location,
        ));
    }
    if base == "ray_query" && !enabled.contains(ENABLE_RAY_QUERY) {
        return Err(missing_declaration(word, &[ENABLE_RAY_QUERY], location));
    }
    if is_ray && vertex_return && !enabled.contains(ENABLE_RAY_VERTEX) {
        return Err(missing_declaration(word, &[ENABLE_RAY_VERTEX], location));
    }
    if !is_ray && vertex_return {
        return Err(rule_violation(word, Rule::Operand, location));
    }
    if base == "acceleration_structure" {
        first_satisfied(
            &[
                FEATURE_EXPERIMENTAL_RAY_QUERY,
                FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES,
            ],
            caps,
        )
        .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    if base == "ray_query" {
        first_satisfied(&[FEATURE_EXPERIMENTAL_RAY_QUERY], caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    if is_ray && vertex_return {
        first_satisfied(&[FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN], caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    Ok(())
}

/// アドレス空間の使われ方を宣言・ステージ・アクセス・能力に照らす。
///
/// 照らす順は、宣言、ステージ、アクセス、能力。`stages` は空でなければ、全部の段が空間の許す段に
/// 入るときだけ通る。`writes` は書き込みを含む使われ方のとき真にする。
/// `Storage(Write)` は常に `access mode` で拒む。`Uniform`・`Storage(Read)`・`Immediate` は
/// `writes` が真のとき、`TaskPayload` は `stages` が mesh を含み `writes` が真のとき `access mode` で拒む。
/// `Storage(ReadWrite)` は `writes` に依らず、`stages` が頂点・fragment を含めば、
/// その順に書き込みの機能を要る。空の `stages` ではステージの規則と書き込みの機能を引かない。
/// 最初に外れた 1 件だけを返し、能力は、それより前の規則を全部通った後にだけ問い合わせる。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まり、語は `Storage(..)` のどれも `storage`。
pub fn check_address_space<C: Capabilities + ?Sized>(
    space: AddressSpace,
    stages: ShaderStageSet,
    writes: bool,
    enabled: &EnabledExtensions,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let word = space.name();
    let declaration = match space {
        AddressSpace::TaskPayload => Some(ENABLE_MESH),
        AddressSpace::RayPayload | AddressSpace::IncomingRayPayload => Some(ENABLE_RAY_TRACING),
        _ => None,
    };
    if let Some(name) = declaration
        && !enabled.contains(name)
    {
        return Err(missing_declaration(word, &[name], location));
    }
    let allowed = match space {
        AddressSpace::Workgroup => Some(compute_stages()),
        AddressSpace::TaskPayload => Some(task_payload_stages()),
        AddressSpace::RayPayload => Some(ray_payload_stages()),
        AddressSpace::IncomingRayPayload => Some(incoming_ray_payload_stages()),
        _ => None,
    };
    if let Some(allowed) = allowed
        && !stages.is_empty()
        && !allowed.contains(stages)
    {
        return Err(rule_violation(word, Rule::Stage, location));
    }
    let write_rejected = match space {
        AddressSpace::Storage(AccessMode::Write) => true,
        AddressSpace::Uniform
        | AddressSpace::Storage(AccessMode::Read)
        | AddressSpace::Immediate => writes,
        AddressSpace::TaskPayload => writes && stages.contains(ShaderStageSet::MESH),
        _ => false,
    };
    if write_rejected {
        return Err(rule_violation(word, Rule::AccessMode, location));
    }
    let key = match space {
        AddressSpace::Immediate => Some(FEATURE_IMMEDIATES),
        AddressSpace::TaskPayload => Some(FEATURE_EXPERIMENTAL_MESH_SHADER),
        AddressSpace::RayPayload | AddressSpace::IncomingRayPayload => {
            Some(FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES)
        }
        _ => None,
    };
    if let Some(feature) = key {
        first_satisfied(&[feature], caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    if space == AddressSpace::Storage(AccessMode::ReadWrite) {
        write_keys(stages, caps).map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    Ok(())
}

/// テクスチャ型の名前を能力に照らす。
///
/// 名前は storage ではない 13 個と storage の 4 個の計 17 個を受け、ほかは表に無い名前として拒む。
/// storage の 4 個は `check_storage_texture_type` で照らすので、ここでは `operand` で拒む。
/// cube array の 2 個は `downlevel:CUBE_ARRAY_TEXTURES`、`texture_external` は `EXTERNAL_TEXTURE` を要る。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
pub fn check_texture_type<C: Capabilities + ?Sized>(
    name: &str,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    if let Some(word) = STORAGE_TEXTURE_NAMES.iter().copied().find(|n| *n == name) {
        return Err(rule_violation(word, Rule::Operand, location));
    }
    let Some((word, key)) = PLAIN_TEXTURES.iter().copied().find(|(n, _)| *n == name) else {
        return Err(not_recognized(name, location));
    };
    if let Some(feature) = key {
        first_satisfied(&[feature], caps)
            .map_err(|seen| capability_insufficient(word, &seen, location))?;
    }
    Ok(())
}

/// storage texture の形式の綴りから形式を引く。
///
/// 41 個の綴りだけを受け、大文字と小文字を区別する完全一致。ほかは `None`。
///
/// ```
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::wgsl::storage_texel_format;
///
/// assert_eq!(storage_texel_format("rgba8unorm"), Some(TextureFormat::Rgba8Unorm));
/// assert_eq!(storage_texel_format("rgba8unorm-srgb"), None);
/// ```
pub fn storage_texel_format(name: &str) -> Option<TextureFormat> {
    STORAGE_FORMATS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, f)| *f)
}

fn storage_format_name(format: TextureFormat) -> Option<&'static str> {
    STORAGE_FORMATS
        .iter()
        .find(|(_, f)| *f == format)
        .map(|(n, _)| *n)
}

fn access_name(access: StorageTextureAccess) -> &'static str {
    match access {
        StorageTextureAccess::ReadOnly => "read",
        StorageTextureAccess::WriteOnly => "write",
        StorageTextureAccess::ReadWrite => "read_write",
        StorageTextureAccess::Atomic => "atomic",
    }
}

fn access_feature(access: StorageTextureAccess) -> (TextureFormatFeature, &'static str) {
    match access {
        StorageTextureAccess::ReadOnly => {
            (TextureFormatFeature::StorageReadOnly, "StorageReadOnly")
        }
        StorageTextureAccess::WriteOnly => {
            (TextureFormatFeature::StorageWriteOnly, "StorageWriteOnly")
        }
        StorageTextureAccess::ReadWrite => {
            (TextureFormatFeature::StorageReadWrite, "StorageReadWrite")
        }
        StorageTextureAccess::Atomic => (TextureFormatFeature::StorageAtomic, "StorageAtomic"),
    }
}

/// storage texture の型を形式・アクセス・ステージ・能力に照らす。
///
/// 名前は storage の 4 個だけを受け、ほかは表に無い名前として拒む。形式が 41 個に入らなければ
/// `operand` で拒む。能力は、形式の機能、`Atomic` の機能（`R64Uint` では引かない）、書き込みの機能
/// （`ReadOnly` と空の `stages` では引かない。頂点、fragment の順）、形式ごとの値の順に照らす。
/// 形式ごとの値は `Capabilities::texture_format_features` を 1 回だけ呼び、アクセスに対応する要素が
/// `S2` 以上のときだけ通る。値を返さない device ではどの組も拒む。
/// 能力の拒否の語は `<名前><<形式の綴り>, <アクセスの綴り>>` の形になる。`requires` の宣言は見ない。
///
/// # Errors
///
/// 拒否は `ContractError::ArtifactRejected`（`kind` は `"wgsl"`）で返す。
/// `reason` は位置があれば `<行>:<列>: ` で始まる。
pub fn check_storage_texture_type<C: Capabilities + ?Sized>(
    name: &str,
    format: TextureFormat,
    access: StorageTextureAccess,
    stages: ShaderStageSet,
    location: Option<DiagnosticLocation>,
    caps: &C,
) -> Result<(), ContractError> {
    let Some(type_name) = STORAGE_TEXTURE_NAMES.iter().copied().find(|n| *n == name) else {
        return Err(not_recognized(name, location));
    };
    let Some(format_name) = storage_format_name(format) else {
        return Err(rule_violation(type_name, Rule::Operand, location));
    };
    let word = format!("{type_name}<{format_name}, {}>", access_name(access));
    let insufficient = |seen: String| capability_insufficient(&word, &seen, location);
    let format_key = match format {
        TextureFormat::R16Unorm
        | TextureFormat::R16Snorm
        | TextureFormat::Rg16Unorm
        | TextureFormat::Rg16Snorm
        | TextureFormat::Rgba16Unorm
        | TextureFormat::Rgba16Snorm => Some(FEATURE_TEXTURE_FORMAT_16BIT_NORM),
        TextureFormat::Bgra8Unorm => Some(FEATURE_BGRA8UNORM_STORAGE),
        TextureFormat::R64Uint => Some(FEATURE_TEXTURE_INT64_ATOMIC),
        _ => None,
    };
    if let Some(feature) = format_key {
        first_satisfied(&[feature], caps).map_err(insufficient)?;
    }
    if access == StorageTextureAccess::Atomic && format != TextureFormat::R64Uint {
        first_satisfied(&[FEATURE_TEXTURE_ATOMIC], caps).map_err(insufficient)?;
    }
    if access != StorageTextureAccess::ReadOnly {
        write_keys(stages, caps).map_err(insufficient)?;
    }
    let (element, element_name) = access_feature(access);
    let query = caps.texture_format_features(format).feature(element);
    if !satisfies(query.level, CapabilityLevel::S2) {
        return Err(insufficient(format!(
            "{element_name}={}",
            level_text(&query)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{CapabilityQuery, LimitsTable};
    use crate::texture_format_features::TextureFormatFeatures;
    use crate::wgsl::parse_source;
    use std::cell::Cell;

    /// シェーダーの格納形式の名前の表と、`to_storage_format` が値を返す形式は同じ集合（TASK-2401 のポインタ）。
    #[test]
    fn storage_format_table_matches_to_storage_format() {
        for &format in TextureFormat::all() {
            assert_eq!(
                storage_format_name(format).is_some(),
                format.to_storage_format().is_some(),
                "{format:?}"
            );
        }
    }

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 0,
        max_dispatch_dims: [0, 0, 0],
        max_texture_size: 0,
    };

    /// 全部 `S2` を返し、`off` の鍵と形式ごとの値だけを外せる能力。問合せの回数を数える。
    struct Caps {
        off: Vec<FeatureId>,
        elements: bool,
        queries: Cell<u32>,
        element_calls: Cell<u32>,
    }

    impl Caps {
        fn new() -> Self {
            Self {
                off: Vec::new(),
                elements: true,
                queries: Cell::new(0),
                element_calls: Cell::new(0),
            }
        }

        fn without(key: FeatureId) -> Self {
            Self {
                off: vec![key],
                ..Self::new()
            }
        }
    }

    fn s2() -> CapabilityQuery {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: None,
        }
    }

    impl Capabilities for Caps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.queries.set(self.queries.get() + 1);
            if self.off.contains(&feature) {
                CapabilityLevel::S0
            } else {
                CapabilityLevel::S2
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn texture_format_features(&self, _: TextureFormat) -> TextureFormatFeatures {
            self.element_calls.set(self.element_calls.get() + 1);
            if !self.elements {
                return TextureFormatFeatures::capture_failed();
            }
            let all = [
                (TextureFormatFeature::UsageStorageBinding, s2()),
                (TextureFormatFeature::StorageReadOnly, s2()),
                (TextureFormatFeature::StorageWriteOnly, s2()),
                (TextureFormatFeature::StorageReadWrite, s2()),
                (TextureFormatFeature::StorageAtomic, s2()),
                (TextureFormatFeature::UsageStorageAtomic, s2()),
            ];
            TextureFormatFeatures::new(s2(), &all).unwrap()
        }
    }

    fn reason(error: ContractError) -> String {
        match error {
            ContractError::ArtifactRejected { reason, .. } => reason,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn enabled(source: &str) -> EnabledExtensions {
        EnabledExtensions::from_unit(&parse_source(source).unwrap(), source)
    }

    // TASK-1625
    #[test]
    fn storage_formats_map_to_variants() {
        let expected = [
            ("r8unorm", TextureFormat::R8Unorm),
            ("r16unorm", TextureFormat::R16Unorm),
            ("r16float", TextureFormat::R16Float),
            ("rg11b10ufloat", TextureFormat::Rg11b10Ufloat),
            ("r64uint", TextureFormat::R64Uint),
            ("rgba32float", TextureFormat::Rgba32Float),
            ("bgra8unorm", TextureFormat::Bgra8Unorm),
        ];
        for (name, format) in expected {
            assert_eq!(storage_texel_format(name), Some(format), "{name}");
        }
        for (name, format) in STORAGE_FORMATS {
            assert_eq!(storage_texel_format(name), Some(format), "{name}");
        }
        for (i, (name, _)) in STORAGE_FORMATS.iter().enumerate() {
            assert!(!STORAGE_FORMATS[..i].iter().any(|(n, _)| n == name));
        }
        for name in ["rgba8unorm-srgb", "RGBA8UNORM", "depth32float", ""] {
            assert_eq!(storage_texel_format(name), None, "{name:?}");
        }
    }

    // TASK-1625
    #[test]
    fn texture_types_are_seventeen() {
        let caps = Caps::new();
        for (name, _) in PLAIN_TEXTURES {
            assert!(check_texture_type(name, None, &caps).is_ok(), "{name}");
            let e = check_storage_texture_type(
                name,
                TextureFormat::Rgba8Unorm,
                StorageTextureAccess::WriteOnly,
                ShaderStageSet::COMPUTE,
                None,
                &caps,
            );
            assert!(reason(e.unwrap_err()).contains("not recognized"), "{name}");
        }
        for name in STORAGE_TEXTURE_NAMES {
            let r = reason(check_texture_type(name, None, &caps).unwrap_err());
            assert!(r.ends_with(&format!("{name}: operand")), "{r}");
        }
        assert_eq!(PLAIN_TEXTURES.len() + STORAGE_TEXTURE_NAMES.len(), 17);
        let r = reason(check_texture_type("texture_4d", None, &caps).unwrap_err());
        assert!(r.contains("not recognized"));
    }

    // TASK-1625
    #[test]
    fn texture_type_capabilities() {
        let cube = Caps::without(DOWNLEVEL_CUBE_ARRAY_TEXTURES);
        let r = reason(check_texture_type("texture_cube_array", None, &cube).unwrap_err());
        assert!(r.contains("downlevel:CUBE_ARRAY_TEXTURES=S0"), "{r}");
        assert!(check_texture_type("texture_cube", None, &cube).is_ok());
        let external = Caps::without(FEATURE_EXTERNAL_TEXTURE);
        let r = reason(check_texture_type("texture_external", None, &external).unwrap_err());
        assert!(r.contains("EXTERNAL_TEXTURE=S0"), "{r}");
    }

    // TASK-1625
    #[test]
    fn ray_payload_spaces() {
        let caps = Caps::new();
        let none = EnabledExtensions::default();
        let rt = enabled("enable wgpu_ray_tracing_pipeline;");
        let rgen = ShaderStageSet::RAY_GENERATION;
        let any_hit = ShaderStageSet::ANY_HIT;
        let hit = ShaderStageSet::CLOSEST_HIT;
        for space in [AddressSpace::RayPayload, AddressSpace::IncomingRayPayload] {
            let r = reason(check_address_space(space, hit, false, &none, None, &caps).unwrap_err());
            assert!(r.contains("enable wgpu_ray_tracing_pipeline"), "{r}");
            let off = Caps::without(FEATURE_EXPERIMENTAL_RAY_TRACING_PIPELINES);
            let r = reason(check_address_space(space, hit, false, &rt, None, &off).unwrap_err());
            assert!(r.contains("EXPERIMENTAL_RAY_TRACING_PIPELINES=S0"), "{r}");
            assert!(
                check_address_space(space, ShaderStageSet::NONE, false, &rt, None, &caps).is_ok()
            );
        }
        let check = |space, stages| check_address_space(space, stages, false, &rt, None, &caps);
        assert!(check(AddressSpace::RayPayload, rgen).is_ok());
        let r = reason(check(AddressSpace::RayPayload, any_hit).unwrap_err());
        assert!(r.ends_with("ray_payload: stage"), "{r}");
        assert!(check(AddressSpace::IncomingRayPayload, any_hit).is_ok());
        let r = reason(check(AddressSpace::IncomingRayPayload, rgen).unwrap_err());
        assert!(r.ends_with("incoming_ray_payload: stage"), "{r}");
    }

    // TASK-1625
    #[test]
    fn scalar_and_format_capabilities() {
        let none = EnabledExtensions::default();
        let off = Caps::without(FEATURE_SHADER_F64);
        let r = reason(check_scalar_type(WgslScalar::F64, None, &none, None, &off).unwrap_err());
        assert!(r.contains("f64") && r.contains("SHADER_F64=S0"), "{r}");
        assert!(check_scalar_type(WgslScalar::F64, None, &none, None, &Caps::new()).is_ok());
        let cs = ShaderStageSet::COMPUTE;
        for (format, key, text) in [
            (
                TextureFormat::Bgra8Unorm,
                FEATURE_BGRA8UNORM_STORAGE,
                "BGRA8UNORM_STORAGE=S0",
            ),
            (
                TextureFormat::R64Uint,
                FEATURE_TEXTURE_INT64_ATOMIC,
                "TEXTURE_INT64_ATOMIC=S0",
            ),
        ] {
            let caps = Caps::without(key);
            let r = reason(
                check_storage_texture_type(
                    "texture_storage_2d",
                    format,
                    StorageTextureAccess::ReadOnly,
                    cs,
                    None,
                    &caps,
                )
                .unwrap_err(),
            );
            assert!(r.contains(text), "{r}");
            assert_eq!(caps.element_calls.get(), 0);
            let ok = Caps::new();
            assert!(
                check_storage_texture_type(
                    "texture_storage_2d",
                    format,
                    StorageTextureAccess::ReadOnly,
                    cs,
                    None,
                    &ok,
                )
                .is_ok()
            );
        }
    }

    // TASK-1625
    #[test]
    fn scalar_rules_run_before_capability() {
        let caps = Caps::new();
        let none = EnabledExtensions::default();
        let r = reason(check_scalar_type(WgslScalar::F16, None, &none, None, &caps).unwrap_err());
        assert!(r.ends_with("f16: enable f16"), "{r}");
        assert_eq!(caps.queries.get(), 0);
        let f16 = enabled("enable f16;");
        let imm = Some(AddressSpace::Immediate);
        let r = reason(check_scalar_type(WgslScalar::F16, imm, &f16, None, &caps).unwrap_err());
        assert!(r.ends_with("f16: address space"), "{r}");
        assert_eq!(caps.queries.get(), 0);
        let uniform = Some(AddressSpace::Uniform);
        assert!(check_scalar_type(WgslScalar::Bool, uniform, &none, None, &caps).is_err());
        assert!(check_scalar_type(WgslScalar::Bool, None, &none, None, &caps).is_ok());
        let off = Caps::without(FEATURE_SHADER_INT64);
        let r = reason(check_scalar_type(WgslScalar::U64, None, &none, None, &off).unwrap_err());
        assert!(r.ends_with("u64: SHADER_INT64=S0"), "{r}");
        let int16 = enabled("enable wgpu_int16;");
        assert!(check_scalar_type(WgslScalar::U16, None, &int16, None, &caps).is_ok());
    }

    // TASK-1625
    #[test]
    fn opaque_types() {
        let caps = Caps::new();
        let none = EnabledExtensions::default();
        for name in ["sampler", "sampler_comparison"] {
            assert!(check_opaque_type(name, false, &none, None, &caps).is_ok());
            let r = reason(check_opaque_type(name, true, &none, None, &caps).unwrap_err());
            assert!(
                r.ends_with(&format!("{name}<vertex_return>: operand")),
                "{r}"
            );
        }
        let r = reason(check_opaque_type("ray_query", false, &none, None, &caps).unwrap_err());
        assert!(r.ends_with("ray_query: enable wgpu_ray_query"), "{r}");
        let r = reason(check_opaque_type("buffer", false, &none, None, &caps).unwrap_err());
        assert!(r.contains("not recognized"));
        let r = reason(
            check_opaque_type("acceleration_structure", false, &none, None, &caps).unwrap_err(),
        );
        assert!(
            r.contains("wgpu_ray_query or wgpu_ray_tracing_pipeline"),
            "{r}"
        );
        let rq = enabled("enable wgpu_ray_query;");
        assert!(check_opaque_type("acceleration_structure", false, &rq, None, &caps).is_ok());
        let r = reason(check_opaque_type("ray_query", true, &rq, None, &caps).unwrap_err());
        assert!(r.contains("ray_query<vertex_return>: enable wgpu_ray_query_vertex_return"));
        let both = enabled("enable wgpu_ray_query, wgpu_ray_query_vertex_return;");
        let off = Caps::without(FEATURE_EXPERIMENTAL_RAY_HIT_VERTEX_RETURN);
        let r = reason(check_opaque_type("ray_query", true, &both, None, &off).unwrap_err());
        assert!(r.contains("EXPERIMENTAL_RAY_HIT_VERTEX_RETURN=S0"), "{r}");
        assert!(check_opaque_type("ray_query", true, &both, None, &caps).is_ok());
    }

    // TASK-1625
    #[test]
    fn address_space_rules() {
        let caps = Caps::new();
        let none = EnabledExtensions::default();
        let cs = ShaderStageSet::COMPUTE;
        let vs = ShaderStageSet::VERTEX;
        let check =
            |space, stages, writes| check_address_space(space, stages, writes, &none, None, &caps);
        assert!(check(AddressSpace::Workgroup, cs, true).is_ok());
        let r = reason(check(AddressSpace::Workgroup, vs, false).unwrap_err());
        assert!(r.ends_with("workgroup: stage"), "{r}");
        assert!(check(AddressSpace::Workgroup, ShaderStageSet::NONE, false).is_ok());
        let r = reason(check(AddressSpace::Storage(AccessMode::Write), cs, false).unwrap_err());
        assert!(r.ends_with("storage: access mode"), "{r}");
        for space in [
            AddressSpace::Uniform,
            AddressSpace::Storage(AccessMode::Read),
            AddressSpace::Immediate,
        ] {
            assert!(check(space, cs, false).is_ok());
            assert!(check(space, cs, true).is_err());
        }
        let r = reason(check(AddressSpace::TaskPayload, ShaderStageSet::TASK, false).unwrap_err());
        assert!(r.ends_with("task_payload: enable wgpu_mesh_shader"), "{r}");
        let mesh = enabled("enable wgpu_mesh_shader;");
        let task = |stages, writes| {
            check_address_space(
                AddressSpace::TaskPayload,
                stages,
                writes,
                &mesh,
                None,
                &caps,
            )
        };
        assert!(task(ShaderStageSet::TASK, true).is_ok());
        assert!(task(ShaderStageSet::MESH, false).is_ok());
        assert!(task(ShaderStageSet::MESH, true).is_err());
        assert!(task(ShaderStageSet::COMPUTE, false).is_err());
    }

    // TASK-1625
    #[test]
    fn read_write_storage_needs_write_keys() {
        let none = EnabledExtensions::default();
        let rw = AddressSpace::Storage(AccessMode::ReadWrite);
        let stages = ShaderStageSet::VERTEX | ShaderStageSet::FRAGMENT;
        let vertex_off = Caps::without(FEATURE_VERTEX_WRITABLE_STORAGE);
        let r =
            reason(check_address_space(rw, stages, false, &none, None, &vertex_off).unwrap_err());
        assert!(r.contains("VERTEX_WRITABLE_STORAGE=S0"), "{r}");
        let both_off = Caps {
            off: vec![
                FEATURE_VERTEX_WRITABLE_STORAGE,
                DOWNLEVEL_FRAGMENT_WRITABLE_STORAGE,
            ],
            ..Caps::new()
        };
        let r = reason(check_address_space(rw, stages, true, &none, None, &both_off).unwrap_err());
        assert!(r.contains("VERTEX_WRITABLE_STORAGE"), "{r}");
        let frag_only = ShaderStageSet::FRAGMENT;
        assert!(check_address_space(rw, frag_only, true, &none, None, &vertex_off).is_ok());
        let compute = ShaderStageSet::COMPUTE;
        assert!(check_address_space(rw, compute, true, &none, None, &both_off).is_ok());
        assert!(
            check_address_space(rw, ShaderStageSet::NONE, true, &none, None, &both_off).is_ok()
        );
    }

    // TASK-1625
    #[test]
    fn storage_texture_order_and_words() {
        let cs = ShaderStageSet::COMPUTE;
        let check = |format, access, stages, caps: &Caps| {
            check_storage_texture_type("texture_storage_2d", format, access, stages, None, caps)
        };
        let ok = Caps::new();
        assert!(
            check(
                TextureFormat::Rgba8Unorm,
                StorageTextureAccess::ReadWrite,
                cs,
                &ok
            )
            .is_ok()
        );
        assert_eq!(ok.element_calls.get(), 1);
        let r = reason(
            check(
                TextureFormat::Rgba8UnormSrgb,
                StorageTextureAccess::WriteOnly,
                cs,
                &ok,
            )
            .unwrap_err(),
        );
        assert!(r.ends_with("texture_storage_2d: operand"), "{r}");
        assert_eq!(ok.element_calls.get(), 1);
        let norm = Caps::without(FEATURE_TEXTURE_FORMAT_16BIT_NORM);
        let r = reason(
            check(
                TextureFormat::R16Unorm,
                StorageTextureAccess::ReadOnly,
                cs,
                &norm,
            )
            .unwrap_err(),
        );
        assert!(
            r.ends_with("texture_storage_2d<r16unorm, read>: TEXTURE_FORMAT_16BIT_NORM=S0"),
            "{r}"
        );
        assert_eq!(norm.element_calls.get(), 0);
        let atomic = Caps::without(FEATURE_TEXTURE_ATOMIC);
        assert!(
            check(
                TextureFormat::R32Uint,
                StorageTextureAccess::Atomic,
                cs,
                &atomic
            )
            .is_err()
        );
        assert!(
            check(
                TextureFormat::R64Uint,
                StorageTextureAccess::Atomic,
                cs,
                &atomic
            )
            .is_ok()
        );
        let write = Caps::without(FEATURE_VERTEX_WRITABLE_STORAGE);
        let vs = ShaderStageSet::VERTEX;
        assert!(
            check(
                TextureFormat::R32Uint,
                StorageTextureAccess::WriteOnly,
                vs,
                &write
            )
            .is_err()
        );
        assert!(
            check(
                TextureFormat::R32Uint,
                StorageTextureAccess::ReadOnly,
                vs,
                &write
            )
            .is_ok()
        );
        let none = Caps {
            elements: false,
            ..Caps::new()
        };
        let r = reason(
            check(
                TextureFormat::R32Uint,
                StorageTextureAccess::ReadWrite,
                cs,
                &none,
            )
            .unwrap_err(),
        );
        assert!(
            r.ends_with("texture_storage_2d<r32uint, read_write>: StorageReadWrite=S0"),
            "{r}"
        );
    }
}
