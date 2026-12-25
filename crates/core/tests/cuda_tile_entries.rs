//! CUDA Tile の成果物の入口の有無の問合せの、公開のパスからの試験（TASK-1717）。device に触らない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::cuda_tile::{TileEntry, TileEntryKind};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::strict_gate::StrictFeatureGate;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

const KINDS: [TileEntryKind; 4] = [
    TileEntryKind::TileIr,
    TileEntryKind::TileirasOutput,
    TileEntryKind::CuTilePython,
    TileEntryKind::NvrtcTileCpp,
];

/// `tile_entries` を上書きしない型。ほかの問合せは全部 `S6` を返す。
struct Plain;

impl Capabilities for Plain {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S6
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// 呼ばれた回数を数え、入口が 1 つある行を返す型。
struct Counting(Cell<u32>);

fn offered() -> Vec<TileEntry> {
    let mut row = TileEntry::without_entry(TileEntryKind::NvrtcTileCpp);
    row.query = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    row.architectures = vec![(10, 0), (12, 1)];
    vec![row]
}

impl Capabilities for Counting {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn tile_entries(&self) -> Vec<TileEntry> {
        self.0.set(self.0.get() + 1);
        offered()
    }
}

/// 既定の本体は、4 つの種類を宣言の順に 1 行ずつ、入口が無い値で返す。ほかの問合せの段階には依らない。
#[test]
fn the_default_answers_every_kind_without_an_entry() {
    assert_eq!(TileEntryKind::ALL, KINDS);
    let dev: &dyn Capabilities = &Plain;
    let rows = dev.tile_entries();
    assert_eq!(rows.len(), KINDS.len());
    for (row, kind) in rows.iter().zip(KINDS) {
        assert_eq!(row.kind, kind);
        assert_eq!(
            row.query,
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NoApi),
                evidence: None,
            },
            "{kind:?}"
        );
        assert!(row.architectures.is_empty(), "{kind:?}");
    }
}

/// 旗の有無に関わらず、機能の絞りは内側の行をそのまま返す。
#[test]
fn the_strict_gate_forwards_the_rows() {
    for flags in [
        InstanceFlags::empty(),
        InstanceFlags::STRICT_WEBGPU_COMPLIANCE,
    ] {
        let gate = StrictFeatureGate::new(Counting(Cell::new(0)), flags);
        assert_eq!(gate.tile_entries(), offered(), "{flags:?}");
        assert_eq!(gate.inner().0.get(), 1, "{flags:?}");
    }
}

/// 問合せの失敗の筋書きは、内側を呼ばずに 4 行とも `S0` を返す。ほかの筋書きは内側の行をそのまま返す。
#[cfg(feature = "fault-injection")]
#[test]
fn the_fault_decorator_replaces_the_rows_only_when_the_query_fails() {
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

    let fails = FaultInjecting::new(Counting(Cell::new(0)), FaultScript::CapabilityQueryFails);
    let rows = fails.tile_entries();
    assert_eq!(rows.iter().map(|r| r.kind).collect::<Vec<_>>(), KINDS);
    for row in &rows {
        assert_eq!(
            row.query,
            CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
            "{:?}",
            row.kind
        );
        assert!(row.architectures.is_empty(), "{:?}", row.kind);
    }
    assert_eq!(fails.inner().0.get(), 0);

    for script in [
        FaultScript::PassThrough,
        FaultScript::CapabilityInsufficient {
            feature: FeatureId("feature:x"),
            required: CapabilityLevel::S2,
        },
    ] {
        let pass = FaultInjecting::new(Counting(Cell::new(0)), script);
        assert_eq!(pass.tile_entries(), offered());
        assert_eq!(pass.inner().0.get(), 1);
    }
}
