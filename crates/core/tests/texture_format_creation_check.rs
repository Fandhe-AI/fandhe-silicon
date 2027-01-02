//! 形式ごとの能力の値とテクスチャの作成の結果を照らす検査の試験（TASK-1948）。
//!
//! 公開のパスだけを使う。プロセスの環境は読まず、設定は `RunSetting::from_lookup` へ渡す。

use std::cell::{Cell, RefCell};
use std::ffi::OsString;

use fandhe_silicon_core::capability::{
    Capabilities, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
use fandhe_silicon_core::test_frame::{
    COMBINATION_ENV, Declaration, Label, MachineCombination, NotRunReason, RunResult, RunSetting,
    Subject, Verdict, judge,
};
use fandhe_silicon_core::texture::{
    ExternalTexture, ExternalTextureDescriptor, TextureDescriptor, TextureDimension, TextureExtent,
    TextureHandle, TextureOps, TextureUsage, TextureView, TextureViewDescriptor,
    validate_texture_capabilities, validate_texture_descriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use fandhe_silicon_core::texture_format_features::{TextureFormatFeature, TextureFormatFeatures};
use fandhe_silicon_core::texture_format_key::{TEXTURE_FORMAT_ROWS, TextureFormatRow};
use fandhe_silicon_core::texture_format_query_check::{
    TextureFormatCreateViolation, check_texture_format_creation,
};

const LEVELS: [CapabilityLevel; 8] = [
    CapabilityLevel::S0,
    CapabilityLevel::S1,
    CapabilityLevel::S2,
    CapabilityLevel::S3,
    CapabilityLevel::S4,
    CapabilityLevel::S5,
    CapabilityLevel::S6,
    CapabilityLevel::Unsupported,
];

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// 段階に、`new` の規則を満たす理由と根拠を添える。
fn value(level: CapabilityLevel) -> CapabilityQuery {
    CapabilityQuery {
        level,
        unsupported_reason: (level == CapabilityLevel::Unsupported)
            .then_some(UnsupportedReason::NotSupported),
        evidence: matches!(
            level,
            CapabilityLevel::S3 | CapabilityLevel::S4 | CapabilityLevel::S5 | CapabilityLevel::S6
        )
        .then_some(CapabilityEvidence::RuntimeApi),
    }
}

/// 受けた記述子の値の写し。
#[derive(Debug)]
struct Received {
    dimension: TextureDimension,
    size: TextureExtent,
    mip_level_count: u32,
    sample_count: u32,
    format: TextureFormat,
    usage: TextureUsage,
    view_formats: usize,
}

/// 能力の値と作成の返しを差し替えられる試験用の device。差し替えが無ければ全部 `S2`。
struct Dev {
    keys: Vec<(FeatureId, CapabilityLevel)>,
    sampling: CapabilityLevel,
    sampling_of: Vec<(TextureFormat, CapabilityLevel)>,
    errors: Vec<(TextureFormat, ContractError)>,
    error_for_all: Option<ContractError>,
    unchecked: bool,
    received: RefCell<Vec<Received>>,
    created: Cell<usize>,
    destroyed: Cell<usize>,
}

impl Dev {
    fn new() -> Self {
        Self {
            keys: Vec::new(),
            sampling: CapabilityLevel::S2,
            sampling_of: Vec::new(),
            errors: Vec::new(),
            error_for_all: None,
            unchecked: false,
            received: RefCell::new(Vec::new()),
            created: Cell::new(0),
            destroyed: Cell::new(0),
        }
    }

    fn sampling_level(&self, format: TextureFormat) -> CapabilityLevel {
        self.sampling_of
            .iter()
            .find(|(f, _)| *f == format)
            .map_or(self.sampling, |(_, l)| *l)
    }

    fn calls(&self) -> usize {
        self.received.borrow().len()
    }

    fn check(&self, rows: &[TextureFormatRow]) -> Result<(), Vec<TextureFormatCreateViolation>> {
        check_texture_format_creation(self, self, rows)
    }
}

impl Capabilities for Dev {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.keys
            .iter()
            .find(|(k, _)| *k == feature)
            .map_or(CapabilityLevel::S2, |(_, l)| *l)
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn texture_format_features(&self, format: TextureFormat) -> TextureFormatFeatures {
        let level = self.sampling_level(format);
        if level == CapabilityLevel::S0 {
            return TextureFormatFeatures::capture_failed();
        }
        let elements: Vec<_> = TextureFormatFeature::ALL
            .iter()
            .map(|&f| {
                let l = if f == TextureFormatFeature::UsageTextureBinding {
                    level
                } else {
                    CapabilityLevel::S2
                };
                (f, value(l))
            })
            .collect();
        TextureFormatFeatures::new(value(CapabilityLevel::S2), &elements).unwrap()
    }
}

impl TextureOps for Dev {
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError> {
        self.received.borrow_mut().push(Received {
            dimension: desc.dimension,
            size: desc.size,
            mip_level_count: desc.mip_level_count,
            sample_count: desc.sample_count,
            format: desc.format,
            usage: desc.usage,
            view_formats: desc.view_formats.len(),
        });
        let replaced = self
            .errors
            .iter()
            .find(|(f, _)| *f == desc.format)
            .map(|(_, e)| e)
            .or(self.error_for_all.as_ref());
        if let Some(e) = replaced {
            return Err(e.clone());
        }
        if !self.unchecked {
            validate_texture_descriptor(desc, u32::MAX, u32::MAX, u32::MAX, u32::MAX)?;
            validate_texture_capabilities(desc, self)?;
        }
        self.created.set(self.created.get() + 1);
        let id = self.created.get() as u64;
        Ok(TextureHandle::__backend_new(1, id, 1, desc))
    }

    fn destroy_texture(&self, _texture: TextureHandle) {
        self.destroyed.set(self.destroyed.get() + 1);
    }

    fn create_view<'t>(
        &self,
        _texture: &'t TextureHandle,
        _desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError> {
        Err(ContractError::InvalidArgument("unused".into()))
    }

    fn destroy_view(&self, _view: TextureView<'_>) {}

    fn create_external_texture<'v>(
        &self,
        _desc: &ExternalTextureDescriptor<'_>,
        _planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError> {
        Err(ContractError::InvalidArgument("unused".into()))
    }

    fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}

    fn create_sampler(
        &self,
        _desc: &SamplerDescriptor<'_>,
    ) -> Result<SamplerHandle, ContractError> {
        Err(ContractError::InvalidArgument(
            "samplers are not used".to_string(),
        ))
    }
}

fn formats() -> Vec<(TextureFormat, FeatureId)> {
    TEXTURE_FORMAT_ROWS
        .iter()
        .flat_map(|r| r.keys.iter())
        .map(|k| (k.format, k.key))
        .collect()
}

fn key_of(format: TextureFormat) -> FeatureId {
    formats().into_iter().find(|(f, _)| *f == format).unwrap().1
}

/// 形式の要る機能を持つ最初の形式と、その機能の鍵。
fn format_with_feature() -> (TextureFormat, FeatureId) {
    formats()
        .into_iter()
        .find_map(|(f, _)| f.required_feature().map(|k| (f, k)))
        .unwrap()
}

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    }
}

/// `format` の要素を `level` にし、その形式の作成に `error` を返して検査する。
fn check_with_error(
    format: TextureFormat,
    level: CapabilityLevel,
    error: ContractError,
) -> Result<(), Vec<TextureFormatCreateViolation>> {
    let mut dev = Dev::new();
    dev.sampling_of.push((format, level));
    dev.errors.push((format, error));
    dev.check(TEXTURE_FORMAT_ROWS)
}

#[test]
fn agreeing_device_passes_for_every_level() {
    let count = formats().len();
    for level in LEVELS {
        let mut dev = Dev::new();
        dev.sampling = level;
        assert_eq!(dev.check(TEXTURE_FORMAT_ROWS), Ok(()), "{level:?}");
        assert_eq!(dev.calls(), count, "{level:?}");
        let expected = if satisfies(level, CapabilityLevel::S2) {
            count
        } else {
            0
        };
        assert_eq!(dev.created.get(), expected, "{level:?}");
        assert_eq!(dev.destroyed.get(), expected, "{level:?}");
    }
}

#[test]
fn missing_required_feature_is_accepted() {
    let (format, feature) = format_with_feature();
    for level in [CapabilityLevel::Unsupported, CapabilityLevel::S0] {
        let mut dev = Dev::new();
        for (f, _) in formats() {
            if f.required_feature() == Some(feature) {
                dev.sampling_of.push((f, CapabilityLevel::Unsupported));
            }
        }
        dev.keys.push((feature, level));
        assert_eq!(
            dev.check(TEXTURE_FORMAT_ROWS),
            Ok(()),
            "{format:?} {level:?}"
        );
        assert_eq!(dev.created.get(), dev.destroyed.get());
    }
}

#[test]
fn wrong_required_feature_refusal_is_reported() {
    let (format, feature) = format_with_feature();
    let level = CapabilityLevel::Unsupported;
    // 試験用の device の `query` は S2。1 件目は値の食い違い、2 件目は値が合うが S2 を満たす。
    let wrong = [
        insufficient(feature, CapabilityLevel::S2, CapabilityLevel::Unsupported),
        insufficient(feature, CapabilityLevel::S2, CapabilityLevel::S2),
    ];
    for error in wrong {
        assert_eq!(
            check_with_error(format, level, error.clone()),
            Err(vec![TextureFormatCreateViolation::ErrorMismatch {
                format,
                level,
                error,
            }])
        );
    }
}

#[test]
fn created_despite_unsupported_is_reported() {
    let format = TextureFormat::Rgba8Unorm;
    let mut dev = Dev::new();
    dev.unchecked = true;
    dev.sampling_of.push((format, CapabilityLevel::Unsupported));
    assert_eq!(
        dev.check(TEXTURE_FORMAT_ROWS),
        Err(vec![TextureFormatCreateViolation::Created {
            format,
            level: CapabilityLevel::Unsupported,
        }])
    );
    assert_eq!(dev.created.get(), formats().len());
    assert_eq!(dev.destroyed.get(), dev.created.get());
}

#[test]
fn unsupported_operation_error_is_reported() {
    let format = TextureFormat::Rgba8Unorm;
    let error = ContractError::Unsupported {
        op: "create_texture",
        backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
    };
    assert_eq!(
        check_with_error(format, CapabilityLevel::Unsupported, error.clone()),
        Err(vec![TextureFormatCreateViolation::ErrorMismatch {
            format,
            level: CapabilityLevel::Unsupported,
            error,
        }])
    );
}

#[test]
fn wrong_fields_are_reported() {
    let format = TextureFormat::Rgba8Unorm;
    assert_eq!(format.required_feature(), None);
    let key = key_of(format);
    let level = CapabilityLevel::Unsupported;
    let right = insufficient(key, CapabilityLevel::S2, level);
    assert_eq!(check_with_error(format, level, right), Ok(()));

    let wrong = [
        insufficient(key_of(TextureFormat::R8Unorm), CapabilityLevel::S2, level),
        insufficient(key, CapabilityLevel::S1, level),
        insufficient(key, CapabilityLevel::S2, CapabilityLevel::S1),
    ];
    for error in wrong {
        assert_eq!(
            check_with_error(format, level, error.clone()),
            Err(vec![TextureFormatCreateViolation::ErrorMismatch {
                format,
                level,
                error,
            }])
        );
    }
}

#[test]
fn refused_usable_format_is_reported() {
    let format = TextureFormat::Rgba8Unorm;
    let level = CapabilityLevel::S2;
    let errors = [
        insufficient(key_of(format), CapabilityLevel::S2, level),
        ContractError::AllocationFailed {
            requested_bytes: 64,
        },
    ];
    for error in errors {
        assert_eq!(
            check_with_error(format, level, error.clone()),
            Err(vec![TextureFormatCreateViolation::Refused {
                format,
                level,
                error,
            }])
        );
    }
}

#[test]
fn required_feature_disagreeing_with_element_is_reported() {
    let (_, feature) = format_with_feature();
    let mut dev = Dev::new();
    dev.keys.push((feature, CapabilityLevel::Unsupported));
    let expected: Vec<_> = formats()
        .into_iter()
        .filter(|(f, _)| f.required_feature() == Some(feature))
        .map(|(format, _)| TextureFormatCreateViolation::Refused {
            format,
            level: CapabilityLevel::S2,
            error: insufficient(feature, CapabilityLevel::S2, CapabilityLevel::Unsupported),
        })
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(dev.check(TEXTURE_FORMAT_ROWS), Err(expected));
}

#[test]
fn violations_keep_row_order_and_empty_rows_pass() {
    let all = formats();
    let picked = [all[0].0, all[all.len() / 2].0, all[all.len() - 1].0];
    let mut dev = Dev::new();
    dev.unchecked = true;
    for format in [picked[2], picked[0], picked[1]] {
        dev.sampling_of.push((format, CapabilityLevel::Unsupported));
    }
    let expected: Vec<_> = picked
        .into_iter()
        .map(|format| TextureFormatCreateViolation::Created {
            format,
            level: CapabilityLevel::Unsupported,
        })
        .collect();
    assert_eq!(dev.check(TEXTURE_FORMAT_ROWS), Err(expected));

    let dev = Dev::new();
    assert_eq!(dev.check(&[]), Ok(()));
    assert_eq!(dev.calls(), 0);
}

#[test]
fn descriptor_uses_sampling_usage_and_block_multiple() {
    let dev = Dev::new();
    assert_eq!(dev.check(TEXTURE_FORMAT_ROWS), Ok(()));
    let received = dev.received.borrow();
    assert_eq!(received.len(), formats().len());
    for (r, (format, _)) in received.iter().zip(formats()) {
        let (width, height) = format.block_dimensions();
        assert_eq!(r.format, format);
        assert_eq!(r.dimension, TextureDimension::D2);
        assert_eq!(
            r.size,
            TextureExtent {
                width: width * 4,
                height: height * 4,
                depth_or_array_layers: 1,
            }
        );
        assert_eq!(r.mip_level_count, 1);
        assert_eq!(r.sample_count, 1);
        assert_eq!(r.usage, TextureUsage::TEXTURE_BINDING);
        assert_eq!(r.view_formats, 0);
    }
}

#[test]
fn check_composes_with_test_frame_judge() {
    let subject = Subject::from_parts("texture_format_creation_check", &[], &[]).unwrap();
    let declared = Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).unwrap();
    let setting = |configured: bool| {
        RunSetting::from_lookup(move |n| {
            (configured && n == COMBINATION_ENV)
                .then(|| OsString::from(MachineCombination::MetalMacMini.name()))
        })
    };
    let calls = Cell::new(0u32);
    let run = |dev: &Dev| {
        calls.set(calls.get() + 1);
        RunResult::Verdict(if dev.check(TEXTURE_FORMAT_ROWS).is_ok() {
            Verdict::Match
        } else {
            Verdict::Mismatch
        })
    };
    let mut agreeing = Dev::new();
    agreeing.sampling = CapabilityLevel::Unsupported;
    let mut broken = Dev::new();
    broken.sampling = CapabilityLevel::Unsupported;
    broken.error_for_all = Some(ContractError::Unsupported {
        op: "create_texture",
        backend: fandhe_silicon_core::capability::BackendKind::Metal,
    });

    let o = judge(&subject, &declared, &setting(true), |_| run(&agreeing));
    assert_eq!(*o.label(), Label::Ok);
    assert_eq!(calls.get(), 1);

    let o = judge(&subject, &declared, &setting(true), |_| run(&broken));
    assert_eq!(*o.label(), Label::Ng);
    assert_eq!(calls.get(), 2);

    let o = judge(&subject, &declared, &setting(false), |_| run(&agreeing));
    assert_eq!(*o.label(), Label::NotRun(NotRunReason::NotConfigured));
    assert_eq!(calls.get(), 2);
}
