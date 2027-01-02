//! パイプライン生成の入力の種類の型と、背後実装ごとの受け付ける種類の表（TASK-1706）。
//!
//! [`PipelineInputKind`] は [`PipelineInput`] の variant と 1 対 1 で、宣言の順も同じ。
//! [`accepted_pipeline_inputs`] は背後実装ごとの表を値で返し、失敗しない。

use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::execution::PipelineInput;

/// 入力の種類。[`PipelineInput`] の variant と 1 対 1 で、宣言の順も同じ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PipelineInputKind {
    /// `PipelineInput::Msl`。
    Msl,
    /// `PipelineInput::SpirV`。
    SpirV,
    /// `PipelineInput::CudaC`。
    CudaC,
    /// `PipelineInput::Ptx`。
    Ptx,
    /// `PipelineInput::Dxil`。
    Dxil,
    /// `PipelineInput::Wgsl`。
    Wgsl,
    /// `PipelineInput::MslSpecialized`。
    MslSpecialized,
    /// `PipelineInput::MslWithOptions`。
    MslWithOptions,
    /// `PipelineInput::MslSpecializedWithOptions`。
    MslSpecializedWithOptions,
    /// `PipelineInput::CudaCWithOptions`。
    CudaCWithOptions,
    /// `PipelineInput::WgslWithOptions`。
    WgslWithOptions,
    /// `PipelineInput::Metallib`。
    Metallib,
}

impl PipelineInputKind {
    /// 宣言の順の全種類。
    pub(crate) const ALL: [Self; 12] = [
        Self::Msl,
        Self::SpirV,
        Self::CudaC,
        Self::Ptx,
        Self::Dxil,
        Self::Wgsl,
        Self::MslSpecialized,
        Self::MslWithOptions,
        Self::MslSpecializedWithOptions,
        Self::CudaCWithOptions,
        Self::WgslWithOptions,
        Self::Metallib,
    ];

    /// 集合の中のビット。12 種で `u32` の幅に収まる。
    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

impl PipelineInput<'_> {
    /// 入力の種類を返す。ソース・語の列・バイト列・入口名は読まない。
    ///
    /// ```
    /// use fandhe_silicon_core::execution::PipelineInput;
    /// use fandhe_silicon_core::pipeline_input_kind::PipelineInputKind;
    ///
    /// let input = PipelineInput::Ptx { source: "", entry_point: "main" };
    /// assert_eq!(input.kind(), PipelineInputKind::Ptx);
    /// ```
    pub const fn kind(&self) -> PipelineInputKind {
        match self {
            PipelineInput::Msl { .. } => PipelineInputKind::Msl,
            PipelineInput::SpirV { .. } => PipelineInputKind::SpirV,
            PipelineInput::CudaC { .. } => PipelineInputKind::CudaC,
            PipelineInput::Ptx { .. } => PipelineInputKind::Ptx,
            PipelineInput::Dxil { .. } => PipelineInputKind::Dxil,
            PipelineInput::Wgsl { .. } => PipelineInputKind::Wgsl,
            PipelineInput::MslSpecialized { .. } => PipelineInputKind::MslSpecialized,
            PipelineInput::MslWithOptions { .. } => PipelineInputKind::MslWithOptions,
            PipelineInput::MslSpecializedWithOptions { .. } => {
                PipelineInputKind::MslSpecializedWithOptions
            }
            PipelineInput::CudaCWithOptions { .. } => PipelineInputKind::CudaCWithOptions,
            PipelineInput::WgslWithOptions { .. } => PipelineInputKind::WgslWithOptions,
            PipelineInput::Metallib { .. } => PipelineInputKind::Metallib,
        }
    }
}

/// 入力の種類の集合。`new` は空で、`with` で足す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineInputKinds {
    bits: u32,
}

impl PipelineInputKinds {
    /// 空の集合。
    pub const fn new() -> Self {
        Self { bits: 0 }
    }

    /// 全種類を含む集合。`PipelineInputKind::ALL` から作るので、種類を足すと追従する。
    #[cfg(feature = "test-support")]
    pub(crate) const fn all() -> Self {
        let mut set = Self::new();
        let mut i = 0;
        while i < PipelineInputKind::ALL.len() {
            set = set.with(PipelineInputKind::ALL[i]);
            i += 1;
        }
        set
    }

    /// `kind` を足した集合を返す。足してある種類を足しても変わらない。
    pub const fn with(self, kind: PipelineInputKind) -> Self {
        Self {
            bits: self.bits | kind.bit(),
        }
    }

    /// `kind` を含むか。
    pub const fn contains(self, kind: PipelineInputKind) -> bool {
        self.bits & kind.bit() != 0
    }

    /// 空か。
    pub const fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// 含む種類を宣言の順に返す。
    pub fn iter(self) -> impl Iterator<Item = PipelineInputKind> {
        PipelineInputKind::ALL
            .into_iter()
            .filter(move |kind| self.contains(*kind))
    }
}

impl Default for PipelineInputKinds {
    fn default() -> Self {
        Self::new()
    }
}

/// 背後実装が受け付ける入力の種類の表。失敗しない。
///
/// ```
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::pipeline_input_kind::{
///     PipelineInputKind, accepted_pipeline_inputs,
/// };
///
/// assert!(accepted_pipeline_inputs(BackendKind::Cuda).contains(PipelineInputKind::Ptx));
/// assert!(accepted_pipeline_inputs(BackendKind::Vulkan).is_empty());
/// ```
pub const fn accepted_pipeline_inputs(backend: BackendKind) -> PipelineInputKinds {
    match backend {
        BackendKind::Metal => PipelineInputKinds::new()
            .with(PipelineInputKind::Msl)
            .with(PipelineInputKind::Wgsl)
            .with(PipelineInputKind::MslSpecialized)
            .with(PipelineInputKind::MslWithOptions)
            .with(PipelineInputKind::MslSpecializedWithOptions)
            .with(PipelineInputKind::Metallib),
        BackendKind::Cuda => PipelineInputKinds::new()
            .with(PipelineInputKind::CudaC)
            .with(PipelineInputKind::Ptx)
            .with(PipelineInputKind::Wgsl)
            .with(PipelineInputKind::CudaCWithOptions),
        BackendKind::Vulkan => PipelineInputKinds::new(),
        BackendKind::Dx12Compute => PipelineInputKinds::new(),
        BackendKind::Gl => PipelineInputKinds::new(),
    }
}

/// 表に無い種類の入力を拒む関門。ソース・語の列・バイト列・入口名は読まない。
///
/// 表が含む種類は `Ok(())`。含まない `Wgsl`・`WgslWithOptions` は `Unsupported`、ほかは `ArtifactRejected`
/// （`kind` は `"unsupported-input"`）。`reason` に種類と背後実装の名前だけを載せる。
#[doc(hidden)]
pub fn __backend_check_pipeline_input(
    backend: BackendKind,
    input: &PipelineInput<'_>,
) -> Result<(), ContractError> {
    let kind = input.kind();
    let accepted = accepted_pipeline_inputs(backend);
    if accepted.contains(kind) {
        return Ok(());
    }
    if matches!(
        kind,
        PipelineInputKind::Wgsl | PipelineInputKind::WgslWithOptions
    ) {
        return Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend,
        });
    }
    let tail = if accepted.is_empty() {
        "it accepts no inputs".to_string()
    } else {
        let names: Vec<String> = accepted.iter().map(|k| format!("{k:?}")).collect();
        format!("accepted inputs are {}", names.join(", "))
    };
    Err(ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason: format!(
            "pipeline input {kind:?} is not accepted by the {backend:?} backend; {tail}"
        ),
    })
}
