//! GL の adapter の列挙（TASK-2596 のポインタ）。
//!
//! GL の部品は、GL を呼べる印を作る口を 1 つ、共有所有で持つ。列挙はその口から印を作って `GL_VERSION` を読み、
//! 版の下限を満たすときだけ adapter を 1 つ返す。adapter は部品を共有所有で持つので、adapter が在る間は口も在る。
//! context と、それを current にする排他は口の側が持ち、列挙では作らない。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::sync::Arc;

use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, PowerPreference};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceRequest};
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};

use super::gl::{Current, StringName};
use super::version::meets_minimum;
use crate::instance::part::{AdapterPart, BackendPart, PartContext};

/// GL の adapter の上限の表。どの欄も 0。
const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// device の作成の失敗の理由。
const NO_DEVICE: &str = "GL device creation is not provided";

/// GL を呼べる印を作る口。context と、それを current にする排他を持つ側が実装する。
pub(super) trait MarkSource: Send + Sync {
    /// context をこのスレッドで current にして印を作る。
    ///
    /// 失敗は理由の文字列で、機材の識別子を載せない。
    fn mark(&self) -> Result<Current<'_>, String>;
}

/// GL の背後実装の部品。
pub(super) struct GlPart {
    source: Arc<dyn MarkSource>,
}

impl GlPart {
    /// 印を作る口から部品を作る。
    pub(super) fn new(source: Arc<dyn MarkSource>) -> Self {
        Self { source }
    }

    /// 版の下限を満たせば adapter を 1 つ返し、満たさないか版を読めなければ `None`。
    ///
    /// 印は版を読む間だけ持つ。印を作れないときは、口の理由を返す。
    fn adapter(self: Arc<Self>) -> Result<Option<Arc<GlAdapter>>, String> {
        let version = self.source.mark()?.string(StringName::Version);
        Ok(meets_minimum(version.as_deref()).then(|| {
            Arc::new(GlAdapter {
                info: AdapterInfo::new(BackendKind::Gl, DeviceType::Other),
                part: self,
            })
        }))
    }
}

impl BackendPart for GlPart {
    fn adapters(self: Arc<Self>) -> Result<Vec<Arc<dyn AdapterPart>>, String> {
        let adapter = self.adapter()?;
        Ok(adapter
            .into_iter()
            .map(|adapter| adapter as Arc<dyn AdapterPart>)
            .collect())
    }
}

/// GL の adapter。機能はどれも対応しないと答え、device は作れない。
struct GlAdapter {
    info: AdapterInfo,
    /// 部品と、その口を生かす。
    part: Arc<GlPart>,
}

impl Capabilities for GlAdapter {
    fn query(&self, _: FeatureId) -> CapabilityLevel {
        CapabilityLevel::Unsupported
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    // 理由を持たない `Unsupported` からは、形式と鍵ごとの表が「対応しない」を作れない。
    fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
        CapabilityQuery {
            level: self.query(feature),
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    }
}

impl AdapterPart for GlAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn fits(&self, _: PowerPreference) -> bool {
        false
    }

    fn create_device(
        &self,
        _: DeviceRequest,
        _: PartContext,
    ) -> Result<Box<dyn Device>, ContractError> {
        Err(ContractError::DeviceUnavailable(NO_DEVICE.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::capability::KeyList;
    use fandhe_silicon_core::compute_extension::{
        MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
    };
    use fandhe_silicon_core::device::{DeviceOwnership, Profile};
    use fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
    use fandhe_silicon_core::instance::MemoryBudgetThresholds;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::limit_value::XLIMIT_SIMD_WIDTH;
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::super::checks::{Row, assert_calls};
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;

    const MAKE_CURRENT: Call = Call::Egl(EglCall::MakeCurrent);
    const GET_STRING: Call = Call::Gl(GlCall::GetString);

    fn marks(simulation: Simulation, version: Option<&'static str>) -> Arc<SimulatedMarks> {
        Arc::new(SimulatedMarks {
            simulation,
            values: GlValues {
                version,
                ..SAMPLE.gl
            },
        })
    }

    fn part(source: &Arc<SimulatedMarks>) -> Arc<GlPart> {
        Arc::new(GlPart::new(Arc::clone(source) as Arc<dyn MarkSource>))
    }

    /// `source` の部品が 1 回の列挙で返す adapter の数。
    fn count(source: &Arc<SimulatedMarks>) -> Result<usize, String> {
        part(source).adapters().map(|adapters| adapters.len())
    }

    // GL-4
    #[test]
    fn an_adapter_is_listed_only_at_or_above_the_minimum_version() {
        for (version, listed) in [
            (Some("3.2.0"), 0),
            (Some("3.3.0"), 1),
            (Some("OpenGL ES 2.0"), 0),
            (Some("OpenGL ES 3.0"), 1),
            (Some("unknown"), 0),
            (None, 0),
        ] {
            let source = marks(Simulation::new(), version);
            assert_eq!(count(&source), Ok(listed), "{version:?}");
            assert_calls(
                &source.simulation.log(),
                &[
                    Row::passes(MAKE_CURRENT, ""),
                    Row::passes(GET_STRING, "Version"),
                ],
            );
        }
    }

    #[test]
    fn a_failed_version_query_lists_nothing() {
        let simulation = Simulation::new().failing(GET_STRING, When::Always, 0x0502);
        let source = marks(simulation, SAMPLE.gl.version);
        assert_eq!(count(&source), Ok(0));
        assert_eq!(source.simulation.unused_failures(), []);
    }

    #[test]
    fn a_missing_mark_is_a_failure_and_not_an_empty_list() {
        let simulation = Simulation::new().failing(MAKE_CURRENT, When::Always, 0x3009);
        let source = marks(simulation, SAMPLE.gl.version);
        assert_eq!(
            count(&source),
            Err("simulated eglMakeCurrent failed: 0x3009".to_owned())
        );
        assert_calls(&source.simulation.log(), &[Row::fails(MAKE_CURRENT, "")]);
    }

    // GL-4
    #[test]
    fn listed_adapters_share_one_part_and_keep_its_source_alive() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let part = part(&source);
        let first = Arc::clone(&part).adapter().unwrap().unwrap();
        let second = Arc::clone(&part).adapter().unwrap().unwrap();
        assert!(Arc::ptr_eq(&first.part, &part));
        assert!(Arc::ptr_eq(&second.part, &part));
        // この試験と部品の 2 つだけが口を持つ。
        assert_eq!(Arc::strong_count(&source), 2);

        let alive = Arc::downgrade(&source);
        drop((source, part, first));
        assert!(alive.upgrade().is_some());
        drop(second);
        assert!(alive.upgrade().is_none());
    }

    // GL-1
    #[test]
    fn the_adapter_belongs_to_gl() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        assert_eq!(
            *adapter.info(),
            AdapterInfo::new(BackendKind::Gl, DeviceType::Other)
        );
    }

    #[test]
    fn the_adapter_answers_that_nothing_is_supported() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        let unsupported = CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        };
        let key = FEATURE_SHADER_F16;
        assert_eq!(adapter.query(key), CapabilityLevel::Unsupported);
        assert_eq!(adapter.query_ex(key), unsupported);
        assert!(
            adapter
                .query_list(KeyList::Features)
                .iter()
                .all(|(_, row)| *row == unsupported)
        );
        assert_eq!(adapter.query_entries(key).key_query(), unsupported);
        assert_eq!(
            adapter
                .texture_format_features(TextureFormat::Rgba8Unorm)
                .format_query(),
            unsupported
        );
        let combination = SyncCombination {
            operation: SyncOperation::Barrier,
            scope: MemoryScope::Workgroup,
            order: MemoryOrder::AcqRel,
        };
        assert_eq!(
            adapter.query_sync_combination(combination).level,
            CapabilityLevel::Unsupported
        );
        assert_eq!(
            adapter.query_value(XLIMIT_SIMD_WIDTH).query().level,
            CapabilityLevel::Unsupported
        );
        assert_eq!(adapter.query_value(XLIMIT_SIMD_WIDTH).value(), None);
        assert_eq!(
            *adapter.limits(),
            LimitsTable {
                max_buffer_bytes: 0,
                max_dispatch_dims: [0, 0, 0],
                max_texture_size: 0,
            }
        );
    }

    #[test]
    fn the_adapter_fits_no_preference_and_creates_no_device() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        for preference in [PowerPreference::LowPower, PowerPreference::HighPerformance] {
            assert!(!adapter.fits(preference), "{preference:?}");
        }
        let request = DeviceRequest {
            backend: BackendKind::Gl,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let context = PartContext {
            flags: InstanceFlags::empty(),
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
        };
        assert_eq!(
            adapter.create_device(request, context).map(|_| ()),
            Err(ContractError::DeviceUnavailable(NO_DEVICE.to_owned()))
        );
    }
}
