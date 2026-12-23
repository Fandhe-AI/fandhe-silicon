//! `adapter` module の型の形を、外の crate から公開のパスだけで固定する試験（TASK-1408）。
#![deny(unreachable_patterns)]

use std::collections::HashSet;

use fandhe_silicon_core::adapter::{
    AdapterInfo, AdapterOptions, DeviceType, FeatureLevel, FeatureLevelSupport, InfoValue,
    PowerPreference, UnavailableReason,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};

const ALL_DEVICE_TYPES: [DeviceType; 5] = [
    DeviceType::Other,
    DeviceType::IntegratedGpu,
    DeviceType::DiscreteGpu,
    DeviceType::VirtualGpu,
    DeviceType::Cpu,
];

const ALL_BACKENDS: [BackendKind; 5] = [
    BackendKind::Metal,
    BackendKind::Vulkan,
    BackendKind::Cuda,
    BackendKind::Dx12Compute,
    BackendKind::Gl,
];

fn device_type_name(t: DeviceType) -> &'static str {
    match t {
        DeviceType::Other => "other",
        DeviceType::IntegratedGpu => "integrated",
        DeviceType::DiscreteGpu => "discrete",
        DeviceType::VirtualGpu => "virtual",
        DeviceType::Cpu => "cpu",
        _ => "unknown",
    }
}

// DEV-258
#[test]
fn device_type_has_five_values() {
    let set: HashSet<DeviceType> = ALL_DEVICE_TYPES.into_iter().collect();
    assert_eq!(set.len(), 5);
    let names: Vec<String> = ALL_DEVICE_TYPES.iter().map(|v| format!("{v:?}")).collect();
    assert_eq!(
        names,
        ["Other", "IntegratedGpu", "DiscreteGpu", "VirtualGpu", "Cpu"]
    );
}

// DEV-258
#[test]
fn device_type_stays_non_exhaustive() {
    let names: Vec<&str> = ALL_DEVICE_TYPES
        .iter()
        .map(|t| device_type_name(*t))
        .collect();
    assert_eq!(names, ["other", "integrated", "discrete", "virtual", "cpu"]);
}

fn power_name(p: PowerPreference) -> &'static str {
    match p {
        PowerPreference::None => "none",
        PowerPreference::LowPower => "low",
        PowerPreference::HighPerformance => "high",
        _ => "unknown",
    }
}

// DEV-241
#[test]
fn power_preference_defaults_to_none() {
    assert_eq!(PowerPreference::default(), PowerPreference::None);
    assert_ne!(PowerPreference::None, PowerPreference::LowPower);
    assert_ne!(PowerPreference::None, PowerPreference::HighPerformance);
    assert_ne!(PowerPreference::LowPower, PowerPreference::HighPerformance);
    assert_eq!(power_name(PowerPreference::None), "none");
    assert_eq!(power_name(PowerPreference::LowPower), "low");
    assert_eq!(power_name(PowerPreference::HighPerformance), "high");
}

// DEV-241
#[test]
fn options_default_has_no_conditions() {
    // `Default` を持たない型でも `AdapterOptions` の既定値が作れる。
    #[derive(Debug, PartialEq)]
    struct Surface(u32);

    let mut o = AdapterOptions::<Surface>::default();
    assert_eq!(o.power_preference, PowerPreference::None);
    assert!(!o.force_fallback_adapter);
    assert_eq!(o.compatible_surface, None);

    o.power_preference = PowerPreference::HighPerformance;
    o.force_fallback_adapter = true;
    o.compatible_surface = Some(Surface(7));
    assert_eq!(o.power_preference, PowerPreference::HighPerformance);
    assert!(o.force_fallback_adapter);
    assert_eq!(o.compatible_surface, Some(Surface(7)));

    let d: AdapterOptions = AdapterOptions::default();
    assert!(d.compatible_surface.is_none());
}

// DEV-252
#[test]
fn options_default_asks_for_core_level() {
    let base: AdapterOptions = AdapterOptions::default();
    assert_eq!(base.feature_level, FeatureLevel::Core);

    let mut o: AdapterOptions = AdapterOptions::default();
    o.feature_level = FeatureLevel::Compatibility;
    assert_eq!(o.feature_level, FeatureLevel::Compatibility);
    assert_eq!(o.power_preference, PowerPreference::None);
    assert!(!o.force_fallback_adapter);
    assert!(o.compatible_surface.is_none());
    assert_ne!(o, base);
}

// DEV-262
#[test]
fn info_new_keeps_backend_and_type() {
    let none = UnavailableReason::NoSource;
    let mut count = 0;
    for backend in ALL_BACKENDS {
        for device_type in ALL_DEVICE_TYPES {
            let info = AdapterInfo::new(backend, device_type);
            assert_eq!(info.backend, backend);
            assert_eq!(info.device_type, device_type);
            assert_eq!(info.name, InfoValue::Unavailable(none));
            assert_eq!(info.vendor, InfoValue::Unavailable(none));
            assert_eq!(info.device, InfoValue::Unavailable(none));
            assert_eq!(info.device_pci_bus_id, InfoValue::Unavailable(none));
            assert_eq!(info.driver, InfoValue::Unavailable(none));
            assert_eq!(info.driver_info, InfoValue::Unavailable(none));
            assert_eq!(info.subgroup_min_size, InfoValue::Unavailable(none));
            assert_eq!(info.subgroup_max_size, InfoValue::Unavailable(none));
            assert_eq!(info.transient_saves_memory, InfoValue::Unavailable(none));
            count += 1;
        }
    }
    assert_eq!(count, 25);
}

fn base_info() -> AdapterInfo {
    AdapterInfo::new(BackendKind::Vulkan, DeviceType::DiscreteGpu)
}

/// 1 つの欄へ 3 つの状態を順に代入し、読み戻し・`clone`・1 欄だけ違う値との不等を確かめる。
macro_rules! check_field {
    ($field:ident, $known:expr) => {{
        let states = [
            InfoValue::Known($known),
            InfoValue::Unavailable(UnavailableReason::NotExposed),
            InfoValue::ReadFailed {
                op: "read",
                detail: "failed".to_string(),
            },
        ];
        for state in states {
            let mut info = base_info();
            info.$field = state.clone();
            assert_eq!(info.$field, state);
            let copy = info.clone();
            assert_eq!(copy, info);
            assert_ne!(info, base_info());
        }
    }};
}

// DEV-258
#[test]
fn info_fields_hold_each_state() {
    check_field!(name, "adapter".to_string());
    check_field!(vendor, 1_u32);
    check_field!(device, 2_u32);
    check_field!(device_pci_bus_id, "0000:01:00.0".to_string());
    check_field!(driver, "driver".to_string());
    check_field!(driver_info, "detail".to_string());
    check_field!(subgroup_min_size, 8_u32);
    check_field!(subgroup_max_size, 64_u32);
    check_field!(transient_saves_memory, true);
}

fn level_name(l: FeatureLevel) -> &'static str {
    match l {
        FeatureLevel::Core => "core",
        FeatureLevel::Compatibility => "compat",
        _ => "unknown",
    }
}

fn support_name(s: FeatureLevelSupport) -> &'static str {
    match s {
        FeatureLevelSupport::Supported => "supported",
        FeatureLevelSupport::Unsupported(_) => "unsupported",
        _ => "unknown",
    }
}

// DEV-251
#[test]
fn feature_level_values() {
    assert_eq!(FeatureLevel::default(), FeatureLevel::Core);
    assert_ne!(FeatureLevel::Core, FeatureLevel::Compatibility);
    assert_eq!(level_name(FeatureLevel::Core), "core");
    assert_eq!(level_name(FeatureLevel::Compatibility), "compat");

    let unsupported = FeatureLevelSupport::Unsupported(UnsupportedReason::NotSupported);
    assert_ne!(FeatureLevelSupport::Supported, unsupported);
    assert_eq!(
        unsupported,
        FeatureLevelSupport::Unsupported(UnsupportedReason::NotSupported)
    );
    assert_ne!(
        unsupported,
        FeatureLevelSupport::Unsupported(UnsupportedReason::NoApi)
    );
    assert_eq!(support_name(FeatureLevelSupport::Supported), "supported");
    assert_eq!(support_name(unsupported), "unsupported");
}

fn value_name(v: &InfoValue<u32>) -> &'static str {
    match v {
        InfoValue::Known(_) => "known",
        InfoValue::Unavailable(_) => "unavailable",
        InfoValue::ReadFailed { .. } => "failed",
        _ => "unknown",
    }
}

fn reason_name(r: UnavailableReason) -> &'static str {
    match r {
        UnavailableReason::NoSource => "no-source",
        UnavailableReason::NotExposed => "not-exposed",
        _ => "unknown",
    }
}

// DEV-258
#[test]
fn info_value_and_reason_stay_non_exhaustive() {
    let failed = |op: &'static str, detail: &str| InfoValue::<u32>::ReadFailed {
        op,
        detail: detail.to_string(),
    };
    let values = [
        InfoValue::<u32>::Known(0),
        InfoValue::Unavailable(UnavailableReason::NoSource),
        InfoValue::Unavailable(UnavailableReason::NotExposed),
        failed("read", "x"),
    ];
    for (i, a) in values.iter().enumerate() {
        for (j, b) in values.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
    }
    assert_eq!(failed("read", "x"), failed("read", "x"));
    assert_ne!(failed("read", "x"), failed("read", "y"));
    assert_ne!(failed("read", "x"), failed("write", "x"));

    let names: Vec<&str> = values.iter().map(value_name).collect();
    assert_eq!(names, ["known", "unavailable", "unavailable", "failed"]);
    assert_eq!(reason_name(UnavailableReason::NoSource), "no-source");
    assert_eq!(reason_name(UnavailableReason::NotExposed), "not-exposed");
}

// DEV-247
#[test]
fn unified_memory_decides_type() {
    let table = [
        (Some(true), DeviceType::IntegratedGpu),
        (Some(false), DeviceType::DiscreteGpu),
        (None, DeviceType::Other),
    ];
    for (input, expected) in table {
        assert_eq!(DeviceType::from_unified_memory(input), expected);
    }
}

// DEV-246
#[test]
fn physical_device_type_maps_known_values() {
    let table = [
        (0, DeviceType::Other),
        (1, DeviceType::IntegratedGpu),
        (2, DeviceType::DiscreteGpu),
        (3, DeviceType::VirtualGpu),
        (4, DeviceType::Cpu),
        (i32::MIN, DeviceType::Other),
        (-1, DeviceType::Other),
        (5, DeviceType::Other),
        (1_000_000, DeviceType::Other),
        (i32::MAX, DeviceType::Other),
    ];
    for (input, expected) in table {
        assert_eq!(DeviceType::from_physical_device_type(input), expected);
    }
}

// DEV-248
#[test]
fn integrated_attribute_accepts_zero_and_one() {
    let table = [(1, DeviceType::IntegratedGpu), (0, DeviceType::DiscreteGpu)];
    for (input, expected) in table {
        let got = DeviceType::from_integrated_attribute("read_attribute", Ok(input));
        assert!(matches!(got, Ok(t) if t == expected), "{input}: {got:?}");
    }
}

// DEV-246
#[test]
fn integrated_attribute_failure_is_device_unavailable() {
    let table = [
        (Ok(i32::MIN), "read_attribute: unexpected value"),
        (Ok(-1), "read_attribute: unexpected value"),
        (Ok(2), "read_attribute: unexpected value"),
        (Ok(i32::MAX), "read_attribute: unexpected value"),
        (Err("code 3".to_string()), "read_attribute: code 3"),
    ];
    for (input, expected) in table {
        let got = DeviceType::from_integrated_attribute("read_attribute", input);
        let Err(ContractError::DeviceUnavailable(s)) = got else {
            panic!("DeviceUnavailable ではない: {got:?}");
        };
        assert_eq!(s, expected);
    }
}
