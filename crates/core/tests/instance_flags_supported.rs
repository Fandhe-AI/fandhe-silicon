//! 約束を満たせる instance の旗の集合の問合せの、公開のパスからの試験（TASK-1393）。device に触らない。

use std::cell::Cell;

use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::strict_gate::StrictFeatureGate;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 問合せを上書きしない型。機能の問合せは全部 `S6` を返す。
struct Plain;

impl Capabilities for Plain {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::S6
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
}

/// `Counting` が返す集合。
const OFFERED: InstanceFlags = InstanceFlags::DEBUG.union(InstanceFlags::DISCARD_HAL_LABELS);

/// 呼ばれた回数を数え、`OFFERED` を返す型。
struct Counting(Cell<u32>);

impl Capabilities for Counting {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }
    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }
    fn instance_flags_supported(&self) -> InstanceFlags {
        self.0.set(self.0.get() + 1);
        OFFERED
    }
}

/// 既定の本体は、ほかの問合せの段階に依らず空の集合を返す。
#[test]
fn the_default_is_the_empty_set() {
    let dev: &dyn Capabilities = &Plain;
    assert_eq!(dev.instance_flags_supported(), InstanceFlags::empty());
}

/// 機能の絞りは、立てた旗の 256 通りのどれでも、内側の集合をそのまま返す。
#[test]
fn the_strict_gate_forwards_the_set_for_any_flags() {
    for bits in 0..=0xFF {
        let flags = InstanceFlags::from_bits(bits).expect("known bits");
        let gate = StrictFeatureGate::new(Counting(Cell::new(0)), flags);
        assert_eq!(gate.instance_flags_supported(), OFFERED, "{flags:?}");
        assert_eq!(gate.inner().0.get(), 1, "{flags:?}");
    }
}

/// 問合せの失敗の筋書きは、内側を呼ばずに空の集合を返す。ほかの筋書きは内側の集合をそのまま返す。
#[cfg(feature = "fault-injection")]
#[test]
fn the_fault_decorator_empties_the_set_only_when_the_query_fails() {
    use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};

    let fails = FaultInjecting::new(Counting(Cell::new(0)), FaultScript::CapabilityQueryFails);
    assert_eq!(fails.instance_flags_supported(), InstanceFlags::empty());
    assert_eq!(fails.inner().0.get(), 0);

    for script in [
        FaultScript::PassThrough,
        FaultScript::CapabilityInsufficient {
            feature: FeatureId("feature:x"),
            required: CapabilityLevel::S2,
        },
    ] {
        let pass = FaultInjecting::new(Counting(Cell::new(0)), script);
        assert_eq!(pass.instance_flags_supported(), OFFERED);
        assert_eq!(pass.inner().0.get(), 1);
    }
}
