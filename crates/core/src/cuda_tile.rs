//! CUDA Tile の成果物の入口の種類と、入口の有無の問合せの行の型（TASK-1717）。
//!
//! 行を返す口は [`Capabilities::tile_entries`](crate::capability::Capabilities::tile_entries)。

use crate::capability::{CapabilityLevel, CapabilityQuery};
use crate::error::UnsupportedReason;

/// 入口が受け付ける成果物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TileEntryKind {
    /// Tile IR。
    TileIr,
    /// `tileiras` の出力。
    TileirasOutput,
    /// cuTile Python DSL で作った成果物。
    CuTilePython,
    /// NVRTC でコンパイルする CUDA Tile C++。
    NvrtcTileCpp,
}

impl TileEntryKind {
    /// 宣言の順の全種類。
    pub const ALL: &'static [Self] = &[
        Self::TileIr,
        Self::TileirasOutput,
        Self::CuTilePython,
        Self::NvrtcTileCpp,
    ];
}

/// 入口の種類 1 つの問合せの行。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TileEntry {
    /// 入口の種類。
    pub kind: TileEntryKind,
    /// 段階・理由・根拠。
    pub query: CapabilityQuery,
    /// 入口が対象にする compute capability の major と minor の組。入口が無ければ空。
    pub architectures: Vec<(u32, u32)>,
}

impl TileEntry {
    /// 入口が無い種類の行を作る。段階は `Unsupported`、理由は `NoApi`、根拠は無し、対象は空。
    ///
    /// ```
    /// use fandhe_silicon_core::capability::CapabilityLevel;
    /// use fandhe_silicon_core::cuda_tile::{TileEntry, TileEntryKind};
    /// use fandhe_silicon_core::error::UnsupportedReason;
    ///
    /// let row = TileEntry::without_entry(TileEntryKind::TileIr);
    /// assert_eq!(row.query.level, CapabilityLevel::Unsupported);
    /// assert_eq!(row.query.unsupported_reason, Some(UnsupportedReason::NoApi));
    /// assert!(row.architectures.is_empty());
    /// ```
    pub fn without_entry(kind: TileEntryKind) -> Self {
        Self {
            kind,
            query: CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NoApi),
                evidence: None,
            },
            architectures: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::pipeline_input_kind::PipelineInputKind;

    /// パイプラインの入力の種類に CUDA Tile の成果物が無い間だけ、既定の行が正しい。
    #[test]
    fn no_pipeline_input_takes_a_tile_artifact() {
        for kind in PipelineInputKind::ALL {
            let name = format!("{kind:?}").to_lowercase();
            assert!(!name.contains("tile"), "{name}");
        }
    }
}
